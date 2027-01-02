//! What rules hear, in the transaction of what happened. It writes down which
//! rules have something to answer, and does nothing else.

use std::collections::BTreeMap;

use inupm_protocol::{
    ConversationId, MemberId, MessageId, RuleHome, RuleTrigger, RunSubject, StageId,
};
use sqlx::types::Json;

use super::{columns, plans::stage_meanings};
use crate::{Result, inbox::has_word, projects::meanings, workspaces::Change};

/// Somebody, or a rule, said something in a conversation.
pub async fn hear_message(
    change: &mut Change<'_>,
    conversation: ConversationId,
    message: MessageId,
    thread: Option<MessageId>,
    body: &str,
) -> Result<()> {
    if body.is_empty() {
        return Ok(());
    }
    let rules = listening(change, RuleHome::Channel { conversation }, "words").await?;
    if rules.is_empty() {
        return Ok(());
    }
    let body = body.to_lowercase();
    let says = |it: &String| has_word(&body, &it.to_lowercase());
    let subject = RunSubject::Message {
        conversation,
        message,
        thread,
    };
    let heard = rules
        .into_iter()
        .filter_map(|(rule, trigger)| match trigger {
            RuleTrigger::Words { words } if words.iter().any(says) => Some((rule, subject)),
            _ => None,
        });
    store(change, heard.collect()).await
}

/// These people are in a conversation from now on.
pub async fn hear_arrivals(
    change: &mut Change<'_>,
    conversation: ConversationId,
    members: &[MemberId],
) -> Result<()> {
    let rules = listening(change, RuleHome::Channel { conversation }, "joined").await?;
    let heard = members.iter().flat_map(|&member| {
        let subject = RunSubject::Person {
            conversation,
            member,
        };
        rules.keys().map(move |rule| (*rule, subject))
    });
    store(change, heard.collect()).await
}

/// These tasks of one project are new.
pub async fn hear_new(change: &mut Change<'_>, project: i64, tasks: &[i64]) -> Result<()> {
    let rules = listening(change, in_project(project)?, "created").await?;
    let heard = hear_tasks(&rules, tasks, |_| true)?;
    store(change, heard).await
}

/// These living tasks of one project got this status from another one.
pub async fn hear_stage(
    change: &mut Change<'_>,
    project: i64,
    tasks: &[i64],
    to: StageId,
) -> Result<()> {
    if tasks.is_empty() {
        return Ok(());
    }
    let wanted = |it: &RuleTrigger| match it {
        RuleTrigger::Stage { stage } => Some(i64::from(*stage)),
        _ => None,
    };
    let rules = listening(change, in_project(project)?, "stage").await?;
    let stages: Vec<_> = rules.values().filter_map(wanted).collect();
    let means = stage_meanings(change, &stages).await?;
    let to = i64::from(to);
    let is_meant = |it: &RuleTrigger| wanted(it).is_some_and(|it| means.get(&it) == Some(&to));
    let heard = hear_tasks(&rules, tasks, is_meant)?;
    store(change, heard).await
}

/// This living task got a tag, which is a living one.
pub async fn hear_tag(change: &mut Change<'_>, project: i64, task: i64, tag: i64) -> Result<()> {
    let wanted = |it: &RuleTrigger| match it {
        RuleTrigger::Tagged { tag } => Some(i64::from(*tag)),
        _ => None,
    };
    let rules = listening(change, in_project(project)?, "tagged").await?;
    if rules.is_empty() {
        return Ok(());
    }
    let tags: Vec<_> = rules.values().filter_map(wanted).collect();
    let means = meanings(change, &tags).await?;
    let is_meant = |it: &RuleTrigger| {
        let means = wanted(it).and_then(|it| means.get(&it));
        means.is_some_and(|it| it.id == tag)
    };
    let heard = hear_tasks(&rules, &[task], is_meant)?;
    store(change, heard).await
}

fn in_project(id: i64) -> Result<RuleHome> {
    let project = id.try_into()?;
    Ok(RuleHome::Project { project })
}

/// Each of these tasks for each rule that means it.
fn hear_tasks(
    rules: &BTreeMap<i64, RuleTrigger>,
    tasks: &[i64],
    is_meant: impl Fn(&RuleTrigger) -> bool,
) -> Result<Vec<(i64, RunSubject)>> {
    let rules: Vec<_> = rules.iter().filter(|it| is_meant(it.1)).collect();
    let mut heard = Vec::new();
    for &task in tasks {
        let task = task.try_into()?;
        heard.extend(rules.iter().map(|it| (*it.0, RunSubject::Task { task })));
    }
    Ok(heard)
}

/// The rules of a home that are awake, do not rest, and wait for such a thing,
/// without the one that does it itself. Where there is none this is one look
/// into an index.
async fn listening(
    change: &mut Change<'_>,
    home: RuleHome,
    event: &'static str,
) -> Result<BTreeMap<i64, RuleTrigger>> {
    // As `may_save`, for all of them at once.
    let listening = "
        SELECT r.id, r.plan -> 'trigger' FROM rules r
            JOIN members m ON m.workspace_id = r.workspace_id AND m.id = r.runs_as
            JOIN conversations c ON c.workspace_id = r.workspace_id AND c.id = r.conversation_id
            JOIN conversation_members i ON i.workspace_id = r.workspace_id
                AND i.conversation_id = r.conversation_id AND i.member_id = r.runs_as
        WHERE r.workspace_id = $1 AND r.conversation_id = $2 AND r.event = $4 AND r.is_awake
            AND $3::bigint IS NULL AND r.id IS DISTINCT FROM $5
            AND m.is_active AND m.access <> 'guest' AND NOT c.is_archived
        UNION ALL
        SELECT r.id, r.plan -> 'trigger' FROM rules r
            JOIN members m ON m.workspace_id = r.workspace_id AND m.id = r.runs_as
            JOIN projects p ON p.workspace_id = r.workspace_id AND p.id = r.project_id
        WHERE r.workspace_id = $1 AND r.project_id = $3 AND r.event = $4 AND r.is_awake
            AND r.id IS DISTINCT FROM $5
            AND m.is_active AND m.access <> 'guest' AND NOT p.is_archived AND p.keeper_id IS NULL
            AND (NOT p.is_restricted OR m.access IN ('owner', 'admin') OR EXISTS (
                SELECT 1 FROM project_members i
                WHERE i.workspace_id = $1 AND i.project_id = p.id AND i.member_id = m.id
            ))
    ";
    let (conversation, project) = columns(home);
    let query = sqlx::query_as::<_, (i64, Json<RuleTrigger>)>(listening);
    let query = query.bind(change.workspace_id());
    let query = query.bind(conversation.map(i64::from));
    let query = query.bind(project.map(i64::from));
    let query = query.bind(event).bind(change.rule_id());
    let rules = query.fetch_all(&mut *change.conn).await?;
    Ok(rules.into_iter().map(|(id, Json(it))| (id, it)).collect())
}

/// Each of these rules has to answer something, in this order.
pub async fn store(change: &mut Change<'_>, heard: Vec<(i64, RunSubject)>) -> Result<()> {
    if heard.is_empty() {
        return Ok(());
    }
    let (rules, subjects): (Vec<_>, Vec<_>) = heard.into_iter().unzip();
    let subjects = subjects.iter().map(serde_json::to_value);
    let subjects = subjects.collect::<Result<Vec<_>, _>>()?;
    let chain = change.acting.as_ref().map(|it| it.chain.clone());
    let insert = "
        INSERT INTO rule_calls (workspace_id, rule_id, subject, chain, heard_at)
        SELECT $1, rule, subject, $4, $5
        FROM unnest($2::bigint[], $3::jsonb[]) WITH ORDINALITY AS heard (rule, subject, nth)
        ORDER BY nth
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(rules).bind(subjects);
    let query = query.bind(chain.unwrap_or_default()).bind(change.now);
    query.execute(&mut *change.conn).await?;
    change.has_time();
    Ok(())
}
