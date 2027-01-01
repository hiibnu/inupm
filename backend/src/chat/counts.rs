//! What someone did not see yet. Counted when it is told, so that no message
//! writes something down for a hundred people.

use std::collections::HashMap;

use inupm_protocol::{
    ConversationId, MemberId, MessageId, ReadMark, ThreadMark, Unread, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::records::position;
use crate::{Result, inbox, workspaces::timestamp};

/// With the newest replies, from one conversation.
const THREADS: i64 = 50;
/// Of them and of those that are followed and unread.
const THREAD_MARKS: i64 = 200;

fn unread(count: i64, first: Option<i64>) -> Result<Option<Unread>> {
    let Some(first) = first else {
        return Ok(None);
    };
    Ok(Some(Unread {
        count: count.try_into()?,
        first: position(first)?,
    }))
}

/// How far these people read these conversations, by person.
pub async fn load_read_marks(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    members: &[MemberId],
    conversations: &[i64],
) -> Result<HashMap<(MemberId, ConversationId), ReadMark>> {
    if conversations.is_empty() {
        return Ok(HashMap::new());
    }
    let members: Vec<_> = members.iter().copied().map(i64::from).collect();
    // The first two conditions about a message are those of the index.
    let query = "
        SELECT i.member_id, i.conversation_id, i.seen_position, unread.count, unread.first
        FROM conversation_members i, LATERAL (
            SELECT count(*) AS count, min(position) AS first FROM (
                SELECT m.position FROM messages m
                WHERE m.workspace_id = $1 AND m.conversation_id = i.conversation_id
                    AND (m.thread_id IS NULL OR m.echo_id IS NOT NULL)
                    AND (m.deleted_at IS NULL OR m.reply_count > 0)
                    AND m.position > i.seen_position AND m.deleted_at IS NULL
                    AND m.line IS NULL
                    AND (m.author_id <> i.member_id OR m.rule_id IS NOT NULL)
                ORDER BY m.position LIMIT $4
            ) AS unseen
        ) AS unread
        WHERE i.workspace_id = $1 AND i.member_id = ANY($2) AND i.conversation_id = ANY($3)
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64, i64, Option<i64>)>(query);
    let query = query.bind(i64::from(workspace)).bind(&members);
    let query = query.bind(conversations).bind(i64::from(limits::COUNTED));
    let rows = query.fetch_all(&mut *conn).await?;
    let mentions = inbox::load_mentions(conn, workspace, &members, conversations).await?;
    rows.into_iter()
        .map(|(member, conversation, seen, count, first)| {
            let conversation = conversation.try_into()?;
            let whose = (member.try_into()?, conversation);
            let mark = ReadMark {
                conversation,
                seen: position(seen)?,
                unread: unread(count, first)?,
                mentions: mentions.get(&whose).copied().unwrap_or_default(),
            };
            Ok((whose, mark))
        })
        .collect()
}

/// Which threads someone wants to know about.
#[derive(Clone, Copy)]
pub enum Threads<'a> {
    /// Those below these messages.
    Under(&'a [i64]),
    /// The latest in each of these conversations.
    In(&'a [i64]),
}

#[derive(FromRow)]
struct ThreadRow {
    member_id: i64,
    conversation_id: i64,
    thread_id: i64,
    choice: Option<bool>,
    is_involved: bool,
    seen_position: i64,
    last_reply_at: Option<OffsetDateTime>,
    is_there: bool,
    count: i64,
    first: Option<i64>,
}

/// What these people have to do with these threads, each with whose it is. Only
/// where they are in the conversation. Without anything if the message above the
/// thread is gone, which is only told of single ones.
pub async fn load_thread_marks(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    members: &[MemberId],
    threads: Threads<'_>,
) -> Result<Vec<(MemberId, MessageId, Option<ThreadMark>)>> {
    let [under, within] = match threads {
        Threads::Under(ids) => [Some(ids), None],
        Threads::In(ids) => [None, Some(ids)],
    };
    if threads.is_empty() {
        return Ok(Vec::new());
    }
    let members: Vec<_> = members.iter().copied().map(i64::from).collect();
    let query = "
        WITH mine AS (
            SELECT t.*, m.last_reply_at, m.deleted_at IS NULL OR m.reply_count > 0 AS is_there,
                row_number() OVER (
                    PARTITION BY t.member_id, t.conversation_id
                    ORDER BY m.last_reply_at DESC NULLS LAST, t.thread_id DESC
                ) AS nth,
                coalesce(t.choice, t.is_involved)
                    AND coalesce(m.last_reply_position > t.seen_position, false) AS is_news
            FROM thread_marks t
            JOIN conversation_members i ON i.workspace_id = t.workspace_id
                AND i.conversation_id = t.conversation_id AND i.member_id = t.member_id
            JOIN messages m ON m.workspace_id = t.workspace_id AND m.id = t.thread_id
            WHERE t.workspace_id = $1 AND t.member_id = ANY($2)
                AND ($3::bigint[] IS NULL OR t.thread_id = ANY($3))
                AND ($4::bigint[] IS NULL OR t.conversation_id = ANY($4))
                AND ($4 IS NULL OR m.deleted_at IS NULL OR m.reply_count > 0)
        ), picked AS (
            SELECT mine.*, row_number() OVER (
                PARTITION BY member_id, conversation_id ORDER BY nth > $5, nth
            ) AS place
            FROM mine WHERE $4 IS NULL OR nth <= $5 OR is_news
        )
        SELECT t.member_id, t.conversation_id, t.thread_id, t.choice, t.is_involved,
            t.seen_position, t.last_reply_at, t.is_there, unread.count, unread.first
        FROM picked t, LATERAL (
            SELECT count(*) AS count, min(position) AS first FROM (
                SELECT m.position FROM messages m
                WHERE m.workspace_id = $1 AND m.thread_id = t.thread_id
                    AND m.position > t.seen_position AND m.deleted_at IS NULL
                    AND (m.author_id <> t.member_id OR m.rule_id IS NOT NULL)
                ORDER BY m.position LIMIT $7
            ) AS unseen
        ) AS unread
        WHERE $4 IS NULL OR t.place <= $6
    ";
    let query = sqlx::query_as::<_, ThreadRow>(query).bind(i64::from(workspace));
    let query = query.bind(members).bind(under).bind(within);
    let query = query.bind(THREADS).bind(THREAD_MARKS);
    let rows = query.bind(i64::from(limits::COUNTED)).fetch_all(conn);
    rows.await?
        .into_iter()
        .map(|row| {
            let thread = row.thread_id.try_into()?;
            let mark = ThreadMark {
                conversation: row.conversation_id.try_into()?,
                thread,
                choice: row.choice,
                is_involved: row.is_involved,
                seen: position(row.seen_position)?,
                unread: unread(row.count, row.first)?,
                last_at: row.last_reply_at.map(timestamp),
            };
            let mark = row.is_there.then_some(mark);
            Ok((row.member_id.try_into()?, thread, mark))
        })
        .collect()
}

impl Threads<'_> {
    fn is_empty(self) -> bool {
        let (Self::Under(ids) | Self::In(ids)) = self;
        ids.is_empty()
    }
}
