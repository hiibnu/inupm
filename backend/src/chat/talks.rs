use std::collections::HashSet;

use inupm_protocol::{Lane, MemberId, WorkspaceId};
use sqlx::PgConnection;

use super::find_lane;
use crate::Result;

/// Who is in the place of a lane, for telling them who writes there.
#[derive(Default)]
pub struct Talk {
    pub people: HashSet<MemberId>,
    /// Those who may write in the lane.
    pub writers: HashSet<MemberId>,
}

/// Nobody, if there is no such lane or nobody can write there any more.
pub async fn load_talk(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    lane: Lane,
) -> Result<Talk> {
    let mut talk = Talk::default();
    if find_lane(conn, workspace, lane).await?.is_none() {
        return Ok(talk);
    }
    let people = "
        SELECT i.member_id, m.is_active, NOT c.is_archived
            AND ($3 OR c.posting = 'everyone' OR i.is_manager)
            AND (c.kind <> 'direct' OR bool_and(m.is_active) OVER ())
        FROM conversations c
        JOIN conversation_members i ON i.workspace_id = c.workspace_id AND i.conversation_id = c.id
        JOIN members m ON m.workspace_id = i.workspace_id AND m.id = i.member_id
        WHERE c.workspace_id = $1 AND c.id = $2
    ";
    let query = sqlx::query_as::<_, (i64, bool, bool)>(people).bind(i64::from(workspace));
    let query = query.bind(i64::from(lane.conversation));
    let query = query.bind(lane.thread.is_some());
    for (member, is_active, may_write) in query.fetch_all(conn).await? {
        if is_active {
            let member = member.try_into()?;
            talk.people.insert(member);
            if may_write {
                talk.writers.insert(member);
            }
        }
    }
    Ok(talk)
}
