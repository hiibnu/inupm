//! Keeps a workspace on a server up to date: connects, sends what the person
//! did, takes in what others did, and saves all of it. What a change means is
//! decided in `inupm_domain::sync`, and the order of the steps comes from
//! `backend/docs/ARCHITECTURE.md`, sections 6 to 10.
//!
//! Everything that waits for the server is in the threads of [`network`].
//! Everything that is decided happens here, on the thread of the interface, so
//! that no view can run in between.

mod address;
mod mailbox;
mod network;
mod pause;
#[cfg(test)]
mod tests;

use std::time::Duration;

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Task};
use inupm_domain::{
    Connection, Workspace,
    sync::{Mismatch, Refused, Replica, Step, Unsent},
};
use inupm_protocol::{Answer, CommandId, GoodbyeReason, Hello, ServerFrame, SessionInfo, Snapshot};

use crate::{APP_NAME, store};
use mailbox::Receiver;
use network::{Failure, Network, News, Request};
use pause::Pauses;

pub use address::Address;

/// After a save that did not work.
const SAVE_AGAIN: Duration = Duration::from_secs(5);

/// Why this copy does not go on by itself. Everything stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    SignedOut,
    Unavailable,
    Outdated,
}

/// What the main window has to do or to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteEvent {
    /// There is another workspace to show, see [`Remote::open`].
    Ready,
    /// The workspace of an earlier session went away, and the one of this
    /// session is not there yet.
    Left,
    /// The server did not take something. The words in it are kept.
    Refused {
        refused: Refused,
        words: Vec<Unsent>,
    },
    Stopped(Stop),
}

/// How far the connection is.
#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    /// Waits for the answer to a request.
    Asking,
    /// The connection with this number is being made.
    Joining(u64),
    Live(u64),
    /// Until the next try.
    Pausing {
        _timer: Task<()>,
    },
    Stopped(Stop),
}

/// The batch that is with the server.
#[derive(Default)]
enum Sending {
    #[default]
    Nothing,
    Batch(CommandId),
    Pausing {
        _timer: Task<()>,
    },
}

pub struct Remote {
    /// Of the main window. Without a copy there is nothing in it yet.
    workspace: Entity<Workspace>,
    address: Address,
    /// `None` until the first answer of the server says who this is.
    replica: Option<Replica>,
    network: Option<Network>,
    phase: Phase,
    sending: Sending,
    /// For the connection, and for a batch.
    pauses: (Pauses, Pauses),
    /// The server said in this run who the session belongs to.
    is_known: bool,
    /// The copy has to come from the server again.
    is_stale: bool,
    /// A delivery up to here ends what was missed.
    behind: Option<u64>,
    saving: Option<Task<()>>,
    /// The words that waited from before were shown.
    has_told_unsent: bool,
    _news: Task<()>,
    _changes: gpui_kit::Subscription,
}

impl EventEmitter<RemoteEvent> for Remote {}

struct Current(Entity<Remote>);

impl Global for Current {}

/// The one of this run, if it talks to a server.
pub fn current(cx: &App) -> Option<Entity<Remote>> {
    cx.try_global::<Current>().map(|it| it.0.clone())
}

/// The server of this run, if there is one. A mistake is told, because going on
/// without a server would look as if it worked.
pub fn address() -> Option<Address> {
    Address::from_env().unwrap_or_else(|error| {
        eprintln!("{APP_NAME}: {error}");
        None
    })
}

/// Reads what the last run kept of the server and puts it on the screen. This
/// comes before anything looks at the workspace.
pub fn prepare(address: &Address, data: &mut Workspace, cx: &mut App) -> Option<Replica> {
    let mut replica = store::read_copy(address.server(), None, cx)?;
    show(&mut replica, data);
    Some(replica)
}

/// Opens the workspace of a copy, as the copy has it.
fn show(replica: &mut Replica, data: &mut Workspace) -> bool {
    if !replica.has_content() {
        return false;
    }
    let Some(random) = random() else {
        return false;
    };
    data.open_shared(replica) && replica.attach(data, random)
}

/// Without random numbers nothing can be sent safely.
fn random() -> Option<[u8; 16]> {
    let mut random = [0; 16];
    let filled = getrandom::fill(&mut random);
    if let Err(error) = &filled {
        eprintln!("{APP_NAME}: the system gives no random numbers: {error}");
    }
    filled.is_ok().then_some(random)
}

/// Follows a workspace from now on, and the server as soon as it answers.
pub fn begin(
    address: Address,
    replica: Option<Replica>,
    workspace: &Entity<Workspace>,
    cx: &mut App,
) {
    let started = Network::start(&address);
    let network = started.map_err(|error| {
        eprintln!("{APP_NAME}: no thread for the server: {error}");
    });
    let remote = cx.new(|cx| {
        let mut remote = Remote::new(address, replica, network.ok(), workspace.clone(), cx);
        remote.go_on(cx);
        remote
    });
    store::watch_copy(&remote, cx);
    cx.set_global(Current(remote));
}

impl Remote {
    fn new(
        address: Address,
        replica: Option<Replica>,
        network: Option<(Network, Receiver<News>)>,
        workspace: Entity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (network, news) = network.unzip();
        let news = cx.spawn(async move |this, cx| {
            let Some(mut news) = news else {
                return;
            };
            while let Some(news) = news.next().await {
                if this.update(cx, |this, cx| this.hear(news, cx)).is_err() {
                    return;
                }
            }
        });
        let changes = cx.observe(&workspace, |this, _, cx| this.notice(cx));
        cx.on_system_wake({
            let this = cx.weak_entity();
            move |cx| {
                // An error means that the application ends.
                _ = this.update(cx, Self::wake);
            }
        })
        .detach();
        Self {
            workspace,
            address,
            replica,
            network,
            phase: Phase::Idle,
            sending: Sending::Nothing,
            pauses: Default::default(),
            is_known: false,
            is_stale: false,
            behind: None,
            saving: None,
            has_told_unsent: false,
            _news: news,
            _changes: changes,
        }
    }

    /// Whether there is a workspace of the server to show.
    pub fn has_content(&self) -> bool {
        self.replica.as_ref().is_some_and(Replica::has_content)
    }

    pub fn stopped(&self) -> Option<Stop> {
        match self.phase {
            Phase::Stopped(stop) => Some(stop),
            _ => None,
        }
    }

    /// Opens the workspace of the server in the place of the open one.
    pub fn open(&mut self, data: &mut Workspace) {
        if let Some(replica) = &mut self.replica {
            show(replica, data);
        }
        data.set_connection(self.connection());
    }

    /// Words that an earlier run could not send. They are told once.
    pub fn left_unsent(&mut self) -> Vec<Unsent> {
        let is_first = !std::mem::replace(&mut self.has_told_unsent, true);
        let replica = self.replica.as_ref().filter(|_| is_first);
        replica.map_or_default(|it| it.unsent().to_vec())
    }

    /// The person has these words now.
    pub fn let_go(&mut self, words: &[Unsent], cx: &mut Context<Self>) {
        let Some(replica) = &mut self.replica else {
            return;
        };
        for words in words {
            if let Some(ix) = replica.unsent().iter().position(|it| it == words) {
                replica.take_unsent(ix);
            }
        }
        self.keep(cx);
    }

    // The screen

    /// Takes in what the person changed. Runs after every change of the
    /// workspace, also after those that come from here.
    fn notice(&mut self, cx: &mut Context<Self>) {
        self.follow_replacement(cx);
        // An error is not possible, because nothing comes from the server.
        _ = self.step(cx, |replica, data| Ok(replica.notice(data)));
    }

    /// Import and sample data can bring an older workspace of this server. It
    /// must not be compared, and nobody may go on in it as it is.
    fn follow_replacement(&mut self, cx: &mut Context<Self>) {
        let Some(replica) = &mut self.replica else {
            return;
        };
        self.workspace.update(cx, |data, cx| {
            if replica.has_content()
                && !replica.is_attached(data)
                && data.holds_workspace(replica.workspace())
                && let Some(random) = random()
                && replica.attach(data, random)
            {
                cx.notify();
            }
        });
    }

    /// Does something with the copy and the screen in one go, and then whatever
    /// follows from it.
    fn step(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Replica, &mut Workspace) -> Result<Step, Mismatch>,
    ) -> Result<(), Mismatch> {
        let connection = self.connection();
        let Some(replica) = &mut self.replica else {
            return Ok(());
        };
        let known = replica.unsent().len();
        let step = self.workspace.update(cx, |data, cx| {
            let step = act(replica, data);
            // The simulation keeps its own choice.
            let is_ours = data.id() == replica.workspace();
            let is_other = is_ours && data.set_connection(connection);
            if is_other || step.as_ref().is_ok_and(|step| step.is_changed) {
                cx.notify();
            }
            step
        })?;
        let mut words = replica.unsent().get(known..).unwrap_or_default().to_vec();
        for refused in step.refused {
            if refused.is_worth_telling() {
                let words = std::mem::take(&mut words);
                cx.emit(RemoteEvent::Refused { refused, words });
            }
        }
        self.keep(cx);
        self.send_next();
        Ok(())
    }

    /// What the person sees of the network. Before the first try has ended,
    /// nothing is wrong yet.
    pub fn connection(&self) -> Connection {
        match self.phase {
            Phase::Stopped(_) => Connection::Offline,
            _ if !self.pauses.0.is_first() && !matches!(self.phase, Phase::Live(_)) => {
                Connection::Offline
            }
            _ if !self.pauses.1.is_first() => Connection::Failing,
            _ => Connection::Online,
        }
    }

    // The disk

    /// What has to be saved before the workspace is, if anything. The workspace
    /// file may never hold a change that the copy does not know.
    pub fn copy_to_save(&mut self, cx: &mut Context<Self>) -> Option<Replica> {
        self.notice(cx);
        self.unsaved().cloned()
    }

    fn unsaved(&self) -> Option<&Replica> {
        self.replica.as_ref().filter(|it| !it.is_saved())
    }

    /// A file with this revision of the copy is on the disk.
    pub fn saved(&mut self, copy: &Replica) {
        let replica = self.replica.as_mut().filter(|it| is_same(it, copy));
        if let Some(replica) = replica {
            replica.saved(copy.revision());
            self.send_next();
        }
    }

    /// Saves at once what waits to be sent, and everything else together with
    /// the workspace.
    fn keep(&mut self, cx: &mut Context<Self>) {
        let Some(copy) = self.unsaved() else {
            return;
        };
        if !copy.is_save_urgent() {
            store::note_change(cx);
            return;
        }
        if self.saving.is_some() {
            return;
        }
        let copy = copy.clone();
        let saving = store::save_copy(copy.clone(), cx);
        self.saving = Some(cx.spawn(async move |this, cx| {
            let saved = saving.await;
            let has_failed = saved.is_err();
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| match saved {
                Ok(()) => {
                    this.saving = None;
                    this.saved(&copy);
                    this.keep(cx);
                }
                Err(error) => store::report(&error, cx),
            });
            if has_failed {
                cx.background_executor().timer(SAVE_AGAIN).await;
                _ = this.update(cx, |this, cx| {
                    this.saving = None;
                    this.keep(cx);
                });
            }
        }));
    }

    // The connection

    /// Does whatever is next to get a connection.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Some(network) = &self.network else {
            return;
        };
        let replica = self.replica.as_ref().filter(|_| self.is_known);
        let start = replica.filter(|_| !self.is_stale).and_then(Replica::start);
        let phase = match (replica, start) {
            (None, _) => network.ask(Request::Session).then_some(Phase::Asking),
            (Some(replica), Some(start)) => {
                let number = network.join(replica.id_on_server(), start);
                number.map(Phase::Joining)
            }
            (Some(replica), None) => {
                let snapshot = Request::Snapshot(replica.id_on_server());
                network.ask(snapshot).then_some(Phase::Asking)
            }
        };
        match phase {
            Some(phase) => self.phase = phase,
            None => self.pause(cx),
        }
    }

    /// Tries again later.
    fn pause(&mut self, cx: &mut Context<Self>) {
        if let Some(network) = &self.network {
            network.cut();
        }
        let wait = self.pauses.0.next(dice());
        self.phase = Phase::Pausing {
            _timer: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                // An error means that the application ends.
                _ = this.update(cx, Self::go_on);
            }),
        };
        cx.notify();
        self.notice(cx);
    }

    /// Goes on with a snapshot. Only the first time at once, or a server that
    /// always asks for one would be asked without end.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.is_stale = true;
        if self.pauses.0.is_first() {
            // It counts as a failure until the copy has caught up.
            self.pauses.0.next(0);
            if let Some(network) = &self.network {
                network.cut();
            }
            self.go_on(cx);
        } else {
            self.pause(cx);
        }
    }

    fn stop(&mut self, stop: Stop, cx: &mut Context<Self>) {
        if self.stopped().is_some() {
            return;
        }
        if let Some(network) = &self.network {
            network.cut();
        }
        self.phase = Phase::Stopped(stop);
        self.sending = Sending::Nothing;
        self.notice(cx);
        cx.notify();
        cx.emit(RemoteEvent::Stopped(stop));
    }

    fn fail(&mut self, failure: Failure, cx: &mut Context<Self>) {
        match failure {
            Failure::SignedOut => self.stop(Stop::SignedOut, cx),
            Failure::Unavailable => self.stop(Stop::Unavailable, cx),
            Failure::Outdated => self.stop(Stop::Outdated, cx),
            Failure::Unreachable | Failure::Malformed => self.pause(cx),
        }
    }

    /// The timers stood still while the computer slept, and the connection is
    /// most likely gone without anyone having said so.
    fn wake(&mut self, cx: &mut Context<Self>) {
        if matches!(self.phase, Phase::Live(_) | Phase::Pausing { .. }) {
            if let Some(network) = &self.network {
                network.cut();
            }
            self.go_on(cx);
        }
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        if self.stopped().is_some() {
            return;
        }
        match news {
            News::Session(Ok(session)) => self.learn_who(&session, cx),
            News::Snapshot(Ok(all)) => self.load(all, cx),
            News::Session(Err(failure)) | News::Snapshot(Err(failure)) => self.fail(failure, cx),
            News::Answer(id, answer) => self.hear_answer(id, answer, cx),
            News::Frame(number, frame) => self.hear_frame(number, frame, cx),
            News::Closed(number, failure) => {
                if self.is_on(number) {
                    self.fail(failure, cx);
                }
            }
        }
    }

    fn is_on(&self, line: u64) -> bool {
        matches!(self.phase, Phase::Joining(number) | Phase::Live(number) if number == line)
    }

    /// The copy on the disk may belong to someone else than the session.
    fn learn_who(&mut self, session: &SessionInfo, cx: &mut Context<Self>) {
        let is_ours = |replica: &Replica| {
            let mut all = session.memberships.iter();
            all.any(|it| replica.is_of(it.workspace, it.member))
        };
        if !self.replica.as_ref().is_some_and(is_ours) {
            let Some(first) = session.memberships.first() else {
                self.stop(Stop::Unavailable, cx);
                return;
            };
            let is_left = self.has_content();
            if !self.leave(cx) {
                // The next try asks who this is again.
                self.pause(cx);
                return;
            }
            let server = self.address.server();
            let whose = Some((first.workspace, first.member));
            let known = store::read_copy(server, whose, cx);
            let new = || Replica::new(server.clone(), first.workspace, first.member);
            self.replica = Some(known.unwrap_or_else(new));
            self.is_known = true;
            self.sending = Sending::Nothing;
            if self.has_content() {
                cx.emit(RemoteEvent::Ready);
            } else if is_left {
                cx.emit(RemoteEvent::Left);
            }
        }
        self.is_known = true;
        self.go_on(cx);
    }

    /// Lets go of the copy that is here, once all of it is on the disk. False if
    /// that did not work, and then everything stays.
    fn leave(&mut self, cx: &mut Context<Self>) -> bool {
        self.notice(cx);
        let Some(copy) = &self.replica else {
            return true;
        };
        if let Some(Err(error)) = self.unsaved().map(|it| store::save_left_copy(it, cx)) {
            store::report(&error, cx);
            return false;
        }
        let id = copy.workspace();
        self.workspace.update(cx, |data, _| data.unlink(id));
        self.replica = None;
        true
    }

    fn load(&mut self, all: Snapshot, cx: &mut Context<Self>) {
        let had_content = self.has_content();
        let loaded = self.step(cx, |replica, data| replica.load(data, all));
        if loaded.is_err() {
            self.pause(cx);
            return;
        }
        self.is_stale = false;
        if !had_content {
            cx.emit(RemoteEvent::Ready);
        }
        self.go_on(cx);
    }

    fn hear_frame(&mut self, number: u64, frame: ServerFrame, cx: &mut Context<Self>) {
        if !self.is_on(number) {
            return;
        }
        match frame {
            ServerFrame::Hello(hello) => self.greet(number, &hello, cx),
            ServerFrame::Delivery(news) => {
                let to = news.to.0;
                match self.step(cx, |replica, data| replica.deliver(data, news)) {
                    Ok(()) => self.catch_up(to, cx),
                    Err(Mismatch::Gap) => self.pause(cx),
                    Err(Mismatch::OtherHistory | Mismatch::Senseless) => self.reload(cx),
                }
            }
            ServerFrame::Goodbye { reason } => match reason {
                GoodbyeReason::SignedOut => self.stop(Stop::SignedOut, cx),
                GoodbyeReason::Removed => self.stop(Stop::Unavailable, cx),
                GoodbyeReason::Outdated => self.stop(Stop::Outdated, cx),
                GoodbyeReason::ComeBack | GoodbyeReason::Unknown => self.pause(cx),
            },
            ServerFrame::Unknown => {}
        }
    }

    fn greet(&mut self, number: u64, hello: &Hello, cx: &mut Context<Self>) {
        let Some(replica) = &mut self.replica else {
            return;
        };
        if replica.greet(hello).is_err() {
            self.reload(cx);
            return;
        }
        let cursor = replica.cursor();
        self.phase = Phase::Live(number);
        self.behind = Some(hello.seq.0);
        self.catch_up(cursor.0, cx);
        // What the server can do may be something else now.
        self.notice(cx);
    }

    /// Only a copy that misses nothing shows that all is well.
    fn catch_up(&mut self, cursor: u64, cx: &mut Context<Self>) {
        if self.behind.is_some_and(|behind| cursor >= behind) {
            self.behind = None;
            self.pauses.0.reset();
            self.notice(cx);
        }
    }

    // Sending

    /// Sends the first batch that waits, once it is on the disk. The next one
    /// has to wait for its answer.
    fn send_next(&mut self) {
        let is_free =
            matches!(self.phase, Phase::Live(_)) && matches!(self.sending, Sending::Nothing);
        let (Some(replica), Some(network), true) = (&self.replica, &self.network, is_free) else {
            return;
        };
        if let Some(batch) = replica.next_batch() {
            let id = batch.id;
            let request = Request::Commands(replica.id_on_server(), batch.clone());
            if network.ask(request) {
                self.sending = Sending::Batch(id);
            }
        }
    }

    fn hear_answer(
        &mut self,
        id: CommandId,
        answer: Result<Answer, Failure>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.sending, Sending::Batch(sent) if sent == id) {
            // From before the session belonged to someone else.
            return;
        }
        self.sending = Sending::Nothing;
        match answer {
            Ok(answer) if answer.id == id => {
                self.pauses.1.reset();
                if self
                    .step(cx, |replica, data| replica.answer(data, &answer))
                    .is_err()
                {
                    self.reload(cx);
                }
            }
            Err(Failure::Malformed) => {
                self.pauses.1.reset();
                // It cannot fail, because it only takes something out.
                _ = self.step(cx, |replica, data| Ok(replica.answer_unreadable(data, id)));
            }
            Err(failure @ (Failure::SignedOut | Failure::Unavailable | Failure::Outdated)) => {
                self.fail(failure, cx);
            }
            Ok(_) | Err(Failure::Unreachable) => self.send_later(cx),
        }
    }

    fn send_later(&mut self, cx: &mut Context<Self>) {
        let wait = self.pauses.1.next(dice());
        self.sending = Sending::Pausing {
            _timer: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                // An error means that the application ends.
                _ = this.update(cx, |this, _| {
                    this.sending = Sending::Nothing;
                    this.send_next();
                });
            }),
        };
        self.notice(cx);
    }
}

/// Without the system any number will do: it only spreads out the tries.
fn dice() -> u32 {
    getrandom::u32().unwrap_or_default()
}

fn is_same(one: &Replica, other: &Replica) -> bool {
    (one.server(), one.workspace(), one.me()) == (other.server(), other.workspace(), other.me())
}
