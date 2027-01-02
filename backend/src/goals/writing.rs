//! What happens to a goal itself, its results, and what it is linked to.

use std::collections::BTreeSet;

use inupm_protocol::{
    GoalChange, GoalId, KeyResult, Measure, MemberId, ProjectId, Quarter, RecordKey, ResultId,
    Scope, TaskId, limits,
};
use time::OffsetDateTime;

use super::{Head, is_double, note};
use crate::{
    Error, Result,
    projects::is_room,
    tasks::{RESTORE_DAYS, name_to_share},
    workspaces::{Change, Step, Stop, title, visible},
};

/// A goal that somebody plans.
pub struct New<'a> {
    pub title: &'a str,
    pub owner: MemberId,
    pub quarter: Quarter,
    pub results: &'a [KeyResult],
    pub projects: &'a [ProjectId],
}

fn columns(quarter: Quarter) -> Step<(i16, i16)> {
    if !quarter.is_valid() {
        return Err(Stop::INVALID);
    }
    let year = i16::try_from(quarter.year).map_err(Error::from)?;
    Ok((year, i16::from(quarter.number)))
}

/// One array for each column.
#[derive(Default)]
struct Results {
    ids: Vec<i64>,
    titles: Vec<String>,
    from: Vec<Option<i64>>,
    to: Vec<Option<i64>>,
    units: Vec<String>,
}

impl Results {
    /// As they are stored, if nothing is wrong with them by themselves.
    fn checked(results: &[KeyResult], without: &[ResultId]) -> Step<Self> {
        let named = results
            .iter()
            .map(|it| it.id)
            .chain(without.iter().copied());
        if results.len().max(without.len()) > limits::GOAL_RESULTS || is_double(named) {
            return Err(Stop::INVALID);
        }
        let mut columns = Self::default();
        for result in results {
            let (from, to, unit) = match &result.measure {
                Measure::Number { from, to, unit } if from != to => {
                    (Some(*from), Some(*to), limits::clean_title(unit))
                }
                Measure::Tasks => (None, None, String::new()),
                Measure::Number { .. } | Measure::Unknown => return Err(Stop::INVALID),
            };
            if !limits::fits(&unit, limits::GOAL_UNIT) {
                return Err(Stop::INVALID);
            }
            columns.ids.push(result.id.into());
            columns
                .titles
                .push(title(&result.title, limits::GOAL_TITLE)?);
            columns.from.push(from);
            columns.to.push(to);
            columns.units.push(unit);
        }
        Ok(columns)
    }

    /// Whether none of them is one of another goal.
    async fn are_free(&self, change: &mut Change<'_>, goal: GoalId) -> Step {
        let free = "
            SELECT NOT EXISTS (
                SELECT 1 FROM goal_results
                WHERE workspace_id = $1 AND id = ANY($2) AND goal_id <> $3
            )
        ";
        let query = sqlx::query_scalar::<_, bool>(free).bind(change.workspace_id());
        let query = query.bind(&self.ids).bind(i64::from(goal));
        let are_free = query.fetch_one(&mut *change.conn).await?;
        are_free.then_some(()).ok_or(Stop::UNAVAILABLE)
    }

    /// Returns how many say something else now.
    async fn write(self, change: &mut Change<'_>, goal: GoalId) -> Result<u64> {
        let write = "
            INSERT INTO goal_results AS known
                (workspace_id, goal_id, id, title, from_value, to_value, unit)
            SELECT $1, $2, it.* FROM unnest($3::bigint[], $4::text[], $5::bigint[], $6::bigint[],
                $7::text[]) AS it
            ON CONFLICT (workspace_id, id) DO UPDATE
                SET title = excluded.title, from_value = excluded.from_value,
                    to_value = excluded.to_value, unit = excluded.unit, is_gone = false
                WHERE known.is_gone OR (known.title, known.from_value, known.to_value, known.unit)
                    IS DISTINCT FROM
                    (excluded.title, excluded.from_value, excluded.to_value, excluded.unit)
        ";
        let query = sqlx::query(write).bind(change.workspace_id());
        let query = query.bind(i64::from(goal)).bind(self.ids);
        let query = query.bind(self.titles).bind(self.from).bind(self.to);
        let done = query.bind(self.units).execute(&mut *change.conn).await?;
        Ok(done.rows_affected())
    }
}

fn check_projects(projects: &[ProjectId], without: &[ProjectId]) -> Step {
    let is_long = projects.len().max(without.len()) > limits::GOAL_PROJECTS;
    let is_wrong = is_long || is_double(projects.iter().chain(without));
    (!is_wrong).then_some(()).ok_or(Stop::INVALID)
}

/// Somebody who sees the goal.
async fn may_own(change: &mut Change<'_>, member: MemberId) -> Step {
    let may_own = "
        SELECT EXISTS (
            SELECT 1 FROM members
            WHERE workspace_id = $1 AND id = $2 AND is_active AND access <> 'guest'
        )
    ";
    let query = sqlx::query_scalar::<_, bool>(may_own).bind(change.workspace_id());
    let query = query.bind(i64::from(member));
    let may_own = query.fetch_one(&mut *change.conn).await?;
    may_own.then_some(()).ok_or(Stop::UNAVAILABLE)
}

/// Whether whoever changes the goal sees them, and nobody keeps one for
/// themselves. No project may be there twice.
async fn are_shared(change: &mut Change<'_>, projects: &[i64]) -> Step {
    let shared = "
        SELECT count(*) = cardinality($2::bigint[]) FROM projects
        WHERE workspace_id = $1 AND id = ANY($2) AND keeper_id IS NULL
    ";
    let query = sqlx::query_scalar::<_, bool>(shared).bind(change.workspace_id());
    let are_shared = query.bind(projects).fetch_one(&mut *change.conn).await?;
    if !are_shared {
        return Err(Stop::UNAVAILABLE);
    }
    let scopes = projects.iter().map(|id| {
        let id = (*id).try_into()?;
        Ok(Scope::Project { id })
    });
    let scopes = scopes.collect::<Result<BTreeSet<_>>>()?;
    let visible = visible(change.conn, change.workspace, &[change.me], Some(&scopes)).await?;
    let mut scopes = scopes.into_iter();
    let are_seen = scopes.all(|it| visible.sees(change.me, it));
    are_seen.then_some(()).ok_or(Stop::UNAVAILABLE)
}

/// Returns how many are new.
async fn add_projects(change: &mut Change<'_>, goal: GoalId, projects: &[i64]) -> Result<u64> {
    let insert = "
        INSERT INTO goal_projects (workspace_id, goal_id, project_id)
        SELECT $1, $2, unnest($3::bigint[]) ON CONFLICT DO NOTHING
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(goal)).bind(projects);
    let done = query.execute(&mut *change.conn).await?;
    Ok(done.rows_affected())
}

/// Whether the goal has as much as it may have. Must follow every write.
async fn settle(change: &mut Change<'_>, goal: GoalId) -> Step {
    let count = "
        SELECT count(*) FILTER (WHERE NOT is_gone), count(*), (
            SELECT count(*) FROM goal_projects WHERE workspace_id = $1 AND goal_id = $2
        )
        FROM goal_results WHERE workspace_id = $1 AND goal_id = $2
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64)>(count).bind(change.workspace_id());
    let query = query.bind(i64::from(goal));
    let (living, ever, projects) = query.fetch_one(&mut *change.conn).await?;
    if living == 0 {
        return Err(Stop::UNAVAILABLE);
    }
    is_room(living, limits::GOAL_RESULTS + 1)?;
    is_room(ever, limits::GOAL_RESULTS_EVER + 1)?;
    is_room(projects, limits::GOAL_PROJECTS + 1)
}

async fn has_room(change: &mut Change<'_>) -> Step {
    let count = "SELECT count(*) FROM goals WHERE workspace_id = $1 AND deleted_at IS NULL";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    is_room(query.fetch_one(&mut *change.conn).await?, limits::GOALS)
}

pub async fn create(change: &mut Change<'_>, id: GoalId, new: New<'_>) -> Step {
    let title = title(new.title, limits::GOAL_TITLE)?;
    let (year, number) = columns(new.quarter)?;
    let results = Results::checked(new.results, &[])?;
    check_projects(new.projects, &[])?;

    let free = "SELECT NOT EXISTS (SELECT 1 FROM goals WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(free).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let is_free: bool = query.fetch_one(&mut *change.conn).await?;
    if !is_free {
        return Err(Stop::UNAVAILABLE);
    }
    may_own(change, new.owner).await?;
    let projects: Vec<_> = new.projects.iter().copied().map(i64::from).collect();
    are_shared(change, &projects).await?;
    results.are_free(change, id).await?;
    has_room(change).await?;

    let insert = "
        INSERT INTO goals (workspace_id, id, title, owner_id, year, quarter)
        VALUES ($1, $2, $3, $4, $5, $6)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(title);
    let query = query.bind(i64::from(new.owner)).bind(year).bind(number);
    query.execute(&mut *change.conn).await?;
    results.write(change, id).await?;
    add_projects(change, id, &projects).await?;
    settle(change, id).await?;
    change.created(RecordKey::Goal { id }, Scope::Goals);
    Ok(())
}

pub async fn change(change: &mut Change<'_>, id: GoalId, to: &GoalChange) -> Step {
    let new_title = to.title.as_deref();
    let new_title = new_title.map(|it| title(it, limits::GOAL_TITLE));
    let new_title = new_title.transpose()?;
    let quarter = to.quarter.map(columns).transpose()?;
    let results = Results::checked(&to.results, &to.without_results)?;
    check_projects(&to.projects, &to.without_projects)?;

    Head::living(change, id).await?;
    if let Some(owner) = to.owner {
        may_own(change, owner).await?;
    }
    let projects: Vec<_> = to.projects.iter().copied().map(i64::from).collect();
    are_shared(change, &projects).await?;
    results.are_free(change, id).await?;

    let update = "
        UPDATE goals SET title = coalesce($3, title), owner_id = coalesce($4, owner_id),
            year = coalesce($5, year), quarter = coalesce($6, quarter)
        WHERE workspace_id = $1 AND id = $2
            AND (title <> $3 OR owner_id <> $4 OR year <> $5 OR quarter <> $6)
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(new_title);
    let query = query.bind(to.owner.map(i64::from));
    let query = query.bind(quarter.map(|it| it.0));
    let query = query.bind(quarter.map(|it| it.1));
    let mut changed = query.execute(&mut *change.conn).await?.rows_affected();
    changed += results.write(change, id).await?;
    changed += add_projects(change, id, &projects).await?;
    // It stays in the table, because check-ins name it and it can come back.
    let without_results = "
        UPDATE goal_results SET is_gone = true
        WHERE workspace_id = $1 AND goal_id = $2 AND id = ANY($3) AND NOT is_gone
    ";
    let without_projects = "
        DELETE FROM goal_projects
        WHERE workspace_id = $1 AND goal_id = $2 AND project_id = ANY($3)
    ";
    let gone_results = to.without_results.iter().copied().map(i64::from);
    let gone_projects = to.without_projects.iter().copied().map(i64::from);
    for (statement, gone) in [
        (without_results, gone_results.collect::<Vec<_>>()),
        (without_projects, gone_projects.collect()),
    ] {
        let query = sqlx::query(statement).bind(change.workspace_id());
        let query = query.bind(i64::from(id)).bind(gone);
        changed += query.execute(&mut *change.conn).await?.rows_affected();
    }
    if changed > 0 {
        settle(change, id).await?;
        note(change, id);
    }
    Ok(())
}

pub async fn link(change: &mut Change<'_>, id: GoalId, task: TaskId, is_linked: bool) -> Step {
    Head::living(change, id).await?;
    let known = "
        SELECT count(*), count(*) FILTER (WHERE task_id = $3) > 0 FROM goal_tasks
        WHERE workspace_id = $1 AND goal_id = $2
    ";
    let query = sqlx::query_as::<_, (i64, bool)>(known).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(task));
    let (count, was_linked) = query.fetch_one(&mut *change.conn).await?;
    if was_linked == is_linked {
        return Ok(());
    }
    let write = if is_linked {
        if name_to_share(change, task).await?.is_none() {
            return Err(Stop::UNAVAILABLE);
        }
        is_room(count, limits::GOAL_TASKS)?;
        "INSERT INTO goal_tasks (workspace_id, goal_id, task_id) VALUES ($1, $2, $3)"
    } else {
        "DELETE FROM goal_tasks WHERE workspace_id = $1 AND goal_id = $2 AND task_id = $3"
    };
    let query = sqlx::query(write).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(task));
    query.execute(&mut *change.conn).await?;
    note(change, id);
    Ok(())
}

/// Returns its living check-ins, which go and come with it.
async fn set_deleted(
    change: &mut Change<'_>,
    id: GoalId,
    at: Option<OffsetDateTime>,
) -> Result<Vec<RecordKey>> {
    let update = "UPDATE goals SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(at);
    query.execute(&mut *change.conn).await?;
    let check_ins = "
        SELECT id FROM check_ins
        WHERE workspace_id = $1 AND goal_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(check_ins).bind(change.workspace_id());
    let found = query.bind(i64::from(id)).fetch_all(&mut *change.conn);
    let keys = found.await?.into_iter();
    keys.map(|id| Ok(RecordKey::CheckIn { id: id.try_into()? }))
        .collect()
}

pub async fn delete(change: &mut Change<'_>, id: GoalId) -> Step {
    if Head::find(change, id).await?.deleted_at.is_some() {
        return Ok(());
    }
    let check_ins = set_deleted(change, id, Some(change.now)).await?;
    for key in check_ins.into_iter().chain([RecordKey::Goal { id }]) {
        change.removed(key, Scope::Goals);
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: GoalId) -> Step {
    let Some(deleted_at) = Head::find(change, id).await?.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change).await?;
    let check_ins = set_deleted(change, id, None).await?;
    for key in check_ins.into_iter().chain([RecordKey::Goal { id }]) {
        change.created(key, Scope::Goals);
    }
    Ok(())
}
