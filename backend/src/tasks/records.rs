use std::collections::HashMap;

use inupm_protocol::{Project, Record, Stage, WorkspaceId};
use sqlx::PgConnection;

use super::TaskRow;
use crate::{Result, workspaces::word};

/// These projects, these tasks, and every task in `whole`.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    projects: &[i64],
    tasks: &[i64],
    whole: &[i64],
) -> Result<Vec<Record>> {
    let workspace = i64::from(workspace);
    let mut records = Vec::new();
    if !projects.is_empty() {
        let mut stages = stages(conn, workspace, projects).await?;
        let query = "
            SELECT id, name, prefix, keeper_id IS NOT NULL, is_archived FROM projects
            WHERE workspace_id = $1 AND id = ANY($2)
        ";
        let query = sqlx::query_as::<_, (i64, String, String, bool, bool)>(query);
        let query = query.bind(workspace).bind(projects);
        for (id, name, prefix, is_private, is_archived) in query.fetch_all(&mut *conn).await? {
            records.push(Record::Project(Project {
                id: id.try_into()?,
                name,
                prefix,
                is_private,
                is_archived,
                stages: stages.remove(&id).unwrap_or_default(),
            }));
        }
    }
    if !tasks.is_empty() || !whole.is_empty() {
        let query = "
            SELECT * FROM tasks
            WHERE workspace_id = $1 AND (id = ANY($2) OR project_id = ANY($3))
                AND deleted_at IS NULL
        ";
        let query = sqlx::query_as::<_, TaskRow>(query).bind(workspace);
        for row in query.bind(tasks).bind(whole).fetch_all(conn).await? {
            records.push(Record::Task(row.record()?));
        }
    }
    Ok(records)
}

async fn stages(
    conn: &mut PgConnection,
    workspace: i64,
    projects: &[i64],
) -> Result<HashMap<i64, Vec<Stage>>> {
    let query = "
        SELECT project_id, id, kind, name, color FROM stages
        WHERE workspace_id = $1 AND project_id = ANY($2) AND deleted_at IS NULL
        ORDER BY place
    ";
    let query = sqlx::query_as::<_, (i64, i64, String, Option<String>, Option<i64>)>(query);
    let query = query.bind(workspace).bind(projects);
    let mut stages = HashMap::<_, Vec<_>>::new();
    for (project, id, kind, name, color) in query.fetch_all(conn).await? {
        stages.entry(project).or_default().push(Stage {
            id: id.try_into()?,
            kind: word(&kind)?,
            name,
            color: color.map(u64::try_from).transpose()?,
        });
    }
    Ok(stages)
}
