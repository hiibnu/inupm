//! Messages that a conversation or one person keeps at hand.

use inupm_protocol::{MemberId, MessageId, Pin, RecordKey, Saved, Scope, WorkspaceId, limits};
use sqlx::PgConnection;
use time::OffsetDateTime;

use super::{Head, Room};
use crate::{
    Result,
    workspaces::{Change, Step, Stop, timestamp},
};

pub async fn pin(change: &mut Change<'_>, id: MessageId) -> Step {
    let head = Head::find_open(change, id).await?;
    let known = "SELECT 1 FROM pins WHERE workspace_id = $1 AND message_id = $2";
    let query = sqlx::query(known).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id));
    if query.fetch_optional(&mut *change.conn).await?.is_some() {
        return Ok(());
    }
    if living_pins(change, head.conversation_id).await? >= limits::PINS {
        return Err(Stop::FULL);
    }
    let insert = "
        INSERT INTO pins (workspace_id, message_id, conversation_id, pinned_by, at)
        VALUES ($1, $2, $3, $4, $5)
    ";
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(head.conversation_id);
    let query = query.bind(i64::from(change.me)).bind(change.now);
    query.execute(&mut *change.conn).await?;
    change.created(RecordKey::Pin { message: id }, head.scope()?);
    Ok(())
}

/// Those of deleted messages are out of sight, so they do not count.
async fn living_pins(change: &mut Change<'_>, conversation: i64) -> Result<usize> {
    let count = "
        SELECT count(*) FROM pins p JOIN messages m
            ON m.workspace_id = p.workspace_id AND m.id = p.message_id
        WHERE p.workspace_id = $1 AND p.conversation_id = $2 AND m.deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(count).bind(i64::from(change.workspace));
    let count = query
        .bind(conversation)
        .fetch_one(&mut *change.conn)
        .await?;
    Ok(usize::try_from(count)?)
}

pub async fn unpin(change: &mut Change<'_>, id: MessageId) -> Step {
    let head = Head::find(change, id).await?;
    if !Room::find(change, head.conversation()?).await?.may_write() {
        return Err(Stop::UNAVAILABLE);
    }
    let delete = "DELETE FROM pins WHERE workspace_id = $1 AND message_id = $2";
    let query = sqlx::query(delete).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id));
    if query.execute(&mut *change.conn).await?.rows_affected() > 0 {
        change.removed(RecordKey::Pin { message: id }, head.scope()?);
    }
    Ok(())
}

pub async fn save(change: &mut Change<'_>, id: MessageId) -> Step {
    let head = Head::find(change, id).await?;
    let scope = head.scope()?;
    if !head.is_there() || !change.sees(scope).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let known = "
        SELECT 1 FROM saved_messages
        WHERE workspace_id = $1 AND member_id = $2 AND message_id = $3
    ";
    let query = sqlx::query(known).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(change.me)).bind(i64::from(id));
    if query.fetch_optional(&mut *change.conn).await?.is_some() {
        return Ok(());
    }
    // All of them, also those out of sight, because they may come back.
    let count = "SELECT count(*) FROM saved_messages WHERE workspace_id = $1 AND member_id = $2";
    let query = sqlx::query_scalar::<_, i64>(count).bind(i64::from(change.workspace));
    let count = query.bind(i64::from(change.me));
    if usize::try_from(count.fetch_one(&mut *change.conn).await?)? >= limits::SAVED {
        return Err(Stop::FULL);
    }
    let insert = "
        INSERT INTO saved_messages (workspace_id, member_id, message_id, conversation_id, at)
        VALUES ($1, $2, $3, $4, $5)
    ";
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(change.me)).bind(i64::from(id));
    let query = query.bind(head.conversation_id).bind(change.now);
    query.execute(&mut *change.conn).await?;
    let record = RecordKey::Saved { message: id };
    change.personal(record, change.me, head.conversation()?, [false, true]);
    Ok(())
}

/// Says nothing about a message that they did not save.
pub async fn unsave(change: &mut Change<'_>, id: MessageId) -> Step {
    let delete = "
        DELETE FROM saved_messages
        WHERE workspace_id = $1 AND member_id = $2 AND message_id = $3
        RETURNING conversation_id
    ";
    let query = sqlx::query_scalar::<_, i64>(delete).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(change.me)).bind(i64::from(id));
    if let Some(conversation) = query.fetch_optional(&mut *change.conn).await? {
        let record = RecordKey::Saved { message: id };
        change.personal(record, change.me, conversation.try_into()?, [true, false]);
    }
    Ok(())
}

/// Pins and saved messages stay while their message is deleted, but nobody
/// sees them.
pub(super) async fn note_life(
    change: &mut Change<'_>,
    id: MessageId,
    scope: Scope,
    is_there: bool,
) -> Step {
    let was_and_is = [!is_there, is_there];
    let known = "SELECT conversation_id FROM pins WHERE workspace_id = $1 AND message_id = $2";
    let query = sqlx::query_scalar(known).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id));
    if let Some(conversation) = query.fetch_optional(&mut *change.conn).await? {
        let record = RecordKey::Pin { message: id };
        if !is_there {
            change.removed(record, scope);
        } else if living_pins(change, conversation).await? <= limits::PINS {
            change.created(record, scope);
        } else {
            // Others took its place meanwhile. Nobody saw it since, so nobody
            // has to hear of it.
            let delete = "DELETE FROM pins WHERE workspace_id = $1 AND message_id = $2";
            let query = sqlx::query(delete).bind(i64::from(change.workspace));
            query.bind(i64::from(id)).execute(&mut *change.conn).await?;
        }
    }
    let savers = "
        SELECT member_id, conversation_id FROM saved_messages
        WHERE workspace_id = $1 AND message_id = $2
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(savers).bind(i64::from(change.workspace));
    let savers = query.bind(i64::from(id));
    for (member, conversation) in savers.fetch_all(&mut *change.conn).await? {
        let record = RecordKey::Saved { message: id };
        let owner = member.try_into()?;
        change.personal(record, owner, conversation.try_into()?, was_and_is);
    }
    Ok(())
}

/// Marks of single messages, or all of some conversations.
#[derive(Clone, Copy)]
pub enum Of<'a> {
    Messages(&'a [i64]),
    Conversations(&'a [i64]),
}

impl<'a> Of<'a> {
    fn columns(self) -> [&'a [i64]; 2] {
        match self {
            Self::Messages(ids) => [ids, &[]],
            Self::Conversations(ids) => [&[], ids],
        }
    }
}

pub async fn load_pins(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    of: Of<'_>,
) -> Result<Vec<Pin>> {
    let [messages, conversations] = of.columns();
    if messages.is_empty() && conversations.is_empty() {
        return Ok(Vec::new());
    }
    let pins = "
        SELECT p.conversation_id, p.message_id, p.pinned_by, p.at
        FROM pins p JOIN messages m ON m.workspace_id = p.workspace_id AND m.id = p.message_id
        WHERE p.workspace_id = $1 AND (p.message_id = ANY($2) OR p.conversation_id = ANY($3))
            AND m.deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64, OffsetDateTime)>(pins);
    let query = query.bind(i64::from(workspace)).bind(messages);
    let rows = query.bind(conversations).fetch_all(conn).await?;
    rows.into_iter()
        .map(|(conversation, message, by, at)| {
            Ok(Pin {
                conversation: conversation.try_into()?,
                message: message.try_into()?,
                by: by.try_into()?,
                at: timestamp(at),
            })
        })
        .collect()
}

/// What these people saved, each with whose it is.
pub async fn load_saved(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    members: &[MemberId],
    of: Of<'_>,
) -> Result<Vec<(MemberId, Saved)>> {
    let [messages, conversations] = of.columns();
    if messages.is_empty() && conversations.is_empty() {
        return Ok(Vec::new());
    }
    let members: Vec<_> = members.iter().copied().map(i64::from).collect();
    let saved = "
        SELECT s.member_id, s.conversation_id, s.message_id, s.at
        FROM saved_messages s JOIN messages m
            ON m.workspace_id = s.workspace_id AND m.id = s.message_id
        WHERE s.workspace_id = $1 AND s.member_id = ANY($2)
            AND (s.message_id = ANY($3) OR s.conversation_id = ANY($4))
            AND m.deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64, OffsetDateTime)>(saved);
    let query = query.bind(i64::from(workspace)).bind(members);
    let rows = query.bind(messages).bind(conversations).fetch_all(conn);
    rows.await?
        .into_iter()
        .map(|(member, conversation, message, at)| {
            let saved = Saved {
                conversation: conversation.try_into()?,
                message: message.try_into()?,
                at: timestamp(at),
            };
            Ok((member.try_into()?, saved))
        })
        .collect()
}
