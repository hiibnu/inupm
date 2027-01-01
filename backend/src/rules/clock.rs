//! Rules that wait for a time, and for tasks that become late. `next_at` says
//! when each of them has to look, and a trigger keeps its job in step.

use inupm_protocol::{RuleHome, RuleId, RuleTrigger, RunSubject};
use sqlx::types::Json;
use time::{Duration, OffsetDateTime, UtcOffset};

use super::{Row, hearing, may_save};
use crate::{
    Error, Result,
    workspaces::{Change, Step, timestamp},
};

/// When the task `t` becomes late in the workspace `w`: at its time, or when its
/// day is over.
macro_rules! late_at {
    () => {
        "((t.due_on + CASE WHEN t.due_minute IS NULL THEN 1 ELSE 0 END)::timestamp
            + (coalesce(t.due_minute, 0) - w.utc_offset_minutes) * interval '1 minute')
            AT TIME ZONE 'UTC'"
    };
}

/// The day in the workspace `$1` at `$2`, which is now. Whatever is late has this
/// date or an earlier one, and whatever becomes late this one or a later one.
macro_rules! today {
    () => {
        "(SELECT ($2 AT TIME ZONE 'UTC' + utc_offset_minutes * interval '1 minute')::date
            FROM workspaces WHERE id = $1)"
    };
}

/// When the next task of the project `p.id` becomes late.
macro_rules! next_late {
    () => {
        concat!(
            "SELECT ",
            late_at!(),
            " FROM tasks t JOIN workspaces w ON w.id = t.workspace_id
            WHERE t.workspace_id = $1 AND t.project_id = p.id AND t.deleted_at IS NULL
                AND t.finished_at IS NULL AND t.due_on >= ",
            today!(),
            " AND ",
            late_at!(),
            " > $2
            ORDER BY t.due_on, coalesce(t.due_minute, 1440) LIMIT 1"
        )
    };
}

/// Lets a rule begin now: what is late already, and a time that is past, are no
/// news to it, and nothing that it heard before is answered.
pub async fn begin(
    change: &mut Change<'_>,
    rule: i64,
    trigger: &RuleTrigger,
    home: RuleHome,
) -> Result<()> {
    forget_heard(change, rule).await?;
    let forget = "DELETE FROM known_late WHERE workspace_id = $1 AND rule_id = $2";
    let query = sqlx::query(forget).bind(change.workspace_id());
    query.bind(rule).execute(&mut *change.conn).await?;
    match (trigger, home) {
        (RuleTrigger::Late, RuleHome::Project { .. }) => {
            learn_late(change, rule).await?;
            wait_for_late(change, rule).await
        }
        (&RuleTrigger::Time { days, minute }, _) => {
            let next = next_time(days, minute.get(), change.now, offset(change).await?)?;
            wait_until(change, rule, Some(next)).await
        }
        _ => wait_until(change, rule, None).await,
    }
}

pub async fn forget_heard(change: &mut Change<'_>, rule: i64) -> Result<()> {
    let forget = "DELETE FROM rule_calls WHERE workspace_id = $1 AND rule_id = $2";
    let query = sqlx::query(forget).bind(change.workspace_id());
    query.bind(rule).execute(&mut *change.conn).await?;
    Ok(())
}

/// The moment of a rule has come. One that rests lets it pass.
pub async fn look_at_clock(change: &mut Change<'_>, rule: RuleId) -> Step {
    let row = Row::find(change, rule.into()).await?;
    let (Some(Json(plan)), true) = (&row.plan, row.is_awake) else {
        return Err(Error::Bug("a clock of a rule that sleeps").into());
    };
    let home = row.home()?;
    let is_resting = !may_save(change, home).await?;
    match plan.trigger {
        RuleTrigger::Late => {
            let late = learn_late(change, row.id).await?;
            if !is_resting {
                let heard = late.into_iter().map(|task| {
                    let task = task.try_into()?;
                    Ok((row.id, RunSubject::Task { task }))
                });
                hearing::store(change, heard.collect::<Result<_>>()?).await?;
            }
            wait_for_late(change, row.id).await?;
        }
        RuleTrigger::Time { days, minute } => {
            let offset = offset(change).await?;
            let today = change.now.to_offset(offset).date().midnight();
            let yesterday = today.assume_offset(offset) - Duration::SECOND;
            // Also if the server was off for days. Those are not made up for.
            let at = next_time(days, minute.get(), yesterday, offset)?;
            if at <= change.now && !is_resting {
                let at = timestamp(at);
                hearing::store(change, vec![(row.id, RunSubject::Clock { at })]).await?;
            }
            let next = next_time(days, minute.get(), change.now, offset)?;
            wait_until(change, row.id, Some(next)).await?;
        }
        _ => wait_until(change, row.id, None).await?,
    }
    Ok(())
}

/// Reckons anew when the late rules of every project look where this change gave
/// a task another date, status, project, or life. Must follow all of them.
pub async fn settle(change: &mut Change<'_>) -> Result<()> {
    let tasks = change.take_dated();
    if tasks.is_empty() {
        return Ok(());
    }
    // With a date that is not past, a task can become late once more, also for
    // the rules of a project that it is not in now. Of those that are late
    // only these can be news. Everything else a rule knows, or its clock is due
    // already, and then it stays so.
    let settle = concat!(
        "WITH listening AS (
            SELECT id, project_id FROM rules
            WHERE workspace_id = $1 AND event = 'late' AND is_awake AND project_id IN (
                SELECT project_id FROM tasks WHERE workspace_id = $1 AND id = ANY($3)
            ) AND (next_at IS NULL OR next_at > $2)
        ), timely AS (
            DELETE FROM known_late k USING tasks t, workspaces w
            WHERE k.workspace_id = $1 AND k.task_id = ANY($3) AND w.id = $1
                AND t.workspace_id = $1 AND t.id = k.task_id AND (t.due_on IS NULL OR ",
        late_at!(),
        " > $2)
        ), soon AS MATERIALIZED (
            SELECT p.id, (",
        next_late!(),
        ") AS at FROM (SELECT DISTINCT project_id AS id FROM listening) AS p
        ), reckoned AS (
            SELECT l.id, least(soon.at, (
                SELECT min(",
        late_at!(),
        ") FROM tasks t JOIN workspaces w ON w.id = t.workspace_id
                WHERE t.workspace_id = $1 AND t.id = ANY($3) AND t.project_id = l.project_id
                    AND t.deleted_at IS NULL AND t.finished_at IS NULL AND ",
        late_at!(),
        " <= $2 AND NOT EXISTS (
                        SELECT 1 FROM known_late k
                        WHERE k.workspace_id = $1 AND k.rule_id = l.id AND k.task_id = t.id
                    )
            )) AS at
            FROM listening l JOIN soon ON soon.id = l.project_id
        )
        UPDATE rules r SET next_at = reckoned.at FROM reckoned
        WHERE r.workspace_id = $1 AND r.id = reckoned.id
            AND r.next_at IS DISTINCT FROM reckoned.at"
    );
    let query = sqlx::query(settle).bind(change.workspace_id());
    let query = query.bind(change.now).bind(tasks);
    if query.execute(&mut *change.conn).await?.rows_affected() > 0 {
        change.has_time();
    }
    Ok(())
}

/// Every open task of its project that is late now becomes one that the rule
/// knows. Returns the new ones, in the order in which they became late.
async fn learn_late(change: &mut Change<'_>, rule: i64) -> Result<Vec<i64>> {
    let learn = concat!(
        "WITH timely AS (
            DELETE FROM known_late k USING tasks t, workspaces w
            WHERE k.workspace_id = $1 AND k.rule_id = $3 AND w.id = $1
                AND t.workspace_id = $1 AND t.id = k.task_id AND (t.due_on IS NULL OR ",
        late_at!(),
        " > $2)
        ), late AS (
            SELECT t.id, ",
        late_at!(),
        " AS at FROM rules r
                JOIN tasks t ON t.workspace_id = r.workspace_id AND t.project_id = r.project_id
                JOIN workspaces w ON w.id = r.workspace_id
            WHERE r.workspace_id = $1 AND r.id = $3 AND t.deleted_at IS NULL
                AND t.finished_at IS NULL AND t.due_on <= ",
        today!(),
        " AND ",
        late_at!(),
        " <= $2
        ), learned AS (
            INSERT INTO known_late (workspace_id, rule_id, task_id) SELECT $1, $3, id FROM late
            ON CONFLICT DO NOTHING RETURNING task_id
        )
        SELECT late.id FROM late JOIN learned ON learned.task_id = late.id ORDER BY late.at, late.id"
    );
    let query = sqlx::query_scalar(learn).bind(change.workspace_id());
    let query = query.bind(change.now).bind(rule);
    Ok(query.fetch_all(&mut *change.conn).await?)
}

/// Must follow `learn_late`, so that nothing that is late is news.
async fn wait_for_late(change: &mut Change<'_>, rule: i64) -> Result<()> {
    let wait = concat!(
        "UPDATE rules r SET next_at = (",
        next_late!(),
        ") FROM projects p
        WHERE r.workspace_id = $1 AND r.id = $3 AND p.workspace_id = $1 AND p.id = r.project_id"
    );
    let query = sqlx::query(wait).bind(change.workspace_id());
    let query = query.bind(change.now).bind(rule);
    query.execute(&mut *change.conn).await?;
    change.has_time();
    Ok(())
}

async fn wait_until(
    change: &mut Change<'_>,
    rule: i64,
    next: Option<OffsetDateTime>,
) -> Result<()> {
    let wait = "UPDATE rules SET next_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(wait).bind(change.workspace_id());
    let query = query.bind(rule).bind(next);
    query.execute(&mut *change.conn).await?;
    if next.is_some() {
        change.has_time();
    }
    Ok(())
}

async fn offset(change: &mut Change<'_>) -> Result<UtcOffset> {
    let offset = "SELECT utc_offset_minutes FROM workspaces WHERE id = $1";
    let query = sqlx::query_scalar::<_, i16>(offset).bind(change.workspace_id());
    let minutes = query.fetch_one(&mut *change.conn).await?;
    Ok(UtcOffset::from_whole_seconds(i32::from(minutes) * 60)?)
}

/// The next such minute after `now`. Bit 0 of `days` is Monday.
fn next_time(
    days: u8,
    minute: u16,
    now: OffsetDateTime,
    offset: UtcOffset,
) -> Result<OffsetDateTime> {
    let today = now.to_offset(offset).date();
    (0..=7)
        .map(|later| today + Duration::days(later))
        .filter(|day| days >> day.weekday().number_days_from_monday() & 1 == 1)
        .map(|day| day.midnight().assume_offset(offset) + Duration::minutes(i64::from(minute)))
        .find(|at| *at > now)
        .ok_or(Error::Bug("a rule without a day"))
}

#[cfg(test)]
mod tests {
    use time::macros::{datetime, offset};

    use super::*;

    #[test]
    fn the_next_time_is_a_day_of_the_workspace() {
        // A Friday in the workspace, and still Thursday in UTC.
        let now = datetime!(2026-10-01 20:00 UTC);
        let next = |days, minute| next_time(days, minute, now, offset!(+7)).unwrap();
        assert_eq!(next(127, 9 * 60), datetime!(2026-10-02 9:00 +7));
        // What is now is past.
        assert_eq!(next(127, 3 * 60), datetime!(2026-10-03 3:00 +7));
        assert_eq!(next(0b1, 0), datetime!(2026-10-05 0:00 +7));
        assert_eq!(next(0b1_0000, 2 * 60), datetime!(2026-10-09 2:00 +7));
        assert!(next_time(0, 0, now, offset!(+7)).is_err());
    }
}
