//! Keeps a workspace on a server and the screen the same, also without a
//! connection. Nothing here touches the network or the disk: whoever does calls
//! [`Replica`] with what came, and asks it what to save and what to send.
//!
//! The rules, and why each one is there, are in `backend/docs/ARCHITECTURE.md`,
//! sections 6 to 10.

mod base;
mod bin;
mod convert;
mod diff;
mod file;
mod link;
mod order;
mod queue;
#[cfg(test)]
mod tests;
mod view;
pub(crate) mod wish;
mod write;

use std::{
    collections::{HashMap, hash_map},
    mem::{Discriminant, discriminant},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    Answer, Batch, Capability, ClientFrame, CommandId, Delivery, Epoch, Hello, IdMint, Outcome,
    PROTOCOL, RefusalReason, Resume, Scope, Seq, Snapshot, TaskField,
};

use crate::{MemberId, Moment, Workspace, WorkspaceId, clock::real_time};
use base::Base;
use bin::Bin;
use diff::{Diff, Own};
use queue::{Entry, Names, Progress};
use view::View;

pub use file::CopyDamage;
pub(crate) use link::Link;
pub use queue::{Refused, Unsent, UnsentPlace};
pub(crate) use wish::Wishes;

/// The account of someone who never signed in on this computer.
const SERVER: &str = "server";

/// See [`Replica::below_queue`].
type Below = HashMap<(wire::TaskId, Discriminant<TaskField>), (TaskField, usize)>;

/// What a step did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Whether the screen shows something else now.
    pub is_changed: bool,
    /// What the server did not take. The words in it are in
    /// [`Replica::unsent`].
    pub refused: Vec<Refused>,
}

/// Why something from the server does not fit what is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Mismatch {
    /// Something in between is missing. Connect again.
    #[error("a delivery does not begin at the cursor")]
    Gap,
    /// The server is another one than before. Load a snapshot.
    #[error("the server has another history")]
    OtherHistory,
    #[error("a snapshot holds no workspace, or that of someone else")]
    Senseless,
}

/// The copy of a workspace on a server that one member has on this computer,
/// and everything they changed in it that the server did not confirm.
///
/// Every step first looks for changes on the screen, because it may overwrite
/// them. The screen is found by itself in the open workspace or in one that it
/// holds. Without one, only the copy moves on.
#[derive(Clone, Debug)]
pub struct Replica {
    server: Arc<str>,
    workspace: wire::WorkspaceId,
    me: wire::MemberId,
    epoch: Option<Epoch>,
    cursor: Seq,
    capabilities: Vec<Capability>,
    /// The records are from another version of the application.
    is_outdated: bool,
    base: Base,
    queue: Vec<Entry>,
    bin: Bin,
    own: Vec<Own>,
    mint: IdMint,
    unsent: Vec<Unsent>,

    // Not in the file
    /// The base with the queue on top. The screen shows exactly this.
    view: View,
    /// The mark of the screen, and how many steps it went through.
    mark: Option<u128>,
    turn: u64,
    names: Names,
    /// Counts the changes of what belongs into the file.
    revision: u64,
    /// The last one that is on the disk.
    saved: u64,
}

impl Replica {
    /// A copy with nothing in it. It needs a snapshot.
    pub fn new(server: Arc<str>, workspace: wire::WorkspaceId, me: wire::MemberId) -> Self {
        Self {
            server,
            workspace,
            me,
            epoch: None,
            cursor: Seq(0),
            capabilities: Vec::new(),
            is_outdated: false,
            base: Base::default(),
            queue: Vec::new(),
            bin: Bin::default(),
            own: Vec::new(),
            mint: IdMint::default(),
            unsent: Vec::new(),
            view: View::of(&Base::default(), me.into()),
            mark: None,
            turn: 0,
            names: Names::default(),
            revision: 0,
            saved: 0,
        }
    }

    /// The address of its server.
    pub fn server(&self) -> &Arc<str> {
        &self.server
    }

    pub fn workspace(&self) -> WorkspaceId {
        self.workspace.into()
    }

    pub fn me(&self) -> MemberId {
        self.me.into()
    }

    /// Its ID in the words of the server.
    pub fn id_on_server(&self) -> wire::WorkspaceId {
        self.workspace
    }

    /// Whether it belongs to this member of this workspace.
    pub fn is_of(&self, workspace: wire::WorkspaceId, me: wire::MemberId) -> bool {
        (self.workspace, self.me) == (workspace, me)
    }

    /// The last change that the copy has.
    pub fn cursor(&self) -> Seq {
        self.cursor
    }

    /// Whether nothing goes on before a snapshot was loaded.
    pub fn needs_snapshot(&self) -> bool {
        self.epoch.is_none() || self.is_outdated
    }

    /// Whether there is anything to show, also without a connection.
    pub fn has_content(&self) -> bool {
        self.base.workspace.is_some()
    }

    /// How many changes the server did not confirm yet.
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// How many of them only this computer knows. That someone read something
    /// is no loss.
    pub fn unsent_changes(&self) -> usize {
        let waiting = self
            .queue
            .iter()
            .filter(|it| it.progress == Progress::Waiting);
        let is_real = |it: &&Entry| {
            let mut commands = it.batch.commands.iter();
            commands.any(|it| !matches!(it, wire::Command::MarkRead { .. }))
        };
        waiting.filter(is_real).count()
    }

    /// Of the workspace.
    pub fn name(&self) -> Arc<str> {
        let about = self.view.workspace.as_ref();
        about.map_or_default(|it| it.name.as_str().into())
    }

    // The screen

    /// Puts the copy on the screen: the workspace with its ID, open or not.
    /// Whatever that showed before does not count. `random` comes from the
    /// system and is another one each time.
    pub fn attach(&mut self, root: &mut Workspace, random: [u8; 16]) -> bool {
        let id = self.workspace();
        let screen = if root.id == id {
            Some(root)
        } else {
            root.parked.iter_mut().find(|it| it.id == id)
        };
        let Some(screen) = screen.filter(|_| self.has_content()) else {
            return false;
        };
        let random = u128::from_be_bytes(random);
        self.names = Names(random);
        self.mark = Some(random);
        self.turn = 0;
        screen.me = self.me();
        screen.link = Some(Link {
            mark: random,
            turn: 0,
            mint: self.mint,
            dice: u64::try_from(random >> 64).unwrap_or_default(),
            offers: 0,
        });
        self.show(screen);
        true
    }

    /// The screen as this copy left it, apart from what the person changed.
    fn screen<'a>(&self, root: &'a mut Workspace) -> Option<&'a mut Workspace> {
        if self.is_shown_by(root) {
            return Some(root);
        }
        root.parked.iter_mut().find(|data| self.is_shown_by(data))
    }

    fn is_shown_by(&self, data: &Workspace) -> bool {
        let link = data.link.as_ref();
        link.is_some_and(|link| Some(link.mark) == self.mark && link.turn == self.turn)
    }

    /// Whether some workspace shows this copy. Whatever takes the place of a
    /// workspace does not until [`Self::attach`] is called again.
    pub fn is_attached(&self, root: &Workspace) -> bool {
        self.is_shown_by(root) || root.parked.iter().any(|data| self.is_shown_by(data))
    }

    fn show(&mut self, screen: &mut Workspace) -> bool {
        self.turn += 1;
        let offers = link::bits_of(&self.capabilities);
        let mut is_changed = false;
        if let Some(link) = &mut screen.link {
            link.turn = self.turn;
            is_changed = std::mem::replace(&mut link.offers, offers) != offers;
        }
        let commands = self.queue.iter().flat_map(|it| &it.batch.commands);
        is_changed |= screen.wishes.note(commands.filter_map(wish::member_of));
        write::write(screen, &self.view) || is_changed
    }

    // Steps

    /// Takes in what the person changed. Call after every change of the
    /// workspace.
    pub fn notice(&mut self, root: &mut Workspace) -> Step {
        self.step(root, |_| Vec::new())
    }

    /// Looks for changes on the screen, does something with the copy, and shows
    /// what came of it.
    fn step(&mut self, root: &mut Workspace, act: impl FnOnce(&mut Self) -> Vec<Refused>) -> Step {
        let mut screen = self.screen(root);
        if let Some(screen) = &mut screen {
            self.look(screen);
        }
        let refused = act(self);
        let is_changed = screen.as_mut().is_some_and(|it| self.show(it));
        Step {
            is_changed,
            refused,
        }
    }

    fn look(&mut self, screen: &mut Workspace) {
        let made = real_time();
        let mut diff = Diff {
            view: &mut self.view,
            bin: &mut self.bin,
            own: &mut self.own,
            made,
            commands: Vec::new(),
        };
        diff.find(screen);
        let commands = diff.commands;
        if let Some(link) = &screen.link {
            self.mint = link.mint;
        }
        let wishes = screen.wishes.take();
        if commands.is_empty() && wishes.is_empty() {
            return;
        }
        for wish in &wishes {
            self.view.apply(wish, made, &self.bin);
        }
        self.revision += 1;
        // Apart, so that a wish that is refused takes nothing else with it.
        for commands in [commands, wishes].into_iter().flat_map(queue::pieces) {
            self.queue.push(Entry {
                batch: Batch {
                    id: self.names.next(),
                    commands,
                },
                made,
                progress: Progress::Waiting,
                since: self.revision,
            });
        }
    }

    /// Computes the view again. Needed whenever the base changes or the queue
    /// loses something.
    fn rebuild(&mut self) {
        self.view = View::of(&self.base, self.me.into());
        for entry in &self.queue {
            for command in &entry.batch.commands {
                self.view.apply(command, entry.made, &self.bin);
            }
        }
        // Someone else decided about it since, so going back is a new decision.
        let view = &self.view;
        self.own
            .retain(|own| view.field(own.task.into(), &own.after).as_ref() == Some(&own.after));
    }

    /// Drops what the copy holds by now.
    fn settle(&mut self) {
        let cursor = self.cursor;
        self.queue.retain(|entry| match entry.progress {
            Progress::Accepted { seq } => seq > cursor,
            Progress::Waiting => true,
        });
    }

    /// What the server has where the queue changes a task, and how many
    /// changes there are.
    fn below_queue(&self) -> Below {
        let mut below = Below::new();
        for (id, to) in queue::changes(&self.queue) {
            match below.entry((id, discriminant(to))) {
                hash_map::Entry::Occupied(mut known) => known.get_mut().1 += 1,
                hash_map::Entry::Vacant(new) => {
                    if let Some(value) = self.base.field(id, to) {
                        new.insert((value, 1));
                    }
                }
            }
        }
        below
    }

    /// Someone else changed something below a change that waits. Whoever takes
    /// that change back means this new value, not the one they knew.
    fn rebase(&mut self, below: Below) {
        for ((id, _), (old, count)) in below {
            let Some(new) = self.base.field(id, &old).filter(|new| *new != old) else {
                continue;
            };
            let waiting = queue::changes(&self.queue).filter(|(other, _)| *other == id);
            let waiting: Vec<_> = waiting.filter(|(_, to)| to.is_same_field(&old)).collect();
            // Then it is one of these, or later than one of them.
            if waiting.len() < count || waiting.iter().any(|(_, to)| **to == new) {
                continue;
            }
            let is_turned = queue::rebase(&mut self.queue, id, &old, &new, self.revision);
            let own = self.own.iter_mut();
            for own in own.filter(|own| own.task == id && own.after.is_same_field(&old)) {
                if is_turned && own.after == old {
                    own.after = new.clone();
                } else if own.before == old {
                    own.instead = Some(new.clone());
                }
            }
        }
    }

    /// Takes in what changed on the server. After an error nothing changed.
    pub fn deliver(&mut self, root: &mut Workspace, news: Delivery) -> Result<Step, Mismatch> {
        if self.needs_snapshot() {
            return Err(Mismatch::OtherHistory);
        }
        if news.from != self.cursor || news.to < news.from {
            return Err(Mismatch::Gap);
        }
        let has_lost = !news.lost.is_empty();
        let step = self.step(root, |this| {
            this.cursor = news.to;
            this.revision += 1;
            let lost = news.lost.clone();
            this.bin.keep_only(|scope| !lost.contains(&scope));
            let below = this.below_queue();
            this.base.apply(news);
            this.settle();
            this.rebase(below);
            this.rebuild();
            Vec::new()
        });
        if has_lost {
            self.forget(root);
        }
        Ok(step)
    }

    /// Forgets the names of deleted tasks, which may be out of sight by now.
    fn forget(&self, root: &mut Workspace) {
        if let Some(screen) = self.screen(root) {
            screen.last_names.clear();
        }
    }

    /// Takes in what the server said to [`Self::next_batch`].
    pub fn answer(&mut self, root: &mut Workspace, answer: &Answer) -> Result<Step, Mismatch> {
        if self.epoch != Some(answer.epoch) {
            return Err(Mismatch::OtherHistory);
        }
        let step = self.step(root, |this| match answer.outcome {
            Outcome::Accepted => {
                let entry = this.queue.iter_mut().find(|it| it.batch.id == answer.id);
                if let Some(entry) = entry {
                    entry.progress = Progress::Accepted { seq: answer.seq };
                    this.revision += 1;
                    this.settle();
                    this.rebuild();
                }
                Vec::new()
            }
            Outcome::Refused(refusal) => this.refuse(answer.id, refusal.reason),
        });
        Ok(step)
    }

    /// The server could not even read a batch. It would block all others.
    pub fn answer_unreadable(&mut self, root: &mut Workspace, id: CommandId) -> Step {
        self.step(root, |this| this.refuse(id, RefusalReason::Invalid))
    }

    fn refuse(&mut self, id: CommandId, reason: RefusalReason) -> Vec<Refused> {
        let Some(ix) = self.queue.iter().position(|it| it.batch.id == id) else {
            return Vec::new();
        };
        self.revision += 1;
        let removed = queue::take_out(&mut self.queue, ix, self.revision);
        self.unsent.extend(removed.iter().flat_map(Entry::texts));
        self.rebuild();
        vec![Refused {
            reason,
            batches: removed.into_iter().map(|entry| entry.batch).collect(),
        }]
    }

    /// Takes everything from the server again and keeps the queue.
    pub fn load(&mut self, root: &mut Workspace, all: Snapshot) -> Result<Step, Mismatch> {
        let has_workspace = all.scopes.iter().any(|it| it.scope == Scope::Workspace);
        if all.me != self.me || !has_workspace {
            return Err(Mismatch::Senseless);
        }
        let step = self.step(root, |this| {
            // The numbers mean something else now, or someone went back to a
            // backup and forgot to say so. It may not hold what was accepted.
            let is_other = this.epoch != Some(all.epoch) || all.seq < this.cursor;
            for entry in this.queue.iter_mut().filter(|_| is_other) {
                entry.progress = Progress::Waiting;
            }
            this.revision += 1;
            this.epoch = Some(all.epoch);
            this.cursor = all.seq;
            this.capabilities = all.capabilities;
            this.is_outdated = false;
            let in_sight: Vec<_> = all.scopes.iter().map(|it| it.scope).collect();
            this.bin.keep_only(|scope| in_sight.contains(&scope));
            let below = this.below_queue();
            this.base = Base::of(all.scopes);
            this.settle();
            this.rebase(below);
            this.rebuild();
            Vec::new()
        });
        self.forget(root);
        Ok(step)
    }

    // The connection

    /// What to say first over a new connection.
    pub fn start(&self) -> Option<ClientFrame> {
        let epoch = self.epoch.filter(|_| !self.is_outdated)?;
        Some(ClientFrame::Start {
            protocol: PROTOCOL,
            epoch,
            cursor: self.cursor,
        })
    }

    /// An error means that a snapshot has to be loaded.
    pub fn greet(&mut self, hello: &Hello) -> Result<(), Mismatch> {
        let is_known = self.epoch == Some(hello.epoch) && hello.me == self.me;
        if hello.resume != Resume::Continue || !is_known || self.is_outdated {
            return Err(Mismatch::OtherHistory);
        }
        if self.capabilities != hello.capabilities {
            self.capabilities.clone_from(&hello.capabilities);
            self.revision += 1;
        }
        Ok(())
    }

    /// The batch to send now, the same one until it has an answer. Nothing
    /// leaves before it is on the disk, see [`Self::saved`].
    pub fn next_batch(&self) -> Option<&Batch> {
        let mut waiting = self.queue.iter();
        let first = waiting.find(|entry| entry.progress == Progress::Waiting)?;
        let may_go = first.since <= self.saved && !self.needs_snapshot();
        may_go.then_some(&first.batch)
    }

    // The file

    /// Counts up with everything that belongs into the file.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_saved(&self) -> bool {
        self.revision <= self.saved
    }

    /// Whether something waits for the disk before it can be sent. Anything
    /// else may wait a moment.
    pub fn is_save_urgent(&self) -> bool {
        self.queue.iter().any(|entry| entry.since > self.saved)
    }

    /// Call once a file with this [`Self::revision`] is safely on the disk.
    pub fn saved(&mut self, revision: u64) {
        self.saved = self.saved.max(revision.min(self.revision));
    }

    // What was not taken

    /// Words that the server did not take, the oldest first.
    pub fn unsent(&self) -> &[Unsent] {
        &self.unsent
    }

    /// Hands words back to the person, who decides from here on.
    pub fn take_unsent(&mut self, ix: usize) -> Option<Unsent> {
        if ix >= self.unsent.len() {
            return None;
        }
        self.revision += 1;
        Some(self.unsent.remove(ix))
    }
}

impl Workspace {
    /// Opens a workspace on a server, which has nothing in it before
    /// [`Replica::attach`]. One that is here already keeps what only this
    /// computer knows about it, unless it is that of another member.
    pub fn open_shared(&mut self, replica: &Replica) -> bool {
        let (id, me) = (replica.workspace(), replica.me());
        if !id.is_on_server() {
            return false;
        }
        self.parked.retain(|it| it.id != id || it.me == me);
        // The session of the server opens it, whoever was in here before.
        let known = self.account.email.clone();
        let email = if known.is_empty() {
            SERVER.into()
        } else {
            known
        };
        self.let_in(&email);
        if self.id == id && self.me == me {
            self.owner = email;
            return true;
        }
        let ix = self.parked.iter().position(|it| it.id == id);
        let next = ix.map(|ix| self.parked.remove(ix));
        let mut next = next.unwrap_or_else(|| {
            let mut new = Self::empty(id, "", me, self.clock);
            new.floor = Arc::new(crate::Floor::small(&[me]));
            new
        });
        next.owner = email;
        self.open(next);
        self.parked
            .retain(|it| it.id != id && it.id != WorkspaceId::VACANT);
        true
    }

    /// Opens nothing, for someone who is in no workspace of the server yet.
    /// What was open waits, so nothing in it goes on by itself.
    pub fn open_vacant(&mut self) {
        if self.id == WorkspaceId::VACANT {
            return;
        }
        self.parked.retain(|it| it.id != WorkspaceId::VACANT);
        let mut vacant = Self::empty(WorkspaceId::VACANT, "", MemberId(1), self.clock);
        vacant.owner = self.account.email.clone();
        self.open(vacant);
    }

    /// When something happened, in the time of this workspace.
    pub fn moment_of(&self, at: wire::Timestamp) -> Moment {
        Moment::of(at, self.utc_offset)
    }

    /// Texts in a workspace that someone began and never sent.
    pub fn drafts_in(&self, id: WorkspaceId) -> usize {
        let mut all = self.all().filter(|it| it.id == id);
        all.next().map_or(0, |it| it.drafts.len())
    }

    /// Whose session of the server it is from now on.
    pub fn set_account(&mut self, email: &str) {
        self.let_in(&email.into());
    }

    /// Takes everything of a server out of this computer, also what is open.
    pub fn forget_servers(&mut self) {
        self.open_vacant();
        self.parked.retain(|it| !it.id.is_on_server());
        self.set_account("");
        // The vacant one was made for the account that goes.
        self.owner = self.account.email.clone();
    }

    /// Whether it is open or waits in the open one.
    pub fn holds_workspace(&self, id: WorkspaceId) -> bool {
        self.all().any(|it| it.id == id)
    }

    /// Nothing keeps this one up to date any more, so nobody can go on in it.
    pub fn unlink(&mut self, id: WorkspaceId) {
        if self.id == id {
            self.link = None;
        }
        for parked in self.parked.iter_mut().filter(|it| it.id == id) {
            parked.link = None;
        }
    }

    /// Leaves a workspace on a server that nothing keeps up to date, because
    /// what someone did in it would go nowhere. Without another one of the same
    /// account they have to sign in. False if there is none at all.
    pub fn leave_unlinked(&mut self) -> bool {
        if !self.is_on_server() || self.link.is_some() {
            return true;
        }
        let parked = self.parked.iter().enumerate();
        let local = parked.filter(|(_, it)| !it.is_on_server());
        let is_mine = |it: &Self| it.owner == self.account.email;
        let last = local.max_by_key(|(_, it)| (is_mine(it), it.opened));
        let Some((ix, is_mine)) = last.map(|(ix, it)| (ix, is_mine(it))) else {
            return false;
        };
        let next = self.parked.remove(ix);
        self.open(next);
        if !is_mine {
            self.sign_out();
            self.account.email = "".into();
        }
        true
    }
}
