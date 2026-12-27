//! What people say about a task. It follows its task, so whoever sees the
//! project of that one sees it.

use std::collections::HashMap;

use inupm_protocol::{
    Comment, CommentId, CommentStretch, Emoji, NewComment, Position, Reaction, RecordKey, TaskId,
    WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::{RESTORE_DAYS, TaskRow, files};
use crate::{
    Result, chat, files as uploads,
    inbox::{self, Felt, Words},
    workspaces::{Change, Step, Stop, timestamp},
};

/// A comment as commands look at it.
#[derive(FromRow)]
pub struct CommentRow {
    pub id: i64,
    task_id: i64,
    author_id: i64,
    pub body: String,
    file_names: String,
    pub deleted_at: Option<OffsetDateTime>,
}

impl CommentRow {
    /// Also a deleted one, but on a task that is there, in a project where
    /// whoever changes something may work.
    async fn find(change: &mut Change<'_>, id: CommentId) -> Step<(Self, TaskRow)> {
        let find = "
            SELECT id, task_id, author_id, body, file_names, deleted_at FROM comments
            WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as::<_, Self>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let comment = found.ok_or(Stop::UNAVAILABLE)?;
        let (task, _) = TaskRow::living(change, comment.task_id.try_into()?).await?;
        Ok((comment, task))
    }

    /// The same, written by whoever changes something.
    pub async fn mine(change: &mut Change<'_>, id: CommentId) -> Step<(Self, TaskRow)> {
        let found = Self::find(change, id).await?;
        let is_mine = found.0.author_id == i64::from(change.me);
        is_mine.then_some(found).ok_or(Stop::UNAVAILABLE)
    }
}

/// Whether something can be said, empty only together with something else.
fn is_body(body: &str, has_more: bool) -> bool {
    limits::fits(body, limits::COMMENT) && (has_more || !body.is_empty())
}

fn has_room(task: &TaskRow) -> Step {
    let has_room = usize::try_from(task.comment_count).is_ok_and(|it| it < limits::COMMENTS);
    has_room.then_some(()).ok_or(Stop::FULL)
}

pub async fn add(change: &mut Change<'_>, new: &NewComment) -> Step {
    let id = new.id;
    let body = limits::clean_text(&new.body);
    if !is_body(body, !new.files.is_empty())
        || !uploads::is_list(&new.files)
        || new.answers == Some(id)
    {
        return Err(Stop::INVALID);
    }
    let (task, _) = TaskRow::living(change, new.task).await?;
    let is_possible = "
        SELECT NOT EXISTS (SELECT 1 FROM comments WHERE workspace_id = $1 AND id = $2)
            AND ($4::bigint IS NULL OR EXISTS (
                SELECT 1 FROM comments
                WHERE workspace_id = $1 AND id = $4 AND task_id = $3 AND deleted_at IS NULL
            ))
    ";
    let query = sqlx::query_scalar(is_possible).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(task.id);
    let query = query.bind(new.answers.map(i64::from));
    let is_possible: bool = query.fetch_one(&mut *change.conn).await?;
    let own: Vec<_> = new.files.iter().copied().map(i64::from).collect();
    if !is_possible || !files::are_new(change, &own).await? {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(&task)?;
    let insert = "
        WITH place AS (
            UPDATE tasks SET last_comment = last_comment + 1 WHERE workspace_id = $1 AND id = $2
            RETURNING last_comment
        )
        INSERT INTO comments
            (workspace_id, id, task_id, position, author_id, sent_at, body, answers_id, file_names)
        SELECT $1, $3, $2, last_comment, $4, $5, $6, $7, (
            SELECT coalesce(string_agg(f.name, E'\\n' ORDER BY nth), '')
            FROM unnest($8::bigint[]) WITH ORDINALITY AS it (id, nth)
                JOIN files f ON f.workspace_id = $1 AND f.id = it.id
        )
        FROM place
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(task.id).bind(i64::from(id));
    let query = query.bind(i64::from(change.me)).bind(change.now);
    let query = query.bind(body).bind(new.answers.map(i64::from));
    query.bind(&own).execute(&mut *change.conn).await?;
    let own: Vec<_> = own.into_iter().map(|it| (it, false)).collect();
    files::attach(change, task.id, Some(id), &own).await?;
    change.created(RecordKey::Comment { id }, task.scope()?);
    task.note(change)?;
    let words = Words {
        body,
        is_edit: false,
    };
    let place = (new.task, task.project_id.try_into()?);
    Ok(inbox::commented(change, id, place, new.answers, words).await?)
}

pub async fn edit(change: &mut Change<'_>, id: CommentId, body: &str) -> Step {
    let body = limits::clean_text(body);
    if !is_body(body, true) {
        return Err(Stop::INVALID);
    }
    let (comment, task) = CommentRow::mine(change, id).await?;
    if comment.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    // Only its author gets this far, who knows what is in it.
    if body.is_empty() && comment.file_names.is_empty() {
        return Err(Stop::INVALID);
    }
    if comment.body == body {
        return Ok(());
    }
    let update = "
        UPDATE comments SET body = $3, is_edited = true WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(comment.id).bind(body);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Comment { id }, task.scope()?);
    let words = Words {
        body,
        is_edit: true,
    };
    let place = (task.task()?, task.project_id.try_into()?);
    Ok(inbox::commented(change, id, place, None, words).await?)
}

async fn set_deleted(change: &mut Change<'_>, id: i64, at: Option<OffsetDateTime>) -> Result<()> {
    // A trigger counts the living ones.
    let update = "UPDATE comments SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(id);
    query.bind(at).execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: CommentId) -> Step {
    let (comment, task) = CommentRow::mine(change, id).await?;
    if comment.deleted_at.is_some() {
        return Ok(());
    }
    let now = change.now;
    set_deleted(change, comment.id, Some(now)).await?;
    change.removed(RecordKey::Comment { id }, task.scope()?);
    Ok(task.note(change)?)
}

pub async fn restore(change: &mut Change<'_>, id: CommentId) -> Step {
    let (comment, task) = CommentRow::mine(change, id).await?;
    let Some(deleted_at) = comment.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(&task)?;
    set_deleted(change, comment.id, None).await?;
    change.created(RecordKey::Comment { id }, task.scope()?);
    Ok(task.note(change)?)
}

pub async fn react(change: &mut Change<'_>, id: CommentId, emoji: &Emoji, is_on: bool) -> Step {
    let (emoji, custom) = chat::stored_emoji(emoji)?;
    let (comment, task) = CommentRow::find(change, id).await?;
    if comment.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    let done = if is_on {
        chat::check_emoji(change, custom).await?;
        let is_full = "
            SELECT count(DISTINCT emoji) >= $3 AND bool_and(emoji <> $4) FROM comment_reactions
            WHERE workspace_id = $1 AND comment_id = $2
        ";
        let query = sqlx::query_scalar::<_, Option<bool>>(is_full);
        let query = query.bind(change.workspace_id()).bind(comment.id);
        let query = query.bind(i64::try_from(limits::REACTIONS)?).bind(&emoji);
        if query.fetch_one(&mut *change.conn).await? == Some(true) {
            return Err(Stop::FULL);
        }
        let insert = "
            INSERT INTO comment_reactions
                (workspace_id, comment_id, member_id, emoji, at, custom_id)
            VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING
        ";
        let query = sqlx::query(insert).bind(change.workspace_id());
        let query = query.bind(comment.id).bind(i64::from(change.me));
        let query = query.bind(&emoji).bind(change.now).bind(custom);
        query.execute(&mut *change.conn).await?
    } else {
        let delete = "
            DELETE FROM comment_reactions
            WHERE workspace_id = $1 AND comment_id = $2 AND member_id = $3 AND emoji = $4
        ";
        let query = sqlx::query(delete).bind(change.workspace_id());
        let query = query.bind(comment.id).bind(i64::from(change.me));
        query.bind(&emoji).execute(&mut *change.conn).await?
    };
    if done.rows_affected() > 0 {
        change.changed(RecordKey::Comment { id }, task.scope()?);
        // Whether nobody else had to do with it can be different now.
        task.note(change)?;
        let felt = Felt::Comment(task.task()?, id);
        inbox::reacted(change, felt, comment.author_id, task.scope()?, is_on).await?;
    }
    Ok(())
}

#[derive(FromRow)]
struct Row {
    id: i64,
    task_id: i64,
    project_id: i64,
    position: i64,
    author_id: i64,
    sent_at: OffsetDateTime,
    body: String,
    is_edited: bool,
    answers_id: Option<i64>,
}

/// Those of these comments that are there, on tasks that are there, in the order
/// of each task.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: &[i64],
) -> Result<Vec<Comment>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let workspace = i64::from(workspace);
    let query = "
        SELECT c.id, c.task_id, t.project_id, c.position, c.author_id, c.sent_at, c.body,
            c.is_edited, c.answers_id
        FROM comments c JOIN tasks t ON t.workspace_id = c.workspace_id AND t.id = c.task_id
        WHERE c.workspace_id = $1 AND c.id = ANY($2) AND c.deleted_at IS NULL
            AND t.deleted_at IS NULL
        ORDER BY c.task_id, c.position
    ";
    let query = sqlx::query_as::<_, Row>(query).bind(workspace);
    let rows = query.bind(ids).fetch_all(&mut *conn).await?;
    let mut files = files::of_comments(conn, workspace, ids).await?;
    let mut reactions = load_reactions(conn, workspace, ids).await?;
    let comments = rows.into_iter().map(|row| {
        Ok(Comment {
            id: row.id.try_into()?,
            task: row.task_id.try_into()?,
            project: row.project_id.try_into()?,
            position: Position(row.position.try_into()?),
            author: row.author_id.try_into()?,
            at: timestamp(row.sent_at),
            body: row.body,
            is_edited: row.is_edited,
            answers: row.answers_id.map(TryInto::try_into).transpose()?,
            files: files.remove(&row.id).unwrap_or_default(),
            reactions: reactions.remove(&row.id).unwrap_or_default(),
        })
    });
    comments.collect()
}

async fn load_reactions(
    conn: &mut PgConnection,
    workspace: i64,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<Reaction>>> {
    let query = "
        SELECT comment_id, emoji, custom_id, array_agg(member_id ORDER BY at, member_id)
        FROM comment_reactions WHERE workspace_id = $1 AND comment_id = ANY($2)
        GROUP BY comment_id, emoji, custom_id ORDER BY comment_id, min(at), emoji
    ";
    let query = sqlx::query_as::<_, (i64, String, Option<i64>, Vec<i64>)>(query);
    let query = query.bind(workspace).bind(ids);
    let mut reactions = HashMap::<_, Vec<_>>::new();
    for (comment, stored, custom, by) in query.fetch_all(conn).await? {
        let of = reactions.entry(comment).or_default();
        of.push(chat::reaction(&stored, custom, by)?);
    }
    Ok(reactions)
}

/// The last living comments on a task, or those right before a position, and
/// from where on they are all there is.
pub async fn page(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    task: TaskId,
    before: Option<Position>,
) -> Result<(Vec<i64>, CommentStretch)> {
    let page = "
        SELECT id, position, octet_length(body) FROM comments
        WHERE workspace_id = $1 AND task_id = $2 AND deleted_at IS NULL
            AND ($3::bigint IS NULL OR position < $3)
        ORDER BY position DESC LIMIT $4
    ";
    let before = before.map(|it| i64::try_from(it.0).unwrap_or(i64::MAX));
    let query = sqlx::query_as::<_, (i64, i64, i32)>(page).bind(i64::from(workspace));
    let query = query.bind(i64::from(task)).bind(before);
    let rows = query.bind(i64::try_from(limits::PAGE + 1)?);
    let mut rows = rows.fetch_all(conn).await?;
    let mut bytes = 0;
    let mut fits = rows.len().min(limits::PAGE);
    for (nth, (.., more)) in rows.iter().take(fits).enumerate() {
        bytes += usize::try_from(*more)?;
        if bytes > limits::PAGE_BYTES {
            fits = nth + 1;
            break;
        }
    }
    let is_all = fits == rows.len();
    rows.truncate(fits);
    let first = rows.last().filter(|_| !is_all).map_or(1, |it| it.1);
    let from = Position(first.try_into()?);
    let ids = rows.into_iter().map(|it| it.0).collect();
    Ok((ids, CommentStretch { task, from }))
}
