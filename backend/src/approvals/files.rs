//! Files that go with a request. Section 120 of `docs/ARCHITECTURE.md`.

use std::collections::HashMap;

use inupm_protocol::{ApprovalId, File, FileId};
use sqlx::{FromRow, PgConnection};

use crate::{
    Result,
    files::FileRow,
    tasks::are_new_files,
    workspaces::{Change, Step, Stop},
};

/// Ties files to a request that was just written. They must be a list that makes
/// sense, and new ones of whoever asks.
pub async fn attach(change: &mut Change<'_>, approval: ApprovalId, files: &[FileId]) -> Step {
    if files.is_empty() {
        return Ok(());
    }
    let ids: Vec<_> = files.iter().copied().map(i64::from).collect();
    if !are_new_files(change, &ids).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let insert = "
        INSERT INTO approval_files (workspace_id, approval_id, file_id, place)
        SELECT $1, $2, id, nth - 1 FROM unnest($3::bigint[]) WITH ORDINALITY AS it (id, nth)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(approval)).bind(ids);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

#[derive(FromRow)]
struct Row {
    approval_id: i64,
    #[sqlx(flatten)]
    file: FileRow,
}

/// The files of each of these requests, in their order.
pub async fn of_approvals(
    conn: &mut PgConnection,
    workspace: i64,
    approvals: &[i64],
) -> Result<HashMap<i64, Vec<File>>> {
    let query = "
        SELECT h.approval_id, f.id, f.name, f.size, f.width, f.height
        FROM approval_files h JOIN files f ON f.workspace_id = h.workspace_id AND f.id = h.file_id
        WHERE h.workspace_id = $1 AND h.approval_id = ANY($2)
        ORDER BY h.approval_id, h.place
    ";
    let query = sqlx::query_as::<_, Row>(query).bind(workspace);
    let mut files = HashMap::<_, Vec<File>>::new();
    for row in query.bind(approvals).fetch_all(conn).await? {
        let of = files.entry(row.approval_id).or_default();
        of.push(row.file.try_into()?);
    }
    Ok(files)
}
