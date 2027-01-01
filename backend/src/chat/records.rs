//! Conversations and messages as readers get them. Whether a reader sees what
//! is named in them is up to the caller, who knows the reader.

use std::collections::HashMap;

use inupm_protocol::{
    ChatLine, Conversation, DocLink, Drawn, Emoji, File, MemberId, Message, MessageContent,
    MessagePlace, Position, ProjectId, Quote, Reaction, Replies, ReplyPlace, TaskLink, TaskName,
    WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use crate::{
    Error, Result, docs, files, rules,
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
    last_position: i64,
    members: Vec<i64>,
    managers: Vec<i64>,
}

/// These conversations, each with the last position that was given out in it.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    conversations: &[i64],
) -> Result<Vec<(Conversation, Position)>> {
    if conversations.is_empty() {
        return Ok(Vec::new());
    }
    let query = "
        SELECT c.id, c.kind, c.name, c.description, c.posting, c.project_id, c.is_private,
            c.is_archived, c.last_position,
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
    let rows = query.bind(conversations).fetch_all(conn).await?;
    rows.into_iter().map(conversation).collect()
}

fn conversation(row: ConversationRow) -> Result<(Conversation, Position)> {
    let conversation = Conversation {
        id: row.id.try_into()?,
        kind: word(&row.kind)?,
        name: row.name,
        description: row.description,
        members: people(row.members)?,
        managers: people(row.managers)?,
        posting: word(&row.posting)?,
        project: row.project_id.map(ProjectId::try_from).transpose()?,
        is_private: row.is_private,
        is_archived: row.is_archived,
    };
    Ok((conversation, position(row.last_position)?))
}

fn people(ids: Vec<i64>) -> Result<Vec<MemberId>> {
    let ids = ids.into_iter().map(MemberId::try_from);
    Ok(ids.collect::<Result<_, _>>()?)
}

pub(super) fn position(position: i64) -> Result<Position> {
    Ok(Position(position.try_into()?))
}

#[derive(FromRow)]
struct MessageRow {
    id: i64,
    conversation_id: i64,
    position: i64,
    author_id: i64,
    rule_id: Option<i64>,
    sent_at: OffsetDateTime,
    body: Option<String>,
    line: Option<Json<ChatLine>>,
    is_edited: bool,
    deleted_at: Option<OffsetDateTime>,
    thread_id: Option<i64>,
    echo_id: Option<i64>,
    reply_count: i32,
    last_reply_position: Option<i64>,
    last_reply_at: Option<OffsetDateTime>,
    quote_author_id: Option<i64>,
    quote_rule_id: Option<i64>,
    quote_sent_at: Option<OffsetDateTime>,
    quote_body: Option<String>,
    source_conversation_id: Option<i64>,
    source_message_id: Option<i64>,
    source_thread_id: Option<i64>,
    task_id: Option<i64>,
    /// Where that one is.
    task_project_id: Option<i64>,
    shares_task: bool,
    asks_approval: bool,
    shared_key: Option<String>,
    shared_title: Option<String>,
    #[sqlx(flatten)]
    doc: DocShown,
}

/// The document that a message was sent to show, and where that one is.
#[derive(FromRow)]
struct DocShown {
    shares_doc: bool,
    doc_id: Option<i64>,
    shared_doc_title: Option<String>,
    doc_conversation_id: Option<i64>,
    doc_project_id: Option<i64>,
}

/// Those of these messages that are there, or whose place is left because of
/// the replies.
pub async fn load_messages(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: &[i64],
) -> Result<Vec<Message>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let query = "
        SELECT m.id, m.conversation_id, m.position, m.author_id, m.sent_at, m.body, m.line,
            m.is_edited, m.deleted_at, m.thread_id, m.echo_id, m.reply_count,
            m.last_reply_position, m.last_reply_at, m.quote_author_id, m.quote_sent_at,
            m.quote_body, m.source_conversation_id, m.source_message_id, m.source_thread_id,
            m.task_id, t.project_id AS task_project_id, m.shares_task, m.shared_key,
            m.shared_title, m.asks_approval, m.shares_doc, m.doc_id, m.shared_doc_title,
            d.conversation_id AS doc_conversation_id, d.project_id AS doc_project_id,
            m.rule_id, m.quote_rule_id
        FROM messages m LEFT JOIN tasks t ON t.workspace_id = m.workspace_id AND t.id = m.task_id
            LEFT JOIN docs d ON d.workspace_id = m.workspace_id AND d.id = m.doc_id
        WHERE m.workspace_id = $1 AND m.id = ANY($2)
            AND (m.deleted_at IS NULL OR m.reply_count > 0)
        ORDER BY m.conversation_id, m.position
    ";
    let query = sqlx::query_as::<_, MessageRow>(query).bind(i64::from(workspace));
    let rows = query.bind(ids).fetch_all(&mut *conn).await?;
    let roots = rows.iter().filter(|it| it.reply_count > 0).map(|it| it.id);
    let mut authors = reply_authors(conn, workspace, &roots.collect::<Vec<_>>()).await?;
    let mut reactions = load_reactions(conn, workspace, ids).await?;
    let mut files = files::of_messages(conn, workspace, ids).await?;
    let by = rows.iter().filter_map(|it: &MessageRow| it.rule_id);
    let quoted = rows.iter().filter_map(|it: &MessageRow| it.quote_rule_id);
    let rules = rules::names(conn, workspace, by.chain(quoted)).await?;
    rows.into_iter()
        .map(|row| {
            let authors = authors.remove(&row.id).unwrap_or_default();
            let reactions = reactions.remove(&row.id).unwrap_or_default();
            let files = files.remove(&row.id).unwrap_or_default();
            message(row, authors, reactions, files, &rules)
        })
        .collect()
}

fn message(
    row: MessageRow,
    authors: Vec<MemberId>,
    reactions: Vec<Reaction>,
    [own, quoted]: [Vec<File>; 2],
    rules: &rules::Names,
) -> Result<Message> {
    let is_deleted = row.deleted_at.is_some();
    let quote = quote(&row, quoted, rules)?;
    let rule = rules::named(rules, row.rule_id)?;
    let task = task(&row)?;
    let doc = doc(&row.doc)?;
    let (shares_task, shares_doc) = (row.shares_task, row.doc.shares_doc);
    let asks_approval = row.asks_approval;
    let content = match (row.body, row.line) {
        _ if is_deleted => MessageContent::Deleted,
        (Some(body), None) => MessageContent::Text {
            body,
            is_edited: row.is_edited,
        },
        (None, Some(Json(line))) => MessageContent::Line { line },
        _ => return Err(Error::Bug("a message is a text or a line")),
    };
    let mut message = Message::new(
        row.id.try_into()?,
        row.conversation_id.try_into()?,
        position(row.position)?,
        row.author_id.try_into()?,
        timestamp(row.sent_at),
        content,
    );
    message.rule = rule;
    if let Some(thread) = row.thread_id {
        message.reply = Some(ReplyPlace {
            thread: thread.try_into()?,
            echo: row.echo_id.map(TryInto::try_into).transpose()?,
        });
    }
    if let (Some(last), Some(at)) = (row.last_reply_position, row.last_reply_at) {
        message.replies = Some(Replies {
            count: row.reply_count.try_into()?,
            last: position(last)?,
            last_at: timestamp(at),
            authors,
        });
    }
    if !is_deleted {
        message.files = own;
        message.quote = quote;
        message.task = task;
        message.shares_task = shares_task;
        message.asks_approval = asks_approval;
        message.doc = doc;
        message.shares_doc = shares_doc;
        message.reactions = reactions;
    }
    Ok(message)
}

/// Also a deleted one, because no event tells when it goes or comes back.
fn task(row: &MessageRow) -> Result<Option<TaskLink>> {
    let (Some(task), Some(project)) = (row.task_id, row.task_project_id) else {
        return Ok(None);
    };
    let was = row.shared_key.clone().zip(row.shared_title.clone());
    Ok(Some(TaskLink {
        task: task.try_into()?,
        project: project.try_into()?,
        was: was.map(|(key, title)| TaskName { key, title }),
    }))
}

/// The same for a document.
fn doc(row: &DocShown) -> Result<Option<DocLink>> {
    let (Some(doc), Some(was)) = (row.doc_id, row.shared_doc_title.clone()) else {
        return Ok(None);
    };
    Ok(Some(DocLink {
        doc: doc.try_into()?,
        home: docs::home(row.doc_conversation_id, row.doc_project_id)?,
        was,
    }))
}

fn quote(row: &MessageRow, files: Vec<File>, rules: &rules::Names) -> Result<Option<Quote>> {
    let (Some(author), Some(at), Some(body), Some(conversation), Some(message)) = (
        row.quote_author_id,
        row.quote_sent_at,
        &row.quote_body,
        row.source_conversation_id,
        row.source_message_id,
    ) else {
        return Ok(None);
    };
    Ok(Some(Quote {
        author: author.try_into()?,
        rule: rules::named(rules, row.quote_rule_id)?,
        at: timestamp(at),
        body: body.clone(),
        files,
        source: Some(MessagePlace {
            conversation: conversation.try_into()?,
            message: message.try_into()?,
            thread: row.source_thread_id.map(TryInto::try_into).transpose()?,
        }),
    }))
}

/// Whoever wrote last in each of these threads.
async fn reply_authors(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    roots: &[i64],
) -> Result<HashMap<i64, Vec<MemberId>>> {
    let mut authors = HashMap::<_, Vec<_>>::new();
    if roots.is_empty() {
        return Ok(authors);
    }
    let query = "
        SELECT root.id, last.author_id
        FROM unnest($2::bigint[]) AS root (id), LATERAL (
            SELECT author_id, max(position) AS position FROM messages
            WHERE workspace_id = $1 AND thread_id = root.id AND deleted_at IS NULL
            GROUP BY author_id ORDER BY max(position) DESC LIMIT $3
        ) AS last
        ORDER BY root.id, last.position DESC
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(query).bind(i64::from(workspace));
    let query = query
        .bind(roots)
        .bind(i64::try_from(limits::REPLY_AUTHORS)?);
    for (root, author) in query.fetch_all(conn).await? {
        authors.entry(root).or_default().push(author.try_into()?);
    }
    Ok(authors)
}

async fn load_reactions(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<Reaction>>> {
    let query = "
        SELECT message_id, emoji, custom_id, array_agg(member_id ORDER BY at, member_id)
        FROM reactions WHERE workspace_id = $1 AND message_id = ANY($2)
        GROUP BY message_id, emoji, custom_id ORDER BY message_id, min(at), emoji
    ";
    let query = sqlx::query_as::<_, (i64, String, Option<i64>, Vec<i64>)>(query);
    let query = query.bind(i64::from(workspace)).bind(ids);
    let mut reactions = HashMap::<_, Vec<_>>::new();
    for (message, stored, custom, by) in query.fetch_all(conn).await? {
        let of = reactions.entry(message).or_default();
        of.push(reaction(&stored, custom, by)?);
    }
    Ok(reactions)
}

/// One kind of reaction from the columns of the database.
pub fn reaction(stored: &str, custom: Option<i64>, by: Vec<i64>) -> Result<Reaction> {
    let emoji = match (stored.split_once(':'), custom) {
        (Some(("drawn", name)), None) => Emoji::Drawn {
            name: word::<Drawn>(name)?,
        },
        (Some(("plain", text)), None) => Emoji::Plain {
            text: text.to_owned(),
        },
        (Some(("custom", _)), Some(id)) => Emoji::Custom { id: id.try_into()? },
        _ => return Err(Error::Bug("a reaction of no kind")),
    };
    let by = people(by)?;
    Ok(Reaction { emoji, by })
}
