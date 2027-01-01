//! Removes tasks for good, and what hung on them. Unlike the rest of what is
//! cleaned up, some of it still stands in records that people hold, so they
//! hear of it.

use inupm_protocol::{RecordKey, Scope, WorkspaceId};
use sqlx::PgConnection;
use time::OffsetDateTime;

use crate::{Result, approvals, goals, own, sync::Events};

/// One step for one workspace, whose lock must be held. Returns whether there
/// was anything.
pub async fn forget(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    seq: i64,
    now: OffsetDateTime,
    most: i64,
) -> Result<bool> {
    let mut events = Events::default();
    let is_more = forget_tasks(conn, workspace.into(), most, &mut events).await?
        | forget_comments(conn, workspace.into(), most, &mut events).await?;
    events.store(conn, workspace, seq, now).await?;
    Ok(is_more)
}

fn note(events: &mut Events, record: RecordKey, scope: Scope) {
    events.note(record, None, Some(scope), Some(scope));
}

fn note_tasks(events: &mut Events, tasks: Vec<(i64, i64)>) -> Result<()> {
    for (id, project) in tasks {
        let record = RecordKey::Task { id: id.try_into()? };
        let id = project.try_into()?;
        note(events, record, Scope::Project { id });
    }
    Ok(())
}

async fn forget_tasks(
    conn: &mut PgConnection,
    workspace: i64,
    most: i64,
    events: &mut Events,
) -> Result<bool> {
    let old = "
        SELECT id FROM tasks WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days'
        LIMIT $2
    ";
    let query = sqlx::query_scalar::<_, i64>(old).bind(workspace).bind(most);
    let old = query.fetch_all(&mut *conn).await?;
    if old.is_empty() {
        return Ok(false);
    }
    let parts = "
        WITH alone AS (
            UPDATE tasks SET whole_id = NULL WHERE workspace_id = $1 AND whole_id = ANY($2)
            RETURNING id, project_id, deleted_at
        )
        SELECT id, project_id FROM alone WHERE deleted_at IS NULL
    ";
    let related = "
        SELECT t.id, t.project_id FROM task_relations r
            JOIN tasks t ON t.workspace_id = r.workspace_id
                AND (r.low_id = ANY($2) AND t.id = r.high_id
                    OR r.high_id = ANY($2) AND t.id = r.low_id)
        WHERE r.workspace_id = $1 AND t.deleted_at IS NULL
    ";
    for changed in [parts, related] {
        let query = sqlx::query_as::<_, (i64, i64)>(changed).bind(workspace);
        note_tasks(events, query.bind(&old).fetch_all(&mut *conn).await?)?;
    }
    let messages = "
        WITH silent AS (
            UPDATE messages SET task_id = NULL, shared_key = NULL, shared_title = NULL
            WHERE workspace_id = $1 AND task_id = ANY($2)
            RETURNING id, conversation_id, deleted_at
        )
        SELECT id, conversation_id FROM silent WHERE deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(messages).bind(workspace);
    for (id, conversation) in query.bind(&old).fetch_all(&mut *conn).await? {
        let record = RecordKey::Message { id: id.try_into()? };
        let id = conversation.try_into()?;
        note(events, record, Scope::Conversation { id });
    }
    own::forget_of_tasks(conn, workspace.try_into()?, &old, events).await?;
    let gone = approvals::Gone::Tasks(&old);
    approvals::forget_of(conn, workspace.try_into()?, gone, events).await?;
    goals::forget_of_tasks(conn, workspace.try_into()?, &old, events).await?;
    let delete = "DELETE FROM tasks WHERE workspace_id = $1 AND id = ANY($2)";
    let query = sqlx::query(delete).bind(workspace).bind(&old);
    query.execute(conn).await?;
    Ok(true)
}

async fn forget_comments(
    conn: &mut PgConnection,
    workspace: i64,
    most: i64,
    events: &mut Events,
) -> Result<bool> {
    let old = "
        SELECT id FROM comments
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    ";
    let query = sqlx::query_scalar::<_, i64>(old).bind(workspace).bind(most);
    let old = query.fetch_all(&mut *conn).await?;
    if old.is_empty() {
        return Ok(false);
    }
    let answers = "
        WITH alone AS (
            UPDATE comments SET answers_id = NULL WHERE workspace_id = $1 AND answers_id = ANY($2)
            RETURNING id, task_id, deleted_at
        )
        SELECT alone.id, t.project_id FROM alone
            JOIN tasks t ON t.workspace_id = $1 AND t.id = alone.task_id
        WHERE alone.deleted_at IS NULL AND t.deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(answers).bind(workspace);
    for (id, project) in query.bind(&old).fetch_all(&mut *conn).await? {
        let record = RecordKey::Comment { id: id.try_into()? };
        let id = project.try_into()?;
        note(events, record, Scope::Project { id });
    }
    let delete = "DELETE FROM comments WHERE workspace_id = $1 AND id = ANY($2)";
    let query = sqlx::query(delete).bind(workspace).bind(&old);
    query.execute(conn).await?;
    Ok(true)
}
