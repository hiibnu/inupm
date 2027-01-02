//! Which event makes which item, for whom. The table of section 49, in the same
//! change as what happened, after its own writes.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use inupm_protocol::{
    ApprovalId, CheckInId, CommentId, ConversationId, DocCommentId, DocId, GoalId, MemberId,
    MessageId, ProjectId, RecordKey, RunSubject, Scope, TaskId,
};
use sqlx::{FromRow, types::Json};

use crate::{
    Result,
    teams::called,
    workspaces::{Change, Step, visible},
};

/// What someone said, or changed about what they said.
#[derive(Clone, Copy)]
pub struct Words<'a> {
    pub body: &'a str,
    /// Those of them that can call everyone: all, but for a rule without the
    /// names of people that were filled in.
    pub typed: &'a str,
    /// They were there before. Then they can call someone, but answer nobody.
    pub is_edit: bool,
}

impl<'a> Words<'a> {
    pub fn new(body: &'a str) -> Self {
        Self {
            body,
            typed: body,
            is_edit: false,
        }
    }
}

/// What an item is about.
#[derive(Clone, Copy)]
enum Source {
    Message(MessageId),
    Task(TaskId),
    Comment(TaskId, CommentId),
    Approval(ApprovalId),
    DocComment(DocId, DocCommentId),
    CheckIn(GoalId, CheckInId),
}

const MENTION: &str = "mention";

/// Makes an item for each of these people with their reason. Whoever caused it gets none,
/// unless a rule did it in their name.
/// Of the reasons for the same words only a mention wins over one that is there
/// already. Everything else that happens again comes up again, also a comment on
/// a document with each answer. There a mention stays one until it is read.
async fn tell(
    change: &mut Change<'_>,
    people: &BTreeMap<i64, &'static str>,
    source: Source,
) -> Step {
    tell_from(change, change.me, people, source).await
}

/// The same in the name of `from`.
async fn tell_from(
    change: &mut Change<'_>,
    from: MemberId,
    people: &BTreeMap<i64, &'static str>,
    source: Source,
) -> Step {
    let from = i64::from(from);
    let is_by_rule = change.acting.is_some();
    let others = people.iter().filter(|(id, _)| is_by_rule || **id != from);
    let others: Vec<_> = others.map(|(id, why)| (*id, *why)).collect();
    if others.is_empty() {
        return Ok(());
    }
    change.may_tell()?;
    // At once, so that a batch which is taken back costs as much.
    let told = put(change, from, others, source).await?;
    change.owe_items(told);
    Ok(())
}

/// Writes them down and returns how many there are, without asking any limit.
async fn put(
    change: &mut Change<'_>,
    from: i64,
    people: Vec<(i64, &str)>,
    source: Source,
) -> Result<u32> {
    let (who, why): (Vec<i64>, Vec<&str>) = people.into_iter().unzip();
    let [mut message, mut task, mut comment, mut approval] = [None::<i64>; 4];
    let [mut doc, mut doc_comment, mut goal, mut check_in] = [None::<i64>; 4];
    match source {
        Source::Message(id) => message = Some(id.into()),
        Source::Task(id) => task = Some(id.into()),
        Source::Comment(on, id) => (task, comment) = (Some(on.into()), Some(id.into())),
        Source::Approval(id) => approval = Some(id.into()),
        Source::DocComment(on, id) => (doc, doc_comment) = (Some(on.into()), Some(id.into())),
        Source::CheckIn(on, id) => (goal, check_in) = (Some(on.into()), Some(id.into())),
    }
    let insert = "
        INSERT INTO inbox_items AS known (workspace_id, member_id, reason, message_id, task_id,
            comment_id, approval_id, from_id, at, raised, shown_at, doc_id, doc_comment_id,
            goal_id, check_in_id, rule_id)
        SELECT $1, who, why, $4, $5, $6, $7, $8, $9, $10, $9, $11, $12, $13, $14,
            $15
        FROM unnest($2::bigint[], $3::text[]) AS it (who, why)
        ON CONFLICT ON CONSTRAINT one_item_for_one_thing DO UPDATE
            SET reason = CASE
                    WHEN known.doc_id IS NOT NULL AND known.reason = 'mention' AND NOT known.is_read
                    THEN known.reason ELSE excluded.reason
                END,
                from_id = excluded.from_id, rule_id = excluded.rule_id, at = excluded.at,
                raised = excluded.raised, shown_at = excluded.shown_at, later_until = NULL,
                is_read = false, is_cleared = false
            WHERE known.class <> 'words' OR known.doc_id IS NOT NULL
                OR known.reason <> 'mention' AND excluded.reason = 'mention'
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(who).bind(why);
    let query = query.bind(message).bind(task).bind(comment);
    let query = query.bind(approval).bind(from);
    let query = query.bind(change.now).bind(change.next_seq);
    let query = query.bind(doc).bind(doc_comment);
    let query = query.bind(goal).bind(check_in);
    let query = query.bind(change.rule_id());
    let done = query.execute(&mut *change.conn).await?;
    Ok(u32::try_from(done.rows_affected())?)
}

/// Nobody answered when `by` called the others there. No limit refuses it: the
/// call is over in any case, and how often someone rings has a limit of its own.
pub async fn missed(
    change: &mut Change<'_>,
    call: MessageId,
    conversation: ConversationId,
    by: MemberId,
) -> Result<()> {
    let by = i64::from(by);
    let mut people = people_in(change, conversation).await?;
    people.retain(|it| it.id != by);
    let people = people.iter().map(|it| (it.id, "missed_call")).collect();
    put(change, by, people, Source::Message(call)).await?;
    Ok(())
}

/// Tells each of these people the texts of a run of the rule that acts.
pub async fn told_by_rule(
    change: &mut Change<'_>,
    run: i64,
    about: RunSubject,
    texts: &BTreeMap<MemberId, String>,
) -> Result<()> {
    let insert = "
        INSERT INTO inbox_items (workspace_id, member_id, reason, from_id, at, raised, shown_at,
            rule_id, run_id, told, told_about)
        VALUES ($1, $2, 'rule', $3, $4, $5, $4, $6, $7, $8, $9) RETURNING id
    ";
    for (&member, text) in texts {
        let query = sqlx::query_scalar::<_, i64>(insert).bind(change.workspace_id());
        let query = query.bind(i64::from(member)).bind(i64::from(change.me));
        let query = query.bind(change.now).bind(change.next_seq);
        let query = query.bind(change.rule_id()).bind(run);
        let query = query.bind(text).bind(Json(about));
        let id = query.fetch_one(&mut *change.conn).await?.try_into()?;
        change.own_of(member, RecordKey::InboxItem { id }, [false, true]);
    }
    change.owe_items(u32::try_from(texts.len())?);
    Ok(())
}

/// Someone who can be called.
#[derive(FromRow)]
struct Person {
    id: i64,
    /// They said themselves that they are not there.
    is_away: bool,
}

/// Who works here and is in the conversation.
async fn people_in(change: &mut Change<'_>, id: ConversationId) -> Result<Vec<Person>> {
    let people = "
        SELECT m.id, m.availability = 'away' AS is_away FROM conversation_members i
            JOIN members m ON m.workspace_id = i.workspace_id AND m.id = i.member_id
        WHERE i.workspace_id = $1 AND i.conversation_id = $2 AND m.is_active
    ";
    let query = sqlx::query_as(people).bind(change.workspace_id());
    Ok(query
        .bind(i64::from(id))
        .fetch_all(&mut *change.conn)
        .await?)
}

/// Who works here and sees a project, a channel, or the goals.
async fn people_at(change: &mut Change<'_>, scope: Scope) -> Result<Vec<Person>> {
    let people = "
        SELECT id, availability = 'away' AS is_away FROM members WHERE workspace_id = $1 AND is_active
    ";
    let query = sqlx::query_as::<_, Person>(people).bind(change.workspace_id());
    let mut people = query.fetch_all(&mut *change.conn).await?;
    let members = people.iter().map(|it| it.id.try_into());
    let members = members.collect::<Result<Vec<MemberId>, _>>()?;
    let visible = visible(
        change.conn,
        change.workspace,
        &members,
        Some(&[scope].into()),
    )
    .await?;
    let seeing: HashSet<_> = members
        .into_iter()
        .filter(|it| visible.sees(*it, scope))
        .collect();
    people.retain(|it| MemberId::try_from(it.id).is_ok_and(|id| seeing.contains(&id)));
    Ok(people)
}

/// Whether a text has a word, or a few in a row. Both are in small letters. The
/// same as `has_word` in the domain, which folds both for each word.
pub fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// Which of these people a text calls: by name, with a team, with everyone, or
/// with a keyword of theirs.
async fn mentioned(
    change: &mut Change<'_>,
    Words { body, typed, .. }: Words<'_>,
    people: &[Person],
) -> Result<BTreeSet<i64>> {
    if body.is_empty() || people.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut found = called(change, &[Some(body)]).await?;
    if typed != body && (found.is_everyone || found.is_here) {
        let typed = called(change, &[Some(typed)]).await?;
        found.is_everyone &= typed.is_everyone;
        found.is_here &= typed.is_here;
    }
    let called = found;
    let named: HashSet<_> = called.people.into_iter().map(i64::from).collect();
    let mut reached: BTreeSet<_> = people
        .iter()
        .filter(|it| called.is_everyone || called.is_here && !it.is_away || named.contains(&it.id))
        .map(|it| it.id)
        .collect();
    let keywords = "
        SELECT word, array_agg(member_id) FROM keywords
        WHERE workspace_id = $1 AND member_id = ANY($2) GROUP BY word
    ";
    let ids: Vec<_> = people.iter().map(|it| it.id).collect();
    let query = sqlx::query_as::<_, (String, Vec<i64>)>(keywords).bind(change.workspace_id());
    let keywords = query.bind(ids).fetch_all(&mut *change.conn).await?;
    if !keywords.is_empty() {
        let text = body.to_lowercase();
        for (word, of) in keywords {
            if has_word(&text, &word.to_lowercase()) {
                reached.extend(of);
            }
        }
    }
    Ok(reached)
}

/// Someone wrote a message or a reply, or other words for it. Only the body
/// counts: a quote was said elsewhere. Must follow what makes people follow the
/// thread.
pub async fn said(
    change: &mut Change<'_>,
    id: MessageId,
    conversation: ConversationId,
    thread: Option<MessageId>,
    words: Words<'_>,
) -> Step {
    let people = people_in(change, conversation).await?;
    let mut reasons = BTreeMap::new();
    if let Some(thread) = thread.filter(|_| !words.is_edit) {
        let follow = "
            SELECT member_id FROM thread_marks
            WHERE workspace_id = $1 AND thread_id = $2 AND coalesce(choice, is_involved)
        ";
        let query = sqlx::query_scalar::<_, i64>(follow).bind(change.workspace_id());
        let query = query.bind(i64::from(thread));
        let follow: HashSet<_> = query
            .fetch_all(&mut *change.conn)
            .await?
            .into_iter()
            .collect();
        let follow = people.iter().filter(|it| follow.contains(&it.id));
        reasons.extend(follow.map(|it| (it.id, "reply")));
    }
    let mentioned = mentioned(change, words, &people).await?;
    reasons.extend(mentioned.into_iter().map(|it| (it, MENTION)));
    tell(change, &reasons, Source::Message(id)).await
}

/// Someone wrote a comment, or other words for it. `answers` is the comment
/// above it.
pub async fn commented(
    change: &mut Change<'_>,
    id: CommentId,
    (task, project): (TaskId, ProjectId),
    answers: Option<CommentId>,
    words: Words<'_>,
) -> Step {
    let people = people_at(change, Scope::Project { id: project }).await?;
    let mut reasons = BTreeMap::new();
    if !words.is_edit {
        let take_part = "
            SELECT who, bool_or(is_answered) FROM (
                SELECT owner_id AS who, false AS is_answered
                FROM tasks WHERE workspace_id = $1 AND id = $2
                UNION ALL SELECT created_by, false FROM tasks t
                WHERE t.workspace_id = $1 AND t.id = $2 AND NOT EXISTS (
                    SELECT 1 FROM task_changes c
                    WHERE c.workspace_id = $1 AND c.task_id = $2 AND c.number = 1
                        AND c.rule_id IS NOT NULL
                )
                UNION ALL SELECT member_id, false FROM task_helpers
                WHERE workspace_id = $1 AND task_id = $2
                UNION ALL SELECT author_id, id IS NOT DISTINCT FROM $3 FROM comments
                WHERE workspace_id = $1 AND task_id = $2 AND deleted_at IS NULL
            ) AS part GROUP BY who
        ";
        let query = sqlx::query_as::<_, (i64, bool)>(take_part).bind(change.workspace_id());
        let query = query.bind(i64::from(task)).bind(answers.map(i64::from));
        let take_part = query.fetch_all(&mut *change.conn).await?;
        let seeing: HashSet<_> = people.iter().map(|it| it.id).collect();
        for (who, is_answered) in take_part {
            if seeing.contains(&who) {
                reasons.insert(who, if is_answered { "reply" } else { "comment" });
            }
        }
    }
    let mentioned = mentioned(change, words, &people).await?;
    reasons.extend(mentioned.into_iter().map(|it| (it, MENTION)));
    tell(change, &reasons, Source::Comment(task, id)).await
}

/// Someone commented on a document in `scope`, or answered there. The text of a
/// document itself calls nobody.
pub async fn commented_doc(
    change: &mut Change<'_>,
    (doc, id): (DocId, DocCommentId),
    scope: Scope,
    body: &str,
    is_answer: bool,
) -> Step {
    let people = people_at(change, scope).await?;
    let take_part = "
        SELECT who, bool_or(is_said) FROM (
            SELECT author_id AS who, false AS is_said FROM docs
            WHERE workspace_id = $1 AND id = $2
            UNION ALL SELECT author_id, true FROM doc_comments
            WHERE workspace_id = $1 AND id = $3 AND $4
            UNION ALL SELECT author_id, true FROM doc_answers
            WHERE workspace_id = $1 AND comment_id = $3 AND $4
        ) AS part GROUP BY who
    ";
    let query = sqlx::query_as::<_, (i64, bool)>(take_part).bind(change.workspace_id());
    let query = query
        .bind(i64::from(doc))
        .bind(i64::from(id))
        .bind(is_answer);
    let take_part = query.fetch_all(&mut *change.conn).await?;
    let seeing: HashSet<_> = people.iter().map(|it| it.id).collect();
    let take_part = take_part.into_iter().filter(|it| seeing.contains(&it.0));
    let reason = |is_said| if is_said { "reply" } else { "doc_comment" };
    let mut reasons: BTreeMap<_, _> = take_part.map(|(who, it)| (who, reason(it))).collect();
    let mentioned = mentioned(change, Words::new(body), &people).await?;
    reasons.extend(mentioned.into_iter().map(|it| (it, MENTION)));
    tell(change, &reasons, Source::DocComment(doc, id)).await
}

/// Someone said how a goal goes. Whoever has a part in it hears so: its owner,
/// whoever said something about it, and the owners of the tasks that count.
pub async fn checked_in(change: &mut Change<'_>, goal: GoalId, id: CheckInId) -> Step {
    let people = people_at(change, Scope::Goals).await?;
    let take_part = "
        SELECT owner_id FROM goals WHERE workspace_id = $1 AND id = $2
        UNION SELECT by_id FROM check_ins
        WHERE workspace_id = $1 AND goal_id = $2 AND deleted_at IS NULL
        UNION SELECT t.owner_id FROM goal_tasks l
            JOIN tasks t ON t.workspace_id = l.workspace_id AND t.id = l.task_id
            JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
        WHERE l.workspace_id = $1 AND l.goal_id = $2 AND t.deleted_at IS NULL
            AND p.keeper_id IS NULL
        UNION SELECT t.owner_id FROM goal_projects l
            JOIN tasks t ON t.workspace_id = l.workspace_id AND t.project_id = l.project_id
        WHERE l.workspace_id = $1 AND l.goal_id = $2 AND t.deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(take_part).bind(change.workspace_id());
    let query = query.bind(i64::from(goal));
    let take_part = query.fetch_all(&mut *change.conn).await?;
    let take_part: HashSet<_> = take_part.into_iter().collect();
    let people = people.iter().filter(|it| take_part.contains(&it.id));
    let reasons = people.map(|it| (it.id, "check_in")).collect();
    tell(change, &reasons, Source::CheckIn(goal, id)).await
}

/// What someone reacted to.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Felt {
    Message(MessageId),
    Comment(TaskId, CommentId),
}

/// Someone reacted to words of `author` in `scope`, or took that back.
pub async fn reacted(
    change: &mut Change<'_>,
    to: Felt,
    author: i64,
    scope: Scope,
    is_on: bool,
) -> Step {
    if !is_on {
        return Ok(speak_last(change, to).await?);
    }
    let member = MemberId::try_from(author)?;
    let scopes = [scope].into();
    let visible = visible(change.conn, change.workspace, &[member], Some(&scopes)).await?;
    if !visible.sees(member, scope) {
        return Ok(());
    }
    // Before the next limit, or tries that are refused here would use it up.
    if member != change.me {
        change.may_tell()?;
    }
    // Whoever switches it on and off comes up only a few times.
    let raises = &change.tools.limits.raises;
    if raises.take((change.reader(), to), 1).is_err() {
        return Ok(speak_last(change, to).await?);
    }
    let source = match to {
        Felt::Message(id) => Source::Message(id),
        Felt::Comment(task, id) => Source::Comment(task, id),
    };
    tell(change, &[(author, "reaction")].into(), source).await
}

/// The item names whoever reacted last. With nobody left it is no record, and
/// stays as it is.
async fn speak_last(change: &mut Change<'_>, to: Felt) -> Result<()> {
    let (update, id) = match to {
        Felt::Message(id) => (
            "
                UPDATE inbox_items i SET from_id = last.member_id FROM (
                    SELECT r.member_id FROM reactions r
                        JOIN messages m ON m.workspace_id = r.workspace_id AND m.id = r.message_id
                    WHERE r.workspace_id = $1 AND r.message_id = $2 AND r.member_id <> m.author_id
                    ORDER BY r.at DESC, r.member_id DESC LIMIT 1
                ) AS last
                WHERE i.workspace_id = $1 AND i.message_id = $2 AND i.class = 'reaction'
            ",
            i64::from(id),
        ),
        Felt::Comment(_, id) => (
            "
                UPDATE inbox_items i SET from_id = last.member_id FROM (
                    SELECT r.member_id, c.task_id FROM comment_reactions r
                        JOIN comments c ON c.workspace_id = r.workspace_id AND c.id = r.comment_id
                    WHERE r.workspace_id = $1 AND r.comment_id = $2 AND r.member_id <> c.author_id
                    ORDER BY r.at DESC, r.member_id DESC LIMIT 1
                ) AS last
                WHERE i.workspace_id = $1 AND i.task_id = last.task_id AND i.comment_id = $2
                    AND i.class = 'reaction'
            ",
            i64::from(id),
        ),
    };
    let query = sqlx::query(update).bind(change.workspace_id()).bind(id);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// A task belongs to someone else from now on, because whoever changes
/// something decided so. Not for an undo.
pub async fn assigned(change: &mut Change<'_>, task: TaskId, owner: MemberId) -> Step {
    let to = [(i64::from(owner), "assigned")].into();
    tell(change, &to, Source::Task(task)).await
}

/// It is the turn of these people to answer what `by` asked.
pub async fn asked(
    change: &mut Change<'_>,
    id: ApprovalId,
    by: MemberId,
    turn_of: &[MemberId],
) -> Step {
    let to = turn_of.iter().map(|it| (i64::from(*it), "approval"));
    tell_from(change, by, &to.collect(), Source::Approval(id)).await
}

/// Whoever changes something answered what `by` asked.
pub async fn answered(change: &mut Change<'_>, id: ApprovalId, by: MemberId) -> Step {
    let to = [(i64::from(by), "answered")].into();
    tell(change, &to, Source::Approval(id)).await
}

/// The item names whoever answered last. With no answer left it is no record,
/// and stays as it is.
pub async fn answer_taken_back(change: &mut Change<'_>, id: ApprovalId) -> Result<()> {
    let update = "
        UPDATE inbox_items i SET from_id = last.member_id FROM (
            SELECT member_id FROM approval_people
            WHERE workspace_id = $1 AND approval_id = $2 AND answered_at IS NOT NULL
            ORDER BY answered_at DESC, place DESC LIMIT 1
        ) AS last
        WHERE i.workspace_id = $1 AND i.approval_id = $2 AND i.reason = 'answered'
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// Before a request goes for good: everything about it goes along.
pub async fn forget_approval(change: &mut Change<'_>, id: ApprovalId) -> Result<()> {
    let delete = "
        DELETE FROM inbox_items WHERE workspace_id = $1 AND approval_id = $2
        RETURNING id, member_id, raised
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64)>(delete).bind(change.workspace_id());
    let gone = query.bind(i64::from(id)).fetch_all(&mut *change.conn);
    for (id, member, raised) in gone.await? {
        // Nobody heard of what this very batch made.
        if raised < change.next_seq {
            let record = RecordKey::InboxItem { id: id.try_into()? };
            change.own_of(member.try_into()?, record, [true, false]);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyword_is_a_whole_word() {
        assert!(has_word("tolong cek invoice.", "invoice"));
        assert!(has_word("invoices, lalu invoice", "invoice"));
        assert!(has_word("stok gudang utama habis", "gudang utama"));
        assert!(!has_word("invoices", "invoice"));
        assert!(!has_word("prainvoice", "invoice"));
        assert!(!has_word("", "invoice"));
    }
}
