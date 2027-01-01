use inupm_protocol::{
    FileKind, FileSearch, FoundFile, FoundFilePlace, FoundFiles, MessagePlace, Scope, limits,
};
use sqlx::{FromRow, Postgres, QueryBuilder};
use time::OffsetDateTime;

use super::{check_days, count, look, places, push_days, push_word, within_limits, words_in};
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    files::FileRow,
    workspaces::{time_of, timestamp},
};

const FROM: &str = "
    message_files h
    JOIN messages m ON m.workspace_id = h.workspace_id AND m.id = h.message_id
    JOIN files f ON f.workspace_id = h.workspace_id AND f.id = h.file_id
";

pub async fn find(app: &App, reader: Reader, search: &FileSearch) -> Result<FoundFiles, Refused> {
    let words = words_in(&search.words)?;
    check_days(search.from, search.until)?;
    within_limits(app, reader, run(app, reader, search, &words)).await
}

#[derive(FromRow)]
struct Row {
    #[sqlx(flatten)]
    file: FileRow,
    message_id: i64,
    conversation_id: i64,
    thread_id: Option<i64>,
    author_id: i64,
    sent_at: OffsetDateTime,
}

async fn run(
    app: &App,
    reader: Reader,
    search: &FileSearch,
    words: &[String],
) -> Result<FoundFiles, Refused> {
    let workspace = i64::from(reader.workspace);
    let (mut tx, seen) = look(&app.pool, reader).await?;
    let mut places = places(&seen);
    if let Some(place) = search.place {
        places.retain(|it| *it == i64::from(place));
    }
    if let Some(id) = search.project {
        let linked = "SELECT id FROM conversations WHERE workspace_id = $1 AND project_id = $2";
        let query = sqlx::query_scalar::<_, i64>(linked).bind(workspace);
        let linked = query.bind(i64::from(id)).fetch_all(&mut *tx).await?;
        let is_seen = seen.sees(reader.member, Scope::Project { id });
        places.retain(|it| is_seen && linked.contains(it));
    }
    let condition = |query: &mut QueryBuilder<Postgres>| {
        query.push("h.workspace_id = ").push_bind(workspace);
        query.push(" AND m.workspace_id = ").push_bind(workspace);
        query
            .push(" AND m.conversation_id = ANY(")
            .push_bind(places.clone());
        query.push(") AND m.deleted_at IS NULL AND m.file_names <> '' AND h.removed_at IS NULL");
        if search.place.is_none() {
            query.push(" AND NOT h.is_quoted");
        }
        for word in words {
            query.push(" AND (");
            push_word(query, "f.folded_name", word);
            query.push(" OR m.author_id IN (SELECT id FROM members WHERE workspace_id = ");
            query.push_bind(workspace).push(" AND ");
            push_word(query, "folded(name)", word);
            query.push("))");
        }
        if let Some(kind) = search.kind {
            query.push(" AND f.kind = ").push_bind(word_of(kind));
        }
        if let Some(by) = search.by {
            query
                .push(" AND m.rule_id IS NULL AND m.author_id = ")
                .push_bind(i64::from(by));
        }
        push_days(query, "m.sent_at", search.from, search.until)?;
        Ok::<_, Error>(())
    };

    let mut page = QueryBuilder::new(
        "SELECT f.id, f.name, f.size, f.width, f.height, m.id AS message_id, m.conversation_id,
            m.thread_id, m.author_id, m.sent_at FROM ",
    );
    page.push(FROM).push(" WHERE ");
    condition(&mut page)?;
    if let Some(before) = search.before {
        page.push(" AND (m.sent_at, m.id, f.id) < (")
            .push_bind(time_of(before.at)?);
        page.push(", ").push_bind(i64::from(before.message));
        page.push(", ").push_bind(i64::from(before.file)).push(")");
    }
    page.push(" ORDER BY m.sent_at DESC, m.id DESC, f.id DESC LIMIT ");
    page.push_bind(i64::try_from(limits::FOUND + 1)?);
    let page = page.build_query_as::<Row>().persistent(false);
    let mut rows = page.fetch_all(&mut *tx).await?;
    let has_more = rows.len() > limits::FOUND;
    rows.truncate(limits::FOUND);
    let count = match search.before {
        None => count(&mut tx, condition, FROM).await?,
        Some(_) => 0,
    };
    tx.commit().await?;

    let files = rows.into_iter().map(found).collect::<Result<Vec<_>>>()?;
    let next = files.last().filter(|_| has_more).map(|it| FoundFilePlace {
        at: it.at,
        message: it.place.message,
        file: it.file.id,
    });
    Ok(FoundFiles { files, count, next })
}

fn found(row: Row) -> Result<FoundFile> {
    Ok(FoundFile {
        file: row.file.try_into()?,
        place: MessagePlace {
            conversation: row.conversation_id.try_into()?,
            message: row.message_id.try_into()?,
            thread: row.thread_id.map(TryInto::try_into).transpose()?,
        },
        by: row.author_id.try_into()?,
        at: timestamp(row.sent_at),
    })
}

pub fn word_of(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Picture => "picture",
        FileKind::Document => "document",
        FileKind::Sheet => "sheet",
        FileKind::Slides => "slides",
        FileKind::Media => "media",
        FileKind::Archive => "archive",
        FileKind::Other => "other",
    }
}
