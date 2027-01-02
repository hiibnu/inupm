//! The account on a server and its workspaces: signs in, connects, sends what
//! the person did, takes in what others did, and saves all of it. What a change
//! means is decided in `inupm_domain::sync`, and the order of the steps comes
//! from `backend/docs/ARCHITECTURE.md`, sections 6 to 10 and 18.
//!
//! Everything that waits for the server or the Keychain is on a thread of its
//! own. Everything that is decided happens here, on the thread of the
//! interface, so that no view can run in between.

mod account;
mod address;
mod ask;
mod attendance;
mod audit;
mod cache;
mod calls;
mod devices;
mod find;
mod hooks;
mod invites;
mod keys;
mod line;
mod loopback;
mod mailbox;
mod network;
mod pause;
mod places;
mod project_updates;
mod sales;
mod sha256;
mod talk;
#[cfg(test)]
mod tests;
mod uploads;

use std::collections::HashMap;

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Task};
use inupm_domain::{
    ConversationId, InviteId, MessagePath, Workspace, WorkspaceId,
    sync::{Refused, Replica, Unsent, UnsentPlace},
};
use inupm_protocol::{
    CommandId, Invitation, Membership, Sales, SalesContacts, Secret, SignedIn, Ways,
};

use crate::{APP_NAME, store};
use account::Account;
use ask::Asker;
use keys::{KeyRing, Keys};
use network::Network;
use pause::Pauses;

pub use account::{Inside, Loss, random_secret};
pub use address::Address;
pub use calls::{CallNews, CallPlace, REACTION, Stay};
pub use mailbox::{Sender, mailbox};
pub use network::Failure;
pub use places::{LinkProblem, can_create, new_key, workspaces};
pub use project_updates::new_update;
pub use sales::new_in_sales;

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
    /// So many tasks were made at once that no server takes them, so none was.
    TooMuch,
    /// A conversation that was started here was there already, so it goes on
    /// under the ID of that one. Comes before anything else hears of it.
    Moved {
        from: ConversationId,
        to: ConversationId,
    },
    /// The message that somebody went to is not there any more.
    Missed(MessagePath),
    Stopped(Stop),
    /// The account is in no workspace that could be opened by itself.
    Choose,
    /// The session cannot be read, so the server is not asked.
    SessionUnread,
    /// The session could not be stored, or not be taken out of its place.
    SessionUnsaved,
    /// Signing out has begun, and nothing of the account is on screen any more.
    Leaving,
    /// Another account came in, so everything of the one before is gone.
    Forgotten,
    /// Nobody is signed in. `is_clean` tells whether all copies are gone.
    SignedOut {
        is_clean: bool,
    },
    /// A call did not begin, or ended without the person.
    Call(CallNews),
    /// The new workspace is there, but whoever was to come was not asked.
    NobodyInvited,
}

/// `Now` where nothing has to be waited for.
pub enum Reply<T> {
    Now(T),
    Later(Task<T>),
}

/// How far the connection is.
#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    /// Waits for the answer to a request.
    Asking,
    /// Waits for what became of the batch in doubt, before everything is loaded
    /// again.
    Settling(CommandId),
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
    /// Of the open workspace.
    replica: Option<Replica>,
    /// Of others that were open before, or that still have something to send.
    others: Vec<Replica>,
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
    /// Waits until nobody writes any more. Only there while somebody does.
    typing: Option<Task<()>>,
    /// Waits until nobody goes on with a draft. Only there while one is new.
    resting: Option<Task<()>>,
    /// Waits until something may be asked again. Only there while it is old.
    looking: Option<Task<()>>,
    /// When the server last heard that this person writes.
    said: talk::Said,
    /// The words that waited from before were shown.
    has_told_unsent: Vec<WorkspaceId>,

    // Files, pictures, and what is looked for
    uploads: uploads::Uploads,
    shelf: cache::Shelf,
    finding: find::Finding,
    calls: calls::Calls,

    // The account
    asker: Asker,
    keys: KeyRing,
    /// What is in there, once it was read.
    kept: Option<Keys>,
    session: Option<Secret>,
    /// The session whose device the server was told in this run.
    named: Option<Secret>,
    /// `None` while nobody is signed in, and with a session from outside.
    account: Option<Account>,
    /// What the session may open, as the server said last.
    memberships: Vec<Membership>,
    invitations: Vec<Invitation>,
    /// The server lets this account join workspaces, and make none.
    is_closed: bool,
    ways: Option<Ways>,
    /// Invitations that whoever comes in turned down on the way.
    turned_down: Vec<InviteId>,
    /// The new workspace whose first people were asked already.
    made: Option<CommandId>,
    asked: invites::Asked,
    hooks: hooks::Hooks,
    attended: attendance::Attended,
    sales: sales::Heard<Sales>,
    contacts: sales::Heard<SalesContacts>,
    /// Someone proved who they are, and the view that asked has not said yet
    /// whether that counts.
    proved: Option<SignedIn>,
    /// Requests that go on when the view that asked is gone.
    errands: HashMap<u64, Task<()>>,
    next_errand: u64,
    leaving: Option<Task<()>>,
    /// Counts up when an account goes. What was asked for before counts for
    /// nothing afterwards.
    era: u64,
    ending: Option<Task<()>>,

    /// Hears what the threads of the network say.
    news: Task<()>,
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

/// What the last run kept, already on the screen.
pub struct Prepared {
    address: Address,
    replica: Option<Replica>,
    account: Option<Account>,
    /// A session from outside.
    lent: Option<Secret>,
}

/// Reads what the last run kept of the server and puts it on the screen. This
/// comes before anything looks at the workspace.
pub fn prepare(address: Address, data: &mut Workspace, cx: &mut App) -> Prepared {
    let lent = address::session_from_env().unwrap_or_else(|error| {
        eprintln!("{APP_NAME}: {error}");
        None
    });
    let account = Account::read(address.server(), cx).filter(|_| lent.is_none());
    let mut replica = match &account {
        Some(account) if account.is_leaving => None,
        Some(account) => account.last_open().and_then(|last| {
            let whose = Some((last.workspace, last.member));
            store::read_copy(address.server(), whose, cx)
        }),
        None if lent.is_some() => store::read_copy(address.server(), None, cx),
        None => None,
    };
    if let Some(account) = &account {
        data.set_account(account.email());
    }
    let is_shown = replica.as_mut().is_some_and(|it| show(it, data));
    if !is_shown {
        // Nothing of this computer alone is on screen where a server decides.
        data.open_vacant();
    }
    Prepared {
        address,
        replica,
        account,
        lent,
    }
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
pub fn begin(prepared: Prepared, workspace: &Entity<Workspace>, cx: &mut App) {
    let remote = cx.new(|cx| {
        let Prepared {
            address,
            replica,
            account,
            lent,
        } = prepared;
        let mut remote = Remote::new(address, replica, lent, workspace.clone(), cx);
        remote.begin_with(account, cx);
        remote
    });
    store::watch_copy(&remote, cx);
    cx.set_global(Current(remote));
}

impl Remote {
    fn new(
        address: Address,
        replica: Option<Replica>,
        lent: Option<Secret>,
        workspace: Entity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let changes = cx.observe(&workspace, |this, _, cx| this.notice(cx));
        cx.on_system_wake({
            let this = cx.weak_entity();
            move |cx| {
                // An error means that the application ends.
                _ = this.update(cx, Self::wake);
            }
        })
        .detach();
        cx.on_app_quit(|this, _| this.leave_at_the_end()).detach();
        let folder = store::folder_in_use(cx).map(ToOwned::to_owned);
        Self {
            workspace,
            replica,
            others: Vec::new(),
            network: None,
            phase: Phase::Idle,
            sending: Sending::Nothing,
            pauses: Default::default(),
            is_known: false,
            is_stale: false,
            behind: None,
            saving: None,
            typing: None,
            resting: None,
            looking: None,
            said: None,
            has_told_unsent: Vec::new(),
            uploads: uploads::Uploads::default(),
            shelf: cache::Shelf::default(),
            finding: find::Finding::default(),
            calls: calls::Calls::default(),
            asker: Asker::new(address.clone()),
            keys: KeyRing::new(&address, folder),
            kept: None,
            session: lent,
            named: None,
            account: None,
            memberships: Vec::new(),
            invitations: Vec::new(),
            is_closed: false,
            ways: None,
            turned_down: Vec::new(),
            made: None,
            asked: invites::Asked::default(),
            hooks: hooks::Hooks::default(),
            attended: attendance::Attended::default(),
            sales: sales::Heard::default(),
            contacts: sales::Heard::default(),
            proved: None,
            errands: HashMap::new(),
            next_errand: 0,
            leaving: None,
            era: 0,
            ending: None,
            address,
            news: Task::ready(()),
            _changes: changes,
        }
    }

    /// Talks to the server with the session that is here now.
    fn connect(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session else {
            return;
        };
        let (network, mut news) = match Network::start(&self.address, session) {
            Ok(started) => started,
            Err(error) => {
                eprintln!("{APP_NAME}: no thread for the server: {error}");
                return;
            }
        };
        self.network = Some(network);
        self.news = cx.spawn(async move |this, cx| {
            while let Some(news) = news.next().await {
                if this.update(cx, |this, cx| this.hear(news, cx)).is_err() {
                    return;
                }
            }
        });
        (self.phase, self.sending) = (Phase::Idle, Sending::Nothing);
        self.pauses = Default::default();
        self.uploads = uploads::Uploads::default();
        self.go_on(cx);
    }

    /// Does something that has to end even if nobody waits for it any more.
    fn run_errand(
        &mut self,
        cx: &mut Context<Self>,
        errand: impl AsyncFnOnce(&gpui_kit::WeakEntity<Self>, &mut gpui_kit::AsyncApp) + 'static,
    ) {
        let number = self.next_errand;
        self.next_errand += 1;
        let running = cx.spawn(async move |this, cx| {
            errand(&this, cx).await;
            // An error means that the application ends.
            _ = this.update(cx, |this, _| this.errands.remove(&number));
        });
        self.errands.insert(number, running);
    }

    /// Whether there is a workspace of the server to show.
    pub fn has_content(&self) -> bool {
        self.replica.as_ref().is_some_and(Replica::has_content)
    }

    /// Whether there is a copy that this version cannot show.
    pub fn has_old_copy(&self) -> bool {
        let known = self.replica.as_ref();
        known.is_some_and(|it| it.was_loaded() && !it.has_content())
    }

    pub fn stopped(&self) -> Option<Stop> {
        match self.phase {
            Phase::Stopped(stop) => Some(stop),
            _ => None,
        }
    }

    /// Opens the workspace of the server in the place of the open one.
    pub fn open(&mut self, data: &mut Workspace) {
        if let Some(account) = &self.account {
            data.set_account(account.email());
        }
        if let Some(replica) = &mut self.replica {
            show(replica, data);
        }
        data.set_connection(self.connection());
    }

    /// Words that an earlier run could not send. They are told once.
    pub fn left_unsent(&mut self) -> Vec<Unsent> {
        let Some(replica) = &self.replica else {
            return Vec::new();
        };
        let id = replica.workspace();
        if self.has_told_unsent.contains(&id) {
            return Vec::new();
        }
        self.has_told_unsent.push(id);
        replica.unsent().to_vec()
    }

    /// Puts words that were not taken back where they were written, with their
    /// files. False if that place is gone.
    pub fn go_on_with(&mut self, words: &Unsent, cx: &mut Context<Self>) -> bool {
        let Some(replica) = &mut self.replica else {
            return false;
        };
        let is_back = self.workspace.update(cx, |data, cx| {
            let is_back = replica.go_on_with(data, words);
            if is_back {
                cx.notify();
            }
            is_back
        });
        self.keep(cx);
        is_back
    }

    /// Keeps words that nobody can send any more until the person has them.
    pub fn keep_unsent(
        &mut self,
        place: UnsentPlace,
        words: String,
        cx: &mut Context<Self>,
    ) -> Option<Unsent> {
        let words = self.replica.as_mut()?.keep_unsent(place, words);
        self.keep(cx);
        Some(words)
    }

    /// The person has these words now.
    pub fn let_go(&mut self, words: &[Unsent], cx: &mut Context<Self>) {
        for words in words {
            for replica in self.replica.iter_mut().chain(&mut self.others) {
                if let Some(ix) = replica.unsent().iter().position(|it| it == words) {
                    replica.take_unsent(ix);
                }
            }
        }
        self.keep(cx);
    }
}
