use std::collections::{BTreeSet, HashMap};

use inupm_protocol::{
    FoundMessages, FoundPlace, Has, Message, MessageSearch, Record, Scope, limits,
};
use sqlx::{Postgres, QueryBuilder};

use super::{check_days, count, look, places, push_days, push_word, within_limits, words_in};
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    chat,
    sync::{for_reader, named_in},
    workspaces::{time_of, visible},
};

const FROM: &str = "messages m";

pub async fn find(
    app: &App,
    reader: Reader,
    search: &MessageSearch,
) -> Result<FoundMessages, Refused> {
    let words = words_in(&search.words)?;
    check_days(search.from, search.until)?;
    let is_asked = !words.is_empty()
        || search.author.is_some()
        || search.place.is_some()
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
    search: &MessageSearch,
    words: &[String],
) -> Result<FoundMessages, Refused> {
    let Reader { workspace, member } = reader;
    let (mut tx, seen) = look(&app.pool, reader).await?;
    let mut places = places(&seen);
    if let Some(place) = search.place {
        places.retain(|it| *it == i64::from(place));
    }
    let condition = |query: &mut QueryBuilder<Postgres>| {
        query
            .push("m.workspace_id = ")
            .push_bind(i64::from(workspace));
        query
            .push(" AND m.conversation_id = ANY(")
            .push_bind(places.clone());
        query.push(") AND m.deleted_at IS NULL AND m.searched IS NOT NULL");
        for word in words {
            query.push(" AND ");
            push_word(query, "m.searched", word);
        }
        if let Some(author) = search.author {
            query
                .push(" AND m.rule_id IS NULL AND m.author_id = ")
                .push_bind(i64::from(author));
        }
        push_days(query, "m.sent_at", search.from, search.until)?;
        match search.has {
            Some(Has::File) => {
                query.push(" AND m.file_names <> ''");
            }
            Some(Has::Link) => {
                query.push(" AND m.body ~ 'https?://'");
            }
            Some(Has::Unknown) | None => {}
        }
        if search.is_timeline_only {
            query.push(" AND (m.thread_id IS NULL OR m.echo_id IS NOT NULL)");
        }
        Ok::<_, Error>(())
    };

    let mut page = QueryBuilder::new("SELECT m.id FROM ");
    page.push(FROM).push(" WHERE ");
    condition(&mut page)?;
    if let Some(before) = search.before {
        page.push(" AND (m.sent_at, m.id) < (")
            .push_bind(time_of(before.at)?);
        page.push(", ")
            .push_bind(i64::from(before.message))
            .push(")");
    }
    page.push(" ORDER BY m.sent_at DESC, m.id DESC LIMIT ");
    page.push_bind(i64::try_from(limits::FOUND + 1)?);
    let page = page.build_query_scalar::<i64>().persistent(false);
    let mut ids = page.fetch_all(&mut *tx).await?;
    let has_more = ids.len() > limits::FOUND;
    ids.truncate(limits::FOUND);
    // A later page repeats what the first one said.
    let count = match search.before {
        None => count(&mut tx, condition, FROM).await?,
        Some(_) => 0,
    };

    let found = chat::load_messages(&mut tx, workspace, &ids).await?;
    let found: Vec<_> = found.into_iter().map(Record::Message).collect();
    let named: BTreeSet<Scope> = found.iter().flat_map(named_in).collect();
    let visible = visible(&mut tx, workspace, &[member], Some(&named)).await?;
    tx.commit().await?;
    let found = found.iter().map(|it| for_reader(it, member, &visible));
    let mut by_id: HashMap<i64, Message> = found
        .filter_map(|it| match it {
            Record::Message(it) => Some((it.id.into(), it)),
            _ => None,
        })
        .collect();
    let messages: Vec<_> = ids.iter().filter_map(|it| by_id.remove(it)).collect();
    let next = messages.last().filter(|_| has_more).map(|last| FoundPlace {
        at: last.at,
        message: last.id,
    });
    Ok(FoundMessages {
        messages,
        count,
        next,
    })
}
