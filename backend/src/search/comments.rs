use std::collections::HashMap;

use inupm_protocol::{Comment, CommentSearch, FoundCommentPlace, FoundComments, Has, limits};
use sqlx::{Postgres, QueryBuilder};

use super::{check_days, count, look, projects, push_days, push_word, within_limits, words_in};
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    tasks,
    workspaces::time_of,
};

const FROM: &str = "
    comments c JOIN tasks t ON t.workspace_id = c.workspace_id AND t.id = c.task_id
";

pub async fn find(
    app: &App,
    reader: Reader,
    search: &CommentSearch,
) -> Result<FoundComments, Refused> {
    let words = words_in(&search.words)?;
    check_days(search.from, search.until)?;
    let is_asked = !words.is_empty()
        || search.author.is_some()
        || search.from.is_some()
        || search.until.is_some()
        || search.has.is_some();
    if !is_asked || search.has == Some(Has::Unknown) {
        return Err(Refused::MALFORMED);
    }
    within_limits(app, reader, run(app, reader, search, &words)).await
}

async fn run(
    app: &App,
    reader: Reader,
    search: &CommentSearch,
    words: &[String],
) -> Result<FoundComments, Refused> {
    let workspace = i64::from(reader.workspace);
    let (mut tx, seen) = look(&app.pool, reader).await?;
    let projects = projects(&seen);
    let condition = |query: &mut QueryBuilder<Postgres>| {
        query.push("c.workspace_id = ").push_bind(workspace);
        query.push(" AND t.project_id = ANY(");
        query.push_bind(projects.clone());
        query.push(") AND c.deleted_at IS NULL AND t.deleted_at IS NULL");
        for word in words {
            query.push(" AND ");
            push_word(query, "c.searched", word);
        }
        if let Some(author) = search.author {
            query.push(" AND c.author_id = ");
            query.push_bind(i64::from(author));
        }
        push_days(query, "c.sent_at", search.from, search.until)?;
        match search.has {
            Some(Has::File) => {
                query.push(" AND c.file_names <> ''");
            }
            Some(Has::Link) => {
                query.push(" AND c.body ~ 'https?://'");
            }
            Some(Has::Unknown) | None => {}
        }
        Ok::<_, Error>(())
    };

    let mut page = QueryBuilder::new("SELECT c.id FROM ");
    page.push(FROM).push(" WHERE ");
    condition(&mut page)?;
    if let Some(before) = search.before {
        page.push(" AND (c.sent_at, c.id) < (");
        page.push_bind(time_of(before.at)?).push(", ");
        page.push_bind(i64::from(before.comment)).push(")");
    }
    page.push(" ORDER BY c.sent_at DESC, c.id DESC LIMIT ");
    page.push_bind(i64::try_from(limits::FOUND + 1)?);
    let page = page.build_query_scalar::<i64>().persistent(false);
    let mut ids = page.fetch_all(&mut *tx).await?;
    let has_more = ids.len() > limits::FOUND;
    ids.truncate(limits::FOUND);
    let count = match search.before {
        None => count(&mut tx, condition, FROM).await?,
        Some(_) => 0,
    };
    let found = tasks::load_comments(&mut tx, reader.workspace, &ids).await?;
    tx.commit().await?;
    let found = found.into_iter().map(|it| (it.id.into(), it));
    let mut by_id: HashMap<i64, Comment> = found.collect();
    let comments: Vec<_> = ids.iter().filter_map(|it| by_id.remove(it)).collect();
    let last = comments.last().filter(|_| has_more);
    let next = last.map(|last| FoundCommentPlace {
        at: last.at,
        comment: last.id,
    });
    Ok(FoundComments {
        comments,
        count,
        next,
    })
}
