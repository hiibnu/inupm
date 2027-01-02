//! A file on its way back, to whoever may read it at this moment.

use std::{
    collections::VecDeque,
    ops::Range,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
};

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, HeaderValue, StatusCode, header, response::Builder},
    response::Response,
};
use futures_core::Stream;
use inupm_protocol::{FileId, Scope, files::PART};
use sqlx::{FromRow, PgConnection};
use tokio::sync::OwnedSemaphorePermit;

use super::Depot;
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    workspaces::visible,
};

/// Bytes that are read at once.
const PIECE: u64 = 256 * 1024;
/// Seconds until one of the other downloads may have ended.
const LATER: u32 = 2;

#[derive(FromRow)]
struct Row {
    name: String,
    size: i64,
    format: Option<String>,
}

/// The one rule for who may read the bytes of a file. Asked anew for every
/// request.
async fn find(conn: &mut PgConnection, reader: Reader, id: FileId) -> Result<Option<Row>> {
    let Reader { workspace, member } = reader;
    let find = "
        SELECT name, size, format FROM files
        WHERE workspace_id = $1 AND id = $2 AND finished_at IS NOT NULL
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(workspace));
    let query = query.bind(i64::from(id));
    let Some(row) = query.fetch_optional(&mut *conn).await? else {
        return Ok(None);
    };
    // Everyone sees all members and all emoji. What someone uploaded is theirs
    // alone until they send it. One of a request is for whoever asked and the
    // approvers.
    let is_open = "
        SELECT EXISTS (SELECT 1 FROM members WHERE workspace_id = $1 AND photo_id = $2)
            OR EXISTS (SELECT 1 FROM emoji WHERE workspace_id = $1 AND file_id = $2)
            OR EXISTS (
                SELECT 1 FROM files f
                WHERE f.workspace_id = $1 AND f.id = $2 AND f.uploader_id = $3 AND NOT EXISTS (
                    SELECT 1 FROM message_files WHERE workspace_id = $1 AND file_id = $2
                ) AND NOT EXISTS (
                    SELECT 1 FROM task_files WHERE workspace_id = $1 AND file_id = $2
                )
            )
            OR EXISTS (
                SELECT 1 FROM approval_files h
                JOIN approval_people p
                    ON p.workspace_id = h.workspace_id AND p.approval_id = h.approval_id
                WHERE h.workspace_id = $1 AND h.file_id = $2 AND p.member_id = $3
            )
    ";
    let query = sqlx::query_scalar(is_open).bind(i64::from(workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(member));
    if query.fetch_one(&mut *conn).await? {
        return Ok(Some(row));
    }
    let places = "
        SELECT DISTINCT m.conversation_id FROM message_files h
        JOIN messages m ON m.workspace_id = h.workspace_id AND m.id = h.message_id
        WHERE h.workspace_id = $1 AND h.file_id = $2 AND h.removed_at IS NULL
            AND m.deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(places).bind(i64::from(workspace));
    let places = query.bind(i64::from(id)).fetch_all(&mut *conn).await?;
    let mut scopes = std::collections::BTreeSet::new();
    for id in places {
        scopes.insert(Scope::Conversation { id: id.try_into()? });
    }
    let tasks = "
        SELECT DISTINCT t.project_id FROM task_files h
            JOIN tasks t ON t.workspace_id = h.workspace_id AND t.id = h.task_id
            LEFT JOIN comments c ON c.workspace_id = h.workspace_id AND c.id = h.comment_id
        WHERE h.workspace_id = $1 AND h.file_id = $2 AND h.removed_at IS NULL
            AND t.deleted_at IS NULL AND c.deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(tasks).bind(i64::from(workspace));
    for id in query.bind(i64::from(id)).fetch_all(&mut *conn).await? {
        scopes.insert(Scope::Project { id: id.try_into()? });
    }
    let visible = visible(conn, workspace, &[member], Some(&scopes)).await?;
    let is_seen = scopes.iter().any(|it| visible.sees(member, *it));
    Ok(is_seen.then_some(row))
}

/// What of a file is wanted.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    All,
    Part(Range<u64>),
    /// They have it already.
    Known,
    /// None of it is in the file.
    Outside,
}

impl Asked {
    pub fn read(headers: &HeaderMap, etag: &str, size: u64) -> Self {
        let text = |name| {
            headers
                .get(name)
                .and_then(|it: &HeaderValue| it.to_str().ok())
        };
        let is_known = text(header::IF_NONE_MATCH).is_some_and(|known| {
            let mut known = known.split(',').map(str::trim);
            known.any(|it| it == "*" || it.strip_prefix("W/").unwrap_or(it) == etag)
        });
        if is_known {
            return Self::Known;
        }
        // The bytes behind an ID never change, so only another ID is stale.
        if text(header::IF_RANGE).is_some_and(|it| it != etag) {
            return Self::All;
        }
        let range = text(header::RANGE).and_then(|it| range_in(it, size));
        match range {
            None => Self::All,
            Some(range) if range.is_empty() => Self::Outside,
            Some(range) => Self::Part(range),
        }
    }
}

/// One range of bytes, empty if it is outside. `None` for whatever is not
/// understood, which counts as not said.
fn range_in(text: &str, size: u64) -> Option<Range<u64>> {
    let (first, last) = text.strip_prefix("bytes=")?.trim().split_once('-')?;
    let number = |it: &str| {
        let is_plain = !it.is_empty() && it.bytes().all(|it| it.is_ascii_digit());
        // More digits than fit are only a place far behind the end.
        is_plain.then(|| it.parse().unwrap_or(u64::MAX))
    };
    if first.is_empty() {
        let count = number(last)?;
        return Some(size.saturating_sub(count)..size);
    }
    let first = number(first)?;
    let end = if last.is_empty() {
        size
    } else {
        let last = number(last).filter(|last| *last >= first)?;
        size.min(last.saturating_add(1))
    };
    Some(first.min(end)..end)
}

pub async fn download(
    app: &App,
    reader: Reader,
    id: FileId,
    headers: &HeaderMap,
) -> Result<Response, Refused> {
    let mut conn = app.pool.acquire().await?;
    let row = find(&mut conn, reader, id).await?;
    let row = row.ok_or(Refused::Unavailable)?;
    let size = u64::try_from(row.size)?;
    let etag = format!("\"{id}\"");
    let asked = Asked::read(headers, &etag, size);
    let answer = Response::builder()
        .header(header::ETAG, etag)
        .header(header::ACCEPT_RANGES, "bytes");
    let answer = described(answer, &row);
    let (status, range) = match asked {
        Asked::Known => {
            let answer = answer.status(StatusCode::NOT_MODIFIED).body(Body::empty());
            return answer.map_err(|_| Error::Bug("a header is wrong").into());
        }
        Asked::Outside => {
            let answer = answer
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(Body::empty());
            return answer.map_err(|_| Error::Bug("a header is wrong").into());
        }
        Asked::All => (StatusCode::OK, 0..size),
        Asked::Part(range) => (StatusCode::PARTIAL_CONTENT, range),
    };
    let place = app.traffic.downloads.take(reader);
    let place = place.map_err(|_| Refused::TooMany(Some(LATER)))?;
    let parts = "
        SELECT blob FROM file_parts WHERE workspace_id = $1 AND file_id = $2 ORDER BY number
    ";
    let query = sqlx::query_scalar::<_, String>(parts).bind(i64::from(reader.workspace));
    let parts = query.bind(i64::from(id)).fetch_all(&mut *conn).await?;
    let mut answer = answer
        .status(status)
        .header(header::CONTENT_LENGTH, range.end - range.start);
    if status == StatusCode::PARTIAL_CONTENT {
        let told = format!("bytes {}-{}/{size}", range.start, range.end - 1);
        answer = answer.header(header::CONTENT_RANGE, told);
    }
    let pieces = Pieces {
        depot: app.depot.clone(),
        parts: parts.into(),
        gone: 0,
        range,
        reading: None,
        _place: place,
    };
    let answer = answer.body(Body::from_stream(pieces));
    answer.map_err(|_| Error::Bug("a header is wrong").into())
}

/// Only what the bytes prove to be a picture is ever shown by a browser.
/// Everything else is something to save, whatever its name says.
fn described(answer: Builder, row: &Row) -> Builder {
    let (kind, way) = match row.format.as_deref() {
        Some("png") => ("image/png", "inline"),
        Some("jpeg") => ("image/jpeg", "inline"),
        Some("gif") => ("image/gif", "inline"),
        Some("webp") => ("image/webp", "inline"),
        _ => ("application/octet-stream", "attachment"),
    };
    let is_plain = |it: char| it.is_ascii_alphanumeric() || matches!(it, '.' | '-' | '_');
    let plain: String = row
        .name
        .chars()
        .map(|it| if is_plain(it) { it } else { '_' })
        .collect();
    let exact = row.name.bytes().map(|byte| {
        if is_plain(byte.into()) {
            char::from(byte).to_string()
        } else {
            format!("%{byte:02X}")
        }
    });
    let exact: String = exact.collect();
    let name = format!("{way}; filename=\"{plain}\"; filename*=UTF-8''{exact}");
    answer
        .header(header::CONTENT_TYPE, kind)
        .header(header::CONTENT_DISPOSITION, name)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        )
        .header("cross-origin-resource-policy", "same-origin")
}

type Reading = Pin<Box<dyn Future<Output = Result<Bytes>> + Send>>;

/// A range of a file, read piece by piece as it is taken.
struct Pieces {
    depot: Arc<Depot>,
    /// Those that are not read to their end.
    parts: VecDeque<String>,
    /// How many are left out of `parts` by now.
    gone: u64,
    /// What is still to be read.
    range: Range<u64>,
    reading: Option<Reading>,
    _place: OwnedSemaphorePermit,
}

impl Pieces {
    /// Where the next piece begins, and all of it in its part.
    fn next(&mut self) -> Option<Reading> {
        if self.range.is_empty() {
            return None;
        }
        let start = self.range.start;
        while self.gone < start / PART {
            self.parts.pop_front();
            self.gone += 1;
        }
        let end = self
            .range
            .end
            .min(start + PIECE)
            .min((self.gone + 1) * PART);
        self.range.start = end;
        let before = self.gone * PART;
        let part = self.parts.front().cloned();
        let depot = self.depot.clone();
        Some(Box::pin(async move {
            let part = part.ok_or(Error::Bug("a whole file misses a part"))?;
            depot.read(&part, start - before..end - before).await
        }))
    }
}

impl Stream for Pieces {
    type Item = Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.reading.is_none() {
            self.reading = self.next();
        }
        let Some(reading) = &mut self.reading else {
            return Poll::Ready(None);
        };
        let piece = ready!(reading.as_mut().poll(context));
        self.reading = None;
        if let Err(error) = &piece {
            // The connection ends, and this is the only place that knows why.
            tracing::error!(%error, "a file could not be read");
            self.range = 0..0;
        }
        Poll::Ready(Some(piece))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(headers: &[(header::HeaderName, &'static str)]) -> Asked {
        let mut all = HeaderMap::new();
        for (name, value) in headers {
            all.insert(name, HeaderValue::from_static(value));
        }
        Asked::read(&all, "\"7\"", 100)
    }

    #[test]
    fn a_range_ends_with_the_file() {
        let range = |text| asked(&[(header::RANGE, text)]);
        for (text, expected) in [
            ("bytes=0-0", 0..1),
            ("bytes=0-99", 0..100),
            ("bytes=99-", 99..100),
            ("bytes=50-1000", 50..100),
            ("bytes=50-99999999999999999999999", 50..100),
            ("bytes=-1", 99..100),
            ("bytes=-1000", 0..100),
        ] {
            assert_eq!(range(text), Asked::Part(expected), "{text}");
        }
        for text in [
            "bytes=100-",
            "bytes=100-200",
            "bytes=-0",
            "bytes=99999999999999999999-",
        ] {
            assert_eq!(range(text), Asked::Outside, "{text}");
        }
        for text in [
            "bytes=",
            "bytes=-",
            "bytes=5-4",
            "bytes=a-b",
            "bytes=0-1,5-6",
            "bytes=+1-2",
            "items=0-1",
            "0-1",
        ] {
            assert_eq!(range(text), Asked::All, "{text}");
        }
    }

    #[test]
    fn what_someone_has_is_not_sent_again() {
        use header::{IF_NONE_MATCH, IF_RANGE, RANGE};
        for known in ["\"7\"", "W/\"7\"", "\"1\", \"7\"", "*"] {
            assert_eq!(asked(&[(IF_NONE_MATCH, known)]), Asked::Known);
        }
        assert_eq!(asked(&[(IF_NONE_MATCH, "\"70\"")]), Asked::All);
        let part = (RANGE, "bytes=1-2");
        let same = asked(&[part.clone(), (IF_RANGE, "\"7\"")]);
        assert_eq!(same, Asked::Part(1..3));
        assert_eq!(asked(&[part, (IF_RANGE, "\"8\"")]), Asked::All);
    }
}
