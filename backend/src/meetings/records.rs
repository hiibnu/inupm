//! Meetings as others see them.

use inupm_protocol::{Meeting, MeetingPlan, MessageId, Record, WorkspaceId, limits};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use crate::{Result, workspaces::timestamp};

/// Of one conversation, the latest. All that are ahead and as many that are over,
/// of which people can make any number in a while.
const LOADED: usize = 2 * limits::MEETINGS;

/// Those of these meetings and in these conversations that are not cancelled and
/// not over for long.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    meetings: &[i64],
    conversations: &[i64],
) -> Result<Vec<Record>> {
    if meetings.is_empty() && conversations.is_empty() {
        return Ok(Vec::new());
    }
    let found = read(conn, workspace, meetings, conversations, false).await?;
    Ok(found.into_iter().map(Record::Meeting).collect())
}

/// Also one that is cancelled or over, as its line shows it.
pub async fn find(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    id: MessageId,
) -> Result<Option<Meeting>> {
    let found = read(conn, workspace, &[id.into()], &[], true).await?;
    Ok(found.into_iter().next())
}

#[derive(FromRow)]
struct Row {
    id: i64,
    conversation_id: i64,
    planned_by: i64,
    title: String,
    note: String,
    starts_at: OffsetDateTime,
    minutes: i32,
    is_cancelled: bool,
    room_id: Option<i64>,
    people: Vec<i64>,
}

async fn read(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    meetings: &[i64],
    conversations: &[i64],
    is_any: bool,
) -> Result<Vec<Meeting>> {
    let find = "
        SELECT t.id, t.conversation_id, t.planned_by, t.title, t.note, t.starts_at, t.is_cancelled,
            t.room_id, (extract(epoch FROM t.ends_at - t.starts_at) / 60)::integer AS minutes,
            ARRAY(
                SELECT p.member_id FROM meeting_people p
                WHERE p.workspace_id = t.workspace_id AND p.meeting_id = t.id
                ORDER BY p.place
            ) AS people
        FROM meetings t
        WHERE t.workspace_id = $1 AND t.id = ANY($2 || ARRAY(
                SELECT latest.id FROM unnest($3::bigint[]) AS asked (id) CROSS JOIN LATERAL (
                    SELECT m.id FROM meetings m
                    WHERE m.workspace_id = $1 AND m.conversation_id = asked.id
                        AND NOT m.is_cancelled
                    ORDER BY m.ends_at DESC, m.id DESC LIMIT $6
                ) AS latest
            ))
            AND ($4 OR NOT t.is_cancelled AND t.ends_at >= now() - $5 * interval '1 day')
        ORDER BY t.id
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(workspace));
    let query = query.bind(meetings).bind(conversations);
    let query = query.bind(is_any).bind(limits::MEETING_DAYS);
    let query = query.bind(i64::try_from(LOADED)?);
    let rows = query.fetch_all(conn).await?;
    rows.into_iter().map(meeting).collect()
}

fn meeting(row: Row) -> Result<Meeting> {
    let people = row.people.into_iter();
    let people = people.map(|it| Ok(it.try_into()?)).collect::<Result<_>>()?;
    Ok(Meeting {
        id: row.id.try_into()?,
        conversation: row.conversation_id.try_into()?,
        by: row.planned_by.try_into()?,
        plan: MeetingPlan {
            title: row.title,
            at: timestamp(row.starts_at),
            minutes: row.minutes.try_into()?,
            people,
            note: row.note,
            room: row.room_id.map(TryInto::try_into).transpose()?,
        },
        is_cancelled: row.is_cancelled,
    })
}
