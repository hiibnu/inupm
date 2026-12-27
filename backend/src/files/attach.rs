//! Which files a message brings.

use std::collections::{HashMap, HashSet};

use inupm_protocol::{File, FileId, MessageId, WorkspaceId, limits};
use sqlx::{FromRow, PgConnection};

use super::FileRow;
use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

/// The files of a message that is about to be sent.
#[derive(Default)]
pub struct Attached {
    own: Vec<i64>,
    quoted: Vec<i64>,
    /// Of all of them, one in a line.
    pub names: String,
}

/// Whether they can be sent. Must come before the message is written, which
/// needs their names.
pub async fn check(change: &mut Change<'_>, own: &[FileId], quoted: Vec<i64>) -> Step<Attached> {
    if own.is_empty() && quoted.is_empty() {
        return Ok(Attached::default());
    }
    let own: Vec<_> = own.iter().copied().map(i64::from).collect();
    let free = "
        SELECT count(*) = cardinality($3::bigint[]) FROM files f
        WHERE f.workspace_id = $1 AND f.uploader_id = $2 AND f.id = ANY($3)
            AND f.ready_for = 'message'
            AND NOT EXISTS (
                SELECT 1 FROM message_files WHERE workspace_id = $1 AND file_id = f.id
            )
            AND NOT EXISTS (
                SELECT 1 FROM scheduled_files WHERE workspace_id = $1 AND file_id = f.id
            )
    ";
    let query = sqlx::query_scalar(free).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(change.me)).bind(&own);
    if !query.fetch_one(&mut *change.conn).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let names = "
        SELECT coalesce(string_agg(f.name, E'\\n' ORDER BY nth), '')
        FROM unnest($2::bigint[] || $3::bigint[]) WITH ORDINALITY AS it (id, nth)
        JOIN files f ON f.workspace_id = $1 AND f.id = it.id
    ";
    let query = sqlx::query_scalar(names).bind(i64::from(change.workspace));
    let query = query.bind(&own).bind(&quoted);
    let names = query.fetch_one(&mut *change.conn).await?;
    Ok(Attached { own, quoted, names })
}

/// Ties them to the message, which must be there by now.
pub async fn attach(change: &mut Change<'_>, message: MessageId, files: &Attached) -> Step {
    let insert = "
        INSERT INTO message_files (workspace_id, message_id, file_id, place, is_quoted)
        SELECT $1, $2, id, nth - 1, $4 FROM unnest($3::bigint[]) WITH ORDINALITY AS it (id, nth)
    ";
    for (ids, is_quoted) in [(&files.own, false), (&files.quoted, true)] {
        if !ids.is_empty() {
            let query = sqlx::query(insert).bind(i64::from(change.workspace));
            let query = query.bind(i64::from(message)).bind(ids).bind(is_quoted);
            query.execute(&mut *change.conn).await?;
        }
    }
    Ok(())
}

/// Ties these files, which must have been checked, to a message that waits.
pub async fn keep_waiting(change: &mut Change<'_>, message: MessageId, files: &[FileId]) -> Step {
    let insert = "
        INSERT INTO scheduled_files (workspace_id, scheduled_id, file_id, place)
        SELECT $1, $2, id, nth - 1 FROM unnest($3::bigint[]) WITH ORDINALITY AS it (id, nth)
    ";
    let files: Vec<_> = files.iter().copied().map(i64::from).collect();
    if !files.is_empty() {
        let query = sqlx::query(insert).bind(change.workspace_id());
        let query = query.bind(i64::from(message)).bind(files);
        query.execute(&mut *change.conn).await?;
    }
    Ok(())
}

/// The files that wait with a message, in their order.
pub async fn waiting(change: &mut Change<'_>, message: MessageId) -> Result<Vec<FileId>> {
    let files = "
        SELECT file_id FROM scheduled_files
        WHERE workspace_id = $1 AND scheduled_id = $2 ORDER BY place
    ";
    let query = sqlx::query_scalar::<_, i64>(files).bind(change.workspace_id());
    let query = query.bind(i64::from(message));
    let files = query.fetch_all(&mut *change.conn).await?.into_iter();
    Ok(files.map(FileId::try_from).collect::<Result<_, _>>()?)
}

/// The files of each of these messages that wait.
pub async fn of_waiting(
    conn: &mut PgConnection,
    workspace: i64,
    messages: &[i64],
) -> Result<HashMap<i64, Vec<File>>> {
    let query = "
        SELECT h.scheduled_id AS message_id, false AS is_quoted, f.id, f.name, f.size, f.width,
            f.height
        FROM scheduled_files h
            JOIN files f ON f.workspace_id = h.workspace_id AND f.id = h.file_id
        WHERE h.workspace_id = $1 AND h.scheduled_id = ANY($2)
        ORDER BY h.scheduled_id, h.place
    ";
    let query = sqlx::query_as::<_, Row>(query).bind(workspace);
    let mut files = HashMap::<_, Vec<File>>::new();
    for row in query.bind(messages).fetch_all(conn).await? {
        let of = files.entry(row.message_id).or_default();
        of.push(row.file.try_into()?);
    }
    Ok(files)
}

/// What goes along if this message is passed on, in order: the files of its
/// quote if it has one, and otherwise its own.
pub async fn passed_on(change: &mut Change<'_>, message: MessageId) -> Step<Vec<i64>> {
    let files = "
        SELECT h.file_id FROM message_files h
        JOIN messages m ON m.workspace_id = h.workspace_id AND m.id = h.message_id
        WHERE h.workspace_id = $1 AND h.message_id = $2 AND h.removed_at IS NULL
            AND h.is_quoted = (m.quote_author_id IS NOT NULL)
        ORDER BY h.place
    ";
    let query = sqlx::query_scalar(files).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(message));
    Ok(query.fetch_all(&mut *change.conn).await?)
}

#[derive(FromRow)]
struct Row {
    message_id: i64,
    is_quoted: bool,
    #[sqlx(flatten)]
    file: FileRow,
}

/// The files of each of these messages: its own, and those of its quote.
pub async fn of_messages(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    messages: &[i64],
) -> Result<HashMap<i64, [Vec<File>; 2]>> {
    let query = "
        SELECT h.message_id, h.is_quoted, f.id, f.name, f.size, f.width, f.height
        FROM message_files h JOIN files f ON f.workspace_id = h.workspace_id AND f.id = h.file_id
        WHERE h.workspace_id = $1 AND h.message_id = ANY($2) AND h.removed_at IS NULL
        ORDER BY h.message_id, h.place
    ";
    let query = sqlx::query_as::<_, Row>(query).bind(i64::from(workspace));
    let mut files = HashMap::<_, [Vec<File>; 2]>::new();
    for row in query.bind(messages).fetch_all(conn).await? {
        let of = files.entry(row.message_id).or_default();
        of[usize::from(row.is_quoted)].push(row.file.try_into()?);
    }
    Ok(files)
}

/// Whether a list of files makes sense, whatever the workspace holds.
pub fn is_list(files: &[FileId]) -> bool {
    let different: HashSet<_> = files.iter().collect();
    files.len() <= limits::FILES && different.len() == files.len()
}
