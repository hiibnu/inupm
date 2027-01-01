//! What a copy still wants from its server besides what comes by itself: parts
//! of histories, and single messages. See `backend/docs/ARCHITECTURE.md`,
//! section 20. Also who writes and who is there, which no copy holds.

use std::{collections::HashSet, sync::Arc};

use inupm_protocol as wire;
use wire::{
    Capability, CommentId, ConversationId, DocId, InboxFilter, InboxPlace, Lane, Load, MemberId,
    MessageId, Page, Position, ProjectId, RuleId, TaskId, ThreadPlace, Timestamp, limits,
};

use super::{
    Mismatch, Replica, Step,
    base::{Base, InView},
    lanes::Held,
    pages::{self, Pages},
    queue,
    talk::Loading,
    view::View,
};
use crate::{
    DraftPlace, MessagePath, MessageRow, OnScreen, TalkPlace, Workspace,
    colleagues::Heard,
    windows::{Want, Window},
};

/// In milliseconds. The frame that someone writes can come after the message
/// that ends it, because they do not take the same way. The next one says it
/// again if they go on.
const OVERTAKEN: i64 = 1_000;

/// The parts of different lanes never wait for each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Need {
    Earlier(Lane),
    Later(Lane),
    Latest(Lane),
    Around(Lane, MessageId),
    Messages(Vec<MessageId>),
    Threads,
    /// Before a position, or the last ones.
    Comments(TaskId, Option<Position>),
    CommentPieces(Vec<CommentId>),
    /// Before a number, or the latest.
    History(TaskId, Option<u32>),
    /// The older versions of a document, before a number or the latest.
    DocVersions(DocId, Option<u32>),
    LatestChanges(ProjectId),
    Talk(TaskId, Option<MessageId>),
    TasksIn(ConversationId),
    RuleRuns(RuleId),
    /// After a row, or the first ones.
    Inbox(InboxFilter, Option<InboxPlace>),
    InboxPieces(Vec<CommentId>),
}

impl Need {
    fn lane(&self) -> Option<Lane> {
        match self {
            Self::Earlier(lane)
            | Self::Later(lane)
            | Self::Latest(lane)
            | Self::Around(lane, _) => Some(*lane),
            _ => None,
        }
    }

    /// Whether it is of no use any more once something came into sight.
    fn is_about_tasks(&self) -> bool {
        matches!(
            self,
            Self::Comments(..)
                | Self::CommentPieces(_)
                | Self::History(..)
                | Self::DocVersions(..)
                | Self::LatestChanges(_)
                | Self::Talk(..)
                | Self::TasksIn(_)
                | Self::RuleRuns(_)
                | Self::Inbox(..)
                | Self::InboxPieces(_)
        )
    }

    fn task(&self) -> Option<TaskId> {
        match self {
            Self::Comments(task, _) | Self::History(task, _) | Self::Talk(task, _) => Some(*task),
            _ => None,
        }
    }

    /// Whether anybody still looks at what it is for.
    fn is_wanted(&self, view: &InView) -> bool {
        match self {
            Self::Comments(task, _) | Self::Talk(task, _) => view.tasks.contains(task),
            Self::CommentPieces(_) => !view.tasks.is_empty(),
            Self::History(task, _) => view.histories.contains(task),
            Self::DocVersions(doc, _) => view.doc_histories.contains(doc),
            Self::LatestChanges(project) => view.overviews.contains(project),
            Self::TasksIn(chat) => view.tasks_in.contains(chat),
            Self::RuleRuns(rule) => view.rules.contains(rule),
            _ => true,
        }
    }

    /// Whether both can go out at once.
    fn is_apart_from(&self, other: &Self) -> bool {
        self != other && (self.lane().is_none() || self.lane() != other.lane())
    }

    /// How to say it now, or nothing if there is no sense in it any more.
    fn load(&self, base: &Base, before: Option<ThreadPlace>) -> Option<Load> {
        let held = |lane: &Lane| {
            base.chats
                .get(&lane.conversation)?
                .lane(lane.thread)
                .copied()
        };
        Some(match self {
            Self::Earlier(lane) => {
                let held = held(lane)?;
                let from = held.island.map(|(from, _)| from).or(held.tail)?;
                Load::Earlier {
                    lane: *lane,
                    before: Position(Some(from).filter(|from| *from > 1)?),
                }
            }
            Self::Later(lane) => Load::Later {
                lane: *lane,
                after: Position(held(lane)?.island?.1),
            },
            Self::Latest(lane) => {
                let is_here = held(lane).is_some_and(|held| held.tail.is_some());
                let is_known = base.chats.contains_key(&lane.conversation);
                (is_known && !is_here).then_some(Load::Latest { lane: *lane })?
            }
            Self::Around(lane, message) => {
                base.chats.get(&lane.conversation)?;
                Load::Around {
                    lane: *lane,
                    message: *message,
                }
            }
            Self::Messages(messages) => {
                let messages = messages.iter().copied();
                let messages: Vec<_> = messages.filter(|it| base.message(*it).is_none()).collect();
                (!messages.is_empty()).then_some(Load::Messages { messages })?
            }
            Self::Threads => Load::Threads { before },
            other => return pages::load(other, base),
        })
    }
}

#[derive(Clone, Debug)]
struct Ask {
    need: Need,
    /// The number that it went out with over the present connection.
    sent: Option<u32>,
    /// Nobody waits for the answer any more, but the server is still at it.
    is_void: bool,
}

/// None of it is in a file.
#[derive(Clone, Debug, Default)]
pub(super) struct Asks {
    all: Vec<Ask>,
    last_request: u32,
    pub in_view: InView,
    /// Named by a draft.
    named: HashSet<MessageId>,
    /// Single messages that were asked for once. Those that did not come are
    /// not there.
    tried: HashSet<MessageId>,
    /// The same for the end of a lane, while the same things are on screen.
    tried_lanes: HashSet<Lane>,
    /// The same for the questions about tasks.
    tried_needs: Vec<Need>,
    pub pages: Pages,
    /// Whether the first threads are here, and where the next ones begin.
    has_threads: bool,
    next_threads: Option<ThreadPlace>,
    online: Option<HashSet<MemberId>>,
}

impl Asks {
    fn add(&mut self, need: Need) {
        let mut waiting = self.all.iter().filter(|ask| !ask.is_void);
        if waiting.all(|ask| ask.need != need) {
            self.all.push(Ask {
                need,
                sent: None,
                is_void: false,
            });
        }
    }

    fn add_once(&mut self, lane: Lane, need: impl FnOnce(Lane) -> Need) {
        if self.tried_lanes.insert(lane) {
            self.add(need(lane));
        }
    }

    fn need_once(&mut self, need: Need) {
        if !self.tried_needs.contains(&need) {
            self.tried_needs.push(need.clone());
            self.add(need);
        }
    }

    fn drop(&mut self, is_over: impl Fn(&Need) -> bool) {
        self.all.retain_mut(|ask| {
            ask.is_void |= is_over(&ask.need);
            !ask.is_void || ask.sent.is_some()
        });
    }

    pub fn loading(&self) -> Loading {
        let waiting = self.all.iter().filter(|ask| !ask.is_void);
        let lanes = waiting.clone().filter_map(|ask| ask.need.lane());
        let comments = waiting.clone().filter_map(|ask| match ask.need {
            Need::Comments(task, _) => Some(task),
            _ => None,
        });
        let inbox = waiting.clone().filter_map(|ask| match ask.need {
            Need::Inbox(list, _) => Some(list),
            _ => None,
        });
        Loading {
            inbox: inbox.collect(),
            lanes: lanes.collect(),
            comments: comments.collect(),
        }
    }

    /// The copy was replaced, so nothing is known about what is not here.
    pub fn begin_again(&mut self) {
        self.tried.clear();
        self.tried_lanes.clear();
        self.tried_needs.clear();
        self.drop(|need| *need == Need::Threads || need.is_about_tasks());
        (self.has_threads, self.next_threads) = (false, None);
    }

    pub fn show(&self, screen: &mut Workspace, view: &View) -> bool {
        let wanted = Window {
            is_start: true,
            is_end: self.has_threads && self.next_threads.is_none(),
            is_loading: self
                .all
                .iter()
                .any(|ask| !ask.is_void && ask.need == Need::Threads),
        };
        let is_changed = std::mem::replace(&mut screen.windows.threads, wanted) != wanted;
        let online = self.online.as_ref();
        let online = online.map(|all| all.iter().map(|id| (*id).into()).collect());
        let known = &mut screen.company.online;
        let is_other = *known != online;
        *known = online;
        let is_loading = |need: &Need| {
            let mut all = self.all.iter();
            all.any(|ask| !ask.is_void && ask.need == *need)
        };
        let mut sheets = self.pages.show(view, screen.utc_offset, is_loading);
        sheets.is_online = self.online.is_some();
        for (id, past) in &sheets.doc_versions {
            if let Some(doc) = screen.docs.iter_mut().find(|it| it.id == *id) {
                doc.loaded.older.clone_from(&past.items);
            }
        }
        for doc in &mut screen.docs {
            if !doc.loaded.older.is_empty() && !sheets.doc_versions.contains_key(&doc.id) {
                doc.loaded.older.clear();
            }
        }
        let known = &mut screen.windows.sheets;
        let is_newer = *known != sheets;
        *known = sheets;
        is_changed | is_other | is_newer | screen.forget_typing(None)
    }
}

fn lane_of((chat, thread): MessageRow) -> Option<Lane> {
    let thread = match thread {
        Some(thread) => Some(thread.on_wire()?),
        None => None,
    };
    Some(Lane {
        conversation: chat.on_wire()?,
        thread,
    })
}

fn path_in(lane: Lane, message: MessageId) -> MessagePath {
    MessagePath {
        chat: lane.conversation.into(),
        parent: lane.thread.map(Into::into),
        id: message.into(),
    }
}

/// An older part that somebody reads, and the message on top of it.
pub(super) type Read = (Lane, MessageId);

impl Replica {
    /// Messages that have to stay whatever part they are in.
    pub(super) fn needed(&self) -> HashSet<MessageId> {
        let commands = self.queue.iter().flat_map(|entry| &entry.batch.commands);
        let mut needed: HashSet<_> = commands.flat_map(queue::messages_of).flatten().collect();
        needed.extend(self.threads_of_words());
        needed.extend(self.asks.pages.messages());
        let threads = self.asks.in_view.lanes.iter();
        needed.extend(threads.filter_map(|lane| lane.thread));
        needed
    }

    /// The first messages of threads in which this person has a draft or a
    /// reply that waits. Without them their words would not be found.
    fn threads_of_words(&self) -> impl Iterator<Item = MessageId> {
        let own = &self.view.personal;
        let waiting = own.scheduled.values().filter_map(|it| it.thread);
        let drafts = own.drafts.keys().filter_map(|place| match place {
            wire::DraftPlace::Thread { id } => Some(*id),
            _ => None,
        });
        let named = self.asks.named.iter().copied();
        named.chain(waiting).chain(drafts)
    }

    /// Takes in what is on screen, and what somebody asked for there. Returns
    /// whether the copy holds something else now.
    pub(super) fn look_around(&mut self, screen: &mut Workspace) -> bool {
        let drafts = screen.drafts.iter().filter_map(|draft| match draft.place {
            DraftPlace::Thread(_, id) => id.on_wire(),
            DraftPlace::Chat(_) | DraftPlace::Task(_) => None,
        });
        self.asks.named = drafts.collect();
        let mut in_view = InView::default();
        for look in &screen.windows.looks {
            match look {
                OnScreen::Chat(id) => in_view.lanes.extend(lane_of((*id, None))),
                OnScreen::Thread(id, root) => {
                    in_view.lanes.extend(lane_of((*id, None)));
                    in_view.lanes.extend(lane_of((*id, Some(*root))));
                }
                OnScreen::Threads => in_view.threads = true,
                OnScreen::Pins(id) => in_view.pins.extend(id.on_wire()),
                OnScreen::Saved => in_view.saved = true,
                OnScreen::Task(id) => in_view.tasks.extend(id.on_wire()),
                OnScreen::History(id) => in_view.histories.extend(id.on_wire()),
                OnScreen::DocHistory(id) => in_view.doc_histories.extend(id.on_wire()),
                OnScreen::Overview(id) => in_view.overviews.extend(id.on_wire()),
                OnScreen::Rule(id) => in_view.rules.extend(id.on_wire()),
                OnScreen::TasksIn(id) => in_view.tasks_in.extend(id.on_wire()),
                OnScreen::Inbox(list) => _ = in_view.inbox.insert((*list).into()),
            }
        }
        let is_other = self.asks.in_view != in_view;
        if is_other {
            self.asks.tried_lanes.clear();
            self.asks.tried_needs.clear();
            self.asks.drop(|need| !need.is_wanted(&in_view));
            self.asks.pages.trim(&in_view, &self.base);
        }
        self.asks.in_view = in_view;
        let mut is_changed = false;
        for want in std::mem::take(&mut screen.windows.wants) {
            is_changed |= self.want(want);
        }
        if is_other {
            let needed = self.needed();
            is_changed |= self.base.trim(&self.asks.in_view, &needed);
        }
        self.ask_for_view();
        is_changed
    }

    fn want(&mut self, want: Want) -> bool {
        match want {
            Want::Earlier(row) => {
                if let Some(lane) = lane_of(row) {
                    self.asks.add(Need::Earlier(lane));
                }
            }
            Want::Later(row) => {
                if let Some(lane) = lane_of(row) {
                    self.asks.add(Need::Later(lane));
                }
            }
            Want::Newest(row) => {
                return lane_of(row).is_some_and(|lane| self.leave_island(lane));
            }
            Want::Around(path) => {
                let lane = lane_of((path.chat, path.parent));
                if let Some((lane, message)) = lane.zip(path.id.on_wire()) {
                    // Whoever goes somewhere else does not wait for the last.
                    self.asks
                        .drop(|need| matches!(need, Need::Around(other, _) if *other == lane));
                    self.asks.add(Need::Around(lane, message));
                }
            }
            Want::MoreThreads => self.asks.add(Need::Threads),
            Want::EarlierComments(task) => {
                let task = task.on_wire();
                let from = task.and_then(|it| Some((it, self.base.comments.from(it)?)));
                if let Some((task, from)) = from.filter(|(_, from)| from.0 > 1) {
                    self.asks.add(Need::Comments(task, Some(from)));
                }
            }
            Want::MoreHistory(task) => {
                let task = task.on_wire();
                let end = task.and_then(|it| Some((it, self.asks.pages.history_end(it)?)));
                if let Some((task, end)) = end {
                    self.asks.add(Need::History(task, Some(end)));
                }
            }
            Want::MoreDocVersions(doc) => {
                let doc = doc.on_wire();
                let end = doc.and_then(|it| Some((it, self.asks.pages.versions_end(it)?)));
                if let Some((doc, end)) = end {
                    self.asks.add(Need::DocVersions(doc, Some(end)));
                }
            }
            Want::MoreInbox(list) => {
                let list = InboxFilter::from(list);
                if let Some(next) = self.base.inbox.next(list) {
                    self.asks.add(Need::Inbox(list, Some(next)));
                }
            }
            Want::MoreTalk(task) => {
                let task = task.on_wire();
                let end = task.and_then(|it| Some((it, self.asks.pages.talk_end(it)?)));
                if let Some((task, end)) = end {
                    self.asks.add(Need::Talk(task, Some(end)));
                }
            }
        }
        false
    }

    /// Goes back to the end of a lane.
    pub(super) fn leave_island(&mut self, lane: Lane) -> bool {
        let needed = self.needed();
        self.asks.drop(|need| {
            need.lane() == Some(lane) && matches!(need, Need::Later(_) | Need::Around(..))
        });
        self.base.leave_island(lane, &needed)
    }

    /// Asks for whatever is missing on screen.
    pub(super) fn ask_for_view(&mut self) {
        let in_view = self.asks.in_view.clone();
        let mut single = Vec::new();
        for lane in &in_view.lanes {
            let Some(chat) = self.base.chats.get(&lane.conversation) else {
                continue;
            };
            let Some(thread) = lane.thread else {
                let floor = chat.timeline.tail.unwrap_or(1);
                let mut held = chat.messages.range(Position(floor)..);
                // Such as an open channel that nobody here joined.
                if floor > 1 && !held.any(|(_, it)| it.is_in_timeline()) {
                    self.asks.add_once(*lane, Need::Earlier);
                }
                continue;
            };
            let root = self.base.message(thread);
            if root.is_none() {
                single.push(thread);
            }
            let is_known = |held: &Held| held.tail.is_some();
            let is_empty = root.is_some_and(|root| root.replies.is_none());
            if !is_empty && !chat.lane(lane.thread).is_some_and(is_known) {
                self.asks.add_once(*lane, Need::Latest);
            }
        }
        if in_view.threads {
            self.ask_for_threads(&mut single);
        }
        for id in &in_view.pins {
            let chat = self.base.chats.get(id);
            single.extend(chat.into_iter().flat_map(|chat| chat.pins.keys()));
        }
        if in_view.saved {
            single.extend(self.base.saved.keys());
        }
        self.ask_for_inbox(&in_view.inbox, &mut single);
        single.extend(self.threads_of_words());
        single.retain(|id| self.base.message(*id).is_none() && self.asks.tried.insert(*id));
        for messages in single.chunks(limits::PIECES) {
            self.asks.add(Need::Messages(messages.to_vec()));
        }
        self.ask_about_tasks(&in_view);
    }

    /// The beginning of the inbox and of what was put off is always here, for
    /// whoever has no connection later.
    fn ask_for_inbox(&mut self, in_view: &HashSet<InboxFilter>, single: &mut Vec<MessageId>) {
        if !self.capabilities.contains(&Capability::Inbox) {
            return;
        }
        let always = [InboxFilter::All, InboxFilter::Later];
        for list in in_view.iter().copied().chain(always) {
            if self.base.inbox.end(list).is_none() {
                self.asks.need_once(Need::Inbox(list, None));
            }
        }
        let has = |id| self.base.message(id).is_some();
        let inbox = &self.base.inbox;
        let (mut messages, mut comments) = inbox.unknown(self.telling.sources(), has);
        for list in in_view {
            let gaps = inbox.gaps(*list, has);
            messages.extend(gaps.0);
            comments.extend(gaps.1);
        }
        single.extend(messages);
        for comments in comments.chunks(limits::PIECES) {
            self.asks.need_once(Need::InboxPieces(comments.to_vec()));
        }
    }

    /// Whether something that a notice is about is still on its way.
    pub(super) fn waits_for_words(&self) -> bool {
        let is_here = |id| self.base.message(id).is_some();
        let sources = self.telling.sources();
        let (messages, comments) = self.base.inbox.unknown(sources, is_here);
        let mut asks = self.asks.all.iter().filter(|it| !it.is_void);
        asks.any(|ask| match &ask.need {
            Need::Messages(all) => all.iter().any(|it| messages.contains(it)),
            Need::InboxPieces(all) => all.iter().any(|it| comments.contains(it)),
            _ => false,
        })
    }

    fn ask_about_tasks(&mut self, in_view: &InView) {
        let has = |it| self.capabilities.contains(&it);
        let (has_comments, has_talk, has_history) = (
            has(Capability::Comments),
            has(Capability::TaskLinks),
            has(Capability::TaskHistory),
        );
        // The server hears of a new task from the queue first.
        let is_there = |id: &&TaskId| self.base.tasks.contains_key(id);
        // One that comes back is asked about again.
        let base = &self.base;
        let is_gone = |need: &Need| match need {
            Need::DocVersions(doc, _) => !base.docs.contains_key(doc),
            Need::RuleRuns(rule) => !base.rules.contains_key(rule),
            need => need.task().is_some_and(|it| !base.tasks.contains_key(&it)),
        };
        self.asks.tried_needs.retain(|need| !is_gone(need));
        let mut needs = Vec::new();
        for task in in_view.tasks.iter().filter(is_there) {
            if has_comments {
                match self.base.comments.tasks.get(task) {
                    Some(held) if held.from.is_some() => {
                        let unknown: Vec<_> = held.unknown_answers().collect();
                        let pieces = unknown.chunks(limits::PIECES);
                        needs.extend(pieces.map(|it| Need::CommentPieces(it.to_vec())));
                    }
                    _ => needs.push(Need::Comments(*task, None)),
                }
            }
            if has_talk {
                needs.push(Need::Talk(*task, None));
            }
        }
        if has_history {
            let histories = in_view.histories.iter().filter(is_there);
            needs.extend(histories.map(|it| Need::History(*it, None)));
        }
        if has(Capability::Documents) {
            let docs = in_view.doc_histories.iter();
            let docs = docs.filter(|id| self.base.docs.contains_key(id));
            needs.extend(docs.map(|it| Need::DocVersions(*it, None)));
        }
        if has_talk {
            let chats = in_view.tasks_in.iter();
            let chats = chats.filter(|id| self.base.chats.contains_key(id));
            needs.extend(chats.map(|it| Need::TasksIn(*it)));
        }
        if has(Capability::Automation) {
            let rules = in_view.rules.iter();
            let have_run = |id: &&RuleId| {
                self.base
                    .rules
                    .get(id)
                    .is_some_and(|it| it.last_run.is_some())
            };
            needs.extend(rules.filter(have_run).map(|it| Need::RuleRuns(*it)));
        }
        for need in needs {
            self.asks.need_once(need);
        }
        if has_history {
            for need in self.asks.pages.due(in_view) {
                self.asks.add(need);
            }
        }
    }

    /// Asks again for what a delivery makes old.
    pub(super) fn look_again(&mut self, news: &wire::Delivery) {
        let in_view = &self.asks.in_view;
        let old = self.asks.pages.touched(news, in_view, &self.base);
        for need in old {
            // Before the first answer came, or without the capability, there is
            // nothing old.
            if self.asks.tried_needs.contains(&need) {
                self.asks.add(need);
            }
        }
    }

    /// When to call [`Self::notice`] although nothing happens, because
    /// something is asked for only so often.
    pub fn next_look(&self) -> Option<std::time::Duration> {
        self.asks.pages.next_due()
    }

    fn ask_for_threads(&mut self, single: &mut Vec<MessageId>) {
        if !self.asks.has_threads {
            self.asks.add(Need::Threads);
            return;
        }
        let mut missing = Vec::new();
        for (id, chat) in &self.base.chats {
            for mark in chat.marks.values().filter(|mark| mark.is_followed()) {
                let Some(at) = mark.last_at else {
                    continue;
                };
                let thread = mark.thread;
                let next = self.asks.next_threads;
                let is_here = next.is_none_or(|next| ThreadPlace { at, thread } > next);
                if !is_here && mark.unread.is_none() {
                    continue;
                }
                if self.base.message(thread).is_none() {
                    single.push(thread);
                }
                let held = chat.lane(Some(thread));
                if held.is_none_or(|held| held.tail.is_none()) {
                    missing.push(Lane {
                        conversation: *id,
                        thread: Some(thread),
                    });
                }
            }
        }
        for lane in missing {
            self.asks.add_once(lane, Need::Latest);
        }
    }

    // Over the connection

    /// What to ask the server for now, with the number for it. Nothing while as
    /// much is on its way as it allows.
    pub fn next_load(&mut self) -> Option<(u32, Load)> {
        if self.needs_snapshot() {
            return None;
        }
        loop {
            let sent = self.asks.all.iter().filter(|ask| ask.sent.is_some());
            let sent: Vec<_> = sent.map(|ask| ask.need.clone()).collect();
            if sent.len() >= limits::LOADS {
                return None;
            }
            let ix = self.asks.all.iter().position(|ask| {
                ask.sent.is_none() && sent.iter().all(|other| ask.need.is_apart_from(other))
            })?;
            let need = &self.asks.all[ix].need;
            let Some(load) = need.load(&self.base, self.asks.next_threads) else {
                self.asks.all.remove(ix);
                continue;
            };
            self.asks.last_request = self.asks.last_request.wrapping_add(1);
            self.asks.all[ix].sent = Some(self.asks.last_request);
            return Some((self.asks.last_request, load));
        }
    }

    /// Takes in the answer to [`Self::next_load`]. After an error nothing
    /// changed, and the connection is of no use any more.
    pub fn page(&mut self, root: &mut Workspace, page: Page) -> Result<Step, Mismatch> {
        let mut asks = self.asks.all.iter();
        let Some(ix) = asks.position(|ask| ask.sent == Some(page.request)) else {
            return Ok(Step::default());
        };
        if self.asks.all[ix].is_void {
            self.asks.all.remove(ix);
            return Ok(Step::default());
        }
        if page.at != self.cursor || self.needs_snapshot() {
            return Err(Mismatch::Gap);
        }
        let mut missed = None;
        let mut step = self.step(root, |this| {
            let need = this.asks.all.remove(ix).need;
            if need == Need::Threads {
                (this.asks.has_threads, this.asks.next_threads) = (true, page.next);
            }
            let around = match need {
                Need::Around(lane, _) => Some(lane),
                _ => None,
            };
            this.asks.pages.take(&need, &page);
            this.called.learn(&page.records);
            let by = page.changes.iter().filter_map(|it| it.rule.as_ref());
            by.for_each(|it| this.called.hear(it));
            let needed = this.needed();
            let comments = this
                .base
                .take_page(&page.stretches, page.records, around, &needed);
            match (&need, page.comments) {
                (Need::Comments(task, before), Some(stretch)) if stretch.task == *task => {
                    this.base.comments.take(stretch, *before, comments);
                }
                (Need::CommentPieces(_), _) => this.base.comments.take_pieces(comments),
                _ => {}
            }
            if let (Need::Inbox(list, before), Some(stretch)) = (&need, page.inbox)
                && stretch.filter == *list
            {
                Arc::make_mut(&mut this.base.inbox).take(stretch, *before);
                this.hear_first_page(*list);
            }
            this.asks.pages.trim(&this.asks.in_view, &this.base);
            if let Need::Around(lane, message) = need {
                let is_here = this.base.is_in_lane(lane, message);
                missed = (!is_here).then(|| path_in(lane, message));
            }
            for stretch in &page.stretches {
                this.asks.tried_lanes.remove(&stretch.lane);
            }
            this.revision += 1;
            this.rebuild();
            Vec::new()
        });
        step.missed = missed;
        Ok(step)
    }

    /// The connection ended: nothing that was asked for will come, and nobody
    /// is known to be there.
    pub fn disconnected(&mut self, root: &mut Workspace) -> Step {
        self.step(root, |this| {
            let in_view = &this.asks.in_view.lanes;
            this.asks.all.retain_mut(|ask| {
                ask.sent = None;
                !ask.is_void && ask.need.lane().is_none_or(|lane| in_view.contains(&lane))
            });
            this.asks.online = None;
            Vec::new()
        })
    }

    /// Whoever reads an older part, for [`Self::return_to`].
    pub(super) fn readers(&self) -> Vec<Read> {
        let lanes = self.asks.in_view.lanes.iter();
        let read = lanes.filter_map(|lane| {
            let chat = self.base.chats.get(&lane.conversation)?;
            let (from, to) = chat.lane(lane.thread)?.island?;
            let mut messages = chat.messages.range(Position(from)..=Position(to));
            let is_in = |it: &wire::Message| match lane.thread {
                Some(thread) => it.reply.is_some_and(|reply| reply.thread == thread),
                None => it.is_in_timeline(),
            };
            let (_, first) = messages.find(|(_, it)| is_in(it))?;
            Some((*lane, first.id))
        });
        read.collect()
    }

    /// Goes back to where people read if that part went with a new copy.
    pub(super) fn return_to(&mut self, readers: Vec<Read>) {
        for (lane, message) in readers {
            let is_known = self.base.chats.contains_key(&lane.conversation);
            if is_known && !self.base.is_in_lane(lane, message) {
                self.asks.add(Need::Around(lane, message));
            }
        }
    }

    // Who writes, and who is there

    /// The server told who has the application open.
    pub fn hear_presence(
        &mut self,
        root: &mut Workspace,
        is_whole: bool,
        came: &[MemberId],
        left: &[MemberId],
    ) -> Step {
        self.step(root, |this| {
            let online = this.asks.online.get_or_insert_default();
            if is_whole {
                online.clear();
            }
            online.extend(came);
            online.retain(|id| !left.contains(id));
            Vec::new()
        })
    }

    /// Someone writes. Shown until [`limits::TYPING_COUNTS`] passed, see
    /// [`Workspace::forget_typing`].
    pub fn hear_typing(&self, root: &mut Workspace, lane: Lane, who: MemberId) -> bool {
        let Some(screen) = self.screen(root) else {
            return false;
        };
        let chat = lane.conversation.into();
        let place = match lane.thread {
            Some(thread) => TalkPlace::Thread(chat, thread.into()),
            None => TalkPlace::Chat(chat),
        };
        let is_known = who != self.me && screen.member(who.into()).is_some();
        if !is_known || screen.conversation(chat).is_none() {
            return false;
        }
        let now = crate::clock::real_time().unix_millis();
        let last = screen.last_by(who.into(), place);
        let said = last.and_then(|it| self.base.message(it.on_wire()?));
        if said.is_some_and(|it| (now - it.at.unix_millis()).abs() < OVERTAKEN) {
            return false;
        }
        let millis = i64::try_from(limits::TYPING_COUNTS).unwrap_or(0) * 1000;
        let until = Timestamp::from_unix_millis(now.saturating_add(millis));
        screen.hear_typing(Heard {
            who: who.into(),
            place,
            until,
            last,
        });
        true
    }

    /// What to tell the others while this person writes there.
    pub fn typing(&self, place: TalkPlace) -> Option<Lane> {
        let lane = match place {
            TalkPlace::Chat(chat) => lane_of((chat, None)),
            TalkPlace::Thread(chat, root) => lane_of((chat, Some(root))),
            TalkPlace::Task(_) | TalkPlace::Doc(_) => None,
        }?;
        // Nobody can write in a place that its server does not know yet.
        let chat = self.base.chats.get(&lane.conversation)?;
        let is_there = lane.thread.is_none_or(|it| self.base.message(it).is_some());
        (is_there && chat.about.is_some()).then_some(lane)
    }

    /// The conversations that wait to be made although they are there already,
    /// because someone else was first.
    pub(super) fn twins(&self, view: &View) -> Vec<wire::Replaced> {
        let commands = self.queue.iter().flat_map(|entry| &entry.batch.commands);
        let twins = commands.filter_map(|command| {
            let wire::Command::StartChat { id, members } = command else {
                return None;
            };
            let known = self.name_of(*id);
            let to = view.chat_with(members)?;
            let is_there = self.base.chats.contains_key(&known);
            (to != known && !is_there).then_some(wire::Replaced { from: *id, to })
        });
        twins.collect()
    }

    fn name_of(&self, id: ConversationId) -> ConversationId {
        let mut aliases = self.aliases.iter().rev();
        aliases.find(|it| it.from == id).map_or(id, |it| it.to)
    }
}
