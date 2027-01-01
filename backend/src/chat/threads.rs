//! Who follows a thread without having asked for it.

use inupm_protocol::{MemberId, MessageId, RecordKey};

use super::Head;
use crate::{
    teams::{Called, called},
    workspaces::{Change, Step},
};

/// Someone replied. `root` is as it was before.
pub async fn note_reply(
    change: &mut Change<'_>,
    thread: MessageId,
    root: &Head,
    position: i64,
    body: &str,
) -> Step {
    let author = change.me;
    involve(change, thread, root, &[author], false, position).await?;
    let saw = "
        UPDATE thread_marks SET seen_position = greatest(seen_position, $4)
        WHERE workspace_id = $1 AND thread_id = $2 AND member_id = $3
    ";
    let query = sqlx::query(saw).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(thread)).bind(i64::from(author));
    query.bind(position).execute(&mut *change.conn).await?;

    // The words of a deleted message call nobody any more.
    let asked = root.body.as_deref().filter(|_| root.deleted_at.is_none());
    let mut all = called(change, &[asked, Some(body)]).await?;
    if root.is_by_rule {
        // The words of a rule can come from a title or a message.
        all.is_everyone = called(change, &[Some(body)]).await?.is_everyone;
    } else {
        all.people.insert(root.author_id.try_into()?);
    }
    involve_called(change, all, thread, root, position - 1).await?;
    Ok(())
}

/// Someone changed the words of a reply, or of a message with replies.
pub async fn note_edit(change: &mut Change<'_>, id: MessageId, head: &Head, body: &str) -> Step {
    let (thread, position) = match head.thread_id {
        Some(thread) => (thread.try_into()?, head.position),
        None if head.reply_count > 0 => {
            let last =
                "SELECT last_reply_position FROM messages WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query_scalar(last).bind(i64::from(change.workspace));
            let query = query.bind(i64::from(id));
            (id, query.fetch_one(&mut *change.conn).await?)
        }
        None => return Ok(()),
    };
    let called = called(change, &[Some(body)]).await?;
    if involve_called(change, called, thread, head, position - 1).await? {
        // Whoever follows it from now on hears so with the counts.
        change.changed(RecordKey::Message { id: thread }, head.scope()?);
    }
    Ok(())
}

async fn involve_called(
    change: &mut Change<'_>,
    called: Called,
    thread: MessageId,
    head: &Head,
    seen: i64,
) -> Step<bool> {
    let people: Vec<_> = called.people.into_iter().collect();
    involve(change, thread, head, &people, called.is_everyone, seen).await
}

/// Lets these people follow a thread, or everyone in the conversation. Only
/// those in it count. `head` is any message of the thread. Returns whether
/// anything is new.
async fn involve(
    change: &mut Change<'_>,
    thread: MessageId,
    head: &Head,
    people: &[MemberId],
    is_everyone: bool,
    seen: i64,
) -> Step<bool> {
    let insert = "
        INSERT INTO thread_marks AS known
            (workspace_id, member_id, thread_id, conversation_id, is_involved, seen_position)
        SELECT $1, i.member_id, $2, $3, true, $6 FROM conversation_members i
        WHERE i.workspace_id = $1 AND i.conversation_id = $3 AND ($5 OR i.member_id = ANY($4))
        ON CONFLICT (workspace_id, thread_id, member_id) DO UPDATE SET is_involved = true
            WHERE NOT known.is_involved
    ";
    // Whoever is called is told as well, so this ends with the same limit.
    if is_everyone || people.len() > 1 {
        change.may_tell()?;
    }
    let people: Vec<_> = people.iter().copied().map(i64::from).collect();
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(thread)).bind(head.conversation_id);
    let query = query.bind(people).bind(is_everyone).bind(seen.max(0));
    let done = query.execute(&mut *change.conn).await?;
    Ok(done.rows_affected() > 0)
}
