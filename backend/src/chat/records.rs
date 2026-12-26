use std::collections::HashMap;

use inupm_protocol::{
    ChatLine, Conversation, ConversationId, MemberId, Message, MessageContent, Position, ProjectId,
    ReadMark, Record, WorkspaceId,
};
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use crate::{
    Error, Result,
    workspaces::{timestamp, word},
};

#[derive(FromRow)]
struct ConversationRow {
    id: i64,
    kind: String,
    name: String,
    description: String,
    posting: String,
    project_id: Option<i64>,
    is_private: bool,
    is_archived: bool,
    members: Vec<i64>,
    managers: Vec<i64>,
}

#[derive(FromRow)]
struct MessageRow {
    id: i64,
    conversation_id: i64,
    position: i64,
    author_id: i64,
    sent_at: OffsetDateTime,
    body: Option<String>,
    line: Option<Json<ChatLine>>,
    is_edited: bool,
}

/// These conversations, these messages, and every message in `whole`. A
/// conversation names its project whoever asks: leaving it out is up to the
/// caller, who knows the reader.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    conversations: &[i64],
    messages: &[i64],
    whole: &[i64],
) -> Result<Vec<Record>> {
    let mut records = Vec::new();
    if !conversations.is_empty() {
        let query = "
            SELECT c.id, c.kind, c.name, c.description, c.posting, c.project_id, c.is_private,
                c.is_archived,
                ARRAY(
                    SELECT i.member_id FROM conversation_members i
                    WHERE i.workspace_id = $1 AND i.conversation_id = c.id ORDER BY i.place
                ) AS members,
                ARRAY(
                    SELECT i.member_id FROM conversation_members i
                    WHERE i.workspace_id = $1 AND i.conversation_id = c.id AND i.is_manager
                    ORDER BY i.place
                ) AS managers
            FROM conversations c WHERE c.workspace_id = $1 AND c.id = ANY($2)
        ";
        let query = sqlx::query_as(query).bind(i64::from(workspace));
        for row in query.bind(conversations).fetch_all(&mut *conn).await? {
            records.push(Record::Conversation(conversation(row)?));
        }
    }
    if !messages.is_empty() || !whole.is_empty() {
        let query = "
            SELECT id, conversation_id, position, author_id, sent_at, body, line, is_edited
            FROM messages
            WHERE workspace_id = $1 AND (id = ANY($2) OR conversation_id = ANY($3))
                AND deleted_at IS NULL
        ";
        let query = sqlx::query_as(query).bind(i64::from(workspace));
        for row in query.bind(messages).bind(whole).fetch_all(conn).await? {
            records.push(Record::Message(message(row)?));
        }
    }
    Ok(records)
}

fn conversation(row: ConversationRow) -> Result<Conversation> {
    let members = |ids: Vec<i64>| {
        let ids = ids.into_iter().map(MemberId::try_from);
        ids.collect::<Result<Vec<_>, _>>()
    };
    Ok(Conversation {
        id: row.id.try_into()?,
        kind: word(&row.kind)?,
        name: row.name,
        description: row.description,
        members: members(row.members)?,
        managers: members(row.managers)?,
        posting: word(&row.posting)?,
        project: row.project_id.map(ProjectId::try_from).transpose()?,
        is_private: row.is_private,
        is_archived: row.is_archived,
    })
}

fn message(row: MessageRow) -> Result<Message> {
    let content = match (row.body, row.line) {
        (Some(body), None) => MessageContent::Text {
            body,
            is_edited: row.is_edited,
        },
        (None, Some(Json(line))) => MessageContent::Line { line },
        _ => return Err(Error::Bug("a message is a text or a line")),
    };
    Ok(Message {
        id: row.id.try_into()?,
        conversation: row.conversation_id.try_into()?,
        position: Position(row.position.try_into()?),
        author: row.author_id.try_into()?,
        at: timestamp(row.sent_at),
        content,
    })
}

/// How far these people read these conversations, by person.
pub async fn load_marks(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    members: &[MemberId],
    conversations: &[i64],
) -> Result<HashMap<(MemberId, ConversationId), ReadMark>> {
    if conversations.is_empty() {
        return Ok(HashMap::new());
    }
    let members: Vec<_> = members.iter().copied().map(i64::from).collect();
    let query = "
        SELECT member_id, conversation_id, seen_position FROM conversation_members
        WHERE workspace_id = $1 AND member_id = ANY($2) AND conversation_id = ANY($3)
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64)>(query).bind(i64::from(workspace));
    let rows = query.bind(members).bind(conversations).fetch_all(conn);
    rows.await?
        .into_iter()
        .map(|(member, conversation, seen)| {
            let conversation = conversation.try_into()?;
            let seen = Position(seen.try_into()?);
            let mark = ReadMark { conversation, seen };
            Ok(((member.try_into()?, conversation), mark))
        })
        .collect()
}
