//! Files of a task, and those of the comments on it.

use std::collections::{BTreeSet, HashMap, HashSet};

use inupm_protocol::{CommentId, File, FileId, RecordKey, Scope, TaskFile, TaskId, limits};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::{RESTORE_DAYS, TaskRow, comments::CommentRow};
use crate::{
    Result,
    files::FileRow,
    workspaces::{Change, Step, Stop, timestamp, visible},
};

/// Whether whoever changes something uploaded all of these for a task or a
/// request for approval, and none of them belongs to one yet.
pub async fn are_new(change: &mut Change<'_>, files: &[i64]) -> Result<bool> {
    let new = "
        SELECT count(*) = cardinality($3::bigint[]) FROM files f
        WHERE f.workspace_id = $1 AND f.uploader_id = $2 AND f.id = ANY($3)
            AND f.ready_for = 'task'
            AND NOT EXISTS (SELECT 1 FROM task_files WHERE workspace_id = $1 AND file_id = f.id)
            AND NOT EXISTS (
                SELECT 1 FROM approval_files WHERE workspace_id = $1 AND file_id = f.id
            )
    ";
    let query = sqlx::query_scalar(new).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(files);
    Ok(query.fetch_one(&mut *change.conn).await?)
}

fn different(files: &[FileId]) -> Step<Vec<i64>> {
    let ids: Vec<_> = files.iter().copied().map(i64::from).collect();
    let is_twice = ids.iter().collect::<HashSet<_>>().len() < ids.len();
    if is_twice {
        return Err(Stop::INVALID);
    }
    Ok(ids)
}

/// Those that a new task begins with, and of which it only gets a copy, because
/// a living task that whoever makes it sees has them. The others must be new.
pub async fn check(change: &mut Change<'_>, files: &[FileId]) -> Step<Vec<(i64, bool)>> {
    let ids = different(files)?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let places = "
        SELECT DISTINCT h.file_id, t.project_id FROM task_files h
            JOIN tasks t ON t.workspace_id = h.workspace_id AND t.id = h.task_id
        WHERE h.workspace_id = $1 AND h.file_id = ANY($2) AND h.comment_id IS NULL
            AND h.removed_at IS NULL AND t.deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(places).bind(change.workspace_id());
    let rows = query.bind(&ids).fetch_all(&mut *change.conn).await?;
    let mut places = Vec::new();
    for (file, project) in rows {
        let id = project.try_into()?;
        places.push((file, Scope::Project { id }));
    }
    let scopes: BTreeSet<_> = places.iter().map(|it| it.1).collect();
    let visible = visible(change.conn, change.workspace, &[change.me], Some(&scopes)).await?;
    let seen = places
        .iter()
        .filter(|(_, scope)| visible.sees(change.me, *scope));
    let known: HashSet<_> = seen.map(|(file, _)| *file).collect();
    let new = ids.iter().copied().filter(|it| !known.contains(it));
    if !are_new(change, &new.collect::<Vec<_>>()).await? {
        return Err(Stop::UNAVAILABLE);
    }
    if ids.len() > limits::TASK_FILES {
        return Err(Stop::FULL);
    }
    let files = ids.into_iter().map(|it| (it, known.contains(&it)));
    Ok(files.collect())
}

/// Puts files behind those that are there, without looking at anything.
pub async fn attach(
    change: &mut Change<'_>,
    task: i64,
    comment: Option<CommentId>,
    files: &[(i64, bool)],
) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let insert = "
        INSERT INTO task_files
            (workspace_id, task_id, file_id, comment_id, place, added_by, added_at, is_copy)
        SELECT $1, $2, file, $3, last.place + nth, $4, $5, is_copy
        FROM unnest($6::bigint[], $7::boolean[]) WITH ORDINALITY AS new (file, is_copy, nth), (
            SELECT coalesce(max(place), -1) AS place FROM task_files
            WHERE workspace_id = $1 AND task_id = $2 AND comment_id IS NOT DISTINCT FROM $3
        ) AS last
    ";
    let (ids, are_copies): (Vec<_>, Vec<_>) = files.iter().copied().unzip();
    let query = sqlx::query(insert).bind(change.workspace_id()).bind(task);
    let query = query
        .bind(comment.map(i64::from))
        .bind(i64::from(change.me));
    let query = query.bind(change.now).bind(ids).bind(are_copies);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

async fn has_room(change: &mut Change<'_>, task: i64, more: usize) -> Step {
    let count = "
        SELECT count(*) FROM task_files
        WHERE workspace_id = $1 AND task_id = $2 AND comment_id IS NULL AND removed_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(count).bind(change.workspace_id());
    let count = query.bind(task).fetch_one(&mut *change.conn).await?;
    let has_room = usize::try_from(count).is_ok_and(|it| it + more <= limits::TASK_FILES);
    has_room.then_some(()).ok_or(Stop::FULL)
}

pub async fn add(change: &mut Change<'_>, id: TaskId, files: &[FileId]) -> Step {
    let ids = different(files)?;
    if ids.is_empty() {
        return Err(Stop::INVALID);
    }
    let (task, _) = TaskRow::living(change, id).await?;
    if !are_new(change, &ids).await? {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, task.id, ids.len()).await?;
    let files: Vec<_> = ids.into_iter().map(|it| (it, false)).collect();
    attach(change, task.id, None, &files).await?;
    Ok(task.note(change)?)
}

/// A file on a task that whoever changes something may take away: every one of
/// the task itself, and of its comments those of their own.
struct Held {
    task: TaskRow,
    comment: Option<CommentRow>,
    removed_at: Option<OffsetDateTime>,
}

impl Held {
    async fn find(change: &mut Change<'_>, task: TaskId, file: FileId) -> Step<Self> {
        let (task, _) = TaskRow::seen(change, task).await?;
        let find = "
            SELECT comment_id, removed_at FROM task_files
            WHERE workspace_id = $1 AND task_id = $2 AND file_id = $3
        ";
        let query = sqlx::query_as::<_, (Option<i64>, Option<OffsetDateTime>)>(find);
        let query = query.bind(change.workspace_id()).bind(task.id);
        let query = query.bind(i64::from(file));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let (comment, removed_at) = found.ok_or(Stop::UNAVAILABLE)?;
        let comment = if let Some(id) = comment {
            let (comment, _) = CommentRow::mine(change, id.try_into()?).await?;
            if comment.deleted_at.is_some() {
                return Err(Stop::UNAVAILABLE);
            }
            Some(comment)
        } else {
            TaskRow::living(change, task.task()?).await?;
            None
        };
        Ok(Self {
            task,
            comment,
            removed_at,
        })
    }

    async fn set_removed(
        &self,
        change: &mut Change<'_>,
        file: FileId,
        at: Option<OffsetDateTime>,
    ) -> Step {
        let update = "
            UPDATE task_files SET removed_at = $4
            WHERE workspace_id = $1 AND task_id = $2 AND file_id = $3
        ";
        let query = sqlx::query(update).bind(change.workspace_id());
        let query = query.bind(self.task.id).bind(i64::from(file)).bind(at);
        query.execute(&mut *change.conn).await?;
        let Some(comment) = &self.comment else {
            return Ok(self.task.note(change)?);
        };
        let names = "
            UPDATE comments SET file_names = (
                SELECT coalesce(string_agg(f.name, E'\\n' ORDER BY h.place), '')
                FROM task_files h JOIN files f ON f.workspace_id = $1 AND f.id = h.file_id
                WHERE h.workspace_id = $1 AND h.comment_id = $2 AND h.removed_at IS NULL
            )
            WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query(names).bind(change.workspace_id());
        query.bind(comment.id).execute(&mut *change.conn).await?;
        let id = comment.id.try_into()?;
        change.changed(RecordKey::Comment { id }, self.task.scope()?);
        Ok(())
    }
}

pub async fn remove(change: &mut Change<'_>, task: TaskId, file: FileId) -> Step {
    let held = Held::find(change, task, file).await?;
    if held.removed_at.is_some() {
        return Ok(());
    }
    if let Some(comment) = &held.comment
        && comment.body.is_empty()
    {
        let others = "
            SELECT EXISTS (
                SELECT 1 FROM task_files
                WHERE workspace_id = $1 AND comment_id = $2 AND file_id <> $3
                    AND removed_at IS NULL
            )
        ";
        let query = sqlx::query_scalar(others).bind(change.workspace_id());
        let query = query.bind(comment.id).bind(i64::from(file));
        if !query.fetch_one(&mut *change.conn).await? {
            return Err(Stop::UNAVAILABLE);
        }
    }
    let now = change.now;
    held.set_removed(change, file, Some(now)).await
}

pub async fn restore(change: &mut Change<'_>, task: TaskId, file: FileId) -> Step {
    let held = Held::find(change, task, file).await?;
    let Some(removed_at) = held.removed_at else {
        return Ok(());
    };
    if change.now - removed_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    if held.comment.is_none() {
        has_room(change, held.task.id, 1).await?;
    }
    held.set_removed(change, file, None).await
}

#[derive(FromRow)]
struct Row {
    /// The task or the comment that has it.
    holder: i64,
    added_by: i64,
    added_at: OffsetDateTime,
    #[sqlx(flatten)]
    file: FileRow,
}

/// The files of each of these tasks itself, in their order.
pub async fn of_tasks(
    conn: &mut PgConnection,
    workspace: i64,
    tasks: &[i64],
) -> Result<Vec<(i64, TaskFile)>> {
    let query = "
        SELECT h.task_id AS holder, h.added_by, h.added_at, f.id, f.name, f.size, f.width,
            f.height
        FROM task_files h JOIN files f ON f.workspace_id = h.workspace_id AND f.id = h.file_id
        WHERE h.workspace_id = $1 AND h.task_id = ANY($2) AND h.comment_id IS NULL
            AND h.removed_at IS NULL
        ORDER BY h.place
    ";
    let query = sqlx::query_as::<_, Row>(query).bind(workspace);
    let rows = query.bind(tasks).fetch_all(conn).await?.into_iter();
    let files = rows.map(|row| {
        let file = TaskFile {
            file: row.file.try_into()?,
            by: row.added_by.try_into()?,
            at: timestamp(row.added_at),
        };
        Ok((row.holder, file))
    });
    files.collect()
}

pub async fn of_comments(
    conn: &mut PgConnection,
    workspace: i64,
    comments: &[i64],
) -> Result<HashMap<i64, Vec<File>>> {
    let query = "
        SELECT h.comment_id AS holder, h.added_by, h.added_at, f.id, f.name, f.size, f.width,
            f.height
        FROM task_files h JOIN files f ON f.workspace_id = h.workspace_id AND f.id = h.file_id
        WHERE h.workspace_id = $1 AND h.comment_id = ANY($2) AND h.removed_at IS NULL
        ORDER BY h.place
    ";
    let query = sqlx::query_as::<_, Row>(query).bind(workspace);
    let mut files = HashMap::<_, Vec<_>>::new();
    for row in query.bind(comments).fetch_all(conn).await? {
        let of = files.entry(row.holder).or_default();
        of.push(row.file.try_into()?);
    }
    Ok(files)
}
