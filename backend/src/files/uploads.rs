//! A file on its way to the server, part by part.

use std::{future::poll_fn, pin::Pin, sync::Arc, time::Duration};

use axum::{
    body::{Body, Bytes, HttpBody as _},
    http::{HeaderMap, header},
};
use inupm_domain::{FileKind, Permission};
use inupm_protocol::{FileId, FilePurpose, FileState, NewFile, files, limits};
use sha2::{Digest as _, Sha256};
use sqlx::{FromRow, PgConnection};
use tokio::{
    sync::OwnedSemaphorePermit,
    time::{sleep, timeout},
};

use super::{depot::is_full, picture};
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    patience::Peer,
    workspaces::{access_of, lock, may},
};

/// Uploads of one member that have not ended.
const UNFINISHED: i64 = 20;
/// How long a part waits for a place, and when to try again without one.
const TURN: Duration = Duration::from_secs(10);
const LATER: u32 = 5;
/// Without a single byte of a part.
const SILENCE: Duration = Duration::from_mins(1);
/// For all of a part.
const WHOLE: Duration = Duration::from_mins(10);

#[derive(FromRow)]
struct Row {
    name: String,
    size: i64,
    purpose: String,
    is_finished: bool,
}

/// The one that this reader uploads, or did.
async fn find(conn: &mut PgConnection, reader: Reader, id: FileId) -> Result<Option<Row>> {
    let find = "
        SELECT name, size, purpose, finished_at IS NOT NULL AS is_finished FROM files
        WHERE workspace_id = $1 AND id = $2 AND uploader_id = $3
    ";
    let query = sqlx::query_as(find).bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(reader.member));
    Ok(query.fetch_optional(conn).await?)
}

/// Keeps room for a file, or says how far it is.
pub async fn begin(app: &App, reader: Reader, new: &NewFile) -> Result<FileState, Refused> {
    let most = match new.purpose {
        FilePurpose::Message | FilePurpose::Task => limits::FILE_BYTES,
        _ => limits::PICTURE_BYTES,
    };
    let purpose = match new.purpose {
        FilePurpose::Message => "message",
        FilePurpose::Photo => "photo",
        FilePurpose::Emoji => "emoji",
        FilePurpose::Task => "task",
        FilePurpose::Unknown => return Err(Refused::MALFORMED),
    };
    let is_name = !new.name.is_empty()
        && limits::clean_file_name(&new.name) == new.name
        && limits::fits(&new.name, limits::FILE_NAME);
    if !is_name || !(1..=most).contains(&new.size) {
        return Err(Refused::MALFORMED);
    }
    let size = i64::try_from(new.size)?;
    let has_room = app.depot.has_room(new.size).await;

    let Reader { workspace, member } = reader;
    let _turn = app.turn(workspace).await?;
    let mut tx = app.pool.begin().await?;
    lock(&mut tx, workspace)
        .await?
        .ok_or(Refused::Unavailable)?;
    let access = access_of(&mut tx, reader)
        .await?
        .ok_or(Refused::Unavailable)?;
    if new.purpose == FilePurpose::Emoji && !may(access, Permission::ManageEmoji) {
        return Err(Refused::Unavailable);
    }

    if let Some(known) = find(&mut tx, reader, new.id).await? {
        if (&*known.name, known.size, &*known.purpose) != (&*new.name, size, purpose) {
            return Err(Refused::Changed);
        }
        let used = "UPDATE files SET unused_at = NULL WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query(used).bind(i64::from(workspace));
        query.bind(i64::from(new.id)).execute(&mut *tx).await?;
        let state = state_of(&mut tx, reader, new.id, &known).await?;
        tx.commit().await?;
        return Ok(state);
    }

    let taken = "SELECT 1 FROM files WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(taken).bind(i64::from(workspace));
    let query = query.bind(i64::from(new.id));
    if query.fetch_optional(&mut *tx).await?.is_some() {
        return Err(Refused::Unavailable);
    }
    let open = "
        SELECT count(*) FROM files
        WHERE workspace_id = $1 AND uploader_id = $2 AND finished_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(open).bind(i64::from(workspace));
    let open = query.bind(i64::from(member)).fetch_one(&mut *tx).await?;
    if open >= UNFINISHED {
        return Err(Refused::TooMany(None));
    }
    let used = "SELECT used_bytes FROM file_storage WHERE workspace_id = $1";
    let query = sqlx::query_scalar::<_, i64>(used).bind(i64::from(workspace));
    let used = query.fetch_optional(&mut *tx).await?.unwrap_or(0);
    if u64::try_from(used)?.saturating_add(new.size) > app.depot.quota {
        return Err(Refused::OverQuota);
    }
    if !has_room {
        return Err(Refused::NoRoom);
    }
    let is_within = app.limits.uploads.take(reader, 1);
    is_within.map_err(|wait| Refused::TooMany(Some(wait)))?;
    let insert = "
        INSERT INTO files (workspace_id, id, uploader_id, purpose, name, size, kind)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
    ";
    let query = sqlx::query(insert).bind(i64::from(workspace));
    let query = query.bind(i64::from(new.id)).bind(i64::from(member));
    let query = query.bind(purpose).bind(&new.name).bind(size);
    let query = query.bind(kind(&new.name));
    query.execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(FileState {
        id: new.id,
        missing: all_parts(new.size)?,
    })
}

fn all_parts(size: u64) -> Result<Vec<u32>> {
    Ok((0..u32::try_from(files::parts(size))?).collect())
}

/// The word of the database.
fn kind(name: &str) -> &'static str {
    match FileKind::of(name) {
        FileKind::Picture => "picture",
        FileKind::Document => "document",
        FileKind::Sheet => "sheet",
        FileKind::Slides => "slides",
        FileKind::Media => "media",
        FileKind::Archive => "archive",
        FileKind::Other => "other",
    }
}

pub async fn state(app: &App, reader: Reader, id: FileId) -> Result<FileState, Refused> {
    let mut conn = app.pool.acquire().await?;
    let row = find(&mut conn, reader, id).await?;
    let row = row.ok_or(Refused::Unavailable)?;
    Ok(state_of(&mut conn, reader, id, &row).await?)
}

async fn state_of(
    conn: &mut PgConnection,
    reader: Reader,
    id: FileId,
    row: &Row,
) -> Result<FileState> {
    let mut missing = Vec::new();
    if !row.is_finished {
        let there = "SELECT number FROM file_parts WHERE workspace_id = $1 AND file_id = $2";
        let query = sqlx::query_scalar::<_, i32>(there).bind(i64::from(reader.workspace));
        let there = query.bind(i64::from(id)).fetch_all(conn).await?;
        missing = all_parts(row.size.try_into()?)?;
        missing.retain(|it| !there.iter().any(|there| u32::try_from(*there) == Ok(*it)));
    }
    Ok(FileState { id, missing })
}

/// Forgets an upload with its bytes, unless something uses the file already.
/// Must run to its end, or the bytes stay without counting for anyone until the
/// cleaning.
pub async fn cancel(app: &App, reader: Reader, id: FileId) -> Result<(), Refused> {
    let _turn = app.turn(reader.workspace).await?;
    let mut tx = app.pool.begin().await?;
    lock(&mut tx, reader.workspace).await?;
    let unused = "
        SELECT 1 FROM files f WHERE f.workspace_id = $1 AND f.id = $2 AND f.uploader_id = $3
            AND NOT EXISTS (
                SELECT 1 FROM message_files WHERE workspace_id = $1 AND file_id = f.id
            )
            AND NOT EXISTS (SELECT 1 FROM task_files WHERE workspace_id = $1 AND file_id = f.id)
            AND NOT EXISTS (
                SELECT 1 FROM approval_files WHERE workspace_id = $1 AND file_id = f.id
            )
            AND NOT EXISTS (SELECT 1 FROM members WHERE workspace_id = $1 AND photo_id = f.id)
            AND NOT EXISTS (SELECT 1 FROM emoji WHERE workspace_id = $1 AND file_id = f.id)
        FOR UPDATE
    ";
    let query = sqlx::query(unused).bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(reader.member));
    if query.fetch_optional(&mut *tx).await?.is_none() {
        return Ok(());
    }
    // Statements of their own, because a part that came just now is only seen
    // with the lock on the file.
    let condemn = "
        UPDATE blobs SET condemned_at = now() WHERE name IN (
            SELECT blob FROM file_parts WHERE workspace_id = $1 AND file_id = $2
        )
        RETURNING name
    ";
    let query = sqlx::query_scalar::<_, String>(condemn).bind(i64::from(reader.workspace));
    let names = query.bind(i64::from(id)).fetch_all(&mut *tx).await?;
    let delete = "DELETE FROM files WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(delete).bind(i64::from(reader.workspace));
    query.bind(i64::from(id)).execute(&mut *tx).await?;
    tx.commit().await?;
    for name in names {
        drop_object(app, &name).await;
    }
    Ok(())
}

/// Which part of which file someone sends.
#[derive(Clone, Copy)]
pub struct Part {
    pub reader: Reader,
    /// Whose session it is. The places are for a person, however many
    /// workspaces they have.
    pub account: i64,
    pub file: FileId,
    pub number: u32,
}

pub async fn put_part(
    app: &Arc<App>,
    part: Part,
    headers: &HeaderMap,
    mut body: Body,
    peer: &Peer,
) -> Result<FileState, Refused> {
    let _sends = peer.sends_much();
    let done = async {
        let done = take_part(app, part, headers, &mut body).await;
        // Whoever is still sending does not hear an answer, so what comes is
        // thrown away. How that ends changes nothing about the answer.
        read(&mut body, files::PART, |_| ()).await.ok();
        done
    };
    let done = timeout(WHOLE, done).await;
    done.unwrap_or(Err(Refused::MALFORMED))
}

async fn take_part(
    app: &Arc<App>,
    part: Part,
    headers: &HeaderMap,
    body: &mut Body,
) -> Result<FileState, Refused> {
    let Part {
        reader,
        file,
        number,
        account,
    } = part;
    let mut conn = app.pool.acquire().await?;
    let row = find(&mut conn, reader, file).await?;
    let row = row.ok_or(Refused::Unavailable)?;
    let size = files::part_size(row.size.try_into()?, number).ok_or(Refused::MALFORMED)?;
    let said = headers.get(header::CONTENT_LENGTH);
    let said = said.and_then(|it| it.to_str().ok()?.parse::<u64>().ok());
    let hash = headers
        .get(files::PART_HASH)
        .and_then(|it| hash_in(it.as_bytes()));
    let hash = hash
        .filter(|_| said == Some(size))
        .ok_or(Refused::MALFORMED)?;
    if let Some(there) = hash_of(&mut conn, part).await? {
        if there != hash {
            return Err(Refused::Changed);
        }
        return Ok(state_of(&mut conn, reader, file, &row).await?);
    }
    // Nobody waits for the network with a connection to the database.
    drop(conn);

    let places = place(app, account).await?;
    if !app.depot.take_room(size).await {
        return Err(Refused::NoRoom);
    }
    let mut bytes = Vec::with_capacity(usize::try_from(size)?);
    let mut found = Sha256::new();
    read(body, size, |more| {
        found.update(more);
        bytes.extend_from_slice(more);
    })
    .await?;
    if u64::try_from(bytes.len())? != size || found.finalize()[..] != hash {
        return Err(Refused::MALFORMED);
    }

    // To its end, because whoever hangs up now would leave bytes that count for
    // nobody.
    let work = app.clone();
    let kept = async move {
        let kept = keep(&work, part, &hash, bytes.into()).await;
        drop(places);
        kept
    };
    app.finish(kept).await
}

/// Writes the bytes of a part that arrived whole.
async fn keep(app: &App, part: Part, hash: &[u8; 32], bytes: Bytes) -> Result<FileState, Refused> {
    let size = i64::try_from(bytes.len())?;
    // The row comes first, so that no object is ever without one.
    let name = format!("{:016x}{:016x}", getrandom::u64()?, getrandom::u64()?);
    let insert = "INSERT INTO blobs (name, workspace_id, size) VALUES ($1, $2, $3)";
    let query = sqlx::query(insert).bind(&name);
    let query = query.bind(i64::from(part.reader.workspace));
    query.bind(size).execute(&app.pool).await?;
    let kept = match app.depot.put(&name, bytes.clone()).await {
        Ok(()) => count(app, part, hash, &name, &bytes).await,
        Err(error) if is_full(&error) => {
            tracing::warn!("the disk is full");
            Err(Refused::NoRoom)
        }
        Err(error) => Err(error.into()),
    };
    // After any other error nobody knows whether the part counts. The cleaning
    // finds out later.
    let is_of_use = match &kept {
        Ok((_, is_first)) => *is_first,
        Err(refused) => matches!(refused, Refused::Failed(_)),
    };
    if !is_of_use {
        drop_object(app, &name).await;
    }
    kept.map(|(state, _)| state)
}

async fn place(app: &App, account: i64) -> Result<[OwnedSemaphorePermit; 2], Refused> {
    let all = async {
        let own = app.traffic.parts.wait(account, TURN).await?;
        let shared = app.traffic.all_parts.wait((), TURN).await?;
        Ok::<_, Error>([own, shared])
    };
    let places = timeout(TURN, all).await.ok().and_then(Result::ok);
    places.ok_or(Refused::TooMany(Some(LATER)))
}

/// Gives the bytes away as they come. Fails with more than `most` of them.
async fn read(body: &mut Body, most: u64, mut take: impl FnMut(&[u8])) -> Result<(), Refused> {
    let mut left = most;
    loop {
        let frame = poll_fn(|it| Pin::new(&mut *body).poll_frame(it));
        let frame = tokio::select! {
            frame = frame => frame,
            () = sleep(SILENCE) => return Err(Refused::MALFORMED),
        };
        let Some(frame) = frame else {
            return Ok(());
        };
        let Ok(more) = frame.map_err(|_| Refused::MALFORMED)?.into_data() else {
            continue;
        };
        let length = u64::try_from(more.len())?;
        left = left.checked_sub(length).ok_or(Refused::MALFORMED)?;
        take(&more);
    }
}

/// From 64 lowercase hex digits.
fn hash_in(text: &[u8]) -> Option<[u8; 32]> {
    let digit = |it: u8| match it {
        b'0'..=b'9' => Some(it - b'0'),
        b'a'..=b'f' => Some(it - b'a' + 10),
        _ => None,
    };
    let mut hash = [0; 32];
    (text.len() == 64).then_some(())?;
    for (byte, [high, low]) in hash.iter_mut().zip(text.as_chunks::<2>().0) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(hash)
}

/// Of a part that is there.
async fn hash_of(conn: &mut PgConnection, part: Part) -> Result<Option<[u8; 32]>> {
    let there = "
        SELECT hash FROM file_parts WHERE workspace_id = $1 AND file_id = $2 AND number = $3
    ";
    let query = sqlx::query_scalar(there).bind(i64::from(part.reader.workspace));
    let query = query
        .bind(i64::from(part.file))
        .bind(i32::try_from(part.number)?);
    Ok(query.fetch_optional(conn).await?)
}

/// Lets a part count whose object is there, and ends the file with the last one.
/// Returns whether it was this object, and not one that came before it.
async fn count(
    app: &App,
    part: Part,
    hash: &[u8; 32],
    blob: &str,
    bytes: &Bytes,
) -> Result<(FileState, bool), Refused> {
    let Part {
        reader,
        file,
        number,
        ..
    } = part;
    let workspace = i64::from(reader.workspace);
    let mut tx = app.pool.begin().await?;
    // Two devices can send the last two parts at once. The second one waits here
    // and then sees the first.
    let lock = "SELECT 1 FROM files WHERE workspace_id = $1 AND id = $2 FOR UPDATE";
    let query = sqlx::query(lock).bind(workspace).bind(i64::from(file));
    query.execute(&mut *tx).await?;
    let row = find(&mut tx, reader, file).await?;
    let mut row = row.ok_or(Refused::Unavailable)?;
    // While the bytes came, the upload can have been cancelled and begun again
    // under the same ID, for which another size was counted.
    let size = files::part_size(row.size.try_into()?, number);
    if size != Some(bytes.len().try_into()?) {
        return Err(Refused::Unavailable);
    }
    let kept = "
        SELECT 1 FROM blobs
        WHERE name = $1 AND workspace_id = $2 AND condemned_at IS NULL FOR UPDATE
    ";
    let query = sqlx::query(kept).bind(blob).bind(workspace);
    if query.fetch_optional(&mut *tx).await?.is_none() {
        return Err(Error::Busy("a part took longer than the cleaning waits").into());
    }
    let insert = "
        INSERT INTO file_parts (workspace_id, file_id, number, hash, blob)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (workspace_id, file_id, number) DO NOTHING
    ";
    let query = sqlx::query(insert).bind(workspace).bind(i64::from(file));
    let query = query
        .bind(i32::try_from(number)?)
        .bind(&hash[..])
        .bind(blob);
    let is_first = query.execute(&mut *tx).await?.rows_affected() > 0;
    // The same part came twice at once. The other one counts, and this object
    // belongs to nothing.
    if !is_first && hash_of(&mut tx, part).await? != Some(*hash) {
        return Err(Refused::Changed);
    }
    let state = state_of(&mut tx, reader, file, &row).await?;
    if state.missing.is_empty() && !row.is_finished {
        finish(app, &mut tx, part, &row, bytes).await?;
        row.is_finished = true;
    }
    // Someone is at it, so the day begins anew.
    let used = "
        UPDATE files SET unused_at = NULL
        WHERE workspace_id = $1 AND id = $2 AND unused_at IS NOT NULL
    ";
    let query = sqlx::query(used).bind(workspace).bind(i64::from(file));
    query.execute(&mut *tx).await?;
    tx.commit().await?;
    Ok((state, is_first))
}

/// `bytes` are those of the part that came last.
async fn finish(
    app: &App,
    conn: &mut PgConnection,
    part: Part,
    row: &Row,
    bytes: &Bytes,
) -> Result<(), Refused> {
    let workspace = i64::from(part.reader.workspace);
    let id = i64::from(part.file);
    let picture = if part.number == 0 {
        picture::look(bytes)
    } else {
        let first = "
            SELECT p.blob, b.size FROM file_parts p JOIN blobs b ON b.name = p.blob
            WHERE p.workspace_id = $1 AND p.file_id = $2 AND p.number = 0
        ";
        let query = sqlx::query_as::<_, (String, i64)>(first).bind(workspace);
        let (blob, size) = query.bind(id).fetch_one(&mut *conn).await?;
        let enough = picture::ENOUGH.min(size.try_into()?);
        picture::look(&app.depot.read(&blob, 0..enough).await?)
    };
    let is_small = |it: picture::Picture| it.width.max(it.height) <= limits::PICTURE_SIDE;
    let is_free = matches!(row.purpose.as_str(), "message" | "task");
    if !is_free && !picture.is_some_and(is_small) {
        return Err(Refused::MALFORMED);
    }
    let update = "
        UPDATE files SET finished_at = now(), format = $3, width = $4, height = $5
        WHERE workspace_id = $1 AND id = $2
    ";
    let side = |it: Option<u32>| it.map(i32::try_from).transpose();
    let query = sqlx::query(update).bind(workspace).bind(id);
    let query = query.bind(picture.map(|it| it.format));
    let query = query.bind(side(picture.map(|it| it.width))?);
    let query = query.bind(side(picture.map(|it| it.height))?);
    query.execute(conn).await?;
    Ok(())
}

/// The same as [`discard`], and what fails is left to the cleaning.
async fn drop_object(app: &App, name: &str) {
    if let Err(error) = discard(app, name).await {
        tracing::warn!(%error, "a part without use stays until the cleaning");
    }
}

/// Removes an object that is known to belong to nothing, and then its row.
async fn discard(app: &App, name: &str) -> Result<()> {
    app.depot.remove(name).await?;
    let delete = "DELETE FROM blobs WHERE name = $1";
    sqlx::query(delete).bind(name).execute(&app.pool).await?;
    Ok(())
}
