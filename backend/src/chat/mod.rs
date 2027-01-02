//! Conversations, who is in them, and their messages.

mod about;
mod attached;
mod channels;
mod chats;
mod counts;
mod keep;
mod later;
mod links;
mod marks;
mod members;
mod messages;
mod reactions;
mod records;
mod talks;
mod threads;
mod windows;

use inupm_protocol::{
    ChatLine, ConversationId, MemberId, MessageId, ProjectId, RecordKey, Scope, limits,
};
use sqlx::{FromRow, types::Json};
use time::OffsetDateTime;

use crate::{
    Result, docs,
    tasks::Named,
    workspaces::{Change, Step, Stop},
};

pub use about::{about, tasks_in};
pub use attached::{remove_file, restore_file};
pub use channels::{change_channel, create_channel, note_everyone, set_manager};
pub use chats::start;
pub use counts::{Threads, load_read_marks, load_thread_marks};
pub use keep::{Of, load_pins, load_saved, pin, save, unpin, unsave};
pub use later::{
    delete as delete_scheduled, edit as edit_scheduled, load as load_scheduled,
    move_to as move_scheduled, restore as restore_scheduled, schedule, send_due, send_now,
    set_aside,
};
pub use links::link;
pub use marks::{follow, mark_read, mark_thread_read, mark_unread};
pub use members::{add, enter, leave_all, remove};
pub use messages::{delete, edit, post_for_rule, restore, send, send_card};
pub use reactions::{check_custom as check_emoji, react, stored as stored_emoji};
pub use records::{load, load_messages, reaction};
pub use talks::{Talk, load_talk};
pub use windows::{Rows, around, earlier, end_of, find_lane, followed, later, timelines};

/// A conversation as the one who changes something stands to it.
#[derive(FromRow)]
pub struct Room {
    kind: String,
    posting: String,
    project_id: Option<i64>,
    is_private: bool,
    is_archived: bool,
    /// A direct conversation whose other person does not work here any more.
    is_abandoned: bool,
    /// Nothing if they are not in it.
    leads: Option<bool>,
}

impl Room {
    pub async fn find(change: &mut Change<'_>, id: ConversationId) -> Step<Self> {
        let room = "
            SELECT c.kind, c.posting, c.project_id, c.is_private, c.is_archived,
                c.kind = 'direct' AND EXISTS (
                    SELECT 1 FROM members m
                    WHERE m.workspace_id = $1 AND m.id IN (c.low_member_id, c.high_member_id)
                        AND NOT m.is_active
                ) AS is_abandoned,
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

    pub fn is_direct(&self) -> bool {
        self.kind == "direct"
    }

    pub fn is_archived(&self) -> bool {
        self.is_archived
    }

    /// A channel that they look after.
    pub fn is_led(&self) -> bool {
        self.is_channel() && self.is_manager()
    }

    pub fn is_channel(&self) -> bool {
        self.kind == "channel"
    }

    pub fn may_write(&self) -> bool {
        self.is_in() && !self.is_archived && !self.is_abandoned
    }

    pub fn may_post(&self) -> bool {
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

/// A message as commands look at it.
#[derive(FromRow)]
#[expect(clippy::struct_excessive_bools, reason = "each is a column of its own")]
struct Head {
    conversation_id: i64,
    position: i64,
    author_id: i64,
    /// Whether a rule said it, which ran as the author.
    is_by_rule: bool,
    /// Nothing for a line.
    body: Option<String>,
    thread_id: Option<i64>,
    reply_count: i32,
    deleted_at: Option<OffsetDateTime>,
    emptied_at: Option<OffsetDateTime>,
    has_quote: bool,
    /// It was sent to show a task, which may be gone.
    shares_task: bool,
    asks_approval: bool,
    task_id: Option<i64>,
    /// The same for a document.
    shares_doc: bool,
    doc_id: Option<i64>,
    /// Whether it says something besides its body.
    has_more: bool,
    /// The line of a call, whose thread is the chat of that call.
    is_call: bool,
}

impl Head {
    async fn find(change: &mut Change<'_>, id: MessageId) -> Step<Self> {
        let message = "
            SELECT conversation_id, position, author_id, rule_id IS NOT NULL AS is_by_rule, body,
                thread_id, reply_count, deleted_at, emptied_at, quote_author_id IS NOT NULL AS has_quote,
                shares_task, asks_approval, task_id, shares_doc, doc_id,
                quote_author_id IS NOT NULL OR file_names <> '' OR shares_task OR asks_approval
                    OR shares_doc AS has_more,
                coalesce(line ->> 'line' = 'call', false) AS is_call
            FROM messages WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as(message).bind(i64::from(change.workspace));
        let head = query.bind(i64::from(id));
        let head = head.fetch_optional(&mut *change.conn).await?;
        head.ok_or(Stop::UNAVAILABLE)
    }

    /// One that someone wrote and that is there, in a place where whoever
    /// changes something may write.
    async fn find_open(change: &mut Change<'_>, id: MessageId) -> Step<Self> {
        let head = Self::find(change, id).await?;
        let room = Room::find(change, head.conversation()?).await?;
        if !head.is_there() || !room.may_write() {
            return Err(Stop::UNAVAILABLE);
        }
        Ok(head)
    }

    fn conversation(&self) -> Result<ConversationId> {
        Ok(self.conversation_id.try_into()?)
    }

    fn scope(&self) -> Result<Scope> {
        let id = self.conversation()?;
        Ok(Scope::Conversation { id })
    }

    fn is_there(&self) -> bool {
        self.body.is_some() && self.deleted_at.is_none()
    }

    fn says_more_than_files(&self) -> bool {
        self.has_quote
            || self.shares_task
            || self.shares_doc
            || self.asks_approval
            || self.body.as_ref().is_some_and(|it| !it.is_empty())
    }

    /// Whether replies can go on under it.
    fn is_root(&self) -> bool {
        (self.body.is_some() || self.is_call)
            && self.thread_id.is_none()
            && (self.deleted_at.is_none() || self.reply_count > 0)
    }
}

/// What stands in a new row of `messages`.
struct New<'a> {
    id: MessageId,
    conversation: ConversationId,
    author: MemberId,
    /// One of both.
    body: Option<&'a str>,
    line: Option<&'a ChatLine>,
    thread: Option<MessageId>,
    echo: Option<MessageId>,
    quote: Option<&'a messages::Quoted>,
    /// Of everything that comes along, one in a line.
    file_names: &'a str,
    /// The task that it shows, as it is called now.
    shares: Option<&'a Named>,
    /// The same for a document. Never both.
    shares_doc: Option<&'a docs::Named>,
    asks_approval: bool,
}

/// Whether a message can have this ID, which is not the second name of a reply
/// either. One that waits has its IDs already.
pub async fn is_free(change: &mut Change<'_>, id: MessageId) -> Result<bool> {
    let free = "
        SELECT NOT EXISTS (SELECT 1 FROM messages WHERE workspace_id = $1 AND id = $2)
            AND NOT EXISTS (SELECT 1 FROM messages WHERE workspace_id = $1 AND echo_id = $2)
            AND NOT EXISTS (SELECT 1 FROM scheduled_messages WHERE workspace_id = $1 AND id = $2)
            AND NOT EXISTS (
                SELECT 1 FROM scheduled_messages WHERE workspace_id = $1 AND echo_id = $2
            )
    ";
    let query = sqlx::query_scalar(free).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Adds a message at the end and returns its position. Its IDs must be free.
async fn append(change: &mut Change<'_>, new: New<'_>) -> Result<i64> {
    let insert = "
        WITH place AS (
            UPDATE conversations SET last_position = last_position + 1
            WHERE workspace_id = $1 AND id = $2
            RETURNING last_position
        )
        INSERT INTO messages
            (workspace_id, id, conversation_id, position, author_id, sent_at, body, line,
             thread_id, echo_id, quote_author_id, quote_sent_at, quote_body,
             source_conversation_id, source_message_id, source_thread_id, file_names,
             shares_task, task_id, shared_key, shared_title, asks_approval,
             shares_doc, doc_id, shared_doc_title, rule_id, quote_rule_id)
        SELECT $1, $3, $2, last_position, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15,
            $16, $17::bigint IS NOT NULL, $17, $18, $19, $20,
            $21::bigint IS NOT NULL, $21, $22, $23, $24
        FROM place
        RETURNING position
    ";
    let quote = new.quote;
    let query = sqlx::query_scalar(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(new.conversation));
    let query = query.bind(i64::from(new.id)).bind(i64::from(new.author));
    let query = query
        .bind(change.now)
        .bind(new.body)
        .bind(new.line.map(Json));
    let query = query.bind(new.thread.map(i64::from));
    let query = query.bind(new.echo.map(i64::from));
    let query = query.bind(quote.map(|it| it.author_id));
    let query = query.bind(quote.map(|it| it.sent_at));
    let query = query.bind(quote.map(|it| it.body.as_str()));
    let query = query.bind(quote.map(|it| it.conversation_id));
    let query = query.bind(quote.map(|it| it.message_id));
    let query = query.bind(quote.and_then(|it| it.thread_id));
    let query = query.bind(new.file_names);
    let query = query.bind(new.shares.map(|it| it.id));
    let query = query.bind(new.shares.map(|it| it.key.as_str()));
    let query = query.bind(new.shares.map(|it| it.title.as_str()));
    let query = query.bind(new.asks_approval);
    let query = query.bind(new.shares_doc.map(|it| it.id));
    let query = query.bind(new.shares_doc.map(|it| it.title.as_str()));
    let query = query.bind(change.rule_id());
    let query = query.bind(quote.and_then(|it| it.rule_id));
    let position = query.fetch_one(&mut *change.conn).await?;
    let id = new.conversation;
    change.created(
        RecordKey::Message { id: new.id },
        Scope::Conversation { id },
    );
    Ok(position)
}

/// Writes down in the conversation what someone just did to it.
async fn tell(
    change: &mut Change<'_>,
    author: MemberId,
    conversation: ConversationId,
    line: &ChatLine,
) -> Result<i64> {
    let id = free_id(change).await?;
    tell_as(change, id, author, conversation, line).await
}

/// For a message that the server itself writes.
pub async fn free_id(change: &mut Change<'_>) -> Result<MessageId> {
    loop {
        let id = change.tools.mint.next(change.now)?.into();
        if is_free(change, id).await? {
            return Ok(id);
        }
    }
}

/// The same under an ID that is free.
pub async fn tell_as(
    change: &mut Change<'_>,
    id: MessageId,
    author: MemberId,
    conversation: ConversationId,
    line: &ChatLine,
) -> Result<i64> {
    let line = New {
        id,
        conversation,
        author,
        body: None,
        line: Some(line),
        thread: None,
        echo: None,
        quote: None,
        file_names: "",
        shares: None,
        shares_doc: None,
        asks_approval: false,
    };
    append(change, line).await
}

/// The conversation of a message that replies can go on under.
pub async fn root_of(change: &mut Change<'_>, id: MessageId) -> Result<Option<ConversationId>> {
    match Head::find(change, id).await {
        Ok(head) if head.is_root() => Ok(Some(head.conversation()?)),
        Ok(_) | Err(Stop::Refused(_) | Stop::TooMany(_)) => Ok(None),
        Err(Stop::Failed(error)) => Err(error),
    }
}

/// Whether all of them work here. No ID may be there twice.
pub async fn are_active(change: &mut Change<'_>, members: &[MemberId]) -> Result<bool> {
    let ids: Vec<_> = members.iter().copied().map(i64::from).collect();
    let count = "
        SELECT count(*) = cardinality($2::bigint[]) FROM members
        WHERE workspace_id = $1 AND id = ANY($2) AND is_active
    ";
    let query = sqlx::query_scalar(count).bind(i64::from(change.workspace));
    Ok(query.bind(ids).fetch_one(&mut *change.conn).await?)
}

/// Whether a conversation can have this ID.
async fn is_free_for_chat(change: &mut Change<'_>, id: ConversationId) -> Result<bool> {
    let free =
        "SELECT NOT EXISTS (SELECT 1 FROM conversations WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(free).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

fn is_text(text: &str) -> bool {
    !text.is_empty() && limits::fits(text, limits::MESSAGE)
}
