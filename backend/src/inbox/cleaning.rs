//! Items that go for good. Section 51.

use inupm_protocol::{InboxItemId, RecordKey, WorkspaceId, limits};
use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;

use super::records::Row;
use crate::{Result, sync::Events};

/// An item to remove, as it was when nobody held the lock.
#[derive(FromRow)]
pub struct Old {
    id: i64,
    shown_at: OffsetDateTime,
    later_until: Option<OffsetDateTime>,
}

/// Items that are too old and do not wait, or too many for their member. Those
/// that wait stay the longest. This reads every item of the workspace, so it
/// must not hold up anyone.
pub async fn find_old(pool: &PgPool, workspace: WorkspaceId) -> Result<Vec<Old>> {
    let old = "
        SELECT id, shown_at, later_until FROM (
            SELECT id, shown_at, later_until,
                row_number() OVER (
                    PARTITION BY member_id
                    ORDER BY later_until IS NOT NULL DESC, shown_at DESC, id DESC
                ) AS nth
            FROM inbox_items WHERE workspace_id = $1
        ) AS ranked
        WHERE nth > $3 OR later_until IS NULL AND shown_at < now() - $2 * interval '1 day'
    ";
    let query = sqlx::query_as(old).bind(i64::from(workspace));
    let query = query.bind(limits::INBOX_DAYS);
    let query = query.bind(i64::try_from(limits::INBOX_KEPT)?);
    Ok(query.fetch_all(pool).await?)
}

/// Removes those of them that nothing happened to since, and notes them for
/// whoever may still hold them.
pub async fn forget(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    old: &[Old],
    events: &mut Events,
) -> Result<()> {
    let find = "
        SELECT k.* FROM known_items k
            JOIN unnest($2::bigint[], $3::timestamptz[], $4::timestamptz[])
                AS old (id, shown_at, later_until)
            ON k.id = old.id AND k.shown_at = old.shown_at
                AND k.later_until IS NOT DISTINCT FROM old.later_until
        WHERE k.workspace_id = $1
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(workspace));
    let query = query.bind(old.iter().map(|it| it.id).collect::<Vec<_>>());
    let query = query.bind(old.iter().map(|it| it.shown_at).collect::<Vec<_>>());
    let query = query.bind(old.iter().map(|it| it.later_until).collect::<Vec<_>>());
    let rows = query.fetch_all(&mut *conn).await?;
    let ids: Vec<_> = rows.iter().map(|it| it.id).collect();
    let delete = "DELETE FROM inbox_items WHERE workspace_id = $1 AND id = ANY($2)";
    let query = sqlx::query(delete).bind(i64::from(workspace)).bind(ids);
    query.execute(conn).await?;
    for row in &rows {
        let id = InboxItemId::try_from(row.id)?;
        let record = RecordKey::InboxItem { id };
        events.note(record, Some(row.member()?), Some(row.scope()?), None);
    }
    Ok(())
}
