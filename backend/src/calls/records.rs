//! Calls as others see them.

use inupm_protocol::{Call, CallState, MemberId, Record, WorkspaceId};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use crate::{Error, Result, workspaces::timestamp};

/// Those that live, of these calls and in these conversations.
pub async fn live(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    calls: &[i64],
    conversations: &[i64],
) -> Result<Vec<Record>> {
    let mut found = load(conn, workspace, Of::Calls(calls)).await?;
    found.extend(load(conn, workspace, Of::Conversations(conversations)).await?);
    Ok(found.into_iter().map(Record::Call).collect())
}

/// Whose calls to read.
#[derive(Clone, Copy)]
pub enum Of<'a> {
    /// These, also when they are over, as a line shows them.
    Lines(&'a [i64]),
    /// Those of these that live.
    Calls(&'a [i64]),
    /// Those that live in these.
    Conversations(&'a [i64]),
}

#[derive(FromRow)]
struct Row {
    id: i64,
    conversation_id: i64,
    begun_by: i64,
    meeting_id: Option<i64>,
    state: String,
    started_at: OffsetDateTime,
    ended_at: Option<OffsetDateTime>,
    people: Vec<i64>,
    guests: Vec<i64>,
}

pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    of: Of<'_>,
) -> Result<Vec<Call>> {
    let (Of::Lines(ids) | Of::Calls(ids) | Of::Conversations(ids)) = of;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT c.id, c.conversation_id, c.begun_by, c.meeting_id, c.state, c.ended_at,
            coalesce(c.running_at, c.begun_at) AS started_at,
            ARRAY(
                SELECT p.member_id FROM call_people p
                WHERE p.workspace_id = c.workspace_id AND p.call_id = c.id AND p.left_at IS NULL
                ORDER BY p.came_at, p.stay
            ) AS people,
            ARRAY(
                SELECT p.member_id FROM call_people p
                WHERE p.workspace_id = c.workspace_id AND p.call_id = c.id
                ORDER BY p.first_at, p.stay
            ) AS guests
        FROM calls c
        WHERE c.workspace_id = $1
            AND CASE WHEN $3 THEN c.conversation_id ELSE c.id END = ANY($2)
            AND ($4 OR c.ended_at IS NULL)
        ORDER BY c.id
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(workspace));
    let query = query.bind(ids).bind(matches!(of, Of::Conversations(_)));
    let query = query.bind(matches!(of, Of::Lines(_)));
    let rows = query.fetch_all(conn).await?;
    rows.into_iter().map(call).collect()
}

fn call(row: Row) -> Result<Call> {
    let members = |ids: Vec<i64>| -> Result<Vec<MemberId>> {
        ids.into_iter().map(|it| Ok(it.try_into()?)).collect()
    };
    Ok(Call {
        id: row.id.try_into()?,
        conversation: row.conversation_id.try_into()?,
        by: row.begun_by.try_into()?,
        meeting: row.meeting_id.map(TryInto::try_into).transpose()?,
        state: match row.state.as_str() {
            "ringing" => CallState::Ringing,
            "running" => CallState::Running,
            "talked" => CallState::Talked,
            "unanswered" => CallState::Unanswered,
            "declined" => CallState::Declined,
            _ => return Err(Error::Bug("a call of an unknown state")),
        },
        started: timestamp(row.started_at),
        ended: row.ended_at.map(timestamp),
        people: members(row.people)?,
        guests: members(row.guests)?,
    })
}
