//! What someone says about how a goal goes. Never changed, only taken back.

use inupm_protocol::{CheckInId, GoalId, GoalStatus, RecordKey, ResultValue, Scope, limits};
use time::OffsetDateTime;

use super::{Head, is_double};
use crate::{
    Result, inbox,
    projects::is_room,
    tasks::RESTORE_DAYS,
    workspaces::{Change, Step, Stop},
};

/// As the database calls it, also for a project.
pub fn status_name(status: GoalStatus) -> Step<&'static str> {
    match status {
        GoalStatus::OnTrack => Ok("on_track"),
        GoalStatus::AtRisk => Ok("at_risk"),
        GoalStatus::Behind => Ok("behind"),
        GoalStatus::Unknown => Err(Stop::INVALID),
    }
}

async fn has_room(change: &mut Change<'_>, goal: i64) -> Step {
    let count = "
        SELECT count(*) FROM check_ins
        WHERE workspace_id = $1 AND goal_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let count = query.bind(goal).fetch_one(&mut *change.conn).await?;
    is_room(count, limits::CHECK_INS)
}

pub async fn add(
    change: &mut Change<'_>,
    id: CheckInId,
    goal: GoalId,
    status: GoalStatus,
    (note, values): (&str, &[ResultValue]),
) -> Step {
    let status = status_name(status)?;
    let note = limits::clean_text(note);
    if !limits::fits(note, limits::CHECK_IN_NOTE)
        || values.len() > limits::GOAL_RESULTS
        || is_double(values.iter().map(|it| it.result))
    {
        return Err(Stop::INVALID);
    }
    Head::living(change, goal).await?;
    let free = "SELECT NOT EXISTS (SELECT 1 FROM check_ins WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(free).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let is_free: bool = query.fetch_one(&mut *change.conn).await?;
    if !is_free {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, goal.into()).await?;
    let insert = "
        INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(goal));
    let query = query.bind(i64::from(change.me)).bind(change.now);
    let query = query.bind(status).bind(note);
    query.execute(&mut *change.conn).await?;
    // Someone can have taken a result out while this waited in a queue.
    let insert = "
        INSERT INTO check_in_values (workspace_id, goal_id, check_in_id, result_id, value)
        SELECT $1, $2, $3, r.id, it.value
        FROM unnest($4::bigint[], $5::bigint[]) AS it (id, value)
            JOIN goal_results r ON r.workspace_id = $1 AND r.goal_id = $2 AND r.id = it.id
        WHERE NOT r.is_gone AND r.from_value IS NOT NULL
    ";
    let (results, values): (Vec<_>, Vec<_>) = values
        .iter()
        .map(|it| (i64::from(it.result), it.value))
        .unzip();
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(goal)).bind(i64::from(id));
    let query = query.bind(results).bind(values);
    query.execute(&mut *change.conn).await?;
    change.created(RecordKey::CheckIn { id }, Scope::Goals);
    inbox::checked_in(change, goal, id).await
}

/// The goal and when it was deleted, of one's own check-in about a goal that is
/// there.
async fn find_mine(change: &mut Change<'_>, id: CheckInId) -> Step<(i64, Option<OffsetDateTime>)> {
    let find = "
        SELECT c.goal_id, c.deleted_at FROM check_ins c
            JOIN goals g ON g.workspace_id = c.workspace_id AND g.id = c.goal_id
        WHERE c.workspace_id = $1 AND c.id = $2 AND c.by_id = $3 AND g.deleted_at IS NULL
    ";
    let query = sqlx::query_as(find).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(change.me));
    let found = query.fetch_optional(&mut *change.conn).await?;
    found.ok_or(Stop::UNAVAILABLE)
}

async fn set_deleted(
    change: &mut Change<'_>,
    id: CheckInId,
    at: Option<OffsetDateTime>,
) -> Result<()> {
    let update = "UPDATE check_ins SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(at);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: CheckInId) -> Step {
    let (_, deleted_at) = find_mine(change, id).await?;
    if deleted_at.is_some() {
        return Ok(());
    }
    set_deleted(change, id, Some(change.now)).await?;
    change.removed(RecordKey::CheckIn { id }, Scope::Goals);
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: CheckInId) -> Step {
    let (goal, deleted_at) = find_mine(change, id).await?;
    let Some(deleted_at) = deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, goal).await?;
    set_deleted(change, id, None).await?;
    change.created(RecordKey::CheckIn { id }, Scope::Goals);
    Ok(())
}
