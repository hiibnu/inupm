//! What happens to a document itself.

use inupm_domain::merge;
use inupm_protocol::{DocHome, DocId, DocText, GuessedKey, RecordKey, Scope, limits};
use sqlx::FromRow;
use time::{Duration, OffsetDateTime};
use tokio::task::spawn_blocking;

use super::{
    Head, columns, may_write,
    places::{Mark, moved},
};
use crate::{
    Error, Result,
    projects::is_room,
    tasks::RESTORE_DAYS,
    workspaces::{Change, Held, Step, Stop, visible},
};

/// Keys that one text can have guessed.
const GUESSED: usize = 20;

fn check(text: &DocText) -> Step {
    let is_text = limits::clean_title(&text.title) == text.title
        && limits::fits(&text.title, limits::DOC_TITLE)
        && limits::fits(&text.body, limits::DOC);
    is_text.then_some(()).ok_or(Stop::INVALID)
}

async fn has_room(change: &mut Change<'_>, home: DocHome) -> Step {
    let count = "
        SELECT count(*) FROM docs
        WHERE workspace_id = $1 AND deleted_at IS NULL AND (conversation_id = $2 OR project_id = $3)
    ";
    let (conversation, project) = columns(home);
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let query = query.bind(conversation).bind(project);
    is_room(query.fetch_one(&mut *change.conn).await?, limits::DOCS)
}

pub async fn create(change: &mut Change<'_>, id: DocId, home: DocHome, text: &DocText) -> Step {
    check(text)?;
    may_write(change, home).await?;
    let free = "SELECT NOT EXISTS (SELECT 1 FROM docs WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(free).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let is_free: bool = query.fetch_one(&mut *change.conn).await?;
    if !is_free {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, home).await?;
    let insert = "
        INSERT INTO docs (workspace_id, id, conversation_id, project_id, author_id, title, body,
            written_by, from_at, written_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $5, $8, $8)
    ";
    let (conversation, project) = columns(home);
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(conversation).bind(project);
    let query = query.bind(i64::from(change.me));
    let query = query.bind(&text.title).bind(&text.body).bind(change.now);
    query.execute(&mut *change.conn).await?;
    change.created(RecordKey::Doc { id }, home.scope());
    Ok(())
}

/// What a document says when someone writes in it.
#[derive(FromRow)]
struct Now {
    title: String,
    body: String,
    written_by: i64,
    from_at: OffsetDateTime,
    restored_at: Option<OffsetDateTime>,
    held_bytes: i32,
}

/// The new text and what it moves. Takes long for long texts, and so must not
/// hold up the runtime.
struct Merged {
    text: DocText,
    is_over: bool,
    marks: Vec<Mark>,
}

fn put_together(
    [from, to, now]: [DocText; 3],
    keys: &[(String, String)],
    marks: Vec<Mark>,
) -> Option<Merged> {
    let to = DocText {
        body: corrected(&from.body, to.body, keys),
        ..to
    };
    let mut written = merge::write(&from, &to, &now);
    // What two changes leave can begin or end with a space.
    written.text.title = limits::clean_title(&written.text.title);
    if written.text == now {
        return None;
    }
    let marks = if marks.is_empty() || written.text.body == now.body {
        Vec::new()
    } else {
        moved(&now.body, &written.text.body, marks)
    };
    Some(Merged {
        text: written.text,
        is_over: written.is_over,
        marks,
    })
}

/// The body with the real keys instead of the guessed ones, if there is room.
fn corrected(from: &str, to: String, keys: &[(String, String)]) -> String {
    if keys.is_empty() {
        return to;
    }
    // First to something that no text has: the real key of one task can be what
    // was guessed for another.
    let mut body = to.clone();
    let sign = |nth: usize| format!("\0{nth}\0");
    for (nth, (guessed, _)) in keys.iter().enumerate() {
        body = merge::correct_key(from, &body, guessed, &sign(nth));
    }
    for (nth, (_, real)) in keys.iter().enumerate() {
        body = body.replace(&sign(nth), real);
    }
    if limits::fits(&body, limits::DOC) {
        body
    } else {
        to
    }
}

/// The guessed keys that are in the text, each with the real one, of tasks that
/// whoever writes sees.
async fn real_keys(
    change: &mut Change<'_>,
    body: &str,
    guessed: &[GuessedKey],
) -> Result<Vec<(String, String)>> {
    let named = guessed
        .iter()
        .filter(|it| !it.key.is_empty() && body.contains(&it.key));
    let (tasks, keys): (Vec<i64>, Vec<&str>) =
        named.map(|it| (i64::from(it.task), &*it.key)).unzip();
    if tasks.is_empty() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT it.key, p.prefix || '-' || t.number, p.id
        FROM unnest($2::bigint[], $3::text[]) WITH ORDINALITY AS it (task, key, nth)
            JOIN tasks t ON t.workspace_id = $1 AND t.id = it.task AND t.deleted_at IS NULL
            JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
        ORDER BY nth
    ";
    let query = sqlx::query_as::<_, (String, String, i64)>(find).bind(change.workspace_id());
    let query = query.bind(tasks).bind(keys);
    let found = query.fetch_all(&mut *change.conn).await?.into_iter();
    let found = found.filter(|(guessed, real, _)| guessed != real);
    let found = found.map(|(guessed, real, project)| {
        let id = project.try_into()?;
        Ok((guessed, real, Scope::Project { id }))
    });
    let found: Vec<_> = found.collect::<Result<_>>()?;
    let scopes = found.iter().map(|it| it.2).collect();
    let visible = visible(change.conn, change.workspace, &[change.me], Some(&scopes)).await?;
    let seen = found
        .into_iter()
        .filter(|it| visible.sees(change.me, it.2))
        .map(|(guessed, real, _)| (guessed, real));
    Ok(seen.collect())
}

/// Someone made `to` of `from`, whatever the document says by now.
pub async fn write(
    change: &mut Change<'_>,
    id: DocId,
    [from, to]: [&DocText; 2],
    guessed: &[GuessedKey],
    restores: Option<u32>,
) -> Step {
    check(from)?;
    check(to)?;
    if guessed.len() > GUESSED || guessed.iter().any(|it| it.key.contains('\0')) {
        return Err(Stop::INVALID);
    }
    let doc = Head::living(change, id).await?;
    let now = "
        SELECT title, body, written_by, from_at, restored_at, held_bytes FROM docs
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query_as::<_, Now>(now).bind(change.workspace_id());
    let now = query.bind(doc.id).fetch_one(&mut *change.conn).await?;
    let marks = "
        SELECT id, passage, part, deleted_at IS NULL AS is_living FROM doc_comments
        WHERE workspace_id = $1 AND doc_id = $2 AND passage IS NOT NULL
    ";
    let query = sqlx::query_as::<_, Mark>(marks).bind(change.workspace_id());
    let marks = query.bind(doc.id).fetch_all(&mut *change.conn).await?;
    let keys = real_keys(change, &to.body, guessed).await?;
    let texts = [
        from.clone(),
        to.clone(),
        DocText {
            title: now.title,
            body: now.body,
        },
    ];
    let merged = spawn_blocking(move || put_together(texts, &keys, marks)).await?;
    let Some(Merged {
        text,
        is_over,
        marks,
    }) = merged
    else {
        return Ok(());
    };

    let goes_on = now.written_by == i64::from(change.me)
        && now.restored_at.is_none()
        && change.now - now.from_at < Duration::minutes(limits::DOC_SITTING)
        && !is_over
        && restores.is_none();
    let before = Held::read(change).await?;
    let bytes = if goes_on {
        let update = "
            UPDATE docs SET title = $3, body = $4, written_at = greatest(from_at, $5)
            WHERE workspace_id = $1 AND id = $2 RETURNING held_bytes
        ";
        let query = sqlx::query_scalar::<_, i32>(update).bind(change.workspace_id());
        let query = query.bind(doc.id).bind(text.title).bind(text.body);
        query.bind(change.now).fetch_one(&mut *change.conn).await?
    } else {
        begin_version(change, &doc, text, restores).await?
    };
    set_marks(change, &doc, marks).await?;
    // The comments of a shorter text can keep more words of lines that went than
    // it lost, which cannot go on for ever.
    let more = if bytes > now.held_bytes {
        0
    } else {
        Held::ABOVE
    };
    Held::read(change).await?.has_room_since(before, more)?;
    Ok(doc.note(change)?)
}

/// Puts the version of now away and begins the next. Returns what the document
/// holds then.
async fn begin_version(
    change: &mut Change<'_>,
    doc: &Head,
    text: DocText,
    restores: Option<u32>,
) -> Result<i32> {
    let keep = "
        INSERT INTO doc_versions (workspace_id, doc_id, number, title, body, written_by, from_at,
            written_at, restored_at)
        SELECT workspace_id, id, number, title, body, written_by, from_at, written_at, restored_at
        FROM docs WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(keep).bind(change.workspace_id()).bind(doc.id);
    query.execute(&mut *change.conn).await?;
    let update = "
        UPDATE docs SET title = $3, body = $4, number = number + 1, written_by = $5, from_at = $6,
            written_at = $6, restored_at = (
                SELECT written_at FROM doc_versions
                WHERE workspace_id = $1 AND doc_id = $2 AND number = $7::bigint
            )
        WHERE workspace_id = $1 AND id = $2 RETURNING held_bytes
    ";
    let query = sqlx::query_scalar(update).bind(change.workspace_id());
    let query = query.bind(doc.id).bind(text.title).bind(text.body);
    let query = query.bind(i64::from(change.me)).bind(change.now);
    let query = query.bind(restores.map(i64::from));
    let bytes = query.fetch_one(&mut *change.conn).await?;
    // People who take turns make a version every few seconds. The newest have
    // half of the room, and the other half those whose text stood longest.
    let trim = "
        DELETE FROM doc_versions WHERE workspace_id = $1 AND doc_id = $2 AND number IN (
            SELECT number FROM (
                SELECT number, row_number() OVER kept AS nth, sum(bytes) OVER kept AS bytes
                FROM (
                    SELECT number, bytes, stood,
                        row_number() OVER newer <= $3 / 2
                            AND sum(bytes) OVER newer <= $4 / 2 AS is_new
                    FROM (
                        SELECT number, octet_length(title) + octet_length(body) AS bytes,
                            lead(from_at, 1, $5) OVER (ORDER BY number) - written_at AS stood
                        FROM doc_versions WHERE workspace_id = $1 AND doc_id = $2
                    ) AS version
                    WINDOW newer AS (ORDER BY number DESC)
                ) AS version
                WINDOW kept AS (
                    ORDER BY is_new DESC, CASE WHEN NOT is_new THEN stood END DESC, number DESC
                )
            ) AS version
            WHERE nth > $3 OR bytes > $4
        )
    ";
    let query = sqlx::query(trim).bind(change.workspace_id()).bind(doc.id);
    let query = query.bind(i64::try_from(limits::DOC_VERSIONS)?);
    let query = query.bind(limits::DOC_VERSIONS_BYTES).bind(change.now);
    query.execute(&mut *change.conn).await?;
    Ok(bytes)
}

async fn set_marks(change: &mut Change<'_>, doc: &Head, marks: Vec<Mark>) -> Result<()> {
    if marks.is_empty() {
        return Ok(());
    }
    // One that only moved says the same as before.
    let without = "
        SELECT id FROM doc_comments WHERE workspace_id = $1 AND id = ANY($2) AND part IS NULL
    ";
    let ids: Vec<_> = marks.iter().map(|it| it.id).collect();
    let query = sqlx::query_scalar::<_, i64>(without).bind(change.workspace_id());
    let without = query.bind(&ids).fetch_all(&mut *change.conn).await?;
    let scope = doc.scope()?;
    for mark in &marks {
        if mark.is_living && (mark.part.is_none() || without.contains(&mark.id)) {
            let id = mark.id.try_into()?;
            change.changed(RecordKey::DocComment { id }, scope);
        }
    }
    let update = "
        UPDATE doc_comments c SET passage = it.passage, part = it.part
        FROM unnest($2::bigint[], $3::text[], $4::integer[]) AS it (id, passage, part)
        WHERE c.workspace_id = $1 AND c.id = it.id
    ";
    let parts: Vec<_> = marks.iter().map(|it| it.part).collect();
    let passages: Vec<_> = marks.into_iter().map(|it| it.passage).collect();
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(ids).bind(passages).bind(parts);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

async fn set_deleted(
    change: &mut Change<'_>,
    doc: &Head,
    at: Option<OffsetDateTime>,
) -> Result<()> {
    let update = "UPDATE docs SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(doc.id).bind(at);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: DocId, only_if_blank: bool) -> Step {
    let doc = Head::find(change, id).await?;
    if doc.deleted_at.is_some() || only_if_blank && !is_blank(change, &doc).await? {
        return Ok(());
    }
    // The application drops the comments with it.
    set_deleted(change, &doc, Some(change.now)).await?;
    change.removed(RecordKey::Doc { id }, doc.scope()?);
    Ok(())
}

/// Whether nobody wrote or said anything in it.
async fn is_blank(change: &mut Change<'_>, doc: &Head) -> Result<bool> {
    let blank = "
        SELECT number, title || body, NOT EXISTS (
            SELECT 1 FROM doc_comments
            WHERE workspace_id = $1 AND doc_id = $2 AND deleted_at IS NULL
        )
        FROM docs WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query_as::<_, (i32, String, bool)>(blank).bind(change.workspace_id());
    let query = query.bind(doc.id).fetch_one(&mut *change.conn);
    let (number, text, is_silent) = query.await?;
    Ok(number == 1 && is_silent && text.trim().is_empty())
}

pub async fn restore(change: &mut Change<'_>, id: DocId) -> Step {
    let doc = Head::find(change, id).await?;
    let Some(deleted_at) = doc.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, doc.home()?).await?;
    set_deleted(change, &doc, None).await?;
    let scope = doc.scope()?;
    change.created(RecordKey::Doc { id }, scope);
    let comments = "
        SELECT id FROM doc_comments
        WHERE workspace_id = $1 AND doc_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(comments).bind(change.workspace_id());
    for comment in query.bind(doc.id).fetch_all(&mut *change.conn).await? {
        let id = comment.try_into().map_err(Error::from)?;
        change.created(RecordKey::DocComment { id }, scope);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(keys: &[(&str, &str)]) -> Vec<(String, String)> {
        let keys = keys.iter();
        keys.map(|(guessed, real)| ((*guessed).to_owned(), (*real).to_owned()))
            .collect()
    }

    #[test]
    fn a_real_key_is_not_taken_for_a_guessed_one() {
        let keys = keys(&[("PG-5", "PG-6"), ("PG-6", "PG-7")]);
        let to = "PG-4\nPG-5 rak\nPG-6 cat".to_owned();
        assert_eq!(corrected("PG-4\n", to, &keys), "PG-4\nPG-6 rak\nPG-7 cat");
    }

    #[test]
    fn a_text_that_would_get_too_long_keeps_its_guesses() {
        let to = format!("PG-9{}", " ".repeat(limits::DOC - 4));
        assert_eq!(corrected("", to.clone(), &keys(&[("PG-9", "PG-10")])), to);
    }

    #[test]
    fn a_title_stays_clean() {
        let text = |title: &str| DocText {
            title: title.to_owned(),
            body: String::new(),
        };
        let texts = [text("a b"), text(""), text("a b c")];
        let merged = put_together(texts, &[], Vec::new()).expect("different");
        assert_eq!(merged.text.title, "c");
    }
}
