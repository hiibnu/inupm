//! Which workspaces have connections, and what goes between a connection and
//! the sender of its workspace.

use std::{
    collections::HashMap,
    mem,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use inupm_protocol::{GoodbyeReason, Lane, Load, MemberId, WorkspaceId, limits};
use tokio::{
    sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc},
    task::AbortHandle,
};

use super::sender::send;
use crate::api::{App, Reader};

/// Frames that wait for one connection at most.
const QUEUE: usize = 16;
/// Bytes that wait for one connection at most, besides the frame on its way. A
/// larger frame waits alone.
const QUEUE_BYTES: u32 = 8 * 1024 * 1024;
/// A larger delivery also needs a place among the large ones of its workspace.
const LARGE: usize = 1024 * 1024;
/// Bytes of large deliveries to one workspace that wait or are on their way, so
/// that opening a channel does not take memory for everyone at once. A larger
/// one goes alone.
/// shortcut: someone who reads slowly on purpose on many connections keeps the
/// others from large ones, until places for each member are needed.
pub const LARGE_BYTES: u32 = 32 * 1024 * 1024;
/// Signs of writing that wait for one sender at most.
const WRITING: usize = 256;

/// What a connection has to pass on. That the queue ends without a goodbye
/// means that the reader was too slow, or that the server ends.
pub enum Outgoing {
    /// With its place in the queue, which is free once this is dropped. Without
    /// one if it may be lost.
    Frame(Arc<str>, Option<OwnedSemaphorePermit>),
    /// The same with its place among the large ones, which it needs until it was
    /// taken.
    Large(Arc<str>, OwnedSemaphorePermit, OwnedSemaphorePermit),
    Goodbye(GoodbyeReason),
}

/// A connection as the sender knows it.
pub struct Connection {
    pub id: u64,
    pub reader: MemberId,
    pub session: i64,
    /// The reader has everything up to here, or it is in the queue.
    pub cursor: i64,
    /// Whether they were not told yet who is there, or missed a change of it.
    pub needs_whole: bool,
    /// Among the large ones, for a delivery that had no place there.
    waits_for: u32,
    queue: mpsc::Sender<Outgoing>,
    /// One for each byte that may wait.
    room: Arc<Semaphore>,
}

/// One for each byte, or all there are.
fn places(frame: &str, all: u32) -> u32 {
    u32::try_from(frame.len()).map_or(all, |it| it.min(all))
}

impl Connection {
    pub fn is_over(&self) -> bool {
        self.queue.is_closed()
    }

    /// Whether there was room for it.
    pub fn pass_on(&self, frame: String) -> bool {
        self.put(frame, None)
    }

    fn put(&self, frame: String, large: Option<OwnedSemaphorePermit>) -> bool {
        let bytes = places(&frame, QUEUE_BYTES);
        let Ok(place) = self.room.clone().try_acquire_many_owned(bytes) else {
            return false;
        };
        let frame = match large {
            Some(large) => Outgoing::Large(frame.into(), place, large),
            None => Outgoing::Frame(frame.into(), Some(place)),
        };
        self.queue.try_send(frame).is_ok()
    }

    /// Passes on everything up to `to`. If it is large and has no place, the
    /// reader stays behind until there is one. False if there was no room in
    /// the queue.
    pub fn deliver(&mut self, frame: String, to: i64, large: &Arc<Semaphore>) -> bool {
        self.waits_for = 0;
        let mut place = None;
        if frame.len() > LARGE {
            let bytes = places(&frame, LARGE_BYTES);
            place = large.clone().try_acquire_many_owned(bytes).ok();
            if place.is_none() {
                self.waits_for = bytes;
                return true;
            }
        }
        self.cursor = to;
        self.put(frame, place)
    }

    /// Whether what they wait for could have a place by now.
    pub fn may_go_on(&self, large: &Semaphore) -> bool {
        large.available_permits() >= self.waits_for as usize
    }

    /// Passes on something that may be lost, if it holds up nothing that may
    /// not.
    pub fn mention(&self, frame: Arc<str>) -> bool {
        self.queue.capacity() > QUEUE / 2
            && self.queue.try_send(Outgoing::Frame(frame, None)).is_ok()
    }

    /// Whether something with a number waits, which only that kind has a place
    /// for.
    pub fn is_behind(&self) -> bool {
        self.room.available_permits() < QUEUE_BYTES as usize
    }

    pub fn say_goodbye(&self, reason: GoodbyeReason) {
        // Without room for it, the end of the queue says that they should come
        // back, and the door tells them the rest.
        if self.queue.try_send(Outgoing::Goodbye(reason)).is_err() {
            tracing::debug!("no room for a goodbye");
        }
    }
}

/// A part of a history that a connection asked for.
pub struct Asked {
    pub connection: u64,
    pub request: u32,
    pub load: Load,
    /// Lets the connection ask for another one once this is dropped.
    _place: OwnedSemaphorePermit,
}

/// Someone writes.
#[derive(Clone, Copy)]
pub struct Writing {
    pub connection: u64,
    pub lane: Lane,
}

pub struct Room {
    wake: Notify,
    /// Whether anything happened since the last pass began.
    is_due: AtomicBool,
    /// Not known to the sender yet. Only touched with the hub locked.
    arrivals: Mutex<Vec<Connection>>,
    /// Bounded by the places of the connections.
    asked: Mutex<Vec<Asked>>,
    writing: mpsc::Sender<Writing>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Room {
    fn new() -> (Arc<Self>, mpsc::Receiver<Writing>) {
        let (writing, written) = mpsc::channel(WRITING);
        let room = Self {
            wake: Notify::new(),
            is_due: AtomicBool::new(false),
            arrivals: Mutex::default(),
            asked: Mutex::default(),
            writing,
        };
        (Arc::new(room), written)
    }

    pub fn wake(&self) {
        self.is_due.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    pub async fn woken(&self) {
        self.wake.notified().await;
    }

    pub fn is_due(&self) -> bool {
        self.is_due.load(Ordering::SeqCst)
    }

    /// Everything that happens from now on needs another pass.
    pub fn begin_pass(&self) {
        self.is_due.store(false, Ordering::SeqCst);
    }

    pub fn take_arrivals(&self) -> Vec<Connection> {
        mem::take(&mut *locked(&self.arrivals))
    }

    pub fn take_asked(&self) -> Vec<Asked> {
        mem::take(&mut *locked(&self.asked))
    }
}

/// The side of a connection.
pub struct Seat {
    id: u64,
    pub news: mpsc::Receiver<Outgoing>,
    room: Arc<Room>,
    loads: Arc<Semaphore>,
}

impl Seat {
    /// Tells the sender that a large delivery was taken.
    pub fn made_room(&self) {
        self.room.wake();
    }

    /// Whether they had a place left for it. An application that keeps the rules
    /// always has.
    pub fn ask(&self, request: u32, load: Load) -> bool {
        let Ok(place) = self.loads.clone().try_acquire_owned() else {
            return false;
        };
        let asked = Asked {
            connection: self.id,
            request,
            load,
            _place: place,
        };
        locked(&self.room.asked).push(asked);
        self.room.wake();
        true
    }

    pub fn write(&self, lane: Lane) {
        let connection = self.id;
        if self
            .room
            .writing
            .try_send(Writing { connection, lane })
            .is_err()
        {
            tracing::debug!("too many people write at once");
        }
    }
}

/// The senders that run.
#[derive(Default)]
pub struct Hub {
    rooms: Mutex<HashMap<WorkspaceId, (Arc<Room>, AbortHandle)>>,
    connections: AtomicU64,
}

impl Hub {
    /// Tells the sender that something changed or that a connection ended.
    pub fn wake(&self, workspace: WorkspaceId) {
        if let Some((room, _)) = locked(&self.rooms).get(&workspace) {
            room.wake();
        }
    }

    /// Tells every sender, if nobody knows which of them it is for.
    pub fn wake_all(&self) {
        for (room, _) in locked(&self.rooms).values() {
            room.wake();
        }
    }

    /// Adds a reader who has everything up to `cursor`, let in by a session.
    pub fn join(
        app: &Arc<App>,
        Reader { workspace, member }: Reader,
        session: i64,
        cursor: i64,
    ) -> Seat {
        let id = app.hub.connections.fetch_add(1, Ordering::Relaxed);
        let (queue, news) = mpsc::channel(QUEUE);
        let mut rooms = locked(&app.hub.rooms);
        let running = rooms
            .get(&workspace)
            .filter(|(_, sender)| !sender.is_finished());
        let room = if let Some((room, _)) = running {
            room.clone()
        } else {
            let (room, written) = Room::new();
            let sender = send(app.clone(), workspace, room.clone(), written);
            let sender = app.running.spawn(sender);
            rooms.insert(workspace, (room.clone(), sender));
            room
        };
        locked(&room.arrivals).push(Connection {
            id,
            reader: member,
            session,
            cursor,
            needs_whole: true,
            waits_for: 0,
            queue,
            room: Arc::new(Semaphore::new(QUEUE_BYTES as usize)),
        });
        room.wake();
        Seat {
            id,
            news,
            room,
            loads: Arc::new(Semaphore::new(limits::LOADS)),
        }
    }

    /// Forgets a sender without connections, unless one arrives just now.
    pub fn close(&self, workspace: WorkspaceId, room: &Room) -> bool {
        let mut rooms = locked(&self.rooms);
        let is_empty = locked(&room.arrivals).is_empty();
        if is_empty {
            rooms.remove(&workspace);
        }
        is_empty
    }
}
