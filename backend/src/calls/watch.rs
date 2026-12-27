//! Keeps LiveKit and the database the same: whoever has no seat goes, and whoever
//! is gone loses theirs. Section 76 of `docs/ARCHITECTURE.md`.

use std::{
    collections::{BTreeSet, HashSet},
    mem,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use inupm_protocol::{Access, CallSeat, WorkspaceId};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;
use tokio::{
    sync::Notify,
    task::{JoinError, JoinSet},
    time::Instant,
};

use super::{
    livekit::LiveKit,
    seats::{self, room_name},
};
use crate::{
    Error, Result,
    api::App,
    workspaces::{Alone, Stop},
};

/// Between two sweeps while there is a call.
const EVERY: Duration = Duration::from_secs(10);
/// While there is none, only for rooms that were left over.
const REST: Duration = Duration::from_mins(1);
/// How long someone may take to connect, or to come back.
const GRACE: time::Duration = time::Duration::seconds(30);
const LONGEST: time::Duration = time::Duration::hours(12);
/// Rooms that are looked at side by side.
// shortcut: a busy company with as many calls still holds up the others, give each
// company places of its own when one has that many.
const AT_ONCE: usize = 16;

/// The rooms where something happened that nobody looked at yet, by their names.
#[derive(Default)]
pub struct Watch {
    rooms: Mutex<BTreeSet<String>>,
    wake: Notify,
}

impl Watch {
    /// Can be called before the commit: whoever looks waits for the lock before
    /// they decide anything. But the call must have been there before.
    pub fn look(&self, room: String) {
        let mut rooms = self.rooms.lock().unwrap_or_else(PoisonError::into_inner);
        rooms.insert(room);
        self.wake.notify_one();
    }

    fn take(&self) -> BTreeSet<String> {
        mem::take(&mut *self.rooms.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The one watcher of this server. It ends after the rooms it is at. One that
/// takes long, because its company is busy, holds up no other.
pub fn start(app: &Arc<App>) {
    let watcher = Arc::clone(app);
    let mut is_stopping = app.is_stopping.clone();
    app.running.spawn(async move {
        let mut next = Instant::now();
        let mut waiting = BTreeSet::new();
        let mut looking = JoinSet::new();
        while !*is_stopping.borrow() {
            let told = watcher.calls.take();
            if !told.is_empty() {
                // Somebody calls, so the next sweep is not far.
                next = next.min(Instant::now() + EVERY);
                waiting.extend(told);
            }
            if next <= Instant::now() {
                let wait = match sweep(&watcher, &mut waiting).await {
                    // Without LiveKit no new ones come either.
                    Ok(false) if watcher.livekit.is_none() => break,
                    Ok(false) => REST,
                    Ok(true) => EVERY,
                    Err(error) => {
                        tracing::error!(%error, "the calls could not be looked at");
                        EVERY
                    }
                };
                next = Instant::now() + wait;
            }
            while looking.len() < AT_ONCE
                && let Some(room) = waiting.pop_first()
            {
                looking.spawn(look_at(Arc::clone(&watcher), room));
            }
            tokio::select! {
                _ = is_stopping.wait_for(|it| *it) => {}
                () = watcher.calls.wake.notified() => {}
                () = tokio::time::sleep_until(next) => {}
                Some(done) = looking.join_next() => note(done),
            }
        }
        while let Some(done) = looking.join_next().await {
            note(done);
        }
    });
}

/// Finds every call that lives and every room that is left over. Returns whether
/// any lives.
async fn sweep(app: &App, waiting: &mut BTreeSet<String>) -> Result<bool> {
    // Before the database: a room is made after its call was committed, so none
    // that is listed here is only not known yet.
    if let Some(livekit) = &app.livekit {
        match livekit.rooms().await {
            Ok(found) => waiting.extend(found),
            Err(error) => tracing::warn!(%error, "the rooms could not be listed"),
        }
    }
    let live = "SELECT room FROM calls WHERE ended_at IS NULL";
    let live: Vec<Vec<u8>> = sqlx::query_scalar(live).fetch_all(&app.pool).await?;
    waiting.extend(live.iter().map(|it| room_name(it)));
    Ok(!live.is_empty())
}

async fn look_at(app: Arc<App>, room: String) {
    if let Err(error) = reconcile(&app, &room).await {
        tracing::warn!(%error, "a call could not be looked at");
    }
}

fn note(done: Result<(), JoinError>) {
    if let Err(error) = done {
        tracing::error!(panicked = error.is_panic(), "looking at a call broke");
    }
}

/// Brings one call and its room together. At any time, twice at once, and as
/// often as one likes.
async fn reconcile(app: &App, room: &str) -> Result<()> {
    let place = match seats::room_of(room) {
        Some(bytes) => seats::place_of(&app.pool, &bytes).await?,
        None => None,
    };
    let livekit = app.livekit.as_ref();
    let Some((workspace, call, true)) = place else {
        return match livekit {
            Some(livekit) => livekit.delete(room).await,
            None => Ok(()),
        };
    };
    let here = match livekit {
        Some(livekit) => match people(livekit, room).await {
            Ok(here) => here,
            Err(error) => {
                // Then nobody can hear anybody either.
                tracing::warn!(%error, "nobody counts as connected");
                HashSet::new()
            }
        },
        None => HashSet::new(),
    };
    let settled = settle(app, workspace, call, &here).await;
    // Also after an error, which may hide a commit that went through.
    app.hub.wake(workspace);
    let left = settled?;
    let Some(livekit) = livekit else {
        return Ok(());
    };
    if left.is_empty() {
        return livekit.delete(room).await;
    }
    for identity in here.difference(&left) {
        livekit.remove(room, identity).await?;
    }
    Ok(())
}

/// Who is in the room, which is there afterwards.
async fn people(livekit: &LiveKit, room: &str) -> Result<HashSet<String>> {
    // A LiveKit that started again has forgotten it.
    livekit.create(room).await?;
    livekit.people(room).await
}

#[derive(FromRow)]
struct Seat {
    member_id: i64,
    stay: i64,
    came_at: OffsetDateTime,
    heard_at: Option<OffsetDateTime>,
    missing_at: Option<OffsetDateTime>,
    is_signed_in: bool,
}

impl Seat {
    fn identity(&self) -> Result<String> {
        let seat = CallSeat {
            member: self.member_id.try_into()?,
            stay: self.stay.try_into()?,
        };
        Ok(seat.to_string())
    }
}

/// Decides about every seat of a call, with who is at LiveKit. Returns the
/// identities that may be there, which are none once the call is over.
async fn settle(
    app: &App,
    workspace: WorkspaceId,
    call: i64,
    here: &HashSet<String>,
) -> Result<HashSet<String>> {
    let _turn = app.turn(workspace).await?;
    let Some(mut alone) = Alone::begin(&app.pool, workspace).await? else {
        return Ok(HashSet::new());
    };
    let now = alone.now;
    // Again, because everything may have changed since.
    let begun = "
        SELECT begun_by, begun_at FROM calls
        WHERE workspace_id = $1 AND id = $2 AND ended_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, OffsetDateTime)>(begun);
    let query = query.bind(i64::from(workspace)).bind(call);
    let Some((by, begun_at)) = query.fetch_optional(alone.conn()).await? else {
        return Ok(HashSet::new());
    };
    let [mut heard, mut missing, mut over] = [const { Vec::new() }; 3];
    for seat in open_seats(alone.conn(), workspace, call).await? {
        let is_here = here.contains(&seat.identity()?);
        let waits_since = if is_here {
            None
        } else if seat.heard_at.is_some() {
            Some(seat.missing_at.unwrap_or(now))
        } else {
            Some(seat.came_at)
        };
        if !seat.is_signed_in || waits_since.is_some_and(|it| now - it >= GRACE) {
            over.push(seat.stay);
        } else if is_here && (seat.heard_at.is_none() || seat.missing_at.is_some()) {
            heard.push(seat.stay);
        } else if !is_here && seat.heard_at.is_some() && seat.missing_at.is_none() {
            missing.push(seat.stay);
        }
    }
    // Neither is told to anybody.
    let note = "
        UPDATE call_people SET heard_at = coalesce(heard_at, $4),
            missing_at = CASE WHEN stay = ANY($3) THEN $4 END
        WHERE workspace_id = $1 AND (stay = ANY($2) OR stay = ANY($3))
    ";
    let query = sqlx::query(note).bind(i64::from(workspace));
    let query = query.bind(heard).bind(missing).bind(now);
    query.execute(alone.conn()).await?;

    // Whose name it is in says nothing here.
    let mut change = alone.change(by.try_into()?, Access::Guest, app.into());
    let is_too_long = now - begun_at >= LONGEST;
    let ended = if is_too_long || app.livekit.is_none() {
        seats::stop(&mut change, call).await
    } else {
        seats::end(&mut change, &over).await
    };
    ended.map_err(failure)?;
    let left = open_seats(change.conn, workspace, call).await?;
    let left = left.iter().map(Seat::identity).collect();
    let events = change.finish().await?;
    alone.commit(events).await?;
    left
}

fn failure(stop: Stop) -> Error {
    match stop {
        Stop::Failed(error) => error,
        _ => Error::Bug("the end of a seat was refused"),
    }
}

async fn open_seats(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    call: i64,
) -> Result<Vec<Seat>> {
    let seats = "
        SELECT p.member_id, p.stay, p.came_at, p.heard_at, p.missing_at,
            EXISTS (
                SELECT 1 FROM sessions s
                WHERE s.id = p.session_id AND s.revoked_at IS NULL AND s.expires_at > now()
            ) AS is_signed_in
        FROM call_people p
        WHERE p.workspace_id = $1 AND p.call_id = $2 AND p.left_at IS NULL
    ";
    let query = sqlx::query_as(seats).bind(i64::from(workspace));
    Ok(query.bind(call).fetch_all(conn).await?)
}

/// The application of this session is signed out, so its seat ends soon.
pub async fn signed_out(app: &App, session: i64) -> Result<()> {
    let find = "
        SELECT k.room FROM call_people p
        JOIN calls k ON k.workspace_id = p.workspace_id AND k.id = p.call_id
        WHERE p.session_id = $1 AND p.left_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, Vec<u8>>(find).bind(session);
    for room in query.fetch_all(&app.pool).await? {
        app.calls.look(room_name(&room));
    }
    Ok(())
}
