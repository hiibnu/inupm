use inupm_protocol::{
    ApprovalCard, ConversationId, MessageId, NewMessage, RecordKey, Scope, limits,
};
use sqlx::FromRow;
use time::{Duration, OffsetDateTime};

use super::{Head, New, Room, append, is_free, is_text, keep, threads};
use crate::{
    docs, files,
    inbox::{self, Words},
    rules,
    tasks::{Named, name_to_share, note_only},
    workspaces::{Change, Step, Stop},
};

/// How long something deleted can come back.
pub(super) const RESTORE_DAYS: Duration = Duration::days(30);

/// A message that can be sent at this moment.
pub(super) struct Ready<'a> {
    pub body: &'a str,
    root: Option<(MessageId, Head)>,
    quote: Option<Quoted>,
    shares: Option<Shown>,
    files: files::Attached,
}

/// What a message is sent to show.
enum Shown {
    Task(Named),
    Doc(docs::Named),
}

impl Shown {
    fn task(&self) -> Option<&Named> {
        match self {
            Self::Task(it) => Some(it),
            Self::Doc(_) => None,
        }
    }

    fn doc(&self) -> Option<&docs::Named> {
        match self {
            Self::Doc(it) => Some(it),
            Self::Task(_) => None,
        }
    }
}

/// Everything that sending needs, without changing anything. `conversation` is
/// what the one in the message means. The card of a request may say nothing.
pub(super) async fn check<'a>(
    change: &mut Change<'_>,
    message: &'a NewMessage,
    conversation: ConversationId,
    is_card: bool,
) -> Step<Ready<'a>> {
    let &NewMessage {
        id,
        thread,
        echo,
        forwards,
        shares,
        shares_doc,
        ..
    } = message;
    let body = limits::clean_text(&message.body);
    let is_shown = shares.is_some() || shares_doc.is_some();
    let is_body = is_text(body)
        || body.is_empty()
            && (is_card || forwards.is_some() || is_shown || !message.files.is_empty());
    if !is_body
        || shares.is_some() && shares_doc.is_some()
        || !files::is_list(&message.files)
        || echo.is_some() && thread.is_none()
        || echo == Some(id)
    {
        return Err(Stop::INVALID);
    }

    let place = Room::find(change, conversation).await?;
    let is_in_timeline = thread.is_none() || echo.is_some();
    if !place.may_write() || is_in_timeline && !place.may_post() {
        return Err(Stop::UNAVAILABLE);
    }
    for id in [Some(id), echo].into_iter().flatten() {
        if !is_free(change, id).await? {
            return Err(Stop::UNAVAILABLE);
        }
    }
    let root = match thread {
        Some(thread) => {
            let root = Head::find(change, thread).await?;
            if !root.is_root() || root.conversation()? != conversation {
                return Err(Stop::UNAVAILABLE);
            }
            Some((thread, root))
        }
        None => None,
    };
    let (quote, passed_on, passed_shown) = match forwards {
        Some(forwards) => {
            let (quote, files, shown) = Quoted::find(change, forwards).await?;
            (Some(quote), files, shown)
        }
        None => (None, Vec::new(), None),
    };
    let shares = if let Some(task) = shares {
        let named = name_to_share(change, task).await?;
        Some(Shown::Task(named.ok_or(Stop::UNAVAILABLE)?))
    } else if let Some(doc) = shares_doc {
        let named = docs::name_to_share(change, doc).await?;
        Some(Shown::Doc(named.ok_or(Stop::UNAVAILABLE)?))
    } else {
        passed_shown
    };
    let files = files::check(change, &message.files, passed_on).await?;
    Ok(Ready {
        body,
        root,
        quote,
        shares,
        files,
    })
}

/// Sends it in the name of whoever changes something, who is its author.
/// `conversation` is what the one in the message means.
pub async fn send(
    change: &mut Change<'_>,
    message: &NewMessage,
    conversation: ConversationId,
) -> Step {
    post(change, message, conversation, false, None).await
}

/// What a rule says. Only `calls` decides whom it calls, so that nothing that
/// was filled into its words does.
pub async fn post_for_rule(
    change: &mut Change<'_>,
    message: &NewMessage,
    calls: Words<'_>,
) -> Step {
    post(change, message, message.conversation, false, Some(calls)).await
}

/// Says that whoever changes something asks for approval, and nothing else.
pub async fn send_card(change: &mut Change<'_>, card: ApprovalCard) -> Step {
    let conversation = change.meant(card.conversation);
    let message = NewMessage {
        thread: card.thread,
        ..NewMessage::text(card.id, conversation, String::new())
    };
    post(change, &message, conversation, true, None).await
}

async fn post(
    change: &mut Change<'_>,
    message: &NewMessage,
    conversation: ConversationId,
    is_card: bool,
    calls: Option<Words<'_>>,
) -> Step {
    let Ready {
        body,
        root,
        quote,
        shares,
        files,
    } = check(change, message, conversation, is_card).await?;
    let id = message.id;
    let new = New {
        id,
        conversation,
        author: change.me,
        body: Some(body),
        line: None,
        thread: message.thread,
        echo: message.echo,
        quote: quote.as_ref(),
        file_names: &files.names,
        shares: shares.as_ref().and_then(Shown::task),
        shares_doc: shares.as_ref().and_then(Shown::doc),
        asks_approval: is_card,
    };
    let position = append(change, new).await?;
    files::attach(change, id, &files).await?;
    if let Some((thread, root)) = root {
        change.changed(RecordKey::Message { id: thread }, root.scope()?);
        threads::note_reply(change, thread, &root, position, body).await?;
    }
    let words = calls.unwrap_or(Words::new(body));
    inbox::said(change, id, conversation, message.thread, words).await?;
    rules::hear_message(change, conversation, id, message.thread, body).await?;
    let task = shares.as_ref().and_then(Shown::task);
    Ok(note_only(change, task.map(|it| it.id)).await?)
}

pub async fn edit(change: &mut Change<'_>, id: MessageId, body: &str) -> Step {
    let body = limits::clean_text(body);
    if !is_text(body) && !body.is_empty() {
        return Err(Stop::INVALID);
    }
    let mine = find_mine(change, id).await?;
    if mine.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    // Only its author gets this far, who knows what is in it.
    if body.is_empty() && !mine.has_more {
        return Err(Stop::INVALID);
    }
    if mine.body.as_deref() == Some(body) {
        return Ok(());
    }
    let update = "
        UPDATE messages SET body = $3, is_edited = true WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(body);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Message { id }, mine.scope()?);
    threads::note_edit(change, id, &mine, body).await?;
    let words = Words {
        is_edit: true,
        ..Words::new(body)
    };
    let thread = mine.thread_id.map(TryInto::try_into).transpose()?;
    inbox::said(change, id, mine.conversation()?, thread, words).await
}

pub async fn delete(change: &mut Change<'_>, id: MessageId) -> Step {
    let mine = find_to_delete(change, id).await?;
    if mine.deleted_at.is_none() {
        set_deleted(change, id, Some(change.now)).await?;
        note_life(change, id, &mine, false).await?;
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: MessageId) -> Step {
    let mine = find_to_delete(change, id).await?;
    let Some(deleted_at) = mine.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS || mine.emptied_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    set_deleted(change, id, None).await?;
    note_life(change, id, &mine, true).await
}

/// A text that whoever changes something wrote themselves, in a place where
/// they may still write.
pub(super) async fn find_mine(change: &mut Change<'_>, id: MessageId) -> Step<Head> {
    let head = Head::find(change, id).await?;
    let is_mine = !head.is_by_rule && head.author_id == i64::from(change.me);
    if !is_mine
        || head.body.is_none()
        || !Room::find(change, head.conversation()?).await?.may_write()
    {
        return Err(Stop::UNAVAILABLE);
    }
    Ok(head)
}

/// One that they can delete and bring back: theirs, or what a rule said, which
/// belongs to whoever may post there.
async fn find_to_delete(change: &mut Change<'_>, id: MessageId) -> Step<Head> {
    let head = Head::find(change, id).await?;
    if !head.is_by_rule {
        return find_mine(change, id).await;
    }
    if change.is_guest()
        || head.body.is_none()
        || !Room::find(change, head.conversation()?).await?.may_post()
    {
        return Err(Stop::UNAVAILABLE);
    }
    Ok(head)
}

async fn set_deleted(change: &mut Change<'_>, id: MessageId, at: Option<OffsetDateTime>) -> Step {
    let update = "UPDATE messages SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(at);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// Notes everything that comes or goes with a message.
async fn note_life(change: &mut Change<'_>, id: MessageId, head: &Head, is_there: bool) -> Step {
    let scope = head.scope()?;
    let record = RecordKey::Message { id };
    // With living replies its place stays.
    match (head.reply_count > 0, is_there) {
        (true, _) => change.changed(record, scope),
        (false, true) => change.created(record, scope),
        (false, false) => change.removed(record, scope),
    }
    if let Some(root) = head.thread_id {
        let id = root.try_into()?;
        change.changed(RecordKey::Message { id }, scope);
    }
    note_only(change, head.task_id).await?;
    keep::note_life(change, id, scope, is_there).await
}

/// What is passed on, as it was.
#[derive(FromRow)]
pub(super) struct Quoted {
    pub author_id: i64,
    pub rule_id: Option<i64>,
    pub sent_at: OffsetDateTime,
    pub body: String,
    pub conversation_id: i64,
    pub message_id: i64,
    pub thread_id: Option<i64>,
}

impl Quoted {
    /// With the files that go along, and the task or document that it shows,
    /// if whoever passes it on sees that one.
    async fn find(change: &mut Change<'_>, id: MessageId) -> Step<(Self, Vec<i64>, Option<Shown>)> {
        let head = Head::find(change, id).await?;
        let scope: Scope = head.scope()?;
        if !head.is_there() || !change.sees(scope).await? {
            return Err(Stop::UNAVAILABLE);
        }
        // Of one that was passed on itself the original: the words with it were
        // meant for others.
        let quote = "
            SELECT coalesce(quote_author_id, author_id) AS author_id,
                CASE WHEN quote_author_id IS NULL THEN rule_id ELSE quote_rule_id END AS rule_id,
                coalesce(quote_sent_at, sent_at) AS sent_at,
                coalesce(quote_body, body) AS body,
                coalesce(source_conversation_id, conversation_id) AS conversation_id,
                coalesce(source_message_id, id) AS message_id,
                CASE WHEN source_message_id IS NULL THEN thread_id ELSE source_thread_id END
                    AS thread_id
            FROM messages WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as(quote).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id));
        let quote: Self = query.fetch_one(&mut *change.conn).await?;
        let files = files::passed_on(change, id).await?;
        let task = head.task_id.filter(|_| head.shares_task);
        let shown = if let Some(task) = task {
            let named = name_to_share(change, task.try_into()?).await?;
            named.map(Shown::Task)
        } else if let Some(doc) = head.doc_id {
            let named = docs::name_to_share(change, doc.try_into()?).await?;
            named.map(Shown::Doc)
        } else {
            None
        };
        if quote.body.is_empty() && files.is_empty() && shown.is_none() {
            return Err(Stop::UNAVAILABLE);
        }
        Ok((quote, files, shown))
    }
}
