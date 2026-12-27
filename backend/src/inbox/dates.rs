//! Tasks that are due, and tasks that are late. Section 53.

use inupm_protocol::{InboxItemId, MemberId, ProjectId, RecordKey, Scope};
use sqlx::{Connection, PgConnection};
use time::Date;

use crate::{
    Result,
    sync::Events,
    workspaces::{Change, Moment},
};

/// Tasks in one step of a morning, each one a batch of its own.
const STEP: usize = 1000;

/// Brings up the date items of some open tasks, each only once for the same day
/// and reason. `$1` is the workspace and `$2` the number of the batch.
macro_rules! due {
    ($today:literal, $which:literal) => {
        concat!(
            "
            WITH wanted AS (
                SELECT t.id, t.owner_id, t.due_on, it.reason,
                    morning(t.due_on + it.later, w.utc_offset_minutes) AS at
                FROM workspaces w
                    JOIN tasks t ON t.workspace_id = w.id
                    JOIN projects p ON p.workspace_id = w.id AND p.id = t.project_id
                    JOIN members m ON m.workspace_id = w.id AND m.id = t.owner_id
                    CROSS JOIN LATERAL (
                        SELECT CASE WHEN t.due_on < ",
            $today,
            " THEN 'overdue' ELSE 'due' END AS reason,
                            CASE WHEN t.due_on < ",
            $today,
            " THEN 1 ELSE 0 END AS later
                    ) AS it
                WHERE w.id = $1 AND t.deleted_at IS NULL AND t.finished_at IS NULL
                    AND NOT p.is_archived AND m.is_active AND t.due_on <= ",
            $today,
            " AND ",
            $which,
            " AND NOT EXISTS (
                        SELECT 1 FROM inbox_items i
                        WHERE i.workspace_id = $1 AND i.member_id = t.owner_id
                            AND i.class = 'date' AND i.task_id = t.id
                            AND i.reason = it.reason AND i.for_day = t.due_on
                    )
                ORDER BY t.due_on, t.id LIMIT 1000
            ), told AS (
                INSERT INTO inbox_items AS known (workspace_id, member_id, reason, task_id, from_id,
                    at, raised, shown_at, for_day)
                SELECT $1, owner_id, reason, id, owner_id, at, $2, at, due_on FROM wanted
                ON CONFLICT ON CONSTRAINT one_item_for_one_thing DO UPDATE
                    SET reason = excluded.reason, at = excluded.at, raised = excluded.raised,
                        shown_at = excluded.shown_at, for_day = excluded.for_day,
                        later_until = NULL, is_read = false, is_cleared = false
                RETURNING id, member_id, task_id
            )
            SELECT told.id, told.member_id, t.project_id FROM told
                JOIN tasks t ON t.workspace_id = $1 AND t.id = told.task_id
            "
        )
    };
}

type Told = (i64, i64, i64);

/// Which tasks something changed for.
#[derive(Clone, Copy)]
pub enum Whose<'a> {
    Tasks(&'a [i64]),
    Project(ProjectId),
    Owner(MemberId),
}

/// Must follow everything that gives an open task another date or owner, or
/// opens it, or brings it back: what the last morning would have said of it is
/// said now. What does not count any more hides by itself.
pub async fn settle(change: &mut Change<'_>, of: Whose<'_>) -> Result<()> {
    // One statement each, so that none is planned as if it were another. A full
    // step means that there can be more.
    loop {
        let query = match of {
            Whose::Tasks([]) => return Ok(()),
            Whose::Tasks(ids) => {
                sqlx::query_as::<_, Told>(due!("w.dates_told_on", "t.id = ANY($3)"))
                    .bind(change.workspace_id())
                    .bind(change.next_seq)
                    .bind(ids)
            }
            Whose::Project(id) => {
                sqlx::query_as::<_, Told>(due!("w.dates_told_on", "t.project_id = $3"))
                    .bind(change.workspace_id())
                    .bind(change.next_seq)
                    .bind(i64::from(id))
            }
            Whose::Owner(id) => {
                sqlx::query_as::<_, Told>(due!("w.dates_told_on", "t.owner_id = $3"))
                    .bind(change.workspace_id())
                    .bind(change.next_seq)
                    .bind(i64::from(id))
            }
        };
        if query.fetch_all(&mut *change.conn).await?.len() < STEP {
            return Ok(());
        }
    }
}

/// One step of the morning of a workspace, whole or not at all. The job stays
/// due until the last one. `conn` must be in a transaction that holds the lock.
pub async fn morning(conn: &mut PgConnection, at: Moment<'_>) -> Result<Events> {
    let workspace = i64::from(at.workspace);
    let mut trial = conn.begin().await?;
    let today = "SELECT last_morning($2, utc_offset_minutes) FROM workspaces WHERE id = $1";
    let query = sqlx::query_scalar::<_, Date>(today)
        .bind(workspace)
        .bind(at.now);
    let today = query.fetch_one(&mut *trial).await?;
    let step = due!("$3::date", "t.due_on >= w.dates_told_on");
    let query = sqlx::query_as::<_, Told>(step).bind(workspace);
    let query = query.bind(at.seq + 1).bind(today);
    let told = query.fetch_all(&mut *trial).await?;
    if told.len() < STEP {
        let update = "UPDATE workspaces SET dates_told_on = $2 WHERE id = $1";
        let query = sqlx::query(update).bind(workspace).bind(today);
        query.execute(&mut *trial).await?;
    }
    let mut events = Events::default();
    for (id, member, project) in told {
        let id = InboxItemId::try_from(id)?;
        let scope = Some(Scope::Project {
            id: project.try_into()?,
        });
        let record = RecordKey::InboxItem { id };
        events.note(record, Some(member.try_into()?), scope, scope);
    }
    trial.commit().await?;
    Ok(events)
}
