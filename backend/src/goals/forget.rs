//! A task that a goal counts can go for good. Then its number goes out of the
//! goal, and everyone who sees goals hears so. Goals and check-ins themselves go
//! in `cleaning.rs`, because nobody hears of that.

use inupm_protocol::{RecordKey, Scope, WorkspaceId};
use sqlx::PgConnection;

use crate::{Result, sync::Events};

/// Must come before they are deleted.
pub async fn forget_of_tasks(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    tasks: &[i64],
    events: &mut Events,
) -> Result<()> {
    let forget = "
        WITH less AS (
            DELETE FROM goal_tasks WHERE workspace_id = $1 AND task_id = ANY($2)
            RETURNING goal_id
        )
        SELECT id FROM goals
        WHERE workspace_id = $1 AND id IN (SELECT goal_id FROM less) AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(forget).bind(i64::from(workspace));
    for id in query.bind(tasks).fetch_all(conn).await? {
        let record = RecordKey::Goal { id: id.try_into()? };
        events.note(record, None, Some(Scope::Goals), Some(Scope::Goals));
    }
    Ok(())
}
