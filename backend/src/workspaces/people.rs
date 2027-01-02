use inupm_protocol::{
    Contact, Look, Member, MemberId, Profile, Record, Status, Workspace, WorkspaceId,
};
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use super::{timestamp, word};
use crate::{Result, approvals};

#[derive(FromRow)]
struct MemberRow {
    id: i64,
    name: String,
    job: String,
    access: String,
    is_active: bool,
    look: Option<Json<Look>>,
    photo_id: Option<i64>,
    contact: Option<Json<Contact>>,
    availability: String,
    status: Option<String>,
    status_until: Option<OffsetDateTime>,
    is_quiet: bool,
    sees_sales: bool,
    leave_quota: Option<i32>,
}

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
            holidays: approvals::holidays(conn, workspace).await?,
        }));
    }
    if members.is_some_and(<[_]>::is_empty) {
        return Ok(records);
    }
    let query = "
        SELECT id, name, job, access, is_active, look, photo_id, contact, availability, status,
            status_until, EXISTS (
                SELECT 1 FROM member_settings s
                WHERE s.workspace_id = members.workspace_id AND s.member_id = members.id
                    AND s.quiet_until IS NOT NULL
            ) AS is_quiet, sees_sales, leave_quota
        FROM members
        WHERE workspace_id = $1 AND ($2::bigint[] IS NULL OR id = ANY($2))
    ";
    let query = sqlx::query_as::<_, MemberRow>(query);
    let query = query.bind(i64::from(workspace)).bind(members);
    let rows = query.fetch_all(&mut *conn).await?;
    let mut away = approvals::away(conn, workspace, members).await?;
    for row in rows {
        let until = row.status_until.map(timestamp);
        records.push(Record::Member(Member {
            id: MemberId::try_from(row.id)?,
            name: row.name,
            job: row.job,
            access: word(&row.access)?,
            is_active: row.is_active,
            profile: Profile {
                contact: row.contact.map(|Json(it)| it),
                availability: word(&row.availability)?,
                status: row.status.map(|text| Status { text, until }),
                look: row.look.map(|Json(it)| it),
                photo: row.photo_id.map(TryInto::try_into).transpose()?,
                is_quiet: row.is_quiet,
                away: away.remove(&row.id).unwrap_or_default(),
                sees_sales: row.sees_sales,
                leave_quota: row.leave_quota.map(u32::try_from).transpose()?,
            },
        }));
    }
    Ok(records)
}
