//! Looking for messages, comments, and their files. Whoever asks only ever hears of what they
//! see, also in the counts.

mod comment_files;
mod comments;
mod files;
mod messages;

use std::time::Duration;

use inupm_domain::Query;
use inupm_protocol::{Scope, Timestamp, limits};
use sqlx::{PgPool, Postgres, QueryBuilder, Transaction};
use tokio::time::timeout;

use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    workspaces::{Visible, time_of, visible},
};

pub use comment_files::find as find_comment_files;
pub use comments::find as find_comments;
pub use files::find as find_files;
pub use messages::find as find_messages;

/// Searches that run in one workspace at the same time.
pub const AT_ONCE: usize = 4;
/// How long another one waits for them, and when to try again.
const TURN: Duration = Duration::from_secs(10);
const LATER: u32 = 2;

/// Runs a search once there is room for it.
async fn within_limits<T>(
    app: &App,
    reader: Reader,
    search: impl Future<Output = Result<T, Refused>>,
) -> Result<T, Refused> {
    let is_within = app.limits.searches.take(reader, 1);
    is_within.map_err(|wait| Refused::TooMany(Some(wait)))?;
    let places = async {
        let own = app.searches.wait(reader.workspace, TURN).await?;
        let shared = app.all_searches.wait((), TURN).await?;
        Ok::<_, Error>([own, shared])
    };
    let places = timeout(TURN, places).await.ok().and_then(Result::ok);
    let _places = places.ok_or(Refused::TooMany(Some(LATER)))?;
    search.await
}

/// The words to look for, folded.
fn words_in(typed: &str) -> Result<Vec<String>, Refused> {
    let query = Query::new(typed);
    let is_only_signs = query.is_empty() && !query.is_blank();
    if is_only_signs || !limits::fits(typed, limits::SEARCH) {
        return Err(Refused::MALFORMED);
    }
    Ok(query.words().to_vec())
}

fn check_days(from: Option<Timestamp>, until: Option<Timestamp>) -> Result<(), Refused> {
    match (from, until) {
        (Some(from), Some(until)) if from >= until => Err(Refused::MALFORMED),
        _ => Ok(()),
    }
}

/// Rights and texts in one picture, that no search can hold on to for long.
async fn look(
    pool: &PgPool,
    reader: Reader,
) -> Result<(Transaction<'static, Postgres>, Visible), Refused> {
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    sqlx::query("SET LOCAL statement_timeout = '5s'")
        .execute(&mut *tx)
        .await?;
    let Reader { workspace, member } = reader;
    let visible = visible(&mut tx, workspace, &[member], None).await?;
    if !visible.is_active(member) {
        return Err(Refused::Unavailable);
    }
    Ok((tx, visible))
}

/// Every conversation that the reader sees.
fn places(visible: &Visible) -> Vec<i64> {
    let places = visible.all().into_iter().filter_map(|scope| match scope {
        Scope::Conversation { id } => Some(id.into()),
        _ => None,
    });
    places.collect()
}

/// The same for projects.
fn projects(visible: &Visible) -> Vec<i64> {
    let projects = visible.all().into_iter().filter_map(|scope| match scope {
        Scope::Project { id } => Some(id.into()),
        _ => None,
    });
    projects.collect()
}

/// Whether `column`, which is folded, has the word. The column is a name in
/// this program, never something that came from outside.
fn push_word(query: &mut QueryBuilder<Postgres>, column: &'static str, word: &str) {
    query.push(column);
    if word.chars().nth(1).is_none() {
        // One letter is in every text, so it only counts at the start of a word.
        // The query lets through only letters and digits, which mean nothing
        // else here.
        query.push(" COLLATE \"pg_c_utf8\" ~ ");
        query.push_bind(format!("(^|[^[:alnum:]]){word}"));
    } else {
        query.push(" LIKE ");
        query.push_bind(format!("%{}%", escaped(word)));
    }
}

/// Signs with a meaning for `LIKE` are plain ones here.
fn escaped(word: &str) -> String {
    let mut escaped = String::with_capacity(word.len());
    for letter in word.chars() {
        if matches!(letter, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(letter);
    }
    escaped
}

/// Adds the days. As with [`push_word`], the column never comes from outside.
fn push_days(
    query: &mut QueryBuilder<Postgres>,
    column: &'static str,
    from: Option<Timestamp>,
    until: Option<Timestamp>,
) -> Result<()> {
    if let Some(from) = from {
        query.push(" AND ").push(column);
        query.push(" >= ").push_bind(time_of(from)?);
    }
    if let Some(until) = until {
        query.push(" AND ").push(column);
        query.push(" < ").push_bind(time_of(until)?);
    }
    Ok(())
}

/// How many rows there are, as far as anyone counts.
async fn count(
    conn: &mut sqlx::PgConnection,
    condition: impl FnOnce(&mut QueryBuilder<Postgres>) -> Result<()>,
    from: &'static str,
) -> Result<u32> {
    let mut query = QueryBuilder::new("SELECT count(*) FROM (SELECT 1 FROM ");
    query.push(from).push(" WHERE ");
    condition(&mut query)?;
    query.push(" LIMIT ").push_bind(i64::from(limits::COUNTED));
    query.push(") AS found");
    // Planned anew each time, because the best way depends on the words.
    let query = query.build_query_scalar::<i64>().persistent(false);
    Ok(query.fetch_one(conn).await?.try_into()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_are_plain() {
        assert_eq!(escaped(r"100%_a\b"), r"100\%\_a\\b");
        assert_eq!(
            words_in("  Laporan 100%_a\\b ").unwrap(),
            ["laporan", "100", "a", "b"]
        );
        assert_eq!(words_in(" ").unwrap(), Vec::<String>::new());
        assert!(words_in("%").is_err());
        assert!(words_in(&"a".repeat(limits::SEARCH + 1)).is_err());
    }
}
