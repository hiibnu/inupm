//! What a request names can go for good. Then the number goes out of it, and
//! those who have it hear so.

use inupm_protocol::{RecordKey, Scope, WorkspaceId};
use sqlx::PgConnection;

use crate::{Result, sync::Events};

/// What is about to go.
#[derive(Clone, Copy)]
pub enum Gone<'a> {
    Tasks(&'a [i64]),
    Cards(&'a [i64]),
}

/// Must come before they are deleted.
pub async fn forget_of(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    gone: Gone<'_>,
    events: &mut Events,
) -> Result<()> {
    let (forget, ids) = match gone {
        Gone::Tasks(ids) => (
            "
                WITH less AS (
                    UPDATE approvals SET task_id = NULL
                    WHERE workspace_id = $1 AND task_id = ANY($2) RETURNING id, asked_by
                )
                SELECT id, asked_by FROM less
                UNION ALL SELECT p.approval_id, p.member_id FROM less JOIN approval_people p
                    ON p.workspace_id = $1 AND p.approval_id = less.id
            ",
            ids,
        ),
        Gone::Cards(ids) => (
            "
                WITH less AS (
                    UPDATE approvals SET card_id = NULL
                    WHERE workspace_id = $1 AND card_id = ANY($2) RETURNING id, asked_by
                )
                SELECT id, asked_by FROM less
                UNION ALL SELECT p.approval_id, p.member_id FROM less JOIN approval_people p
                    ON p.workspace_id = $1 AND p.approval_id = less.id
            ",
            ids,
        ),
    };
    let query = sqlx::query_as::<_, (i64, i64)>(forget).bind(i64::from(workspace));
    for (id, member) in query.bind(ids).fetch_all(conn).await? {
        let record = RecordKey::Approval { id: id.try_into()? };
        let own = Some(Scope::Own);
        events.note(record, Some(member.try_into()?), own, own);
    }
    Ok(())
}
