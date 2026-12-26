//! The emoji that a workspace made itself.

use inupm_domain::{Permission, emoji_name};
use inupm_protocol::{CustomEmoji, EmojiId, FileId, Record, RecordKey, Scope, WorkspaceId, limits};
use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};

use super::{Change, Step, Stop, managing::may};
use crate::Result;

/// How long a deleted one can come back.
const RESTORE_DAYS: Duration = Duration::days(30);
/// With the deleted ones, which everyone gets as well.
const KEPT: usize = 2 * limits::EMOJI;

pub async fn add(change: &mut Change<'_>, id: EmojiId, name: &str, file: FileId) -> Step {
    if name.is_empty() || emoji_name(name) != name || !limits::fits(name, limits::EMOJI_NAME) {
        return Err(Stop::INVALID);
    }
    check_right(change)?;
    let is_possible = "
        SELECT NOT EXISTS (SELECT 1 FROM emoji WHERE workspace_id = $1 AND id = $2)
            AND NOT EXISTS (SELECT 1 FROM emoji WHERE workspace_id = $1 AND file_id = $3)
            AND EXISTS (
                SELECT 1 FROM files
                WHERE workspace_id = $1 AND id = $3 AND uploader_id = $4 AND ready_for = 'emoji'
            )
    ";
    let query = sqlx::query_scalar(is_possible).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(file));
    let query = query.bind(i64::from(change.me));
    if !query.fetch_one(&mut *change.conn).await? {
        return Err(Stop::UNAVAILABLE);
    }
    check_room(change, name).await?;
    let kept = "SELECT count(*) FROM emoji WHERE workspace_id = $1";
    let query = sqlx::query_scalar::<_, i64>(kept).bind(i64::from(change.workspace));
    if usize::try_from(query.fetch_one(&mut *change.conn).await?)? >= KEPT {
        return Err(Stop::FULL);
    }
    let insert = "
        INSERT INTO emoji (workspace_id, id, name, file_id, added_by) VALUES ($1, $2, $3, $4, $5)
    ";
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(name).bind(i64::from(file));
    let query = query.bind(i64::from(change.me));
    query.execute(&mut *change.conn).await?;
    change.created(RecordKey::Emoji { id }, Scope::Workspace);
    Ok(())
}

/// It stays as a record for as long as it can come back or a reaction shows it.
pub async fn delete(change: &mut Change<'_>, id: EmojiId) -> Step {
    let (_, deleted_at) = find(change, id).await?;
    if deleted_at.is_none() {
        let now = change.now;
        set_deleted(change, id, Some(now)).await?;
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: EmojiId) -> Step {
    let (name, deleted_at) = find(change, id).await?;
    let Some(deleted_at) = deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    check_room(change, &name).await?;
    set_deleted(change, id, None).await
}

fn check_right(change: &Change<'_>) -> Step {
    let may = may(change.access, Permission::ManageEmoji);
    may.then_some(()).ok_or(Stop::UNAVAILABLE)
}

async fn find(change: &mut Change<'_>, id: EmojiId) -> Step<(String, Option<OffsetDateTime>)> {
    check_right(change)?;
    let find = "SELECT name, deleted_at FROM emoji WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query_as(find).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id));
    let found = query.fetch_optional(&mut *change.conn).await?;
    found.ok_or(Stop::UNAVAILABLE)
}

/// Must come last, because everyone sees all emoji and so may know why.
async fn check_room(change: &mut Change<'_>, name: &str) -> Step {
    let others = "
        SELECT count(*), coalesce(bool_or(name = $2), false) FROM emoji
        WHERE workspace_id = $1 AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, bool)>(others).bind(i64::from(change.workspace));
    let (count, is_taken) = query.bind(name).fetch_one(&mut *change.conn).await?;
    if is_taken {
        return Err(Stop::TAKEN);
    }
    if usize::try_from(count)? >= limits::EMOJI {
        return Err(Stop::FULL);
    }
    Ok(())
}

async fn set_deleted(change: &mut Change<'_>, id: EmojiId, at: Option<OffsetDateTime>) -> Step {
    let update = "UPDATE emoji SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(at);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Emoji { id }, Scope::Workspace);
    Ok(())
}

/// All of them, or only some.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    emoji: Option<&[i64]>,
) -> Result<Vec<Record>> {
    if emoji.is_some_and(<[_]>::is_empty) {
        return Ok(Vec::new());
    }
    let query = "
        SELECT id, name, file_id, added_by, deleted_at IS NOT NULL FROM emoji
        WHERE workspace_id = $1 AND ($2::bigint[] IS NULL OR id = ANY($2))
    ";
    let query = sqlx::query_as::<_, (i64, String, i64, i64, bool)>(query);
    let query = query.bind(i64::from(workspace)).bind(emoji);
    let rows = query.fetch_all(conn).await?;
    rows.into_iter()
        .map(|(id, name, file, by, is_deleted)| {
            Ok(Record::Emoji(CustomEmoji {
                id: id.try_into()?,
                name,
                file: file.try_into()?,
                by: by.try_into()?,
                is_deleted,
            }))
        })
        .collect()
}
