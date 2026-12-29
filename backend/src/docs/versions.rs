use inupm_protocol::{DocId, DocVersion, Scope, WorkspaceId, limits};
use sqlx::{FromRow, PgConnection};

use super::records::{VersionRow, home};
use crate::Result;

#[derive(FromRow)]
struct Row {
    /// How many the page could have without its ends.
    total: i64,
    #[sqlx(flatten)]
    version: VersionRow,
}

/// Where a document is, if it is there.
pub async fn scope_of(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    doc: DocId,
) -> Result<Option<Scope>> {
    let find = "
        SELECT conversation_id, project_id FROM docs
        WHERE workspace_id = $1 AND id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (Option<i64>, Option<i64>)>(find).bind(i64::from(workspace));
    let found = query.bind(i64::from(doc)).fetch_optional(conn).await?;
    let scope = found.map(|(conversation, project)| Ok(home(conversation, project)?.scope()));
    scope.transpose()
}

/// The last versions of a document, or those right before a number, the newest
/// first, and whether there are older ones.
pub async fn page(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    doc: DocId,
    before: Option<u32>,
) -> Result<(Vec<DocVersion>, bool)> {
    // The last one of a page may go above its bytes.
    let page = "
        SELECT total, number, title, body, written_by, from_at, written_at, restored_at FROM (
            SELECT *, count(*) OVER () AS total, row_number() OVER newer AS nth,
                sum(octet_length(title) + octet_length(body)) OVER newer
                    - octet_length(title) - octet_length(body) AS bytes_before
            FROM (
                SELECT number, title, body, written_by, from_at, written_at, restored_at
                FROM docs WHERE workspace_id = $1 AND id = $2
                UNION ALL
                SELECT number, title, body, written_by, from_at, written_at, restored_at
                FROM doc_versions WHERE workspace_id = $1 AND doc_id = $2
            ) AS version
            WHERE $3::bigint IS NULL OR number < $3
            WINDOW newer AS (ORDER BY number DESC)
        ) AS ranked
        WHERE nth <= $4 AND bytes_before <= $5
        ORDER BY number DESC
    ";
    let query = sqlx::query_as::<_, Row>(page).bind(i64::from(workspace));
    let query = query.bind(i64::from(doc)).bind(before.map(i64::from));
    let query = query.bind(i64::try_from(limits::DOC_VERSIONS_PAGE)?);
    let query = query.bind(i64::try_from(limits::PAGE_BYTES)?);
    let rows = query.fetch_all(conn).await?;
    let total = rows.first().map_or(0, |it| it.total);
    let has_older = total > i64::try_from(rows.len())?;
    let versions = rows.into_iter().map(|it| it.version.version());
    Ok((versions.collect::<Result<_>>()?, has_older))
}
