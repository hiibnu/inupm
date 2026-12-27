use inupm_protocol::{ProjectId, Record, Scope, TaskId, WorkspaceId};
use sqlx::PgConnection;

use super::{TaskRow, details::of_tasks};
use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

/// These tasks, and every task in these projects.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    tasks: &[i64],
    projects: &[i64],
) -> Result<Vec<Record>> {
    if tasks.is_empty() && projects.is_empty() {
        return Ok(Vec::new());
    }
    let query = "
        SELECT * FROM tasks
        WHERE workspace_id = $1 AND (id = ANY($2) OR project_id = ANY($3)) AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, TaskRow>(query).bind(i64::from(workspace));
    let query = query.bind(tasks).bind(projects);
    let rows = query.fetch_all(&mut *conn).await?;
    let ids: Vec<_> = rows.iter().map(|it| it.id).collect();
    let mut details = of_tasks(conn, workspace, &ids).await?;
    let records = rows.into_iter().map(|row| {
        let details = details.remove(&row.id).unwrap_or_default();
        Ok(Record::Task(row.record(details)?))
    });
    records.collect()
}

/// Those of these tasks that are there, each with its project.
pub async fn living_projects(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    tasks: &[TaskId],
) -> Result<Vec<(TaskId, ProjectId)>> {
    let living = "
        SELECT id, project_id FROM tasks
        WHERE workspace_id = $1 AND id = ANY($2) AND deleted_at IS NULL
        ORDER BY id
    ";
    let tasks: Vec<_> = tasks.iter().copied().map(i64::from).collect();
    let query = sqlx::query_as::<_, (i64, i64)>(living).bind(i64::from(workspace));
    let rows = query.bind(tasks).fetch_all(conn).await?.into_iter();
    let living = rows.map(|(task, project)| Ok((task.try_into()?, project.try_into()?)));
    living.collect()
}

/// A task as a message names it.
pub struct Named {
    pub id: i64,
    pub key: String,
    pub title: String,
}

/// What to call a task in a message that shows it. `None` if it is not there,
/// private, or out of sight of whoever sends the message.
pub async fn name_to_share(change: &mut Change<'_>, id: TaskId) -> Result<Option<Named>> {
    let find = "
        SELECT t.project_id, p.prefix || '-' || t.number, t.title FROM tasks t
            JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
        WHERE t.workspace_id = $1 AND t.id = $2 AND t.deleted_at IS NULL AND p.keeper_id IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, String, String)>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let Some((project, key, title)) = query.fetch_optional(&mut *change.conn).await? else {
        return Ok(None);
    };
    let scope = Scope::Project {
        id: project.try_into()?,
    };
    let id = id.into();
    Ok(change
        .sees(scope)
        .await?
        .then_some(Named { id, key, title }))
}

/// Whether whoever changes something may say that a message is about this task.
pub async fn may_be_linked(change: &mut Change<'_>, id: TaskId) -> Step {
    let (_, project) = TaskRow::living(change, id).await?;
    let is_shared = project.keeper.is_none();
    is_shared.then_some(()).ok_or(Stop::UNAVAILABLE)
}
