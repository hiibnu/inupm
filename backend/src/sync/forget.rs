//! Old events. A reader who was away for longer loads a snapshot.

use std::{sync::Arc, time::Duration};

use sqlx::PgPool;
use tokio::time::interval;

use crate::{Result, api::App};

const EVERY: Duration = Duration::from_hours(1);

pub fn start(app: &Arc<App>) {
    let pool = app.pool.clone();
    let mut is_stopping = app.is_stopping.clone();
    app.running.spawn(async move {
        let mut hour = interval(EVERY);
        loop {
            tokio::select! {
                _ = is_stopping.wait_for(|it| *it) => return,
                _ = hour.tick() => {}
            }
            if let Err(error) = forget(&pool).await {
                tracing::error!(%error, "old events could not be deleted");
            }
        }
    });
}

/// One workspace after the other, each under its lock.
async fn forget(pool: &PgPool) -> Result<()> {
    let old = "
        SELECT DISTINCT workspace_id FROM events WHERE happened_at < now() - interval '30 days'
    ";
    let workspaces: Vec<i64> = sqlx::query_scalar(old).fetch_all(pool).await?;
    for workspace in workspaces {
        let mut tx = pool.begin().await?;
        let forgotten = "
            WITH old AS (
                SELECT max(seq) AS seq FROM events
                WHERE workspace_id = $1 AND happened_at < now() - interval '30 days'
            )
            UPDATE workspace_counters SET forgotten_seq = old.seq FROM old
            WHERE workspace_id = $1 AND old.seq > forgotten_seq
            RETURNING forgotten_seq
        ";
        let query = sqlx::query_scalar::<_, i64>(forgotten).bind(workspace);
        let Some(seq) = query.fetch_optional(&mut *tx).await? else {
            continue;
        };
        let delete = "DELETE FROM events WHERE workspace_id = $1 AND seq <= $2";
        let query = sqlx::query(delete).bind(workspace).bind(seq);
        let deleted = query.execute(&mut *tx).await?.rows_affected();
        tx.commit().await?;
        tracing::info!(workspace, deleted, "old events deleted");
    }
    Ok(())
}
