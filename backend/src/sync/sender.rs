//! One task per workspace that tells its connections what changed. Catching up
//! and staying up to date are the same thing here: a new connection is one that
//! is further behind.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    mem,
    sync::Arc,
    time::Duration,
};

use inupm_protocol::{GoodbyeReason, Seq, ServerFrame, WorkspaceId};
use sqlx::{PgConnection, PgPool};
use tokio::{
    sync::{Semaphore, mpsc},
    time::{Instant, sleep, sleep_until},
};

use super::{
    ephemeral::{Presence, Talks},
    hub::{Asked, Connection, LARGE_BYTES, Room, Writing},
    loads, look,
    news::News,
};
use crate::{Result, api::App, auth::still_open, chat, workspaces::visible};

const TRY_AGAIN: Duration = Duration::from_secs(1);
/// Parts of histories that one pass looks for, of one connection and of all.
const LOADS_OF_ONE: usize = 2;
const LOADS: usize = 16;

/// Everything that a sender knows. It ends with the last connection.
struct Sender {
    pool: PgPool,
    workspace: WorkspaceId,
    connections: Vec<Connection>,
    /// The longest waiting ones first.
    asked: Vec<Asked>,
    /// One for each byte of large deliveries that may be on their way.
    large: Arc<Semaphore>,
    presence: Presence,
    talks: Talks,
    /// Up to where the last pass went.
    passed: i64,
}

pub async fn send(
    app: Arc<App>,
    workspace: WorkspaceId,
    room: Arc<Room>,
    mut written: mpsc::Receiver<Writing>,
) {
    let mut sender = Sender {
        pool: app.pool.clone(),
        workspace,
        connections: Vec::new(),
        asked: Vec::new(),
        large: Arc::new(Semaphore::new(LARGE_BYTES as usize)),
        presence: Presence::default(),
        talks: Talks::default(),
        passed: -1,
    };
    let mut has_failed = false;
    loop {
        let mut writing = None;
        if has_failed {
            sleep(TRY_AGAIN).await;
        } else {
            tokio::select! {
                () = room.woken() => {}
                it = written.recv() => writing = it,
                () = until(sender.presence.due()) => {}
            }
        }
        if has_failed || room.is_due() {
            room.begin_pass();
            sender.connections.append(&mut room.take_arrivals());
            sender.connections.retain(|it| !it.is_over());
            if sender.connections.is_empty() {
                if app.hub.close(workspace, &room) {
                    return;
                }
                // Someone arrived in between.
                has_failed = false;
                room.wake();
                continue;
            }
            sender.asked.append(&mut room.take_asked());
            let passed = sender.pass().await;
            has_failed = passed.is_err();
            if let Err(error) = passed {
                tracing::error!(%workspace, %error, "nothing could be delivered");
                continue;
            }
            if sender.can_answer_more() {
                room.wake();
            }
        }
        sender.tell_presence();
        if let Some(writing) = writing
            && let Err(error) = sender.tell_writing(writing).await
        {
            tracing::error!(%workspace, %error, "nobody could hear who writes");
        }
    }
}

async fn until(moment: Option<Instant>) {
    match moment {
        Some(moment) => sleep_until(moment).await,
        None => std::future::pending().await,
    }
}

fn written(frame: &ServerFrame) -> Option<Arc<str>> {
    match serde_json::to_string(frame) {
        Ok(frame) => Some(frame.into()),
        Err(error) => {
            tracing::error!(%error, "a frame could not be written");
            None
        }
    }
}

impl Sender {
    /// Brings every connection up to the last number, unless there is no place
    /// for a large delivery yet, and answers what they asked for. After an error,
    /// a cursor has only moved together with its delivery.
    async fn pass(&mut self) -> Result<()> {
        let (mut tx, counter) = look(&self.pool, self.workspace).await?;
        let to = counter.seq;
        if self.passed != to {
            // Any change can be one of rights.
            self.talks.forget();
            self.passed = to;
        }
        self.part(&mut tx).await?;
        // What they miss is gone, or never was. The next hello tells them so.
        let is_known = |it: &Connection| (counter.forgotten_seq..=to).contains(&it.cursor);
        self.connections.retain(is_known);
        let open: HashSet<_> = self.connections.iter().map(|it| it.id).collect();
        self.asked.retain(|it| open.contains(&it.connection));

        self.deliver(&mut tx, to).await?;
        let (mut pages, failed) = self.answers(&mut tx, to).await;
        drop(tx);
        self.connections.retain(|it| {
            let mut pages = pages.remove(&it.id).unwrap_or_default().into_iter();
            // One reader who does not keep up must not hold up the others.
            if !pages.all(|page| it.pass_on(page)) {
                return false;
            }
            let has_failed = failed == Some(it.id);
            if has_failed {
                it.say_goodbye(GoodbyeReason::ComeBack);
            }
            !has_failed
        });
        Ok(())
    }

    /// Ends the connections of those who have no right to them any more, looked
    /// up for all of them, because signing out has no number. Then tells the new
    /// ones who is there.
    async fn part(&mut self, conn: &mut PgConnection) -> Result<()> {
        let sessions: Vec<_> = self.connections.iter().map(|it| it.session).collect();
        let open: HashSet<_> = still_open(conn, &sessions).await?.into_iter().collect();
        let readers = self.connections.iter().map(|it| it.reader);
        let people: Vec<_> = readers.chain(self.presence.people()).collect();
        let nowhere = BTreeSet::new();
        let visible = visible(conn, self.workspace, &people, Some(&nowhere)).await?;
        self.connections.retain(|it| {
            let reason = if !open.contains(&it.session) {
                GoodbyeReason::SignedOut
            } else if !visible.is_active(it.reader) {
                GoodbyeReason::Removed
            } else {
                return true;
            };
            it.say_goodbye(reason);
            false
        });

        let now = Instant::now();
        let here = self.connections.iter().map(|it| it.reader).collect();
        self.presence.look(&here, now);
        self.presence.retain(|it| visible.is_active(it), now);
        if self.connections.iter().any(|it| it.needs_whole)
            && let Some(whole) = written(&self.presence.whole(now))
        {
            for it in self.connections.iter_mut().filter(|it| it.needs_whole) {
                it.needs_whole = !it.mention(whole.clone());
            }
        }
        Ok(())
    }

    /// Tells each connection what it must hear, one after the other: all of it
    /// together can be more than fits into memory.
    async fn deliver(&mut self, conn: &mut PgConnection, to: i64) -> Result<()> {
        // Places can get free at any time, so who is next is said only once.
        let behind = self.connections.iter();
        let behind = behind.filter(|it| it.cursor < to && it.may_go_on(&self.large));
        let Some(after) = behind.clone().map(|it| it.cursor).min() else {
            return Ok(());
        };
        let next: HashSet<_> = behind.clone().map(|it| it.id).collect();
        let readers: BTreeSet<_> = behind.map(|it| it.reader).collect();
        let readers: Vec<_> = readers.into_iter().collect();
        let news = News::load(conn, self.workspace, &readers, after, to).await?;
        let mut slow = HashSet::new();
        for it in &mut self.connections {
            // The first ones may have taken the places meanwhile.
            if !next.contains(&it.id) || !it.may_go_on(&self.large) {
                continue;
            }
            let delivery = news.delivery(it.reader, it.cursor)?;
            let frame = serde_json::to_string(&ServerFrame::Delivery(delivery))?;
            if !it.deliver(frame, to, &self.large) {
                slow.insert(it.id);
            }
        }
        self.connections.retain(|it| !slow.contains(&it.id));
        Ok(())
    }

    /// Whether this connection still waits for its delivery of the last pass.
    fn is_behind(&self, connection: u64) -> bool {
        let mut all = self.connections.iter();
        all.any(|it| it.id == connection && it.cursor < self.passed)
    }

    /// Whoever is behind is answered after their delivery.
    fn can_answer_more(&self) -> bool {
        self.asked.iter().any(|it| !self.is_behind(it.connection))
    }

    /// Looks for what waits longest, and leaves the rest for the next pass.
    /// Returns the pages for each connection, and the one whose question cannot
    /// be answered: others must not wait because of it.
    async fn answers(
        &mut self,
        conn: &mut PgConnection,
        to: i64,
    ) -> (HashMap<u64, Vec<String>>, Option<u64>) {
        let mut pages = HashMap::<_, Vec<_>>::new();
        let mut answered = HashMap::<u64, usize>::new();
        let mut left = LOADS;
        let mut waiting = mem::take(&mut self.asked).into_iter();
        while let Some(asked) = waiting.next() {
            let count = answered.entry(asked.connection).or_default();
            if left == 0 || *count == LOADS_OF_ONE || self.is_behind(asked.connection) {
                self.asked.push(asked);
                continue;
            }
            *count += 1;
            left -= 1;
            match self.page(conn, to, &asked).await {
                Ok(page) => pages.entry(asked.connection).or_default().extend(page),
                Err(error) => {
                    let workspace = self.workspace;
                    tracing::error!(%workspace, %error, "a history could not be read");
                    // The database may answer nothing more in this pass, so the
                    // others wait for the next one.
                    self.asked.extend(waiting);
                    self.asked.retain(|it| it.connection != asked.connection);
                    return (pages, Some(asked.connection));
                }
            }
        }
        (pages, None)
    }

    async fn page(
        &self,
        conn: &mut PgConnection,
        to: i64,
        asked: &Asked,
    ) -> Result<Option<String>> {
        let Some(it) = self.connections.iter().find(|it| it.id == asked.connection) else {
            return Ok(None);
        };
        let at = Seq(to.try_into()?);
        let page = loads::answer(
            conn,
            self.workspace,
            it.reader,
            at,
            asked.request,
            &asked.load,
        );
        let page = ServerFrame::Page(page.await?);
        Ok(Some(serde_json::to_string(&page)?))
    }

    /// Tells everyone who came and who left, once it is time.
    fn tell_presence(&mut self) {
        let now = Instant::now();
        if self.presence.due().is_none_or(|it| it > now) {
            return;
        }
        let Some(changes) = self.presence.changes(now) else {
            return;
        };
        let changes = written(&changes.into());
        let whole = written(&self.presence.whole(now));
        for it in &mut self.connections {
            let frame = if it.needs_whole { &whole } else { &changes };
            it.needs_whole = !frame.clone().is_some_and(|frame| it.mention(frame));
        }
    }

    /// Tells the others in the conversation, as long as they have everything
    /// that has a number.
    async fn tell_writing(&mut self, Writing { connection, lane }: Writing) -> Result<()> {
        let writer = self.connections.iter().find(|it| it.id == connection);
        let Some(member) = writer.map(|it| it.reader) else {
            return Ok(());
        };
        if self.talks.get(lane).is_none() {
            let (mut tx, _) = look(&self.pool, self.workspace).await?;
            let talk = chat::load_talk(&mut tx, self.workspace, lane).await?;
            self.talks.keep(lane, talk);
        }
        let talk = self.talks.get(lane);
        let Some(talk) = talk.filter(|it| it.writers.contains(&member)) else {
            return Ok(());
        };
        let Some(frame) = written(&ServerFrame::Typing { lane, member }) else {
            return Ok(());
        };
        let others = self.connections.iter().filter(|it| it.reader != member);
        for it in others.filter(|it| talk.people.contains(&it.reader)) {
            let has_all = it.cursor == self.passed && !it.is_behind();
            if has_all && !it.mention(frame.clone()) {
                tracing::debug!("someone does not hear who writes");
            }
        }
        Ok(())
    }
}
