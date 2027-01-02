//! What people say about a document, or about one line of it.

use inupm_protocol::{DocCommentId, DocId, Passage, RecordKey, limits};
use sqlx::FromRow;
use time::OffsetDateTime;
use tokio::task::spawn_blocking;

use super::{Head, may_write, places};
use crate::{
    Result, inbox,
    projects::is_room,
    tasks::RESTORE_DAYS,
    workspaces::{Change, Step, Stop},
};

fn text(typed: &str) -> Step<&str> {
    let text = limits::clean_text(typed);
    if text.is_empty() || !limits::fits(text, limits::COMMENT) {
        return Err(Stop::INVALID);
    }
    Ok(text)
}

/// A comment as commands look at it.
#[derive(FromRow)]
struct Row {
    id: i64,
    doc_id: i64,
    author_id: i64,
    part: Option<i32>,
    resolved_by: Option<i64>,
    deleted_at: Option<OffsetDateTime>,
}

impl Row {
    /// Also a deleted one, but on a document that is there.
    async fn find(change: &mut Change<'_>, id: DocCommentId) -> Step<(Self, Head)> {
        let find = "
            SELECT id, doc_id, author_id, part, resolved_by, deleted_at FROM doc_comments
            WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as::<_, Self>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let comment = found.ok_or(Stop::UNAVAILABLE)?;
        let doc = Head::seen(change, comment.doc_id.try_into()?).await?;
        Ok((comment, doc))
    }

    async fn living(change: &mut Change<'_>, id: DocCommentId) -> Step<(Self, Head)> {
        let found = Self::find(change, id).await?;
        let is_there = found.0.deleted_at.is_none();
        is_there.then_some(found).ok_or(Stop::UNAVAILABLE)
    }

    async fn mine(change: &mut Change<'_>, id: DocCommentId) -> Step<(Self, Head)> {
        let found = Self::find(change, id).await?;
        let is_mine = found.0.author_id == i64::from(change.me);
        is_mine.then_some(found).ok_or(Stop::UNAVAILABLE)
    }

    async fn set_deleted(&self, change: &mut Change<'_>, at: Option<OffsetDateTime>) -> Result<()> {
        let update = "UPDATE doc_comments SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query(update).bind(change.workspace_id());
        let query = query.bind(self.id).bind(at);
        query.execute(&mut *change.conn).await?;
        Ok(())
    }
}

async fn has_room(change: &mut Change<'_>, doc: &Head) -> Step {
    let count = "
        SELECT count(*) FROM doc_comments
        WHERE workspace_id = $1 AND doc_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let query = query.bind(doc.id);
    let count = query.fetch_one(&mut *change.conn).await?;
    is_room(count, limits::DOC_COMMENTS)
}

/// Where the line is now that someone saw.
async fn find_part(change: &mut Change<'_>, doc: &Head, passage: &Passage) -> Step<Option<i32>> {
    let body = "SELECT body FROM docs WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query_scalar::<_, String>(body).bind(change.workspace_id());
    let body = query.bind(doc.id).fetch_one(&mut *change.conn).await?;
    // Takes long for some texts, and so must not hold up the runtime.
    let lines = spawn_blocking(move || places::lines(&body)).await;
    let lines = lines.map_err(crate::Error::from)?;
    let says_it = |line: &String| places::cut(line) == places::cut(&passage.text);
    let seen = usize::try_from(passage.part).map_err(crate::Error::from)?;
    let is_there = lines.get(seen).is_some_and(says_it);
    let part = is_there.then_some(seen);
    let part = part.or_else(|| lines.iter().position(says_it));
    let part = part.map(i32::try_from).transpose();
    Ok(part.map_err(crate::Error::from)?)
}

pub async fn add(
    change: &mut Change<'_>,
    id: DocCommentId,
    doc: DocId,
    passage: Option<&Passage>,
    body: &str,
) -> Step {
    let body = text(body)?;
    if passage.is_some_and(|it| it.text.contains('\0')) {
        return Err(Stop::INVALID);
    }
    let head = Head::seen(change, doc).await?;
    let free = "SELECT NOT EXISTS (SELECT 1 FROM doc_comments WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(free).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let is_free: bool = query.fetch_one(&mut *change.conn).await?;
    if !is_free {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, &head).await?;
    let part = match passage {
        Some(passage) => find_part(change, &head, passage).await?,
        None => None,
    };
    let insert = "
        INSERT INTO doc_comments (workspace_id, id, doc_id, author_id, said_at, body, passage, part)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(head.id);
    let query = query.bind(i64::from(change.me)).bind(change.now).bind(body);
    let query = query.bind(passage.map(|it| places::cut(&it.text)));
    query.bind(part).execute(&mut *change.conn).await?;
    change.created(RecordKey::DocComment { id }, head.scope()?);
    if part.is_some() {
        head.note(change)?;
    }
    inbox::commented_doc(change, (doc, id), head.scope()?, body, false).await
}

pub async fn answer(change: &mut Change<'_>, id: DocCommentId, body: &str) -> Step {
    let body = text(body)?;
    let (comment, doc) = Row::living(change, id).await?;
    let last = "
        SELECT count(*), coalesce(max(place), 0) FROM doc_answers
        WHERE workspace_id = $1 AND comment_id = $2
    ";
    let query = sqlx::query_as::<_, (i64, i32)>(last).bind(change.workspace_id());
    let (count, last) = query.bind(comment.id).fetch_one(&mut *change.conn).await?;
    is_room(count, limits::DOC_ANSWERS)?;
    let insert = "
        INSERT INTO doc_answers (workspace_id, comment_id, place, author_id, said_at, body)
        VALUES ($1, $2, $3, $4, $5, $6)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(comment.id).bind(last + 1);
    let query = query.bind(i64::from(change.me)).bind(change.now).bind(body);
    query.execute(&mut *change.conn).await?;
    if comment.resolved_by.is_some() {
        set_resolved(change, &comment, None).await?;
    }
    change.changed(RecordKey::DocComment { id }, doc.scope()?);
    let place = (comment.doc_id.try_into().map_err(crate::Error::from)?, id);
    inbox::commented_doc(change, place, doc.scope()?, body, true).await
}

async fn set_resolved(change: &mut Change<'_>, comment: &Row, by: Option<i64>) -> Result<()> {
    let update = "UPDATE doc_comments SET resolved_by = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(comment.id).bind(by);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn resolve(change: &mut Change<'_>, id: DocCommentId, is_resolved: bool) -> Step {
    let (comment, doc) = Row::living(change, id).await?;
    if comment.author_id != i64::from(change.me) {
        may_write(change, doc.home()?).await?;
    }
    if comment.resolved_by.is_some() == is_resolved {
        return Ok(());
    }
    let by = is_resolved.then_some(change.me.into());
    set_resolved(change, &comment, by).await?;
    change.changed(RecordKey::DocComment { id }, doc.scope()?);
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: DocCommentId) -> Step {
    let (comment, doc) = Row::mine(change, id).await?;
    if comment.deleted_at.is_some() {
        return Ok(());
    }
    comment.set_deleted(change, Some(change.now)).await?;
    change.removed(RecordKey::DocComment { id }, doc.scope()?);
    if comment.part.is_some() {
        doc.note(change)?;
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: DocCommentId) -> Step {
    let (comment, doc) = Row::mine(change, id).await?;
    let Some(deleted_at) = comment.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, &doc).await?;
    comment.set_deleted(change, None).await?;
    change.created(RecordKey::DocComment { id }, doc.scope()?);
    if comment.part.is_some() {
        doc.note(change)?;
    }
    Ok(())
}
