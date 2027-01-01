//! The history of tasks, as one reader may see it.

use inupm_protocol::{Happened, MemberId, ProjectId, TaskChange, TaskId, WorkspaceId, limits};
use serde_json::Value;
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use super::history::key_in;
use crate::{Result, rules, workspaces::timestamp};

/// What of `c` the reader `$2` may know of, who sees the projects `$3`: nothing
/// that happened while the task was private to someone else, and nothing about
/// a task that is out of their sight, not even that there was something.
macro_rules! seen {
    ($select:literal, $rest:literal) => {
        concat!(
            "SELECT ",
            $select,
            " FROM task_changes c
                JOIN tasks t ON t.workspace_id = c.workspace_id AND t.id = c.task_id
            WHERE c.workspace_id = $1 AND t.deleted_at IS NULL
                AND (c.keeper_id IS NULL OR c.keeper_id = $2)
                AND (c.what ->> 'what' <> 'relation' OR (
                    (c.what -> 'other' ->> 'project')::bigint = ANY($3) AND EXISTS (
                        SELECT 1 FROM tasks o
                        WHERE o.workspace_id = $1 AND o.id = (c.what -> 'other' ->> 'task')::bigint
                            AND o.project_id = ANY($3)
                    )
                )) AND ",
            $rest
        )
    };
}

#[derive(FromRow)]
struct Row {
    task_id: i64,
    number: i32,
    changed_by: i64,
    rule_id: Option<i64>,
    changed_at: OffsetDateTime,
    what: Json<Value>,
}

impl Row {
    /// Keys of tasks in places that the reader does not see are left out, and
    /// what only the server needs is no part of `Happened`.
    fn change(self, projects: &[i64], rules: &rules::Names) -> Result<TaskChange> {
        let Json(mut what) = self.what;
        if let Some(what) = what.as_object_mut() {
            let mut hidden = Vec::new();
            for (name, value) in what.iter() {
                if let Some(key) = key_in(value)?
                    && !projects.contains(&key.project.into())
                {
                    hidden.push(name.clone());
                }
            }
            what.retain(|name, _| !hidden.contains(name));
        }
        Ok(TaskChange {
            task: self.task_id.try_into()?,
            number: self.number.try_into()?,
            by: self.changed_by.try_into()?,
            rule: rules::named(rules, self.rule_id)?,
            at: timestamp(self.changed_at),
            what: serde_json::from_value::<Happened>(what)?,
        })
    }
}

async fn changes(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    rows: Vec<Row>,
    projects: &[i64],
) -> Result<Vec<TaskChange>> {
    let by = rows.iter().filter_map(|it| it.rule_id);
    let names = rules::names(conn, workspace, by).await?;
    let changes = rows.into_iter().map(|it| it.change(projects, &names));
    changes.collect()
}

/// One page of the history of a task that the reader sees, the newest first,
/// and for the first page how many entries there are.
pub async fn page(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    projects: &[i64],
    task: TaskId,
    before: Option<u32>,
) -> Result<(Vec<TaskChange>, Option<u32>)> {
    let page = seen!(
        "c.task_id, c.number, c.changed_by, c.rule_id, c.changed_at, c.what",
        "c.task_id = $4 AND ($5::integer IS NULL OR c.number < $5)
        ORDER BY c.number DESC LIMIT $6"
    );
    let query = sqlx::query_as::<_, Row>(page).bind(i64::from(workspace));
    let query = query.bind(i64::from(reader)).bind(projects);
    let query = query.bind(i64::from(task));
    let query = query.bind(before.map(|it| i32::try_from(it).unwrap_or(i32::MAX)));
    let query = query.bind(i64::try_from(limits::HISTORY_PAGE)?);
    let rows = query.fetch_all(&mut *conn).await?;
    let count = if before.is_none() {
        let count = concat!(
            "SELECT count(*) FROM (",
            seen!("1", "c.task_id = $4 LIMIT $5"),
            ") AS seen"
        );
        let query = sqlx::query_scalar::<_, i64>(count).bind(i64::from(workspace));
        let query = query.bind(i64::from(reader)).bind(projects);
        let query = query.bind(i64::from(task));
        let query = query.bind(i64::from(limits::COUNTED));
        Some(query.fetch_one(&mut *conn).await?.try_into()?)
    } else {
        None
    };
    Ok((changes(conn, workspace, rows, projects).await?, count))
}

/// The latest changes of all living tasks in a project that the reader sees.
pub async fn latest(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    reader: MemberId,
    projects: &[i64],
    project: ProjectId,
) -> Result<Vec<TaskChange>> {
    let latest = seen!(
        "c.task_id, c.number, c.changed_by, c.rule_id, c.changed_at, c.what",
        "t.project_id = $4 ORDER BY c.changed_at DESC, c.task_id, c.number DESC LIMIT $5"
    );
    let query = sqlx::query_as::<_, Row>(latest).bind(i64::from(workspace));
    let query = query.bind(i64::from(reader)).bind(projects);
    let query = query.bind(i64::from(project));
    let query = query.bind(i64::try_from(limits::LATEST_CHANGES)?);
    let rows = query.fetch_all(&mut *conn).await?;
    changes(conn, workspace, rows, projects).await
}
