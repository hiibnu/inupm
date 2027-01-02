//! Removes files that nothing needs, and objects that belong to no file.

use sqlx::{PgConnection, PgPool};

use super::Depot;
use crate::{Result, workspaces::lock};

/// Files in one step, so that nobody waits long for the lock.
const STEP: i64 = 500;
/// Seconds after which an object of ours must have its row, if the clocks of
/// the disk and the server differ.
const DAY: i64 = 86_400;
/// Names that are compared with the database at once.
const NAMES: usize = 1_000;

/// Whether anything holds the file `f`.
const IS_USED: &str = "(
    EXISTS (SELECT 1 FROM message_files WHERE workspace_id = $1 AND file_id = f.id)
    OR EXISTS (SELECT 1 FROM scheduled_files WHERE workspace_id = $1 AND file_id = f.id)
    OR EXISTS (SELECT 1 FROM task_files WHERE workspace_id = $1 AND file_id = f.id)
    OR EXISTS (SELECT 1 FROM approval_files WHERE workspace_id = $1 AND file_id = f.id)
    OR EXISTS (SELECT 1 FROM members WHERE workspace_id = $1 AND photo_id = f.id)
    OR EXISTS (SELECT 1 FROM emoji WHERE workspace_id = $1 AND file_id = f.id)
)";

/// Files are not removed as soon as nothing holds them, because someone may be
/// about to send them.
pub async fn clean(pool: &PgPool, depot: &Depot) -> Result<()> {
    let some = "SELECT workspace_id FROM file_storage WHERE used_bytes > 0";
    let workspaces: Vec<i64> = sqlx::query_scalar(some).fetch_all(pool).await?;
    for workspace in workspaces {
        // One that is busy for too long is no reason to leave all the others.
        if let Err(error) = clean_one(pool, workspace).await {
            tracing::error!(workspace, %error, "files without use stay for now");
        }
    }
    remove_orphans(pool, depot).await
}

async fn clean_one(pool: &PgPool, workspace: i64) -> Result<()> {
    while forget_removed(pool, workspace).await? {}
    mark(pool, workspace).await?;
    while delete_unused(pool, workspace).await? {}
    Ok(())
}

async fn locked(
    pool: &PgPool,
    workspace: i64,
) -> Result<sqlx::Transaction<'static, sqlx::Postgres>> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, workspace.try_into()?).await?;
    Ok(tx)
}

/// What someone took out of a message, a comment, or a task long ago does not
/// come back.
async fn forget_removed(pool: &PgPool, workspace: i64) -> Result<bool> {
    let mut tx = locked(pool, workspace).await?;
    let delete = "
        DELETE FROM message_files WHERE workspace_id = $1 AND (message_id, file_id) IN (
            SELECT message_id, file_id FROM message_files
            WHERE workspace_id = $1 AND removed_at < now() - interval '30 days' LIMIT $2
        )
    ";
    let done = sqlx::query(delete).bind(workspace).bind(STEP);
    let mut count = done.execute(&mut *tx).await?.rows_affected();
    let delete = "
        DELETE FROM task_files WHERE workspace_id = $1 AND (task_id, file_id) IN (
            SELECT task_id, file_id FROM task_files
            WHERE workspace_id = $1 AND removed_at < now() - interval '30 days' LIMIT $2
        )
    ";
    let done = sqlx::query(delete).bind(workspace).bind(STEP);
    count += done.execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    Ok(count > 0)
}

async fn mark(pool: &PgPool, workspace: i64) -> Result<()> {
    let mut tx = locked(pool, workspace).await?;
    let marks = [
        format!(
            "UPDATE files f SET unused_at = now()
            WHERE f.workspace_id = $1 AND f.unused_at IS NULL AND NOT {IS_USED}"
        ),
        format!(
            "UPDATE files f SET unused_at = NULL
            WHERE f.workspace_id = $1 AND f.unused_at IS NOT NULL AND {IS_USED}"
        ),
    ];
    for mark in marks {
        execute(&mut tx, mark, workspace, None).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn delete_unused(pool: &PgPool, workspace: i64) -> Result<bool> {
    let mut tx = locked(pool, workspace).await?;
    // Asked again, because someone may have sent it since the step before.
    let delete = format!(
        "DELETE FROM files WHERE workspace_id = $1 AND id IN (
            SELECT f.id FROM files f
            WHERE f.workspace_id = $1 AND f.unused_at < now() - interval '1 day'
                AND NOT {IS_USED}
            LIMIT $2
        )"
    );
    let count = execute(&mut tx, delete, workspace, Some(STEP)).await?;
    tx.commit().await?;
    Ok(count > 0)
}

/// The statement is made of nothing but constants of this file.
async fn execute(
    conn: &mut PgConnection,
    statement: String,
    workspace: i64,
    most: Option<i64>,
) -> Result<u64> {
    let mut query = sqlx::query(sqlx::AssertSqlSafe(statement)).bind(workspace);
    if let Some(most) = most {
        query = query.bind(most);
    }
    Ok(query.execute(conn).await?.rows_affected())
}

/// Objects whose part never counted, or whose file is gone. A part takes less
/// than an hour, so none of these can still be on its way.
async fn remove_orphans(pool: &PgPool, depot: &Depot) -> Result<()> {
    let old = "
        SELECT b.name FROM blobs b
        WHERE b.made_at < now() - interval '1 hour'
            AND NOT EXISTS (SELECT 1 FROM file_parts p WHERE p.blob = b.name)
    ";
    let names: Vec<String> = sqlx::query_scalar(old).fetch_all(pool).await?;
    let (mut removed, mut stubborn) = (0_u32, 0_u32);
    for name in names {
        if condemn(pool, &name).await? {
            // It stays condemned, and the next run tries again.
            if let Err(error) = depot.remove(&name).await {
                tracing::debug!(%error, "a part could not be deleted");
                stubborn += 1;
                continue;
            }
            let delete = "DELETE FROM blobs WHERE name = $1";
            sqlx::query(delete).bind(&name).execute(pool).await?;
            removed += 1;
        }
    }
    if removed > 0 {
        tracing::info!(removed, "parts without a file deleted");
    }
    if stubborn > 0 {
        tracing::error!(stubborn, "parts without a file could not be deleted");
    }
    Ok(())
}

/// Whether nothing uses the object, and nothing ever will.
async fn condemn(pool: &PgPool, name: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let lock = "SELECT 1 FROM blobs WHERE name = $1 FOR UPDATE SKIP LOCKED";
    let locked = sqlx::query(lock)
        .bind(name)
        .fetch_optional(&mut *tx)
        .await?;
    // A second statement, because the first one looks at the database as it was
    // before it had the lock.
    let used = "SELECT EXISTS (SELECT 1 FROM file_parts WHERE blob = $1)";
    let query = sqlx::query_scalar(used).bind(name);
    if locked.is_none() || query.fetch_one(&mut *tx).await? {
        return Ok(false);
    }
    let condemn = "UPDATE blobs SET condemned_at = now() WHERE name = $1";
    sqlx::query(condemn).bind(name).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
}

/// Objects that the database never knew cannot come from this server, so they
/// are counted and left alone.
pub async fn count_strangers(pool: &PgPool, depot: &Depot) -> Result<usize> {
    let yesterday = time::OffsetDateTime::now_utc().unix_timestamp() - DAY;
    let names = depot.older_than(yesterday).await?;
    let mut strangers = 0;
    for names in names.chunks(NAMES) {
        let known = "SELECT count(*) FROM blobs WHERE name = ANY($1)";
        let query = sqlx::query_scalar::<_, i64>(known).bind(names);
        let known = usize::try_from(query.fetch_one(pool).await?)?;
        strangers += names.len().saturating_sub(known);
    }
    if strangers > 0 {
        tracing::warn!(strangers, "the folder of files holds what is not ours");
    }
    Ok(strangers)
}
