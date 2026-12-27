//! Removes for good what was deleted long ago. Mostly without an event: nobody
//! can restore it by then, and nothing shows a deleted emoji that a copy still
//! has. Only of tasks and comments something still stands in other records.

use inupm_protocol::WorkspaceId;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::{Result, tasks, workspaces::lock};

/// Messages in one step, so that nobody waits long for the lock.
const STEP: i64 = 500;

/// Replies, and messages that nobody replied to.
const DELETE: &str = "
    DELETE FROM messages m WHERE m.workspace_id = $1 AND m.id IN (
        SELECT d.id FROM messages d
        WHERE d.workspace_id = $1 AND d.deleted_at < now() - interval '30 days'
            AND NOT EXISTS (
                SELECT 1 FROM messages r WHERE r.workspace_id = $1 AND r.thread_id = d.id
            )
        LIMIT $2
    )
";
/// What is left has replies, so only its place stays.
const EMPTY: &str = "
    WITH emptied AS (
        UPDATE messages SET emptied_at = now(), body = '', file_names = '',
            quote_author_id = NULL, quote_sent_at = NULL, quote_body = NULL,
            source_conversation_id = NULL, source_message_id = NULL, source_thread_id = NULL,
            task_id = NULL, shares_task = false, shared_key = NULL, shared_title = NULL
        WHERE workspace_id = $1 AND id IN (
            SELECT id FROM messages
            WHERE workspace_id = $1 AND emptied_at IS NULL
                AND deleted_at < now() - interval '30 days'
            LIMIT $2
        )
        RETURNING id
    ), files AS (
        DELETE FROM message_files WHERE workspace_id = $1 AND message_id IN (SELECT id FROM emptied)
    ), reactions AS (
        DELETE FROM reactions WHERE workspace_id = $1 AND message_id IN (SELECT id FROM emptied)
    ), pins AS (
        DELETE FROM pins WHERE workspace_id = $1 AND message_id IN (SELECT id FROM emptied)
    ), saved AS (
        DELETE FROM saved_messages
        WHERE workspace_id = $1 AND message_id IN (SELECT id FROM emptied)
    )
    SELECT id FROM emptied
";
/// Emoji that no reaction shows. Their pictures go with the files.
const EMOJI: &str = "
    DELETE FROM emoji e WHERE e.workspace_id = $1 AND e.id IN (
        SELECT d.id FROM emoji d
        WHERE d.workspace_id = $1 AND d.deleted_at < now() - interval '30 days'
            AND NOT EXISTS (
                SELECT 1 FROM reactions r WHERE r.workspace_id = $1 AND r.custom_id = d.id
            )
            AND NOT EXISTS (
                SELECT 1 FROM comment_reactions r
                WHERE r.workspace_id = $1 AND r.custom_id = d.id
            )
        LIMIT $2
    )
";

const STEPS: &str = "
    DELETE FROM task_steps WHERE workspace_id = $1 AND id IN (
        SELECT id FROM task_steps
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
/// With their options and values.
const FIELDS: &str = "
    DELETE FROM fields WHERE workspace_id = $1 AND id IN (
        SELECT id FROM fields
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
const TEMPLATES: &str = "
    DELETE FROM templates WHERE workspace_id = $1 AND id IN (
        SELECT id FROM templates
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";

/// `tell` hears of each workspace where something happened that people have to
/// hear of.
pub async fn clean(pool: &PgPool, tell: impl Fn(WorkspaceId)) -> Result<()> {
    let old = "
        SELECT workspace_id FROM messages WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM emoji WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM tasks WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM task_steps WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM comments WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM fields WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM templates WHERE deleted_at < now() - interval '30 days'
    ";
    let workspaces: Vec<i64> = sqlx::query_scalar(old).fetch_all(pool).await?;
    for workspace in workspaces {
        // One that is busy for too long is no reason to leave all the others.
        if let Err(error) = clean_one(pool, workspace).await {
            tracing::error!(workspace, %error, "what was deleted stays for now");
        }
        tell(workspace.try_into()?);
    }
    Ok(())
}

async fn clean_one(pool: &PgPool, workspace: i64) -> Result<()> {
    // Once a reply is gone, the message above it may be the next one.
    while step(pool, workspace, DELETE).await? {}
    while step(pool, workspace, EMPTY).await? {}
    while forget_tasks(pool, workspace.try_into()?).await? {}
    for statement in [STEPS, FIELDS, TEMPLATES, EMOJI] {
        while step(pool, workspace, statement).await? {}
    }
    Ok(())
}

async fn forget_tasks(pool: &PgPool, workspace: WorkspaceId) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let Some(seq) = lock(&mut tx, workspace).await? else {
        return Ok(false);
    };
    let now = OffsetDateTime::now_utc();
    let is_more = tasks::forget(&mut tx, workspace, seq, now, STEP).await?;
    tx.commit().await?;
    Ok(is_more)
}

/// Returns whether there was anything.
async fn step(pool: &PgPool, workspace: i64, statement: &'static str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    // The same lock as for a batch, so that nobody restores or answers something
    // meanwhile.
    lock(&mut tx, workspace.try_into()?).await?;
    let query = sqlx::query(statement).bind(workspace).bind(STEP);
    let count = query.execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    Ok(count > 0)
}
