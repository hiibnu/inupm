//! Messages that wait for their time. Each has the ID that it will be sent
//! under, so no message can ever go out twice.

use std::collections::HashMap;

use inupm_protocol::{
    File, MemberId, MessageId, NewMessage, NewScheduled, Record, RecordKey, Scheduled, Scope,
    Timestamp, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::{
    Room, is_text,
    messages::{RESTORE_DAYS, check, send},
};
use crate::{
    Result, files,
    own::{Which, time_ahead},
    projects::is_room,
    workspaces::{Change, Step, Stop, access_of, timestamp, word},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    author_id: i64,
    conversation_id: i64,
    thread_id: Option<i64>,
    task_id: Option<i64>,
    echo_id: Option<i64>,
    body: String,
    send_at: OffsetDateTime,
    problem: Option<String>,
    deleted_at: Option<OffsetDateTime>,
}

impl Row {
    /// One that whoever changes something wrote. `None` if it was sent, is gone,
    /// or is of someone else.
    async fn find(change: &mut Change<'_>, id: MessageId) -> Result<Option<Self>> {
        let find = "
            SELECT * FROM scheduled_messages
            WHERE workspace_id = $1 AND id = $2 AND author_id = $3
        ";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id)).bind(i64::from(change.me));
        Ok(query.fetch_optional(&mut *change.conn).await?)
    }

    async fn waiting(change: &mut Change<'_>, id: MessageId) -> Step<Self> {
        let row = Self::find(change, id).await?;
        let row = row.filter(|it| it.deleted_at.is_none());
        row.ok_or(Stop::UNAVAILABLE)
    }
}

fn key(message: MessageId) -> RecordKey {
    RecordKey::Scheduled { message }
}

async fn has_room(change: &mut Change<'_>) -> Step {
    let count = "
        SELECT count(*) FROM scheduled_messages
        WHERE workspace_id = $1 AND author_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me));
    is_room(query.fetch_one(&mut *change.conn).await?, limits::SCHEDULED)
}

pub async fn schedule(change: &mut Change<'_>, new: &NewScheduled) -> Step {
    let message = &new.message;
    // A document has no place in the row that waits.
    if message.forwards.is_some() || message.shares_doc.is_some() {
        return Err(Stop::INVALID);
    }
    let at = time_ahead(change, new.at)?;
    let conversation = change.meant(message.conversation);
    let ready = check(change, message, conversation, false).await?;
    has_room(change).await?;
    let insert = "
        INSERT INTO scheduled_messages
            (workspace_id, id, author_id, conversation_id, thread_id, task_id, echo_id, body,
                send_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(message.id)).bind(i64::from(change.me));
    let query = query.bind(i64::from(conversation));
    let query = query.bind(message.thread.map(i64::from));
    let query = query.bind(message.shares.map(i64::from));
    let query = query.bind(message.echo.map(i64::from));
    let query = query.bind(ready.body).bind(at);
    query.execute(&mut *change.conn).await?;
    files::keep_waiting(change, message.id, &message.files).await?;
    change.own(key(message.id), [false, true]);
    change.has_time();
    Ok(())
}

pub async fn edit(change: &mut Change<'_>, id: MessageId, body: &str) -> Step {
    let body = limits::clean_text(body);
    if !is_text(body) && !body.is_empty() {
        return Err(Stop::INVALID);
    }
    let row = Row::waiting(change, id).await?;
    let has_more = row.task_id.is_some() || !files::waiting(change, id).await?.is_empty();
    if body.is_empty() && !has_more {
        return Err(Stop::INVALID);
    }
    if row.body == body {
        return Ok(());
    }
    let update = "UPDATE scheduled_messages SET body = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(body);
    query.execute(&mut *change.conn).await?;
    change.own(key(id), [true, true]);
    Ok(())
}

pub async fn move_to(change: &mut Change<'_>, id: MessageId, at: Timestamp) -> Step {
    let at = time_ahead(change, at)?;
    let row = Row::waiting(change, id).await?;
    if row.send_at == at && row.problem.is_none() {
        return Ok(());
    }
    let update = "
        UPDATE scheduled_messages SET send_at = $3, problem = NULL
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(at);
    query.execute(&mut *change.conn).await?;
    change.own(key(id), [true, true]);
    change.has_time();
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: MessageId) -> Step {
    let row = Row::find(change, id).await?.ok_or(Stop::UNAVAILABLE)?;
    if row.deleted_at.is_none() {
        set_deleted(change, id, Some(change.now)).await?;
        change.own(key(id), [true, false]);
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: MessageId) -> Step {
    let row = Row::find(change, id).await?.ok_or(Stop::UNAVAILABLE)?;
    let Some(deleted_at) = row.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change).await?;
    set_deleted(change, id, None).await?;
    change.own(key(id), [false, true]);
    change.has_time();
    Ok(())
}

async fn set_deleted(
    change: &mut Change<'_>,
    id: MessageId,
    at: Option<OffsetDateTime>,
) -> Result<()> {
    let update = "
        UPDATE scheduled_messages SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(at);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn send_now(change: &mut Change<'_>, id: MessageId) -> Step {
    if let Some(row) = Row::find(change, id).await? {
        if row.deleted_at.is_some() {
            return Err(Stop::UNAVAILABLE);
        }
        return send_row(change, id, row).await;
    }
    let was_sent = "
        SELECT EXISTS (
            SELECT 1 FROM messages
            WHERE workspace_id = $1 AND id = $2 AND author_id = $3 AND rule_id IS NULL
                AND body IS NOT NULL
        )
    ";
    let query = sqlx::query_scalar(was_sent).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(change.me));
    let was_sent: bool = query.fetch_one(&mut *change.conn).await?;
    was_sent.then_some(()).ok_or(Stop::UNAVAILABLE)
}

/// Sends one whose time has come. After a refusal nothing of it may stay.
pub async fn send_due(change: &mut Change<'_>, id: MessageId) -> Step {
    let row = Row::waiting(change, id).await?;
    send_row(change, id, row).await
}

/// The row goes first, because the message needs its ID and its files.
async fn send_row(change: &mut Change<'_>, id: MessageId, row: Row) -> Step {
    let files = files::waiting(change, id).await?;
    let delete = "DELETE FROM scheduled_messages WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(delete).bind(change.workspace_id());
    query.bind(row.id).execute(&mut *change.conn).await?;
    change.own(key(id), [true, false]);
    let conversation = row.conversation_id.try_into().map_err(crate::Error::from)?;
    let new = NewMessage {
        thread: message_id(row.thread_id)?,
        echo: message_id(row.echo_id)?,
        files,
        shares: row
            .task_id
            .map(TryInto::try_into)
            .transpose()
            .map_err(crate::Error::from)?,
        ..NewMessage::text(id, conversation, row.body)
    };
    send(change, &new, conversation).await
}

fn message_id(id: Option<i64>) -> Result<Option<MessageId>> {
    Ok(id.map(MessageId::try_from).transpose()?)
}

/// It could not go out, so it waits for its author from now on, who hears why.
pub async fn set_aside(change: &mut Change<'_>, id: MessageId) -> Step {
    let row = Row::waiting(change, id).await?;
    let problem = problem(change, &row).await?;
    let update = "UPDATE scheduled_messages SET problem = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(problem);
    query.execute(&mut *change.conn).await?;
    change.own(key(id), [true, true]);
    Ok(())
}

async fn problem(change: &mut Change<'_>, row: &Row) -> Step<&'static str> {
    if access_of(change.conn, change.reader()).await?.is_none() {
        return Ok("closed");
    }
    let id = row.conversation_id.try_into().map_err(crate::Error::from)?;
    if !change.sees(Scope::Conversation { id }).await? {
        return Ok("gone");
    }
    let room = Room::find(change, id).await?;
    let is_in_timeline = row.thread_id.is_none() || row.echo_id.is_some();
    let is_closed = !room.may_write() || is_in_timeline && !room.may_post();
    Ok(if is_closed { "closed" } else { "gone" })
}

pub async fn load(
    conn: &mut PgConnection,
    workspace: i64,
    which: Which<'_>,
) -> Result<Vec<(MemberId, Record)>> {
    if which.is_none() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT * FROM scheduled_messages
        WHERE workspace_id = $1 AND author_id = ANY($2) AND deleted_at IS NULL
            AND (id = ANY($3) OR author_id = ANY($4))
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(workspace);
    let query = query.bind(which.readers).bind(which.ids).bind(which.whole);
    let rows = query.fetch_all(&mut *conn).await?;
    let ids: Vec<_> = rows.iter().map(|it| it.id).collect();
    let mut files: HashMap<i64, Vec<File>> = files::of_waiting(conn, workspace, &ids).await?;
    let records = rows.into_iter().map(|row| {
        let record = Scheduled {
            message: row.id.try_into()?,
            conversation: row.conversation_id.try_into()?,
            thread: message_id(row.thread_id)?,
            echo: message_id(row.echo_id)?,
            body: row.body,
            files: files.remove(&row.id).unwrap_or_default(),
            shares: row.task_id.map(TryInto::try_into).transpose()?,
            at: timestamp(row.send_at),
            problem: row.problem.as_deref().map(word).transpose()?,
        };
        Ok((row.author_id.try_into()?, Record::Scheduled(record)))
    });
    records.collect()
}
