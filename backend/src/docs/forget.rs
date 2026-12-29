//! Removes documents and comments for good. A message can still show such a
//! document, so whoever holds that one hears of it.

use inupm_protocol::{RecordKey, Scope, WorkspaceId};
use sqlx::PgConnection;
use time::OffsetDateTime;

use crate::{Result, sync::Events};

/// With the answers. Nobody hears of it: it was gone for everyone already.
const COMMENTS: &str = "
    DELETE FROM doc_comments WHERE workspace_id = $1 AND id IN (
        SELECT id FROM doc_comments
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";

/// One step for one workspace, whose lock must be held. Returns whether there
/// was anything.
pub async fn forget(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    seq: i64,
    now: OffsetDateTime,
    most: i64,
) -> Result<bool> {
    let query = sqlx::query(COMMENTS).bind(i64::from(workspace)).bind(most);
    let comments = query.execute(&mut *conn).await?.rows_affected();
    let old = "
        SELECT id FROM docs WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days'
        LIMIT $2
    ";
    let query = sqlx::query_scalar::<_, i64>(old).bind(i64::from(workspace));
    let old = query.bind(most).fetch_all(&mut *conn).await?;
    if old.is_empty() {
        return Ok(comments > 0);
    }
    let messages = "
        WITH silent AS (
            UPDATE messages SET doc_id = NULL, shared_doc_title = NULL
            WHERE workspace_id = $1 AND doc_id = ANY($2)
            RETURNING id, conversation_id, deleted_at
        )
        SELECT id, conversation_id FROM silent WHERE deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(messages).bind(i64::from(workspace));
    let mut events = Events::default();
    for (id, conversation) in query.bind(&old).fetch_all(&mut *conn).await? {
        let record = RecordKey::Message { id: id.try_into()? };
        let id = conversation.try_into()?;
        let scope = Some(Scope::Conversation { id });
        events.note(record, None, scope, scope);
    }
    let delete = "DELETE FROM docs WHERE workspace_id = $1 AND id = ANY($2)";
    let query = sqlx::query(delete).bind(i64::from(workspace)).bind(old);
    query.execute(&mut *conn).await?;
    events.store(conn, workspace, seq, now).await?;
    Ok(true)
}
