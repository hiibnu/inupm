//! What happens at a time, without anyone asking for it. Triggers keep the
//! table of jobs in step with what they follow from, so nothing here adds or
//! removes one. Section 57 of `docs/ARCHITECTURE.md`.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use inupm_protocol::{MemberId, MessageId, WorkspaceId};
use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;

use crate::{
    Error, Result,
    api::App,
    calls::Watch,
    inbox,
    limits::Limits,
    sync::Events,
    workspaces::{Deed, Mint, Moment, Step, Stop, Tools, by_itself, lock, moment},
};

/// The kinds that this server does. One that is not here stays in the table, and
/// nobody wakes up for it.
const KINDS: &[&str] = &["send", "wake", "quiet", "dates", "ring", "rule", "clock"];
/// Jobs that are looked at under one lock.
const ROUND: i64 = 100;
/// How long one round keeps the lock before it leaves the rest to the next one.
/// Whoever types a message meanwhile waits for it.
const LONGEST: Duration = Duration::from_millis(250);
/// How long one company that is busy may keep the others waiting. Longer than a
/// round of another server takes.
const PATIENCE: Duration = Duration::from_secs(2);
/// The longest sleep, for another server on the same database and for a clock
/// that was set.
const REST: Duration = Duration::from_mins(1);
/// After a round that failed as a whole.
const RETRY: Duration = Duration::from_secs(5);
/// Doubles with every try up to here, in minutes.
const LONGEST_WAIT: i64 = 60;

/// The one worker of this server. It ends after the round it is in.
pub fn start(app: &Arc<App>) {
    let worker = Arc::clone(app);
    let mut is_stopping = app.is_stopping.clone();
    app.running.spawn(async move {
        while !*is_stopping.borrow() {
            let wait = match work(&worker, || *worker.is_stopping.borrow()).await {
                Ok(wait) => wait,
                Err(error) => {
                    tracing::error!(%error, "the jobs could not be looked at");
                    RETRY
                }
            };
            tokio::select! {
                _ = is_stopping.wait_for(|it| *it) => {}
                () = worker.alarm.notified() => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
    });
}

/// Does everything that is due, and returns how long there is nothing to do.
async fn work(app: &App, is_over: impl Fn() -> bool) -> Result<Duration> {
    let mut turns = Turns::default();
    while !is_over() {
        let now = moment(&mut *app.pool.acquire().await?).await?;
        let Some(workspace) = turns.next(&app.pool, now).await? else {
            break;
        };
        match round(&app.pool, app.into(), workspace, now, PATIENCE).await {
            Ok(()) => {}
            // It is not the fault of the others.
            Err(error) => {
                let workspace = i64::from(workspace);
                tracing::error!(workspace, %error, "a round of jobs failed");
                turns.stuck.push(workspace);
            }
        }
        // Also after an error, which may hide a commit that went through.
        app.hub.wake(workspace);
    }
    let longest = if turns.stuck.is_empty() { REST } else { RETRY };
    let first = "
        SELECT extract(epoch FROM next_at - clock_timestamp())::float8 FROM jobs
        WHERE kind = ANY($1) AND NOT workspace_id = ANY($2) ORDER BY next_at LIMIT 1
    ";
    let query = sqlx::query_scalar::<_, f64>(first).bind(KINDS);
    let query = query.bind(&turns.stuck);
    let Some(seconds) = query.fetch_optional(&app.pool).await? else {
        return Ok(longest);
    };
    // An error means that it became due meanwhile.
    let wait = Duration::try_from_secs_f64(seconds).unwrap_or(Duration::ZERO);
    Ok(wait.min(longest))
}

/// Does everything that is due at `now`, for a test that wants to choose the
/// time. The server itself does the same with the time of the database.
pub async fn run_due(pool: &PgPool, now: OffsetDateTime) -> Result<()> {
    let (mint, limits, calls) = (Mint::default(), Limits::default(), Watch::default());
    let tools = Tools {
        mint: &mint,
        limits: &limits,
        calls: &calls,
    };
    let mut turns = Turns::default();
    while let Some(workspace) = turns.next(pool, now).await? {
        // For ever, because a test says who comes first.
        round(pool, tools, workspace, now, Duration::ZERO).await?;
    }
    Ok(())
}

/// Whose turn it is, so that one with much to do does not come before all the
/// others.
#[derive(Default)]
struct Turns {
    had: Vec<i64>,
    /// These failed, and wait for the next time that the worker looks.
    stuck: Vec<i64>,
}

impl Turns {
    async fn next(&mut self, pool: &PgPool, now: OffsetDateTime) -> Result<Option<WorkspaceId>> {
        let mut found = oldest(pool, now, &[&*self.had, &self.stuck].concat()).await?;
        if found.is_none() && !self.had.is_empty() {
            self.had.clear();
            found = oldest(pool, now, &self.stuck).await?;
        }
        self.had.extend(found);
        Ok(found.map(WorkspaceId::try_from).transpose()?)
    }
}

/// The workspace with the oldest job that is due.
async fn oldest(pool: &PgPool, now: OffsetDateTime, but: &[i64]) -> Result<Option<i64>> {
    let oldest = "
        SELECT workspace_id FROM jobs
        WHERE next_at <= $1 AND kind = ANY($2) AND NOT workspace_id = ANY($3)
        ORDER BY next_at LIMIT 1
    ";
    let query = sqlx::query_scalar(oldest).bind(now).bind(KINDS);
    Ok(query.bind(but).fetch_optional(pool).await?)
}

#[derive(FromRow)]
struct Job {
    kind: String,
    about: i64,
}

/// One change of a workspace with some of the jobs that are due in it. Fails if
/// it does not get the lock within `patience`, where zero means for ever.
async fn round(
    pool: &PgPool,
    tools: Tools<'_>,
    workspace: WorkspaceId,
    now: OffsetDateTime,
    patience: Duration,
) -> Result<()> {
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await?;
    wait_at_most(&mut tx, patience).await?;
    let Some(seq) = lock(&mut tx, workspace).await? else {
        return Ok(());
    };
    // Only the first lock is one that others hold for long.
    wait_at_most(&mut tx, Duration::ZERO).await?;
    let began = Instant::now();
    // Only now: what another worker did meanwhile is not there any more. One
    // command can set off thousands of rules, so everything else comes first.
    let due = "
        SELECT kind, about FROM jobs
        WHERE workspace_id = $1 AND next_at <= $2 AND kind = ANY($3)
        ORDER BY kind = 'rule', due_at, about LIMIT $4
    ";
    let query = sqlx::query_as::<_, Job>(due).bind(i64::from(workspace));
    let query = query.bind(now).bind(KINDS).bind(ROUND);
    let jobs = query.fetch_all(&mut *tx).await?;
    let at = Moment {
        workspace,
        seq,
        now,
        tools,
    };
    let mut events = Events::default();
    for job in jobs {
        match run(&mut tx, at, &job).await {
            Ok(more) => events.extend(more),
            // Its author told others too much. That is no fault of the job.
            Err(Stop::TooMany(wait)) => wait_for(&mut tx, at, &job, wait).await?,
            Err(stop) => {
                let error = match stop {
                    Stop::Failed(error) => error,
                    _ => Error::Bug("a job that was refused"),
                };
                let id = i64::from(workspace);
                tracing::error!(workspace = id, kind = job.kind, %error, "a job failed");
                try_later(&mut tx, at, &job).await?;
            }
        }
        if began.elapsed() > LONGEST {
            break;
        }
    }
    events.store(&mut tx, workspace, seq, now).await?;
    tx.commit().await?;
    Ok(())
}

async fn wait_at_most(conn: &mut PgConnection, time: Duration) -> Result<()> {
    let set = "SELECT set_config('lock_timeout', $1, true)";
    let millis = time.as_millis().to_string();
    sqlx::query(set).bind(millis).execute(conn).await?;
    Ok(())
}

async fn run(conn: &mut PgConnection, at: Moment<'_>, job: &Job) -> Step<Events> {
    match job.kind.as_str() {
        "send" => send(conn, at, job.about.try_into()?).await,
        "wake" => {
            let whose = "SELECT member_id FROM inbox_items WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query_scalar::<_, i64>(whose).bind(i64::from(at.workspace));
            let member = query.bind(job.about).fetch_one(&mut *conn).await?;
            let deed = Deed::Wake(job.about);
            by_itself(conn, at, member.try_into()?, deed).await
        }
        "quiet" => by_itself(conn, at, job.about.try_into()?, Deed::EndQuiet).await,
        "dates" => Ok(inbox::morning(conn, at).await?),
        "ring" => {
            let whose = "SELECT begun_by FROM calls WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query_scalar::<_, i64>(whose).bind(i64::from(at.workspace));
            let member = query.bind(job.about).fetch_one(&mut *conn).await?;
            let deed = Deed::StopRinging(job.about.try_into()?);
            by_itself(conn, at, member.try_into()?, deed).await
        }
        "rule" => {
            let whose = "
                SELECT rules.runs_as FROM rule_calls JOIN rules USING (workspace_id)
                WHERE workspace_id = $1 AND rule_calls.id = $2 AND rules.id = rule_calls.rule_id
            ";
            let query = sqlx::query_scalar::<_, i64>(whose).bind(i64::from(at.workspace));
            // One before it in this round can have dropped it.
            let Some(member) = query.bind(job.about).fetch_optional(&mut *conn).await? else {
                return Ok(Events::default());
            };
            by_itself(conn, at, member.try_into()?, Deed::Answer(job.about)).await
        }
        "clock" => {
            let whose = "SELECT runs_as FROM rules WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query_scalar::<_, i64>(whose).bind(i64::from(at.workspace));
            let member = query.bind(job.about).fetch_one(&mut *conn).await?;
            let deed = Deed::LookAtClock(job.about.try_into()?);
            by_itself(conn, at, member.try_into()?, deed).await
        }
        _ => Err(Error::Bug("a job that nobody does").into()),
    }
}

async fn send(conn: &mut PgConnection, at: Moment<'_>, message: MessageId) -> Step<Events> {
    let author = "SELECT author_id FROM scheduled_messages WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query_scalar::<_, i64>(author).bind(i64::from(at.workspace));
    let author = query.bind(i64::from(message)).fetch_one(&mut *conn).await?;
    let author = MemberId::try_from(author)?;
    match by_itself(conn, at, author, Deed::Send(message)).await {
        Err(Stop::Refused(_)) => by_itself(conn, at, author, Deed::SetAside(message)).await,
        sent => sent,
    }
}

/// It counts as one try, however often that happens: only what was tried may wait
/// longer than its time.
async fn wait_for(conn: &mut PgConnection, at: Moment<'_>, job: &Job, seconds: u32) -> Result<()> {
    let update = "
        UPDATE jobs SET tries = greatest(tries, 1),
            next_at = $4 + $5 * interval '1 second'
        WHERE workspace_id = $1 AND kind = $2 AND about = $3
    ";
    let query = sqlx::query(update).bind(i64::from(at.workspace));
    let query = query.bind(&job.kind).bind(job.about);
    query
        .bind(at.now)
        .bind(i64::from(seconds))
        .execute(conn)
        .await?;
    Ok(())
}

async fn try_later(conn: &mut PgConnection, at: Moment<'_>, job: &Job) -> Result<()> {
    let update = "
        UPDATE jobs SET tries = tries + 1,
            next_at = $4 + least(2 ^ least(tries + 1, 10), $5) * interval '1 minute'
        WHERE workspace_id = $1 AND kind = $2 AND about = $3
    ";
    let query = sqlx::query(update).bind(i64::from(at.workspace));
    let query = query.bind(&job.kind).bind(job.about);
    query.bind(at.now).bind(LONGEST_WAIT).execute(conn).await?;
    Ok(())
}
