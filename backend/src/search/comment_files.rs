//! Files of comments. Those of tasks themselves are in the copies of whoever
//! asks.

use inupm_protocol::{
    CommentFileSearch, FoundTaskFile, FoundTaskFilePlace, FoundTaskFiles, limits,
};
use sqlx::{FromRow, Postgres, QueryBuilder};
use time::OffsetDateTime;

use super::{
    check_days, count, files::word_of, look, projects, push_days, push_word, within_limits,
    words_in,
};
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    files::FileRow,
    workspaces::{time_of, timestamp},
};

const FROM: &str = "
    task_files h
    JOIN comments c ON c.workspace_id = h.workspace_id AND c.id = h.comment_id
    JOIN tasks t ON t.workspace_id = h.workspace_id AND t.id = h.task_id
    JOIN files f ON f.workspace_id = h.workspace_id AND f.id = h.file_id
";

pub async fn find(
    app: &App,
    reader: Reader,
    search: &CommentFileSearch,
) -> Result<FoundTaskFiles, Refused> {
    let words = words_in(&search.words)?;
    check_days(search.from, search.until)?;
    within_limits(app, reader, run(app, reader, search, &words)).await
}

#[derive(FromRow)]
struct Row {
    #[sqlx(flatten)]
    file: FileRow,
    task_id: i64,
    comment_id: i64,
    added_by: i64,
    sent_at: OffsetDateTime,
}

async fn run(
    app: &App,
    reader: Reader,
    search: &CommentFileSearch,
    words: &[String],
) -> Result<FoundTaskFiles, Refused> {
    let workspace = i64::from(reader.workspace);
    let (mut tx, seen) = look(&app.pool, reader).await?;
    let mut projects = projects(&seen);
    if let Some(project) = search.project {
        projects.retain(|it| *it == i64::from(project));
    }
    let condition = |query: &mut QueryBuilder<Postgres>| {
        query.push("h.workspace_id = ").push_bind(workspace);
        query.push(" AND c.workspace_id = ").push_bind(workspace);
        query.push(" AND t.project_id = ANY(");
        query.push_bind(projects.clone());
        query.push(") AND h.removed_at IS NULL AND c.file_names <> ''");
        query.push(" AND c.deleted_at IS NULL AND t.deleted_at IS NULL");
        for word in words {
            query.push(" AND (");
            push_word(query, "f.folded_name", word);
            query.push(" OR h.added_by IN (SELECT id FROM members WHERE workspace_id = ");
            query.push_bind(workspace).push(" AND ");
            push_word(query, "folded(name)", word);
            query.push("))");
        }
        if let Some(kind) = search.kind {
            query.push(" AND f.kind = ").push_bind(word_of(kind));
        }
        if let Some(by) = search.by {
            query.push(" AND h.added_by = ").push_bind(i64::from(by));
        }
        push_days(query, "c.sent_at", search.from, search.until)?;
        Ok::<_, Error>(())
    };

    let mut page = QueryBuilder::new(
        "SELECT f.id, f.name, f.size, f.width, f.height, h.task_id, c.id AS comment_id,
            h.added_by, c.sent_at FROM ",
    );
    page.push(FROM).push(" WHERE ");
    condition(&mut page)?;
    if let Some(before) = search.before {
        page.push(" AND (c.sent_at, c.id, f.id) < (");
        page.push_bind(time_of(before.at)?).push(", ");
        page.push_bind(i64::from(before.comment)).push(", ");
        page.push_bind(i64::from(before.file)).push(")");
    }
    page.push(" ORDER BY c.sent_at DESC, c.id DESC, f.id DESC LIMIT ");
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
    let last = files.last().filter(|_| has_more);
    let next = last.map(|it| FoundTaskFilePlace {
        at: it.at,
        comment: it.comment,
        file: it.file.id,
    });
    Ok(FoundTaskFiles { files, count, next })
}

fn found(row: Row) -> Result<FoundTaskFile> {
    Ok(FoundTaskFile {
        file: row.file.try_into()?,
        task: row.task_id.try_into()?,
        comment: row.comment_id.try_into()?,
        by: row.added_by.try_into()?,
        at: timestamp(row.sent_at),
    })
}
