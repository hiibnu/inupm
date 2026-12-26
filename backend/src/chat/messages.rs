use inupm_protocol::{ConversationId, MessageId, RecordKey, Scope, limits};
use sqlx::FromRow;
use time::{Duration, OffsetDateTime};

use super::{Content, Room, append};
use crate::workspaces::{Change, Step, Stop};

/// How long something deleted can come back.
const RESTORE_DAYS: Duration = Duration::days(30);

pub async fn send(
    change: &mut Change<'_>,
    id: MessageId,
    conversation: ConversationId,
    body: &str,
) -> Step {
    let body = readable(body)?;
    if !Room::find(change, conversation).await?.may_post() {
        return Err(Stop::UNAVAILABLE);
    }
    let position = append(change, change.me, conversation, id, Content::Text(body)).await?;
    position.map(|_| ()).ok_or(Stop::UNAVAILABLE)
}

pub async fn edit(change: &mut Change<'_>, id: MessageId, body: &str) -> Step {
    let body = readable(body)?;
    let mine = Mine::find(change, id).await?;
    if mine.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    if mine.body == body {
        return Ok(());
    }
    let update = "
        UPDATE messages SET body = $3, is_edited = true WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(body);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Message { id }, mine.scope()?);
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: MessageId) -> Step {
    let mine = Mine::find(change, id).await?;
    if mine.deleted_at.is_none() {
        set_deleted(change, id, Some(change.now)).await?;
        change.removed(RecordKey::Message { id }, mine.scope()?);
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: MessageId) -> Step {
    let mine = Mine::find(change, id).await?;
    let Some(deleted_at) = mine.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    set_deleted(change, id, None).await?;
    change.created(RecordKey::Message { id }, mine.scope()?);
    Ok(())
}

fn readable(body: &str) -> Step<&str> {
    let body = limits::clean_text(body);
    if body.is_empty() || !limits::fits(body, limits::MESSAGE) {
        return Err(Stop::INVALID);
    }
    Ok(body)
}

/// A text that whoever changes something wrote, in a place where they may still
/// write.
#[derive(FromRow)]
struct Mine {
    conversation_id: i64,
    body: String,
    deleted_at: Option<OffsetDateTime>,
}

impl Mine {
    async fn find(change: &mut Change<'_>, id: MessageId) -> Step<Self> {
        let message = "
            SELECT conversation_id, body, deleted_at FROM messages
            WHERE workspace_id = $1 AND id = $2 AND author_id = $3 AND body IS NOT NULL
        ";
        let query = sqlx::query_as::<_, Self>(message).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id)).bind(i64::from(change.me));
        let mine = query.fetch_optional(&mut *change.conn).await?;
        let mine = mine.ok_or(Stop::UNAVAILABLE)?;
        let conversation = mine.conversation_id.try_into()?;
        if !Room::find(change, conversation).await?.may_write() {
            return Err(Stop::UNAVAILABLE);
        }
        Ok(mine)
    }

    fn scope(&self) -> Step<Scope> {
        let id = self.conversation_id.try_into()?;
        Ok(Scope::Conversation { id })
    }
}

async fn set_deleted(change: &mut Change<'_>, id: MessageId, at: Option<OffsetDateTime>) -> Step {
    let update = "UPDATE messages SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(at);
    query.execute(&mut *change.conn).await?;
    Ok(())
}
