//! What a member does with the items of their inbox. Section 50. Each command
//! sets a value, touches nothing that was raised after `up_to`, and passes over
//! what is not theirs, not there, or out of sight without a word.

use std::collections::HashMap;

use inupm_protocol::{
    ConversationId, InboxItemId, InboxSubject, MessageId, Position, RecordKey, Scope, Seq,
    Timestamp, limits,
};

use super::records::Row;
use crate::{
    Result,
    own::time_ahead,
    workspaces::{Change, Step, Stop, visible},
};

fn number(it: u64) -> i64 {
    i64::try_from(it).unwrap_or(i64::MAX)
}

/// Those of these rows that whoever changes something sees, with their place.
async fn seen(change: &mut Change<'_>, rows: &[Row]) -> Result<HashMap<i64, Scope>> {
    let places = rows.iter().map(|it| Ok((it.id, it.scope()?)));
    let mut places = places.collect::<Result<HashMap<_, _>>>()?;
    let scopes = places.values().copied().collect();
    let visible = visible(change.conn, change.workspace, &[change.me], Some(&scopes)).await?;
    places.retain(|_, scope| visible.sees(change.me, *scope));
    Ok(places)
}

fn note(change: &mut Change<'_>, places: &HashMap<i64, Scope>, changed: Vec<i64>) -> Result<()> {
    for id in changed {
        if let Some(scope) = places.get(&id) {
            let id = InboxItemId::try_from(id)?;
            change.changed_for(change.me, RecordKey::InboxItem { id }, *scope);
        }
    }
    Ok(())
}

/// The items of a list that can be changed.
async fn listed(
    change: &mut Change<'_>,
    items: &[InboxItemId],
    up_to: Seq,
) -> Step<HashMap<i64, Scope>> {
    if items.is_empty() || items.len() > limits::INBOX_ITEMS {
        return Err(Stop::INVALID);
    }
    let find = "
        SELECT * FROM known_items
        WHERE workspace_id = $1 AND member_id = $2 AND raised <= $3 AND id = ANY($4) AND is_living
    ";
    let ids: Vec<_> = items.iter().copied().map(i64::from).collect();
    let query = sqlx::query_as::<_, Row>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(number(up_to.0));
    let rows = query.bind(ids).fetch_all(&mut *change.conn).await?;
    Ok(seen(change, &rows).await?)
}

async fn set_read(change: &mut Change<'_>, places: HashMap<i64, Scope>, is_read: bool) -> Step {
    let update = "
        UPDATE inbox_items SET is_read = $3
        WHERE workspace_id = $1 AND id = ANY($2) AND is_read <> $3 RETURNING id
    ";
    let ids: Vec<_> = places.keys().copied().collect();
    let query = sqlx::query_scalar(update).bind(change.workspace_id());
    let query = query.bind(ids).bind(is_read);
    let changed = query.fetch_all(&mut *change.conn).await?;
    Ok(note(change, &places, changed)?)
}

/// Marks everything about something as read, also what was cleared or waits.
pub async fn read(change: &mut Change<'_>, about: InboxSubject, up_to: Seq) -> Step {
    let (find, id) = match about {
        InboxSubject::Thread { message } => (
            "
                SELECT * FROM known_items
                WHERE workspace_id = $1 AND member_id = $2 AND raised <= $3 AND NOT is_read
                    AND coalesce(thread_id, message_id) = $4 AND is_living
            ",
            i64::from(message),
        ),
        InboxSubject::Task { task } => (
            "
                SELECT * FROM known_items
                WHERE workspace_id = $1 AND member_id = $2 AND raised <= $3 AND NOT is_read
                    AND task_id = $4 AND is_living
            ",
            i64::from(task),
        ),
        InboxSubject::Approval { approval } => (
            "
                SELECT * FROM known_items
                WHERE workspace_id = $1 AND member_id = $2 AND raised <= $3 AND NOT is_read
                    AND approval_id = $4 AND is_living
            ",
            i64::from(approval),
        ),
        InboxSubject::Doc { doc } => (
            "
                SELECT * FROM known_items
                WHERE workspace_id = $1 AND member_id = $2 AND raised <= $3 AND NOT is_read
                    AND doc_id = $4 AND is_living
            ",
            i64::from(doc),
        ),
        InboxSubject::Goal { goal } => (
            "
                SELECT * FROM known_items
                WHERE workspace_id = $1 AND member_id = $2 AND raised <= $3 AND NOT is_read
                    AND goal_id = $4 AND is_living
            ",
            i64::from(goal),
        ),
        InboxSubject::Rule { rule } => (
            "
                SELECT * FROM known_items
                WHERE workspace_id = $1 AND member_id = $2 AND raised <= $3 AND NOT is_read
                    AND rule_id = $4 AND run_id IS NOT NULL
            ",
            i64::from(rule),
        ),
        InboxSubject::Unknown => return Err(Stop::UNSUPPORTED),
    };
    let query = sqlx::query_as::<_, Row>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(number(up_to.0));
    let rows = query.bind(id).fetch_all(&mut *change.conn).await?;
    let places = seen(change, &rows).await?;
    set_read(change, places, true).await
}

pub async fn mark(
    change: &mut Change<'_>,
    items: &[InboxItemId],
    is_read: bool,
    up_to: Seq,
) -> Step {
    let places = listed(change, items, up_to).await?;
    set_read(change, places, is_read).await
}

pub async fn clear(
    change: &mut Change<'_>,
    items: &[InboxItemId],
    is_cleared: bool,
    up_to: Seq,
) -> Step {
    let places = listed(change, items, up_to).await?;
    let update = "
        UPDATE inbox_items SET is_cleared = $3
        WHERE workspace_id = $1 AND id = ANY($2) AND is_cleared <> $3 RETURNING id
    ";
    let ids: Vec<_> = places.keys().copied().collect();
    let query = sqlx::query_scalar(update).bind(change.workspace_id());
    let query = query.bind(ids).bind(is_cleared);
    let changed = query.fetch_all(&mut *change.conn).await?;
    Ok(note(change, &places, changed)?)
}

pub async fn put_off(
    change: &mut Change<'_>,
    items: &[InboxItemId],
    until: Option<Timestamp>,
    up_to: Seq,
) -> Step {
    let until = until.map(|it| time_ahead(change, it)).transpose()?;
    let places = listed(change, items, up_to).await?;
    let ids: Vec<_> = places.keys().copied().collect();
    let (update, until) = match until {
        Some(until) if until > change.now => {
            change.has_time();
            let update = "
                UPDATE inbox_items SET later_until = $3, is_read = false
                WHERE workspace_id = $1 AND id = ANY($2)
                    AND (is_read OR later_until IS DISTINCT FROM $3)
                RETURNING id
            ";
            (update, until)
        }
        // It came back then, as far as anyone can tell now.
        Some(until) => {
            let update = "
                UPDATE inbox_items SET later_until = NULL, shown_at = $3, is_read = false
                WHERE workspace_id = $1 AND id = ANY($2)
                    AND (is_read OR later_until IS NOT NULL OR shown_at <> $3)
                RETURNING id
            ";
            (update, until)
        }
        None => {
            let update = "
                UPDATE inbox_items SET later_until = NULL, shown_at = at
                WHERE workspace_id = $1 AND id = ANY($2) AND $3 IS NOT NULL
                    AND (later_until IS NOT NULL OR shown_at <> at)
                RETURNING id
            ";
            (update, change.now)
        }
    };
    let query = sqlx::query_scalar(update).bind(change.workspace_id());
    let query = query.bind(ids).bind(until);
    let changed = query.fetch_all(&mut *change.conn).await?;
    Ok(note(change, &places, changed)?)
}

/// Whoever reads a conversation has read who called them in its timeline, by
/// name or for a call that they missed. Those of replies are read in their threads. They must be in it.
pub async fn read_mentions(change: &mut Change<'_>, id: ConversationId) -> Step {
    let find = "
        SELECT k.* FROM known_items k JOIN conversation_members i
            ON i.workspace_id = k.workspace_id AND i.conversation_id = k.conversation_id
                AND i.member_id = k.member_id
        WHERE k.workspace_id = $1 AND k.member_id = $2 AND k.conversation_id = $3
            AND k.reason IN ('mention', 'missed_call') AND k.thread_id IS NULL AND NOT k.is_read AND k.is_living
            AND k.position <= i.seen_position
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(i64::from(id));
    let rows = query.fetch_all(&mut *change.conn).await?;
    let places = seen(change, &rows).await?;
    set_read(change, places, true).await
}

/// Whoever reads a thread has read everything about it up to there. They must
/// be in its conversation.
pub async fn read_thread(change: &mut Change<'_>, thread: MessageId, seen_to: Position) -> Step {
    let find = "
        SELECT * FROM known_items
        WHERE workspace_id = $1 AND member_id = $2 AND coalesce(thread_id, message_id) = $3
            AND NOT is_read AND is_living AND position <= $4
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(i64::from(thread));
    let query = query.bind(number(seen_to.0));
    let rows = query.fetch_all(&mut *change.conn).await?;
    let places = seen(change, &rows).await?;
    set_read(change, places, true).await
}

/// The time of an item that was put off has come, wherever its source is.
pub async fn wake(change: &mut Change<'_>, id: i64) -> Step {
    let update = "
        UPDATE inbox_items SET shown_at = later_until, later_until = NULL, is_read = false,
            raised = $3
        WHERE workspace_id = $1 AND id = $2 AND later_until <= $4
    ";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(id);
    let query = query.bind(change.next_seq).bind(change.now);
    query.execute(&mut *change.conn).await?;
    let find = "SELECT * FROM known_items WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query_as::<_, Row>(find).bind(change.workspace_id());
    let row = query.bind(id).fetch_one(&mut *change.conn).await?;
    let record = RecordKey::InboxItem { id: id.try_into()? };
    change.changed_for(change.me, record, row.scope()?);
    Ok(())
}
