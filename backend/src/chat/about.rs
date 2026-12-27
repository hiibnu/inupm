//! What is said about tasks, in the conversations that a reader sees.

use inupm_protocol::{ConversationId, MessageId, TaskId, WorkspaceId, limits};
use sqlx::PgConnection;

use crate::Result;

/// The latest living messages about a task in these conversations, or those
/// right before one of them, and for the first page how many there are.
pub async fn about(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    task: TaskId,
    conversations: &[i64],
    before: Option<MessageId>,
) -> Result<(Vec<MessageId>, Option<u32>)> {
    let page = "
        SELECT id FROM messages
        WHERE workspace_id = $1 AND task_id = $2 AND deleted_at IS NULL
            AND conversation_id = ANY($3)
            AND ($4::bigint IS NULL OR (sent_at, id) < (
                SELECT sent_at, id FROM messages
                WHERE workspace_id = $1 AND id = $4 AND conversation_id = ANY($3)
            ))
        ORDER BY sent_at DESC, id DESC LIMIT $5
    ";
    let query = sqlx::query_scalar::<_, i64>(page).bind(i64::from(workspace));
    let query = query.bind(i64::from(task)).bind(conversations);
    let query = query.bind(before.map(i64::from));
    let query = query.bind(i64::try_from(limits::TALK_PAGE)?);
    let ids = query.fetch_all(&mut *conn).await?.into_iter();
    let ids = ids.map(|it| Ok(it.try_into()?)).collect::<Result<_>>()?;
    if before.is_some() {
        return Ok((ids, None));
    }
    let count = "
        SELECT count(*) FROM (
            SELECT 1 FROM messages
            WHERE workspace_id = $1 AND task_id = $2 AND deleted_at IS NULL
                AND conversation_id = ANY($3)
            LIMIT $4
        ) AS found
    ";
    let query = sqlx::query_scalar::<_, i64>(count).bind(i64::from(workspace));
    let query = query.bind(i64::from(task)).bind(conversations);
    let query = query.bind(i64::from(limits::COUNTED));
    Ok((ids, Some(query.fetch_one(conn).await?.try_into()?)))
}

/// The living tasks in these projects that living messages of a conversation
/// are about.
pub async fn tasks_in(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    conversation: ConversationId,
    projects: &[i64],
) -> Result<Vec<TaskId>> {
    let tasks = "
        SELECT DISTINCT t.id FROM messages m
            JOIN tasks t ON t.workspace_id = m.workspace_id AND t.id = m.task_id
        WHERE m.workspace_id = $1 AND m.conversation_id = $2 AND m.deleted_at IS NULL
            AND t.deleted_at IS NULL AND t.project_id = ANY($3)
        ORDER BY t.id DESC LIMIT $4
    ";
    let query = sqlx::query_scalar::<_, i64>(tasks).bind(i64::from(workspace));
    let query = query.bind(i64::from(conversation)).bind(projects);
    let query = query.bind(i64::try_from(limits::TASKS_IN)?);
    let tasks = query.fetch_all(conn).await?.into_iter();
    tasks.map(|it| Ok(it.try_into()?)).collect()
}
