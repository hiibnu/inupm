use std::collections::HashMap;

use inupm_protocol::{
    CheckIn, Goal, KeyResult, Measure, Quarter, Record, ResultValue, WorkspaceId,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use crate::{
    Result,
    workspaces::{timestamp, word},
};

#[derive(FromRow)]
struct GoalRow {
    id: i64,
    title: String,
    owner_id: i64,
    year: i16,
    quarter: i16,
}

#[derive(FromRow)]
struct ResultRow {
    id: i64,
    goal_id: i64,
    title: String,
    from_value: Option<i64>,
    to_value: Option<i64>,
    unit: String,
}

impl ResultRow {
    fn result(self) -> Result<KeyResult> {
        let measure = match (self.from_value, self.to_value) {
            (Some(from), Some(to)) => Measure::Number {
                from,
                to,
                unit: self.unit,
            },
            _ => Measure::Tasks,
        };
        Ok(KeyResult {
            id: self.id.try_into()?,
            title: self.title,
            measure,
        })
    }
}

#[derive(FromRow)]
struct CheckInRow {
    id: i64,
    goal_id: i64,
    by_id: i64,
    said_at: OffsetDateTime,
    status: String,
    note: String,
}

/// These goals and check-ins, or all of them. Only what is there.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    [goals, check_ins]: [&[i64]; 2],
    is_all: bool,
) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    if is_all || !goals.is_empty() {
        records = load_goals(conn, workspace, goals, is_all).await?;
    }
    if is_all || !check_ins.is_empty() {
        records.extend(load_check_ins(conn, workspace, check_ins, is_all).await?);
    }
    Ok(records)
}

async fn load_goals(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: &[i64],
    is_all: bool,
) -> Result<Vec<Record>> {
    let find = "
        SELECT id, title, owner_id, year, quarter FROM goals
        WHERE workspace_id = $1 AND deleted_at IS NULL AND ($3 OR id = ANY($2))
    ";
    let query = sqlx::query_as::<_, GoalRow>(find).bind(i64::from(workspace));
    let rows = query.bind(ids).bind(is_all).fetch_all(&mut *conn).await?;
    let ids: Vec<_> = rows.iter().map(|it| it.id).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT id, goal_id, title, from_value, to_value, unit FROM goal_results
        WHERE workspace_id = $1 AND goal_id = ANY($2) AND NOT is_gone ORDER BY id
    ";
    let query = sqlx::query_as::<_, ResultRow>(find).bind(i64::from(workspace));
    let mut results = HashMap::<_, Vec<_>>::new();
    for row in query.bind(&ids).fetch_all(&mut *conn).await? {
        let of = results.entry(row.goal_id).or_default();
        of.push(row.result()?);
    }
    let projects = "
        SELECT goal_id, project_id FROM goal_projects
        WHERE workspace_id = $1 AND goal_id = ANY($2) ORDER BY project_id
    ";
    let tasks = "
        SELECT goal_id, task_id FROM goal_tasks
        WHERE workspace_id = $1 AND goal_id = ANY($2) ORDER BY task_id
    ";
    let mut projects = linked(conn, workspace, projects, &ids).await?;
    let mut tasks = linked(conn, workspace, tasks, &ids).await?;
    let goals = rows.into_iter().map(|row| {
        Ok(Record::Goal(Goal {
            id: row.id.try_into()?,
            title: row.title,
            owner: row.owner_id.try_into()?,
            quarter: Quarter {
                year: row.year.try_into()?,
                number: row.quarter.try_into()?,
            },
            results: results.remove(&row.id).unwrap_or_default(),
            projects: projects.remove(&row.id).unwrap_or_default(),
            tasks: tasks.remove(&row.id).unwrap_or_default(),
        }))
    });
    goals.collect()
}

/// What each of these goals is linked to.
async fn linked<T>(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    find: &'static str,
    goals: &[i64],
) -> Result<HashMap<i64, Vec<T>>>
where
    T: TryFrom<i64>,
    crate::Error: From<T::Error>,
{
    let query = sqlx::query_as::<_, (i64, i64)>(find).bind(i64::from(workspace));
    let mut linked = HashMap::<_, Vec<_>>::new();
    for (goal, to) in query.bind(goals).fetch_all(conn).await? {
        linked.entry(goal).or_default().push(to.try_into()?);
    }
    Ok(linked)
}

async fn load_check_ins(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: &[i64],
    is_all: bool,
) -> Result<Vec<Record>> {
    let find = "
        SELECT c.id, c.goal_id, c.by_id, c.said_at, c.status, c.note
        FROM check_ins c JOIN goals g ON g.workspace_id = c.workspace_id AND g.id = c.goal_id
        WHERE c.workspace_id = $1 AND c.deleted_at IS NULL AND g.deleted_at IS NULL
            AND ($3 OR c.id = ANY($2))
    ";
    let query = sqlx::query_as::<_, CheckInRow>(find).bind(i64::from(workspace));
    let rows = query.bind(ids).bind(is_all).fetch_all(&mut *conn).await?;
    let ids: Vec<_> = rows.iter().map(|it| it.id).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT check_in_id, result_id, value FROM check_in_values
        WHERE workspace_id = $1 AND check_in_id = ANY($2) ORDER BY check_in_id, result_id
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64)>(find).bind(i64::from(workspace));
    let mut values = HashMap::<_, Vec<_>>::new();
    for (check_in, result, value) in query.bind(ids).fetch_all(conn).await? {
        let result = result.try_into()?;
        let of = values.entry(check_in).or_default();
        of.push(ResultValue { result, value });
    }
    let check_ins = rows.into_iter().map(|row| {
        Ok(Record::CheckIn(CheckIn {
            id: row.id.try_into()?,
            goal: row.goal_id.try_into()?,
            by: row.by_id.try_into()?,
            at: timestamp(row.said_at),
            status: word(&row.status)?,
            note: row.note,
            values: values.remove(&row.id).unwrap_or_default(),
        }))
    });
    check_ins.collect()
}
