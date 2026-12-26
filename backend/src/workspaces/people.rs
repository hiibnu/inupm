use inupm_protocol::{Member, MemberId, Record, Workspace, WorkspaceId};
use sqlx::PgConnection;

use super::word;
use crate::Result;

/// The workspace and its members: all of them, or only some.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    with_workspace: bool,
    members: Option<&[i64]>,
) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    if with_workspace {
        let query = "SELECT name, utc_offset_minutes FROM workspaces WHERE id = $1";
        let query = sqlx::query_as(query).bind(i64::from(workspace));
        let (name, utc_offset_minutes) = query.fetch_one(&mut *conn).await?;
        records.push(Record::Workspace(Workspace {
            id: workspace,
            name,
            utc_offset_minutes,
        }));
    }
    if members.is_some_and(<[_]>::is_empty) {
        return Ok(records);
    }
    let query = "
        SELECT id, name, job, access, is_active FROM members
        WHERE workspace_id = $1 AND ($2::bigint[] IS NULL OR id = ANY($2))
    ";
    let query = sqlx::query_as::<_, (i64, String, String, String, bool)>(query);
    let query = query.bind(i64::from(workspace)).bind(members);
    for (id, name, job, access, is_active) in query.fetch_all(conn).await? {
        records.push(Record::Member(Member {
            id: MemberId::try_from(id)?,
            name,
            job,
            access: word(&access)?,
            is_active,
        }));
    }
    Ok(records)
}
