//! Which messages stand in one stretch of a lane. The conversation must be one
//! that the reader sees.

use std::collections::HashMap;

use inupm_protocol::{
    ConversationId, Lane, MemberId, MessageId, Position, Stretch, ThreadPlace, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::records::position;
use crate::{
    Error, Result,
    workspaces::{time_of, timestamp},
};

/// What an index has for the timeline, word by word, so that it is used.
macro_rules! in_timeline {
    () => {
        "(thread_id IS NULL OR echo_id IS NOT NULL) AND (deleted_at IS NULL OR reply_count > 0)"
    };
}

macro_rules! rows_of {
    ($lane:expr, $side:literal) => {
        concat!(
            "SELECT id, conversation_id, position, thread_id,
                octet_length(coalesce(body, line::text)) + coalesce(octet_length(quote_body), 0)
                    AS bytes
            FROM messages WHERE workspace_id = $1 AND ",
            $lane,
            " AND position ",
            $side,
            " LIMIT $4"
        )
    };
}

macro_rules! timeline {
    ($side:literal) => {
        rows_of!(concat!("conversation_id = $2 AND ", in_timeline!()), $side)
    };
}

macro_rules! thread {
    ($side:literal) => {
        rows_of!("thread_id = $2 AND deleted_at IS NULL", $side)
    };
}

#[derive(FromRow)]
struct Row {
    id: i64,
    conversation_id: i64,
    position: i64,
    thread_id: Option<i64>,
    /// Of its words, or of all that a line says.
    bytes: Option<i32>,
}

/// One stretch of a lane.
pub struct Rows {
    pub stretch: Stretch,
    /// Everything in it, and the message above every reply in it.
    pub ids: Vec<i64>,
}

impl Rows {
    fn new(lane: Lane, from: Position, to: Option<Position>, rows: &[Row]) -> Self {
        let mut ids: Vec<_> = lane.thread.map(i64::from).into_iter().collect();
        ids.extend(
            rows.iter()
                .flat_map(|it| [Some(it.id), it.thread_id])
                .flatten(),
        );
        ids.sort_unstable();
        ids.dedup();
        Self {
            stretch: Stretch { lane, from, to },
            ids,
        }
    }
}

/// Everything from the start of `rows` that fits into one page, and whether
/// that is all there is on this side. There must be one more than `most` of
/// them if there are more.
fn cut(mut rows: Vec<Row>, most: usize, most_bytes: usize) -> (Vec<Row>, bool) {
    let mut bytes = 0;
    let mut fits = rows.len().min(most);
    for (nth, row) in rows.iter().take(most).enumerate() {
        bytes += usize::try_from(row.bytes.unwrap_or(0)).unwrap_or(0);
        if bytes > most_bytes {
            fits = nth + 1;
            break;
        }
    }
    let is_all = fits == rows.len();
    rows.truncate(fits);
    (rows, is_all)
}

/// The last position that was given out in a conversation, if the lane is one:
/// the timeline, or replies to a message that is there or left its place.
pub async fn find_lane(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    lane: Lane,
) -> Result<Option<Position>> {
    let find = "
        SELECT c.last_position FROM conversations c
        WHERE c.workspace_id = $1 AND c.id = $2 AND ($3::bigint IS NULL OR EXISTS (
            SELECT 1 FROM messages m
            WHERE m.workspace_id = $1 AND m.id = $3 AND m.conversation_id = c.id
                AND m.thread_id IS NULL AND (m.line IS NULL OR m.line ->> 'line' = 'call')
                AND (m.deleted_at IS NULL OR m.reply_count > 0)
        ))
    ";
    let query = sqlx::query_scalar(find).bind(i64::from(workspace));
    let query = query.bind(i64::from(lane.conversation));
    let query = query.bind(lane.thread.map(i64::from));
    let last: Option<i64> = query.fetch_optional(conn).await?;
    last.map(position).transpose()
}

/// One more than `most` rows, from `edge` on in one direction.
async fn fetch(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    lane: Lane,
    [timeline, thread]: [&'static str; 2],
    edge: Position,
    most: usize,
) -> Result<Vec<Row>> {
    let (sql, id) = match lane.thread {
        Some(id) => (thread, i64::from(id)),
        None => (timeline, i64::from(lane.conversation)),
    };
    let query = sqlx::query_as(sql).bind(i64::from(workspace)).bind(id);
    let query = query.bind(i64::try_from(edge.0).unwrap_or(i64::MAX));
    let query = query.bind(i64::try_from(most + 1)?);
    Ok(query.fetch_all(conn).await?)
}

const BELOW: [&str; 2] = [
    timeline!("< $3 ORDER BY position DESC"),
    thread!("< $3 ORDER BY position DESC"),
];
const ABOVE: [&str; 2] = [
    timeline!("> $3 ORDER BY position"),
    thread!("> $3 ORDER BY position"),
];
const FIRST: Position = Position(1);

/// Where a part begins whose first row is the last one of `rows`.
fn begin(rows: &[Row], is_all: bool) -> Result<Position> {
    match rows.last() {
        Some(first) if !is_all => position(first.position),
        _ => Ok(FIRST),
    }
}

/// The last `most` of a lane, and whatever comes after them.
pub async fn end_of(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    lane: Lane,
    most: usize,
) -> Result<Rows> {
    let edge = Position(u64::MAX);
    let rows = fetch(conn, workspace, lane, BELOW, edge, most).await?;
    let (rows, is_all) = cut(rows, most, limits::PAGE_BYTES);
    Ok(Rows::new(lane, begin(&rows, is_all)?, None, &rows))
}

/// Right before a position, which is at least 1.
pub async fn earlier(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    lane: Lane,
    before: Position,
) -> Result<Rows> {
    let rows = fetch(conn, workspace, lane, BELOW, before, limits::PAGE).await?;
    let (rows, is_all) = cut(rows, limits::PAGE, limits::PAGE_BYTES);
    let to = Position(before.0.saturating_sub(1));
    Ok(Rows::new(lane, begin(&rows, is_all)?, Some(to), &rows))
}

/// Right after a position.
pub async fn later(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    lane: Lane,
    after: Position,
) -> Result<Rows> {
    let rows = fetch(conn, workspace, lane, ABOVE, after, limits::PAGE).await?;
    let (rows, is_all) = cut(rows, limits::PAGE, limits::PAGE_BYTES);
    let to = end(&rows, is_all)?;
    Ok(Rows::new(lane, Position(after.0 + 1), to, &rows))
}

fn end(rows: &[Row], is_all: bool) -> Result<Option<Position>> {
    let last = rows.last().filter(|_| !is_all);
    last.map(|it| position(it.position)).transpose()
}

/// On both sides of a message of this conversation, also of one that is not
/// there any more or stands in another lane.
pub async fn around(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    lane: Lane,
    message: MessageId,
) -> Result<Option<Rows>> {
    let place = "
        SELECT position FROM messages
        WHERE workspace_id = $1 AND conversation_id = $2 AND id = $3
    ";
    let query = sqlx::query_scalar(place).bind(i64::from(workspace));
    let query = query.bind(i64::from(lane.conversation));
    let query = query.bind(i64::from(message));
    let Some(place) = query.fetch_optional(&mut *conn).await? else {
        return Ok(None);
    };
    let place = position(place)?;
    let (half, bytes) = (limits::PAGE / 2, limits::PAGE_BYTES / 2);
    let next = Position(place.0 + 1);
    let below = fetch(conn, workspace, lane, BELOW, next, half).await?;
    let (mut rows, is_all) = cut(below, half, bytes);
    let from = begin(&rows, is_all)?;
    let above = fetch(conn, workspace, lane, ABOVE, place, half).await?;
    let (above, is_all) = cut(above, half, bytes);
    let to = end(&above, is_all)?;
    rows.extend(above);
    Ok(Some(Rows::new(lane, from, to, &rows)))
}

fn size(rows: &[Row]) -> usize {
    let sizes = rows.iter().filter_map(|it| it.bytes);
    sizes.filter_map(|it| usize::try_from(it).ok()).sum()
}

/// The end of the timeline of each of these conversations, which share what a
/// snapshot has room for. Counted as it goes over the wire: every message with a
/// fixed size on top, and with the one that it answers, which comes along.
pub async fn timelines(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    conversations: &[i64],
) -> Result<HashMap<ConversationId, Rows>> {
    if conversations.is_empty() {
        return Ok(HashMap::new());
    }
    let last = concat!(
        "SELECT last.* FROM unnest($2::bigint[]) AS wanted (id), LATERAL (
            SELECT id, conversation_id, position, thread_id,
                500 + coalesce(octet_length(to_json(body)::text), octet_length(line::text), 0)
                    + coalesce(octet_length(to_json(quote_body)::text), 0)
                    + coalesce((
                        SELECT 500 + octet_length(to_json(root.body)::text) FROM messages root
                        WHERE root.workspace_id = $1 AND root.id = messages.thread_id
                    ), 0) AS bytes
            FROM messages WHERE workspace_id = $1 AND conversation_id = wanted.id AND ",
        in_timeline!(),
        " ORDER BY position DESC LIMIT $3
        ) AS last ORDER BY last.conversation_id, last.position DESC"
    );
    let query = sqlx::query_as::<_, Row>(last).bind(i64::from(workspace));
    let query = query.bind(conversations);
    let query = query.bind(i64::try_from(limits::PAGE + 1)?);
    let mut found = HashMap::<_, Vec<_>>::new();
    for row in query.fetch_all(conn).await? {
        found.entry(row.conversation_id).or_default().push(row);
    }
    let share = limits::SNAPSHOT_MESSAGES / found.len().max(1);
    let share = share.min(limits::PAGE_BYTES);
    let of_conversation = |id: &i64| {
        let rows = found.remove(id).unwrap_or_default();
        (*id, cut(rows, limits::PAGE, share))
    };
    let mut parts: Vec<_> = conversations.iter().map(of_conversation).collect();
    let all: usize = parts.iter().map(|(_, (rows, _))| size(rows)).sum();
    if all > limits::SNAPSHOT_MESSAGES {
        // One message too much in each adds up. The last one is always there.
        for (_, (rows, is_all)) in &mut parts {
            if rows.len() > 1 && size(rows) > share {
                rows.pop();
                *is_all = false;
            }
        }
    }
    let parts = parts.into_iter().map(|(id, (rows, is_all))| {
        let conversation = ConversationId::try_from(id)?;
        let lane = Lane {
            conversation,
            thread: None,
        };
        let rows = Rows::new(lane, begin(&rows, is_all)?, None, &rows);
        Ok((conversation, rows))
    });
    parts.collect()
}

/// A page of the threads that someone follows, the last one replied to first,
/// and where the next page begins.
pub async fn followed(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    before: Option<ThreadPlace>,
) -> Result<(Vec<Lane>, Option<ThreadPlace>)> {
    let threads = "
        SELECT m.conversation_id, m.id, m.last_reply_at
        FROM thread_marks t
        JOIN messages m ON m.workspace_id = t.workspace_id AND m.id = t.thread_id
        JOIN conversations c ON c.workspace_id = m.workspace_id AND c.id = m.conversation_id
        JOIN conversation_members i ON i.workspace_id = t.workspace_id
            AND i.conversation_id = m.conversation_id AND i.member_id = t.member_id
        WHERE t.workspace_id = $1 AND t.member_id = $2 AND coalesce(t.choice, t.is_involved)
            AND m.reply_count > 0 AND NOT c.is_archived
            AND ($3::timestamptz IS NULL
                OR (m.last_reply_at, m.id) < ($3, $4))
        ORDER BY m.last_reply_at DESC, m.id DESC LIMIT $5
    ";
    let query = sqlx::query_as::<_, (i64, i64, Option<OffsetDateTime>)>(threads);
    let query = query.bind(i64::from(workspace)).bind(i64::from(reader));
    let query = query.bind(before.map(|it| time_of(it.at)).transpose()?);
    let query = query.bind(before.map(|it| i64::from(it.thread)));
    let query = query.bind(i64::try_from(limits::THREADS + 1)?);
    let rows = query.fetch_all(conn).await?;
    let mut places = Vec::with_capacity(rows.len());
    for (conversation, thread, at) in rows {
        let at = at.ok_or(Error::Bug("a thread without a last reply"))?;
        let thread = MessageId::try_from(thread)?;
        let lane = Lane {
            conversation: conversation.try_into()?,
            thread: Some(thread),
        };
        let at = timestamp(at);
        places.push((lane, ThreadPlace { at, thread }));
    }
    let has_more = places.len() > limits::THREADS;
    places.truncate(limits::THREADS);
    let next = places.last().map(|(_, place)| *place);
    let lanes = places.into_iter().map(|(lane, _)| lane).collect();
    Ok((lanes, next.filter(|_| has_more)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(bytes: &[i32]) -> Vec<Row> {
        let row = |(nth, bytes): (usize, &i32)| Row {
            id: 1,
            conversation_id: 1,
            position: i64::try_from(nth).unwrap(),
            thread_id: None,
            bytes: Some(*bytes),
        };
        bytes.iter().enumerate().map(row).collect()
    }

    #[test]
    fn a_page_ends_with_the_message_that_is_too_much() {
        let cut = |bytes: &[i32]| {
            let (rows, is_all) = cut(rows(bytes), 3, 10);
            (rows.len(), is_all)
        };
        assert_eq!(cut(&[]), (0, true));
        assert_eq!(cut(&[1, 1, 1]), (3, true));
        assert_eq!(cut(&[1, 1, 1, 1]), (3, false));
        assert_eq!(cut(&[5, 5, 1]), (3, true));
        assert_eq!(cut(&[5, 6, 1]), (2, false));
        assert_eq!(cut(&[50, 1]), (1, false));
        assert_eq!(cut(&[1, 50]), (2, true));
    }
}
