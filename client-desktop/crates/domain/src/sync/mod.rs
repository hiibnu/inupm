//! Keeps a workspace on a server and the screen the same, also without a
//! connection. Nothing here touches the network or the disk: whoever does calls
//! [`Replica`] with what came, and asks it what to save and what to send.
//!
//! The rules, and why each one is there, are in `backend/docs/ARCHITECTURE.md`,
//! sections 6 to 10 and 20 to 23.

mod approvals;
mod asks;
mod base;
mod bin;
mod comments;
pub(crate) mod convert;
mod convert_own;
mod convert_tasks;
mod dependents;
mod diff;
mod diff_comments;
mod diff_own;
mod diff_projects;
mod diff_talk;
mod diff_tasks;
mod doc_queue;
mod docs;
mod drafts;
mod facts;
mod file;
mod goals;
mod inbox;
mod lanes;
mod link;
mod meetings;
mod moves;
pub(crate) mod order;
mod own;
mod pages;
mod personal;
mod queue;
mod rebase;
mod rename;
mod rules;
mod settling;
mod taking;
mod talk;
mod telling;
#[cfg(test)]
mod tests;
mod uploads;
mod view;
mod view_comments;
mod view_inbox;
mod view_own;
mod view_tags;
mod view_tasks;
pub(crate) mod wish;
mod write;
mod write_comments;
mod write_docs;
mod write_inbox;
mod write_own;
mod write_projects;
mod write_talk;
mod write_tasks;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    Answer, Batch, Capability, ClientFrame, Command, CommandId, Delivery, Epoch, Hello, IdMint,
    Outcome, PROTOCOL, RECORDS, RefusalReason, Replaced, ReplacedSection, ReplacedTag, Resume,
    Scope, Seq, Snapshot, Timestamp,
};

use crate::{
    ConversationId, MemberId, MessagePath, Picture, Workspace, WorkspaceId, clock::real_time,
};
use asks::Asks;
use base::Base;
use bin::Bin;
use diff::Diff;
use drafts::Drafts;
use own::{Own, OwnFact, OwnSetting};
use queue::{Entry, Names, Progress};
use rules::Called;
use telling::Telling;
use view::{Aliases, TagAliases, View};

pub use file::{CopyDamage, pasted_for};
pub(crate) use goals::KnownGoal;
pub(crate) use link::Link;
pub use queue::{Refused, Unsent, UnsentPlace};
pub(crate) use rules::named_in;
pub use uploads::Upload;
pub(crate) use uploads::files_with;
pub(crate) use wish::Wishes;
pub(crate) use write_comments::said;

/// The account of someone who never signed in on this computer.
const SERVER: &str = "server";

/// What a step did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Whether the screen shows something else now.
    pub is_changed: bool,
    /// What the server did not take. The words in it are in
    /// [`Replica::unsent`].
    pub refused: Vec<Refused>,
    /// Conversations that have another name from now on, because someone else
    /// was first to start them. Whatever is open there goes along.
    pub moved: Vec<(ConversationId, ConversationId)>,
    /// Somebody wanted to see this message, and it is not there any more.
    pub missed: Option<MessagePath>,
    /// Someone wanted more new tasks at once than a server takes, so none of
    /// them was made.
    pub is_too_much: bool,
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
    /// The version of the records. Those of another one have holes in them.
    records: u32,
    base: Base,
    queue: Vec<Entry>,
    bin: Bin,
    own: Vec<Own>,
    settings: Vec<OwnSetting>,
    facts: Vec<OwnFact>,
    mint: IdMint,
    unsent: Vec<Unsent>,
    /// The oldest first.
    aliases: Vec<Replaced>,
    tag_aliases: Vec<ReplacedTag>,
    section_aliases: Vec<ReplacedSection>,
    /// Whether the server has what this device kept for itself until then.
    taken_over: bool,
    drafts: Drafts,
    telling: Telling,
    /// The sums of what was pasted for this workspace. The files themselves
    /// have to go with the account, also long after they were sent.
    pasted: Vec<u64>,

    // Not in the file
    /// The base with the queue on top. The screen shows exactly this.
    view: View,
    /// The mark of the screen, and how many steps it went through.
    mark: Option<u128>,
    turn: u64,
    /// Whether tasks went out of sight whose words the screen may still hold.
    has_lost: bool,
    names: Names,
    /// See [`rules::Called`].
    called: Called,
    /// The batch that went out last, as long as it has no answer. Files that
    /// arrive meanwhile must not put another one in its place.
    leaving: Option<CommandId>,
    /// Uploads that the server can forget.
    dropped: Vec<wire::FileId>,
    /// Photos and emoji, as far as they are here.
    pictures: Arc<HashMap<wire::FileId, Picture>>,
    asks: Asks,
    /// What this person finished and may come back: the status it had, and the
    /// task that already stood in for it.
    finishing: HashMap<wire::TaskId, (wire::StageId, Option<wire::TaskId>)>,
    /// See [`Step::is_too_much`].
    is_too_much: bool,
    /// The batch that [`Self::settle_doubt`] was about.
    settled: Option<(CommandId, Epoch)>,
    /// Conversations that the screen still has under another name.
    moves: Vec<Replaced>,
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
            records: RECORDS,
            base: Base::default(),
            queue: Vec::new(),
            bin: Bin::default(),
            own: Vec::new(),
            settings: Vec::new(),
            facts: Vec::new(),
            mint: IdMint::default(),
            unsent: Vec::new(),
            aliases: Vec::new(),
            tag_aliases: Vec::new(),
            section_aliases: Vec::new(),
            taken_over: false,
            drafts: Drafts::default(),
            telling: Telling::default(),
            pasted: Vec::new(),
            view: View::of(
                &Base::default(),
                me.into(),
                Aliases::new(),
                TagAliases::new(),
            ),
            mark: None,
            turn: 0,
            has_lost: false,
            names: Names::default(),
            called: Called::default(),
            leaving: None,
            dropped: Vec::new(),
            pictures: Arc::default(),
            asks: Asks::default(),
            finishing: HashMap::new(),
            is_too_much: false,
            settled: None,
            moves: Vec::new(),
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

    /// Whether the server has this conversation already.
    pub fn has_conversation(&self, id: ConversationId) -> bool {
        let id = id.on_wire();
        id.is_some_and(|id| self.base.chats.contains_key(&id))
    }

    /// The last change that the copy has.
    pub fn cursor(&self) -> Seq {
        self.cursor
    }

    /// Whether nothing goes on before a snapshot was loaded.
    pub fn needs_snapshot(&self) -> bool {
        self.epoch.is_none() || self.is_outdated()
    }

    fn is_outdated(&self) -> bool {
        self.records != RECORDS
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
            // Drafts are on the screen as well, and counted there.
            commands.any(|it| !queue::is_mark(it) && !queue::is_draft(it))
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
        self.has_lost = true;
        screen.me = self.me();
        screen.link = Some(Link {
            mark: random,
            turn: 0,
            mint: self.mint,
            dice: u64::try_from(random >> 64).unwrap_or_default(),
            offers: 0,
            has_own: false,
        });
        // Its file may be older than this copy.
        self.moves.clone_from(&self.aliases);
        self.drop_old_marks(screen);
        self.call_rules(screen);
        self.look_around(screen);
        // The file may hold what only the screen of the last run needed.
        if self.base.drop_loose(&self.needed()) {
            self.rebuild();
        }
        self.show(screen);
        self.take_over(screen);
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
            is_changed |= std::mem::replace(&mut link.has_own, self.taken_over) != self.taken_over;
        }
        let commands = self.queue.iter().flat_map(|it| &it.batch.commands);
        is_changed |= screen.wishes.note(commands.filter_map(wish::member_of));
        for it in std::mem::take(&mut self.moves) {
            is_changed |= screen.move_chat(it.from.into(), it.to.into());
        }
        let here = write::Here {
            loading: &self.asks.loading(),
            files: &self.sources(),
            pictures: &self.pictures,
        };
        is_changed |= self.called.show(screen);
        is_changed |= write::write(screen, &self.view, &here);
        is_changed |= self.show_waiting_docs(screen);
        is_changed |= self.show_drafts(screen);
        is_changed |= self.show_uploads(screen);
        self.tell_next(screen);
        let is_deleted = |id: crate::TaskId| {
            let id = id.on_wire();
            id.is_some_and(|id| self.bin.task(id).is_some())
        };
        // An old undo can bring words back at any time.
        screen.forget_tasks(is_deleted);
        // Costs a look at every task, so not with every change.
        if std::mem::take(&mut self.has_lost) {
            screen.forget_step_logs(is_deleted);
        }
        let (chats, tasks) = (&self.view.chats, &self.view.tasks);
        let finds = &mut screen.finds;
        is_changed |= finds.keep_only(|it| chats.contains_key(&it), |it| tasks.contains_key(&it));
        is_changed | self.asks.show(screen, &self.view)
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
        self.ask_for_view();
        let moved = self.moves.iter().map(|it| (it.from.into(), it.to.into()));
        let moved = moved.collect();
        let is_changed = screen.is_some_and(|screen| {
            let is_changed = self.show(screen);
            self.take_over(screen) || is_changed
        });
        Step {
            is_changed,
            refused,
            moved,
            missed: None,
            is_too_much: std::mem::take(&mut self.is_too_much),
        }
    }

    fn look(&mut self, screen: &mut Workspace) {
        self.find_changes(screen);
        let is_changed = self.follow_choices(screen);
        if self.look_around(screen) || is_changed {
            self.rebuild();
        }
    }

    fn find_changes(&mut self, screen: &mut Workspace) {
        let made = real_time();
        let mut diff = Diff {
            view: &mut self.view,
            bin: &mut self.bin,
            own: &mut self.own,
            settings: &mut self.settings,
            facts: &mut self.facts,
            offers: &self.capabilities,
            made,
            commands: Vec::new(),
            files: HashMap::new(),
            is_too_much: false,
            settled: HashSet::new(),
            stages_back: HashSet::new(),
            gone_steps: Vec::new(),
        };
        diff.find(screen);
        let Diff {
            commands,
            files: mut offered,
            is_too_much,
            ..
        } = diff;
        self.is_too_much |= is_too_much;
        let mut commands = commands;
        let alone = self.take_drafts(screen, &mut commands);
        if let Some(link) = &screen.link {
            self.mint = link.mint;
        }
        let wishes = self.fill_wishes(screen.wishes.take(), &commands);
        let pictures = std::mem::take(&mut screen.uploads.offered);
        offered.extend(pictures.into_iter().map(|it| (it.id, it.into())));
        let is_redrawn = std::mem::take(&mut self.drafts.is_redrawn);
        if commands.is_empty() && wishes.is_empty() && alone.is_empty() {
            if is_redrawn {
                self.rebuild();
            }
            return;
        }
        for wish in alone.iter().chain(&wishes) {
            self.view.apply(wish, made, &self.bin);
        }
        self.note_finishing(&commands);
        let is_withdrawn = self.withdraw(&mut commands);
        let lanes: Vec<_> = commands.iter().filter_map(queue::lane_of).collect();
        self.revision += 1;
        let is_joined = self.join_texts(&mut commands, made);
        // Apart, so that a wish that is refused takes nothing else with it.
        let all = [commands, wishes].into_iter();
        let all = all.flat_map(|commands| uploads::apart(commands, &offered));
        let alone = alone.into_iter().map(|it| (vec![it], Vec::new()));
        let all: Vec<_> = all.chain(alone).collect();
        let all = all.into_iter().flat_map(|(commands, files)| {
            let pieces = queue::pieces(commands).into_iter();
            pieces.map(move |commands| (commands, files.clone()))
        });
        for (commands, files) in all {
            self.keep_pictures(&files);
            self.note_pasted(&files);
            self.queue_up(commands, files, made);
        }
        // Whoever writes while they read an older part goes to the end.
        let left = lanes.into_iter().map(|lane| self.leave_island(lane));
        if left.fold(is_withdrawn | is_redrawn | is_joined, |any, it| any | it) {
            self.rebuild();
        }
    }

    fn queue_up(&mut self, commands: Vec<Command>, files: Vec<Upload>, made: Timestamp) {
        self.queue.push(Entry {
            files,
            is_there: false,
            is_second: false,
            has_left: false,
            batch: Batch {
                id: self.names.next(),
                commands,
            },
            made,
            progress: Progress::Waiting,
            since: self.revision,
        });
    }

    /// What the server has, without the queue.
    fn bare_view(&self) -> View {
        let aliases = self.aliases.iter().map(|it| (it.from, it.to));
        let tags = self.tag_aliases.iter().map(|it| (it.from, it.to));
        let mut view = View::of(
            &self.base,
            self.me.into(),
            aliases.collect(),
            tags.collect(),
        );
        let sections = self.section_aliases.iter().map(|it| (it.from, it.to));
        view.section_aliases = sections.collect();
        view.remember_cancelled(&self.bin);
        view
    }

    /// Computes the view again. Needed whenever the base changes or the queue
    /// loses something.
    fn rebuild(&mut self) {
        self.forget_section_aliases();
        let doc_times = std::mem::take(&mut self.view.doc_times);
        self.view = self.bare_view();
        self.view.doc_times = doc_times;
        let twins = self.twins(&self.view);
        if !twins.is_empty() {
            // Someone else started the same conversation meanwhile.
            for twin in twins {
                self.replace(twin);
            }
            let aliases = self.aliases.iter().map(|it| (it.from, it.to));
            self.view.aliases = aliases.collect();
        }
        for entry in &self.queue {
            for file in &entry.files {
                self.bin.put_file(file.record());
            }
            for command in &entry.batch.commands {
                let is_counted = queue::brings(command).or(queue::takes(command)).is_some();
                if entry.is_there && (is_counted || queue::is_for_docs(command)) {
                    continue;
                }
                self.view.apply(command, entry.made, &self.bin);
            }
        }
        // Someone else decided about it since, so going back is a new decision.
        let view = &self.view;
        self.own
            .retain(|own| view.field(own.task.into(), &own.after).as_ref() == Some(&own.after));
        self.facts
            .retain(|own| own.after.now(view).as_ref() == Some(&own.after));
        self.settings.retain(|own| {
            let chat = view.chats.get(&own.conversation.into());
            let now = chat.and_then(|chat| talk::channel_field(&chat.about, &own.after));
            now.as_ref() == Some(&own.after)
        });
    }

    /// Drops what the copy holds by now.
    fn settle(&mut self) {
        self.settle_versions();
        let (cursor, count) = (self.cursor, self.queue.len());
        self.queue.retain(|entry| match entry.progress {
            Progress::Accepted { seq } => seq > cursor,
            Progress::Waiting => true,
        });
        if self.queue.len() < count {
            // What it was about may have been here for it alone.
            self.base.drop_loose(&self.needed());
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
        let removed = news.removed.iter().filter_map(|key| match key {
            wire::RecordKey::Message { id } => Some((*id).into()),
            _ => None,
        });
        let removed: HashSet<crate::MessageId> = removed.collect();
        let unsaid = news.removed.iter().filter_map(|key| match key {
            wire::RecordKey::Comment { id } => Some((*id).into()),
            _ => None,
        });
        let unsaid: HashSet<crate::CommentId> = unsaid.collect();
        let is_found = self.screen(root).is_some_and(|screen| {
            let offset = screen.utc_offset;
            let mut is_changed = screen.finds.forget(&removed, &unsaid);
            for record in &news.records {
                is_changed |= match record {
                    wire::Record::Message(message) => screen.finds.learn(message, offset),
                    wire::Record::Comment(comment) => screen.finds.learn_comment(comment, offset),
                    _ => false,
                };
            }
            is_changed
        });
        let mut step = self.step(root, |this| {
            this.cursor = news.to;
            this.revision += 1;
            let lost = news.lost.clone();
            this.bin.keep_only(|scope| !lost.contains(&scope));
            let below = this.below_queue();
            let facts = this.facts_below_queue();
            let plans = this.plans_below_queue();
            let readers = this.readers();
            if !news.gained.is_empty() {
                this.asks.begin_again();
                Arc::make_mut(&mut this.base.inbox).forget_ends();
            }
            let gained = news.gained.iter().flat_map(|it| &it.records);
            this.called.learn(gained.chain(&news.records));
            this.note_there(&news);
            this.note_docs_there(news.records.iter());
            this.look_again(&news);
            let messages = this.candidates(&news);
            let items = news.records.iter().filter_map(|it| match it {
                wire::Record::InboxItem(it) => Some(it.clone()),
                _ => None,
            });
            let items: Vec<_> = items.collect();
            let removed = news.removed.iter().filter_map(|key| match key {
                wire::RecordKey::Task { id } => Some(*id),
                _ => None,
            });
            this.lose_tasks(removed);
            let needed = this.needed();
            this.base.apply(news, &needed);
            this.settle_keys();
            this.hear_news(&items, messages);
            this.base.trim(&this.asks.in_view, &needed);
            this.asks.pages.trim(&this.asks.in_view, &this.base);
            this.return_to(readers);
            this.settle();
            this.rebase(below);
            this.rebase_facts(facts);
            this.rebase_plans(&plans);
            this.rebuild();
            Vec::new()
        });
        if has_lost {
            self.forget(root);
        }
        step.is_changed |= is_found;
        Ok(step)
    }

    /// Takes in what the server said to [`Self::next_batch`].
    pub fn answer(&mut self, root: &mut Workspace, answer: &Answer) -> Result<Step, Mismatch> {
        if self.epoch != Some(answer.epoch) {
            return Err(Mismatch::OtherHistory);
        }
        let step = self.step(root, |this| match answer.outcome {
            Outcome::Accepted => {
                if this.accept(answer) {
                    this.settle();
                    this.rebuild();
                }
                Vec::new()
            }
            Outcome::Refused(refusal) => this.refuse(answer.id, refusal.reason),
        });
        Ok(step)
    }

    /// Tells whether it was about something that is still in the queue.
    fn accept(&mut self, answer: &Answer) -> bool {
        self.leaving.take_if(|it| *it == answer.id);
        let mut entries = self.queue.iter();
        let Some(ix) = entries.position(|it| it.batch.id == answer.id) else {
            return false;
        };
        self.queue[ix].progress = Progress::Accepted { seq: answer.seq };
        self.revision += 1;
        self.note_versions(ix, answer.seq);
        for replaced in &answer.replaced {
            self.replace(*replaced);
        }
        for replaced in &answer.replaced_tags {
            self.replace_tag(*replaced);
        }
        for replaced in &answer.replaced_sections {
            self.replace_section(*replaced);
        }
        true
    }

    /// The server could not even read a batch. It would block all others.
    pub fn answer_unreadable(&mut self, root: &mut Workspace, id: CommandId) -> Step {
        self.step(root, |this| this.refuse(id, RefusalReason::Invalid))
    }

    fn refuse(&mut self, id: CommandId, reason: RefusalReason) -> Vec<Refused> {
        self.leaving.take_if(|it| *it == id);
        let Some(ix) = self.queue.iter().position(|it| it.batch.id == id) else {
            return Vec::new();
        };
        self.revision += 1;
        let entry = &mut self.queue[ix];
        if reason == RefusalReason::Unavailable && !entry.files.is_empty() && !entry.is_second {
            // Most likely the server threw the files away, because this computer
            // was gone for days. A refused batch is refused for good, so it needs
            // another name.
            entry.begin_anew(self.names.next(), self.revision);
            return Vec::new();
        }
        vec![self.take_out(ix, reason)]
    }

    /// Takes everything from the server again and keeps the queue.
    pub fn load(&mut self, root: &mut Workspace, all: Snapshot) -> Result<Step, Mismatch> {
        let has_workspace = all.scopes.iter().any(|it| it.scope == Scope::Workspace);
        if all.me != self.me || !has_workspace {
            return Err(Mismatch::Senseless);
        }
        // What was deleted since then is not told.
        let is_asking = self
            .screen(root)
            .is_some_and(|screen| screen.finds.begin_again());
        let mut step = self.step(root, |this| {
            // The numbers mean something else now, or someone went back to a
            // backup and forgot to say so. It may not hold what was accepted.
            let is_other = this.epoch != Some(all.epoch) || all.seq < this.cursor;
            let is_kept = |id| !is_other || this.is_settled_in(id, all.epoch);
            let kept: Vec<_> = this.queue.iter().map(|it| is_kept(it.batch.id)).collect();
            let out = queue::maybe_out(&this.queue);
            for (ix, (entry, is_kept)) in this.queue.iter_mut().zip(kept).enumerate() {
                if !is_kept {
                    entry.has_left |=
                        is_other && (entry.progress != Progress::Waiting || out.contains(&ix));
                    (entry.progress, entry.is_there) = (Progress::Waiting, false);
                }
            }
            this.settled = None;
            this.revision += 1;
            let records = all.scopes.iter().flat_map(|it| &it.records);
            this.called.learn(records);
            if !is_other {
                this.note_docs_there(all.scopes.iter().flat_map(|it| &it.records));
            }
            this.jump(all.seq, this.epoch.is_none() || !is_other);
            this.epoch = Some(all.epoch);
            this.cursor = all.seq;
            this.capabilities = all.capabilities;
            this.records = RECORDS;
            let in_sight: Vec<_> = all.scopes.iter().map(|it| it.scope).collect();
            this.bin.keep_only(|scope| in_sight.contains(&scope));
            let below = this.below_queue();
            let facts = this.facts_below_queue();
            let plans = this.plans_below_queue();
            let readers = this.readers();
            this.asks.begin_again();
            this.asks.pages = pages::Pages::default();
            let mut new = Base::of(all.scopes, &this.needed());
            let before = &this.base.inbox;
            Arc::make_mut(&mut new.inbox).keep_from(before, |it| in_sight.contains(&it));
            let known: Vec<_> = this.base.tasks.keys().copied().collect();
            let gone = known.into_iter();
            this.lose_tasks(gone.filter(|id| !new.tasks.contains_key(id)));
            this.base = new;
            this.settle_keys();
            this.return_to(readers);
            this.settle();
            this.rebase(below);
            this.rebase_facts(facts);
            this.rebase_plans(&plans);
            this.rebuild();
            Vec::new()
        });
        self.forget(root);
        step.is_changed |= is_asking;
        Ok(step)
    }

    // The connection

    /// What to say first over a new connection.
    pub fn start(&self) -> Option<ClientFrame> {
        let epoch = self.epoch.filter(|_| !self.is_outdated())?;
        Some(ClientFrame::Start {
            protocol: PROTOCOL,
            epoch,
            cursor: self.cursor,
        })
    }

    /// An error means that a snapshot has to be loaded.
    pub fn greet(&mut self, hello: &Hello) -> Result<(), Mismatch> {
        let is_known = self.epoch == Some(hello.epoch) && hello.me == self.me;
        if hello.resume != Resume::Continue || !is_known || self.is_outdated() {
            return Err(Mismatch::OtherHistory);
        }
        if self.capabilities != hello.capabilities {
            self.capabilities.clone_from(&hello.capabilities);
            self.revision += 1;
        }
        self.telling.is_fresh = true;
        Ok(())
    }

    /// The batch to send now, the same one until it has an answer. Nothing
    /// leaves before it is on the disk, see [`Self::saved`].
    pub fn next_batch(&self) -> Option<&Batch> {
        let leaving = self.leaving.and_then(|id| {
            let mut all = self.queue.iter();
            all.position(|it| it.batch.id == id && it.progress == Progress::Waiting)
        });
        let leaving = leaving.filter(|ix| self.queue[*ix].is_ready());
        let ix = leaving.or_else(|| queue::first_ready(&self.queue, Entry::is_ready))?;
        let first = &self.queue[ix];
        let may_go = first.since <= self.saved && !self.needs_snapshot();
        may_go.then_some(&first.batch)
    }

    /// The batch of [`Self::next_batch`] is on its way. It stays the next one
    /// until it has an answer.
    pub fn leaves(&mut self, id: CommandId) {
        self.leaving = Some(id);
        self.settled = None;
    }

    /// The server never saw it, because one of its files was not there.
    pub fn stays(&mut self, id: CommandId) {
        self.leaving.take_if(|it| *it == id);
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
        let mut queue = self.queue.iter();
        queue.any(|entry| entry.since > self.saved) || self.telling.is_urgent(self.saved)
    }

    /// Call once a file with this [`Self::revision`] is safely on the disk.
    pub fn saved(&mut self, revision: u64) {
        self.saved = self.saved.max(revision.min(self.revision));
    }
}
