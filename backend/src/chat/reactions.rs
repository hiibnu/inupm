use inupm_protocol::{Drawn, Emoji, MessageId, RecordKey, is_emoji, limits};

use super::Head;
use crate::{
    inbox::{self, Felt},
    workspaces::{Change, Step, Stop},
};

pub async fn react(change: &mut Change<'_>, id: MessageId, emoji: &Emoji, is_on: bool) -> Step {
    let (emoji, custom) = stored(emoji)?;
    let head = Head::find_open(change, id).await?;
    // A deleted one can still be taken back.
    if is_on {
        check_custom(change, custom).await?;
    }
    let done = if is_on {
        let is_full = "
            SELECT count(DISTINCT emoji) >= $3 AND bool_and(emoji <> $4) FROM reactions
            WHERE workspace_id = $1 AND message_id = $2
        ";
        let query = sqlx::query_scalar::<_, Option<bool>>(is_full);
        let query = query.bind(i64::from(change.workspace)).bind(i64::from(id));
        let query = query.bind(i64::try_from(limits::REACTIONS)?).bind(&emoji);
        if query.fetch_one(&mut *change.conn).await? == Some(true) {
            return Err(Stop::FULL);
        }
        let insert = "
            INSERT INTO reactions (workspace_id, message_id, member_id, emoji, at, custom_id)
            VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING
        ";
        let query = sqlx::query(insert).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id)).bind(i64::from(change.me));
        let query = query.bind(&emoji).bind(change.now).bind(custom);
        query.execute(&mut *change.conn).await?
    } else {
        let delete = "
            DELETE FROM reactions
            WHERE workspace_id = $1 AND message_id = $2 AND member_id = $3 AND emoji = $4
        ";
        let query = sqlx::query(delete).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id)).bind(i64::from(change.me));
        query.bind(&emoji).execute(&mut *change.conn).await?
    };
    if done.rows_affected() > 0 {
        let scope = head.scope()?;
        change.changed(RecordKey::Message { id }, scope);
        // Nobody wrote what a rule said.
        if !head.is_by_rule {
            inbox::reacted(change, Felt::Message(id), head.author_id, scope, is_on).await?;
        }
    }
    Ok(())
}

/// Whether someone can react with this one of the workspace now.
pub async fn check_custom(change: &mut Change<'_>, custom: Option<i64>) -> Step {
    let Some(custom) = custom else {
        return Ok(());
    };
    let is_there = "
        SELECT EXISTS (
            SELECT 1 FROM emoji WHERE workspace_id = $1 AND id = $2 AND deleted_at IS NULL
        )
    ";
    let query = sqlx::query_scalar::<_, bool>(is_there).bind(i64::from(change.workspace));
    let is_there = query.bind(custom).fetch_one(&mut *change.conn).await?;
    is_there.then_some(()).ok_or(Stop::UNAVAILABLE)
}

/// The word of the database for it, and the ID if it is one of the workspace.
pub fn stored(emoji: &Emoji) -> Step<(String, Option<i64>)> {
    match emoji {
        Emoji::Drawn { name } => {
            let name = match name {
                Drawn::Agree => "agree",
                Drawn::Love => "love",
                Drawn::Done => "done",
                Drawn::Seen => "seen",
                Drawn::Celebrate => "celebrate",
                Drawn::Funny => "funny",
                Drawn::Unknown => return Err(Stop::UNSUPPORTED),
            };
            Ok((format!("drawn:{name}"), None))
        }
        Emoji::Plain { text } if is_emoji(text) => Ok((format!("plain:{text}"), None)),
        Emoji::Plain { .. } => Err(Stop::INVALID),
        Emoji::Custom { id } => Ok((format!("custom:{id}"), Some((*id).into()))),
        Emoji::Unknown => Err(Stop::UNSUPPORTED),
    }
}
