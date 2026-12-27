//! How far someone read, and which threads they chose to follow.

use inupm_protocol::{ConversationId, MessageId, Position, RecordKey};

use super::{Head, Room};
use crate::{
    inbox,
    workspaces::{Change, Step, Stop},
};

/// Beyond every message means the last one anyway.
fn stored(position: Position) -> i64 {
    i64::try_from(position.0).unwrap_or(i64::MAX)
}

pub async fn mark_read(change: &mut Change<'_>, id: ConversationId, seen: Position) -> Step {
    let update = "
        UPDATE conversation_members i SET seen_position = least($4, c.last_position)
        FROM conversations c
        WHERE i.workspace_id = $1 AND i.conversation_id = $2 AND i.member_id = $3
            AND c.workspace_id = $1 AND c.id = $2
            AND i.seen_position < least($4, c.last_position)
    ";
    set_seen(change, id, update, stored(seen)).await?;
    // Also without any new message: an old one can call someone since it was
    // edited.
    inbox::read_mentions(change, id).await
}

pub async fn mark_unread(change: &mut Change<'_>, id: ConversationId, from: Position) -> Step {
    if from.0 == 0 {
        return Err(Stop::INVALID);
    }
    let update = "
        UPDATE conversation_members i
            SET seen_position = greatest(least($4, c.last_position) - 1, 0)
        FROM conversations c
        WHERE i.workspace_id = $1 AND i.conversation_id = $2 AND i.member_id = $3
            AND c.workspace_id = $1 AND c.id = $2
            AND i.seen_position <> greatest(least($4, c.last_position) - 1, 0)
    ";
    set_seen(change, id, update, stored(from)).await
}

async fn set_seen(
    change: &mut Change<'_>,
    id: ConversationId,
    update: &'static str,
    position: i64,
) -> Step {
    if !Room::find(change, id).await?.is_in() {
        return Err(Stop::UNAVAILABLE);
    }
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(change.me));
    let query = query.bind(position);
    if query.execute(&mut *change.conn).await?.rows_affected() > 0 {
        change.marked(id, change.me, [true, true]);
    }
    Ok(())
}

/// The conversation of a thread that whoever changes something is in.
async fn place_of(change: &mut Change<'_>, head: &Head) -> Step<ConversationId> {
    let id = head.conversation()?;
    let is_thread = (head.body.is_some() || head.is_call) && head.thread_id.is_none();
    if !is_thread || !Room::find(change, id).await?.is_in() {
        return Err(Stop::UNAVAILABLE);
    }
    Ok(id)
}

pub async fn mark_thread_read(change: &mut Change<'_>, thread: MessageId, seen: Position) -> Step {
    let head = Head::find(change, thread).await?;
    let id = place_of(change, &head).await?;
    let update = "
        UPDATE thread_marks t SET seen_position = least($4, c.last_position)
        FROM conversations c
        WHERE t.workspace_id = $1 AND t.thread_id = $2 AND t.member_id = $3
            AND c.workspace_id = $1 AND c.id = t.conversation_id
            AND t.seen_position < least($4, c.last_position)
    ";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(thread)).bind(i64::from(change.me));
    let query = query.bind(stored(seen));
    let done = query.execute(&mut *change.conn).await?;
    note(change, thread, id, done.rows_affected());
    inbox::read_thread(change, thread, seen).await
}

pub async fn follow(change: &mut Change<'_>, thread: MessageId, is_followed: bool) -> Step {
    let head = Head::find(change, thread).await?;
    let id = place_of(change, &head).await?;
    if !head.is_root() {
        return Err(Stop::UNAVAILABLE);
    }
    let insert = "
        INSERT INTO thread_marks AS known (workspace_id, member_id, thread_id, conversation_id,
            choice, is_involved, seen_position)
        SELECT $1, $3, $2, c.id, $5, false, c.last_position FROM conversations c
        WHERE c.workspace_id = $1 AND c.id = $4
        ON CONFLICT (workspace_id, thread_id, member_id) DO UPDATE SET choice = $5
            WHERE known.choice IS DISTINCT FROM $5
    ";
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(thread)).bind(i64::from(change.me));
    let query = query.bind(i64::from(id)).bind(is_followed);
    let done = query.execute(&mut *change.conn).await?;
    note(change, thread, id, done.rows_affected());
    Ok(())
}

fn note(change: &mut Change<'_>, thread: MessageId, id: ConversationId, rows: u64) {
    if rows > 0 {
        let record = RecordKey::ThreadMark { thread };
        change.personal(record, change.me, id, [true, true]);
    }
}
