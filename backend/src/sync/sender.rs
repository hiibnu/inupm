//! One task per workspace that tells its connections what changed. Catching up
//! and staying up to date are the same thing here: a new connection is one that
//! is further behind.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use inupm_protocol::{GoodbyeReason, MemberId, ServerFrame, WorkspaceId};
use sqlx::{PgConnection, PgPool};
use tokio::{
    sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc},
    task::AbortHandle,
    time::sleep,
};

use super::{look, news::News};
use crate::{
    Result,
    api::{App, Reader},
    auth::still_open,
    workspaces::visible,
};

/// Frames that wait for one connection at most.
const QUEUE: usize = 16;
/// Bytes that wait for one connection at most, besides the frame on its way. A
/// larger frame waits alone.
const QUEUE_BYTES: u32 = 8 * 1024 * 1024;
const TRY_AGAIN: Duration = Duration::from_secs(1);

/// What a connection has to pass on. That the queue ends without a goodbye
/// means that the reader was too slow, or that the server ends.
pub enum Outgoing {
    /// With its place in the queue, which is free once this is dropped.
    Frame(String, OwnedSemaphorePermit),
    Goodbye(GoodbyeReason),
}

struct Connection {
    reader: MemberId,
    session: i64,
    /// The reader has everything up to here, or it is in the queue.
    cursor: i64,
    queue: mpsc::Sender<Outgoing>,
    /// One for each byte that may wait.
    room: Arc<Semaphore>,
}

impl Connection {
    /// Whether there was room for it.
    fn pass_on(&self, frame: String) -> bool {
        let bytes = u32::try_from(frame.len()).map_or(QUEUE_BYTES, |it| it.min(QUEUE_BYTES));
        let place = self.room.clone().try_acquire_many_owned(bytes);
        place.is_ok_and(|place| self.queue.try_send(Outgoing::Frame(frame, place)).is_ok())
    }

    fn say_goodbye(&self, reason: GoodbyeReason) {
        // Without room for it, the end of the queue says that they should come
        // back, and the door tells them the rest.
        if self.queue.try_send(Outgoing::Goodbye(reason)).is_err() {
            tracing::debug!("no room for a goodbye");
        }
    }
}

#[derive(Default)]
struct Room {
    wake: Notify,
    /// Not known to the sender yet. Only touched with the hub locked.
    arrivals: Mutex<Vec<Connection>>,
}

/// The senders that run.
#[derive(Default)]
pub struct Hub(Mutex<HashMap<WorkspaceId, (Arc<Room>, AbortHandle)>>);

impl Hub {
    /// Tells the sender that something changed or that a connection ended.
    pub fn wake(&self, workspace: WorkspaceId) {
        let rooms = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((room, _)) = rooms.get(&workspace) {
            room.wake.notify_one();
        }
    }

    /// Tells every sender, if nobody knows which of them it is for.
    pub fn wake_all(&self) {
        let rooms = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for (room, _) in rooms.values() {
            room.wake.notify_one();
        }
    }

    /// Adds a reader who has everything up to `cursor`, let in by a session.
    pub fn join(
        app: &Arc<App>,
        Reader { workspace, member }: Reader,
        session: i64,
        cursor: i64,
    ) -> mpsc::Receiver<Outgoing> {
        let (queue, outgoing) = mpsc::channel(QUEUE);
        let mut rooms = app.hub.0.lock().unwrap_or_else(PoisonError::into_inner);
        let running = rooms
            .get(&workspace)
            .filter(|(_, sender)| !sender.is_finished());
        let room = if let Some((room, _)) = running {
            room.clone()
        } else {
            let room = Arc::new(Room::default());
            let sender = app
                .running
                .spawn(send(app.clone(), workspace, room.clone()));
            rooms.insert(workspace, (room.clone(), sender));
            room
        };
        room.arrivals().push(Connection {
            reader: member,
            session,
            cursor,
            queue,
            room: Arc::new(Semaphore::new(QUEUE_BYTES as usize)),
        });
        room.wake.notify_one();
        outgoing
    }

    /// Forgets a sender without connections, unless one arrives just now.
    fn close(&self, workspace: WorkspaceId, room: &Room) -> bool {
        let mut rooms = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_empty = room.arrivals().is_empty();
        if is_empty {
            rooms.remove(&workspace);
        }
        is_empty
    }
}

impl Room {
    fn arrivals(&self) -> std::sync::MutexGuard<'_, Vec<Connection>> {
        self.arrivals.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

async fn send(app: Arc<App>, workspace: WorkspaceId, room: Arc<Room>) {
    let mut connections = Vec::new();
    let mut has_failed = false;
    loop {
        if has_failed {
            sleep(TRY_AGAIN).await;
        } else {
            room.wake.notified().await;
        }
        connections.append(&mut room.arrivals());
        connections.retain(|it: &Connection| !it.queue.is_closed());
        if connections.is_empty() {
            if app.hub.close(workspace, &room) {
                return;
            }
            // Someone arrived in between.
            has_failed = false;
            room.wake.notify_one();
            continue;
        }
        let passed = pass(&app.pool, workspace, &mut connections).await;
        has_failed = passed.is_err();
        if let Err(error) = passed {
            tracing::error!(%workspace, %error, "nothing could be delivered");
        }
    }
}

/// Brings every connection up to the last number. After an error, no cursor
/// has moved.
async fn pass(
    pool: &PgPool,
    workspace: WorkspaceId,
    connections: &mut Vec<Connection>,
) -> Result<()> {
    let (mut tx, counter) = look(pool, workspace).await?;
    let to = counter.seq;
    let gone = gone(&mut tx, workspace, connections).await?;
    connections.retain(|it| match gone(it) {
        Some(reason) => {
            it.say_goodbye(reason);
            false
        }
        None => true,
    });
    // What they miss is gone, or never was. The next hello tells them so.
    connections.retain(|it| (counter.forgotten_seq..=to).contains(&it.cursor));
    let behind = connections.iter().filter(|it| it.cursor < to);
    let Some(after) = behind.clone().map(|it| it.cursor).min() else {
        return Ok(());
    };
    let mut readers: Vec<_> = behind.map(|it| it.reader).collect();
    readers.sort_unstable();
    readers.dedup();
    let news = News::load(&mut tx, workspace, &readers, after, to).await?;
    tx.commit().await?;

    let mut frames = Vec::with_capacity(connections.len());
    for it in connections.iter() {
        frames.push(if it.cursor < to {
            let delivery = news.delivery(it.reader, it.cursor)?;
            Some(serde_json::to_string(&ServerFrame::Delivery(delivery))?)
        } else {
            None
        });
    }
    let mut frames = frames.into_iter();
    connections.retain_mut(|it| {
        let frame = frames.next().flatten();
        if it.cursor == to {
            return true;
        }
        it.cursor = to;
        // One reader who does not keep up must not hold up the others.
        frame.is_some_and(|frame| it.pass_on(frame))
    });
    Ok(())
}

/// Why a connection must end, looked up for all of them, because signing out
/// has no number.
async fn gone(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    connections: &[Connection],
) -> Result<impl Fn(&Connection) -> Option<GoodbyeReason> + use<>> {
    let sessions: Vec<_> = connections.iter().map(|it| it.session).collect();
    let open: HashSet<_> = still_open(conn, &sessions).await?.into_iter().collect();
    let readers: Vec<_> = connections.iter().map(|it| it.reader).collect();
    let visible = visible(conn, workspace, &readers, Some(&BTreeSet::new())).await?;
    Ok(move |it: &Connection| {
        if !open.contains(&it.session) {
            Some(GoodbyeReason::SignedOut)
        } else if !visible.is_active(it.reader) {
            Some(GoodbyeReason::Removed)
        } else {
            None
        }
    })
}
