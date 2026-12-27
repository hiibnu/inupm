//! Old events, and what is left of attempts, sessions, and invitations. A reader
//! who was away for longer than events are kept loads a snapshot.

use std::{sync::Arc, time::Duration};

use sqlx::PgPool;
use tokio::time::interval;

use crate::{Result, api::App, cleaning, files};

const EVERY: Duration = Duration::from_hours(1);

pub fn start(app: &Arc<App>) {
    let keeper = Arc::clone(app);
    let mut is_stopping = app.is_stopping.clone();
    app.running.spawn(async move {
        let App {
            pool, depot, hub, ..
        } = &*keeper;
        if let Err(error) = files::count_strangers(pool, depot).await {
            tracing::error!(%error, "the folder of files could not be read");
        }
        let mut hour = interval(EVERY);
        loop {
            tokio::select! {
                _ = is_stopping.wait_for(|it| *it) => return,
                _ = hour.tick() => {}
            }
            if let Err(error) = forget(pool).await {
                tracing::error!(%error, "old events could not be deleted");
            }
            if let Err(error) = clean_up(pool).await {
                tracing::error!(%error, "what is over could not be deleted");
            }
            if let Err(error) = cleaning::clean(pool, |it| hub.wake(it)).await {
                tracing::error!(%error, "what was deleted could not be removed");
            }
            // After the messages, which let go of their files.
            if let Err(error) = files::clean(pool, depot).await {
                tracing::error!(%error, "files without use could not be removed");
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

/// Each statement looks again at a row that someone changes at the same time,
/// so none of them needs a lock.
async fn clean_up(pool: &PgPool) -> Result<()> {
    let over = [
        "DELETE FROM sign_in_attempts WHERE expires_at < now() - interval '1 day'",
        "DELETE FROM google_attempts WHERE expires_at < now() - interval '1 day'",
        "DELETE FROM daily_counts WHERE day < (now() AT TIME ZONE 'UTC')::date - 1",
        "DELETE FROM sessions
            WHERE least(revoked_at, expires_at) < now() - interval '30 days'",
        "DELETE FROM invitations
            WHERE coalesce(ended_at, expires_at) < now() - interval '90 days'",
    ];
    for delete in over {
        sqlx::query(delete).execute(pool).await?;
    }
    Ok(())
}
