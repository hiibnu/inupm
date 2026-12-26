//! Taking a file out of a message, and putting it back.

use inupm_protocol::{FileId, MessageId, RecordKey};
use time::OffsetDateTime;

use super::{
    Head,
    messages::{RESTORE_DAYS, find_mine},
};
use crate::workspaces::{Change, Step, Stop};

pub async fn remove_file(change: &mut Change<'_>, message: MessageId, file: FileId) -> Step {
    let (head, removed_at) = find(change, message, file).await?;
    if removed_at.is_some() {
        return Ok(());
    }
    let others = "
        SELECT EXISTS (
            SELECT 1 FROM message_files
            WHERE workspace_id = $1 AND message_id = $2 AND file_id <> $3 AND NOT is_quoted
                AND removed_at IS NULL
        )
    ";
    let query = sqlx::query_scalar(others).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(message)).bind(i64::from(file));
    let has_others: bool = query.fetch_one(&mut *change.conn).await?;
    if !has_others && !head.says_more_than_files() {
        return Err(Stop::UNAVAILABLE);
    }
    let now = change.now;
    set_removed(change, message, file, Some(now)).await?;
    change.changed(RecordKey::Message { id: message }, head.scope()?);
    Ok(())
}

pub async fn restore_file(change: &mut Change<'_>, message: MessageId, file: FileId) -> Step {
    let (head, removed_at) = find(change, message, file).await?;
    let Some(removed_at) = removed_at else {
        return Ok(());
    };
    if change.now - removed_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    set_removed(change, message, file, None).await?;
    change.changed(RecordKey::Message { id: message }, head.scope()?);
    Ok(())
}

/// One of the files that whoever changes something put into a message of
/// theirs, and since when it is out of it.
async fn find(
    change: &mut Change<'_>,
    message: MessageId,
    file: FileId,
) -> Step<(Head, Option<OffsetDateTime>)> {
    let head = find_mine(change, message).await?;
    if head.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    let find = "
        SELECT removed_at FROM message_files
        WHERE workspace_id = $1 AND message_id = $2 AND file_id = $3 AND NOT is_quoted
    ";
    let query = sqlx::query_scalar(find).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(message)).bind(i64::from(file));
    let found = query.fetch_optional(&mut *change.conn).await?;
    Ok((head, found.ok_or(Stop::UNAVAILABLE)?))
}

async fn set_removed(
    change: &mut Change<'_>,
    message: MessageId,
    file: FileId,
    at: Option<OffsetDateTime>,
) -> Step {
    let update = "
        UPDATE message_files SET removed_at = $4
        WHERE workspace_id = $1 AND message_id = $2 AND file_id = $3
    ";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(message)).bind(i64::from(file));
    query.bind(at).execute(&mut *change.conn).await?;
    let names = "
        UPDATE messages SET file_names = (
            SELECT coalesce(string_agg(f.name, E'\\n' ORDER BY h.is_quoted, h.place), '')
            FROM message_files h JOIN files f ON f.workspace_id = $1 AND f.id = h.file_id
            WHERE h.workspace_id = $1 AND h.message_id = $2 AND h.removed_at IS NULL
        )
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(names).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(message));
    query.execute(&mut *change.conn).await?;
    Ok(())
}
