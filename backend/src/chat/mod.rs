//! Channels, who is in them, and their messages.

mod channels;
mod messages;
mod records;

use inupm_protocol::{ChatLine, ConversationId, MemberId, MessageId, ProjectId, RecordKey, Scope};
use sqlx::{FromRow, types::Json};

use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

pub use channels::{add, enter, leave_all, mark_read, remove};
pub use messages::{delete, edit, restore, send};
pub use records::{load, load_marks};

/// A conversation as the one who changes something stands to it.
#[derive(FromRow)]
struct Room {
    posting: String,
    project_id: Option<i64>,
    is_private: bool,
    is_archived: bool,
    /// Nothing if they are not in it.
    leads: Option<bool>,
}

impl Room {
    async fn find(change: &mut Change<'_>, id: ConversationId) -> Step<Self> {
        let room = "
            SELECT c.posting, c.project_id, c.is_private, c.is_archived,
                i.is_manager AS leads
            FROM conversations c LEFT JOIN conversation_members i
                ON i.workspace_id = c.workspace_id AND i.conversation_id = c.id
                    AND i.member_id = $3
            WHERE c.workspace_id = $1 AND c.id = $2
        ";
        let query = sqlx::query_as(room).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id)).bind(i64::from(change.me));
        let room = query.fetch_optional(&mut *change.conn).await?;
        room.ok_or(Stop::UNAVAILABLE)
    }

    fn is_in(&self) -> bool {
        self.leads.is_some()
    }

    fn is_manager(&self) -> bool {
        self.leads == Some(true)
    }

    fn may_write(&self) -> bool {
        self.is_in() && !self.is_archived
    }

    fn may_post(&self) -> bool {
        self.may_write() && (self.posting == "everyone" || self.is_manager())
    }

    /// Everything that someone may see because they are in here.
    fn scopes(&self, id: ConversationId) -> Result<Vec<Scope>> {
        let mut scopes = vec![Scope::Conversation { id }];
        if let Some(project) = self.project_id {
            let id = ProjectId::try_from(project)?;
            scopes.push(Scope::Project { id });
        }
        Ok(scopes)
    }
}

enum Content<'a> {
    Text(&'a str),
    Line(&'a ChatLine),
}

/// Adds a message at the end and returns its position. `None` if the ID is
/// taken.
async fn append(
    change: &mut Change<'_>,
    author: MemberId,
    conversation: ConversationId,
    id: MessageId,
    content: Content<'_>,
) -> Result<Option<i64>> {
    let (body, line) = match content {
        Content::Text(body) => (Some(body), None),
        Content::Line(line) => (None, Some(Json(line))),
    };
    let insert = "
        WITH free AS (
            SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM messages WHERE workspace_id = $1 AND id = $3)
        ), place AS (
            UPDATE conversations SET last_position = last_position + 1
            WHERE workspace_id = $1 AND id = $2 AND EXISTS (SELECT 1 FROM free)
            RETURNING last_position
        )
        INSERT INTO messages
            (workspace_id, id, conversation_id, position, author_id, sent_at, body, line)
        SELECT $1, $3, $2, last_position, $4, $5, $6, $7 FROM place
        RETURNING position
    ";
    let query = sqlx::query_scalar(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(conversation)).bind(i64::from(id));
    let query = query.bind(i64::from(author)).bind(change.now);
    let query = query.bind(body).bind(line);
    let position = query.fetch_optional(&mut *change.conn).await?;
    if position.is_some() {
        let scope = Scope::Conversation { id: conversation };
        change.created(RecordKey::Message { id }, scope);
    }
    Ok(position)
}

/// Writes down in the conversation what someone just did to it.
async fn tell(
    change: &mut Change<'_>,
    author: MemberId,
    conversation: ConversationId,
    line: &ChatLine,
) -> Result<i64> {
    loop {
        let id = change.mint.next(change.now)?.into();
        if let Some(position) =
            append(change, author, conversation, id, Content::Line(line)).await?
        {
            return Ok(position);
        }
    }
}
