//! The last known copy of the server. Nothing gets in here but what the server
//! sent. Of what was said it holds only parts, see `lanes.rs`.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    ConversationId, Delivery, Doc, DocComment, DocCommentId, DocHome, DocId, EmojiId, FileId, Lane,
    MemberId, MessageId, Pin, Position, ProjectId, Record, RecordKey, Saved, Scope, ScopeContent,
    Stretch, Tag, TagId, TaskField, TaskId, Template, TemplateId, ThreadMark,
};

use super::{
    comments::Comments,
    files_with,
    goals::Goals,
    inbox::Inbox,
    lanes::{Held, KEPT_LINES, KEPT_MARKED, KEPT_THREADS, MOST_LINES},
    personal::Personal,
    rules::Rules,
    view::field_of,
};

#[derive(Clone, Debug)]
pub(super) struct BaseChat {
    /// Missing only while a scope is read, whose records come in any order.
    pub about: Option<Arc<wire::Conversation>>,
    /// With the count of the server.
    pub seen: Option<wire::ReadMark>,
    /// Those in a part of a lane, and single ones that something else needs.
    /// All lanes of a conversation share one counter.
    pub messages: BTreeMap<Position, Arc<wire::Message>>,
    pub timeline: Held,
    /// By the message that was replied to. Without an entry nothing is known
    /// but what that message says.
    pub threads: BTreeMap<MessageId, Held>,
    pub marks: BTreeMap<MessageId, ThreadMark>,
    pub pins: BTreeMap<MessageId, Pin>,
}

impl Default for BaseChat {
    /// Nothing is missing before a server says so.
    fn default() -> Self {
        Self {
            about: None,
            seen: None,
            messages: BTreeMap::new(),
            timeline: Held::from(1),
            threads: BTreeMap::new(),
            marks: BTreeMap::new(),
            pins: BTreeMap::new(),
        }
    }
}

impl BaseChat {
    /// Whether it is in a part of one of its lanes.
    fn is_in_lane(&self, message: &wire::Message) -> bool {
        let position = message.position.0;
        let is_in_thread = |it: wire::ReplyPlace| {
            let held = self.threads.get(&it.thread);
            held.is_some_and(|held| held.holds(position))
        };
        message.is_in_timeline() && self.timeline.holds(position)
            || message.reply.is_some_and(is_in_thread)
    }

    pub fn lane(&self, thread: Option<MessageId>) -> Option<&Held> {
        match thread {
            Some(thread) => self.threads.get(&thread),
            None => Some(&self.timeline),
        }
    }

    fn lane_mut(&mut self, thread: Option<MessageId>) -> &mut Held {
        match thread {
            Some(thread) => self.threads.entry(thread).or_default(),
            None => &mut self.timeline,
        }
    }

    /// Where a timeline begins that only keeps its end.
    fn shorter_floor(&self) -> Option<u64> {
        let floor = self.timeline.tail?;
        let lines = self.messages.range(Position(floor)..).rev();
        let mut lines = lines.filter(|(_, it)| it.is_in_timeline());
        let first = lines.nth(KEPT_LINES - 1)?.0.0;
        (lines.count() > MOST_LINES - KEPT_LINES).then_some(first)
    }
}

/// What a person looks at, so nothing of it is let go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct InView {
    pub lanes: HashSet<Lane>,
    /// The page with all threads.
    pub threads: bool,
    /// The lists of pinned messages.
    pub pins: HashSet<ConversationId>,
    /// The list of saved messages.
    pub saved: bool,
    /// Tasks whose comments and messages are open.
    pub tasks: HashSet<TaskId>,
    /// Those whose history is.
    pub histories: HashSet<TaskId>,
    /// The documents whose older versions are.
    pub doc_histories: HashSet<DocId>,
    /// The rules whose runs are.
    pub rules: HashSet<wire::RuleId>,
    pub overviews: HashSet<ProjectId>,
    /// The tasks that the messages of a conversation are about.
    pub tasks_in: HashSet<ConversationId>,
    pub inbox: HashSet<wire::InboxFilter>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Base {
    pub workspace: Option<wire::Workspace>,
    pub members: BTreeMap<MemberId, wire::Member>,
    /// Also deleted ones, because old reactions show them.
    pub emoji: BTreeMap<EmojiId, wire::CustomEmoji>,
    pub chats: BTreeMap<ConversationId, BaseChat>,
    places: HashMap<MessageId, (ConversationId, Position)>,
    /// Those of every message that was here in this run. Some may be in the
    /// cache although the message is not held any more.
    files: HashMap<MessageId, Vec<FileId>>,
    pub saved: BTreeMap<MessageId, Saved>,
    pub projects: BTreeMap<ProjectId, Arc<wire::Project>>,
    pub tasks: BTreeMap<TaskId, Arc<wire::Task>>,
    /// Also deleted and merged ones, because tasks still name them.
    pub tags: BTreeMap<TagId, Arc<Tag>>,
    pub templates: BTreeMap<TemplateId, Arc<Template>>,
    pub docs: BTreeMap<DocId, Arc<Doc>>,
    pub doc_comments: BTreeMap<DocCommentId, Arc<DocComment>>,
    pub goals: Arc<Goals>,
    pub rules: Arc<Rules>,
    /// Those that live.
    pub calls: BTreeMap<MessageId, wire::Call>,
    /// Those that stand and are not long over.
    pub meetings: BTreeMap<MessageId, wire::Meeting>,
    pub comments: Comments,
    pub personal: Personal,
    pub inbox: Arc<Inbox>,
    /// Counts what was looked at.
    uses: u64,
}

impl Base {
    pub fn of(scopes: Vec<ScopeContent>, needed: &HashSet<MessageId>) -> Self {
        let mut base = Self::default();
        for scope in scopes {
            base.gain(scope);
        }
        base.drop_loose(needed);
        base
    }

    pub fn files_of(&self, id: MessageId) -> impl Iterator<Item = FileId> {
        self.files.get(&id).into_iter().flatten().copied()
    }

    /// Nothing is dropped, because what needs a message is known only later.
    pub fn from_records(records: Vec<Record>, tails: &[Stretch]) -> Self {
        let mut base = Self::default();
        for record in records {
            base.put(record);
        }
        for tail in tails {
            if let Some(chat) = base.chats.get_mut(&tail.lane.conversation)
                && tail.lane.thread.is_none()
            {
                chat.timeline = Held::from(tail.from.0);
            }
        }
        base
    }

    /// Everything for the file: neither parts for whoever went to an old
    /// message, nor the replies in threads.
    pub fn records(&self) -> Vec<Record> {
        let mut all = Vec::with_capacity(self.tasks.len() + self.places.len() + 64);
        all.extend(self.workspace.clone().map(Record::Workspace));
        all.extend(self.members.values().cloned().map(Record::Member));
        all.extend(self.emoji.values().cloned().map(Record::Emoji));
        for chat in self.chats.values() {
            let about = chat.about.as_deref().cloned();
            all.extend(about.map(Record::Conversation));
            all.extend(chat.seen.map(Record::ReadMark));
            let floor = chat.timeline.tail.unwrap_or(1);
            let is_kept = |it: &Arc<wire::Message>| {
                it.is_in_timeline() && it.position.0 >= floor || !chat.is_in_lane(it)
            };
            let kept = chat.messages.values().filter(|it| is_kept(it));
            let roots: HashSet<_> = kept.filter_map(|it| Some(it.reply?.thread)).collect();
            let is_kept = |it: &&Arc<wire::Message>| is_kept(it) || roots.contains(&it.id);
            let messages = chat.messages.values().filter(is_kept);
            all.extend(messages.map(|it| Record::Message(wire::Message::clone(it))));
            all.extend(chat.marks.values().copied().map(Record::ThreadMark));
            all.extend(chat.pins.values().copied().map(Record::Pin));
        }
        all.extend(self.saved.values().copied().map(Record::Saved));
        let tags = self.tags.values();
        all.extend(tags.map(|it| Record::Tag(Tag::clone(it))));
        let projects = self.projects.values();
        all.extend(projects.map(|it| Record::Project(wire::Project::clone(it))));
        let tasks = self.tasks.values();
        all.extend(tasks.map(|it| Record::Task(wire::Task::clone(it))));
        let templates = self.templates.values();
        all.extend(templates.map(|it| Record::Template(Template::clone(it))));
        let docs = self.docs.values();
        all.extend(docs.map(|it| Record::Doc(Doc::clone(it))));
        let said = self.doc_comments.values();
        all.extend(said.map(|it| Record::DocComment(DocComment::clone(it))));
        all.extend(self.goals.records());
        let rules = self.rules.values();
        all.extend(rules.map(|it| Record::Rule(wire::Rule::clone(it))));
        all.extend(self.calls.values().cloned().map(Record::Call));
        all.extend(self.meetings.values().cloned().map(Record::Meeting));
        all.extend(self.personal.records());
        all.extend(self.inbox.records());
        all
    }

    /// The end of every timeline, for the file.
    pub fn tails(&self) -> Vec<Stretch> {
        let tails = self.chats.iter().filter_map(|(id, chat)| {
            Some(Stretch {
                lane: Lane {
                    conversation: *id,
                    thread: None,
                },
                from: Position(chat.timeline.tail?),
                to: None,
            })
        });
        tails.collect()
    }

    pub fn message(&self, id: MessageId) -> Option<&Arc<wire::Message>> {
        let (chat, position) = self.places.get(&id)?;
        self.chats.get(chat)?.messages.get(position)
    }

    /// The present value of the same field of a task.
    pub fn field(&self, task: TaskId, like: &TaskField) -> Option<TaskField> {
        field_of(self.tasks.get(&task)?, like)
    }

    /// Takes in a delivery, in the order of its fields.
    pub fn apply(&mut self, delivery: Delivery, needed: &HashSet<MessageId>) {
        let mut lost = Vec::new();
        for scope in delivery.lost {
            match scope {
                Scope::Conversation { id } => lost.push(id),
                Scope::Project { id } => self.forget_project(id),
                Scope::Workspace | Scope::Goals | Scope::Own | Scope::Unknown => {}
            }
            self.lose(scope);
        }
        for scope in delivery.gained {
            self.gain(scope);
        }
        for key in delivery.removed {
            if let RecordKey::Conversation { id } = key {
                lost.push(id);
            }
            self.remove(key);
        }
        lost.retain(|id| !self.chats.contains_key(id));
        self.forget_origins(&lost);
        // The first reply to a message: nothing before it is missing.
        for record in &delivery.records {
            if let Record::Message(it) = record
                && let Some(reply) = it.reply
                && let Some(root) = self.message(reply.thread)
                && root.replies.is_none()
            {
                self.start_thread(reply.thread);
            }
        }
        // First, because what someone said is kept for them.
        for record in &delivery.records {
            self.put_item(record);
        }
        for record in delivery.records {
            self.put(record);
        }
        self.drop_loose(needed);
    }

    /// Words that were passed on from a conversation out of sight stay, without
    /// the way back. The server does not send them again for that. What a
    /// document there was called goes.
    fn forget_origins(&mut self, lost: &[ConversationId]) {
        if lost.is_empty() {
            return;
        }
        for message in self
            .chats
            .values_mut()
            .flat_map(|it| it.messages.values_mut())
        {
            if let Some(link) = &message.doc
                && let DocHome::Channel { conversation } = link.home
                && lost.contains(&conversation)
            {
                Arc::make_mut(message).doc = None;
            }
            let source = message.quote.as_ref().and_then(|it| it.source);
            if source.is_some_and(|it| lost.contains(&it.conversation))
                && let Some(quote) = &mut Arc::make_mut(message).quote
            {
                quote.source = None;
            }
        }
    }

    /// What a task was called in a project out of sight, and what it had to do
    /// with tasks there, is nobody's business here any more. Neither is which of
    /// them or of its documents a message is about.
    fn forget_project(&mut self, id: ProjectId) {
        let messages = self.chats.values_mut();
        for message in messages.flat_map(|it| it.messages.values_mut()) {
            if message.task.as_ref().is_some_and(|it| it.project == id) {
                Arc::make_mut(message).task = None;
            }
            let home = DocHome::Project { project: id };
            if message.doc.as_ref().is_some_and(|it| it.home == home) {
                Arc::make_mut(message).doc = None;
            }
        }
        for task in self.tasks.values_mut() {
            let details = &task.details;
            let has_former = details.former.iter().any(|it| it.project == id);
            if has_former || details.relations.iter().any(|it| it.project == id) {
                forget_project_in(&mut Arc::make_mut(task).details, id);
            }
        }
    }

    fn start_thread(&mut self, id: MessageId) {
        let place = self.places.get(&id).map(|(chat, _)| *chat);
        if let Some(chat) = place.and_then(|chat| self.chats.get_mut(&chat)) {
            self.uses += 1;
            let held = chat.threads.entry(id).or_default();
            held.tail = Some(1);
            held.used = self.uses;
        }
    }

    /// Takes in what a page proves, and what it holds. `around` is the lane in
    /// which somebody went to a message. Returns the comments, which follow
    /// other rules.
    pub fn take_page(
        &mut self,
        stretches: &[Stretch],
        records: Vec<Record>,
        around: Option<Lane>,
        needed: &HashSet<MessageId>,
    ) -> Vec<wire::Comment> {
        let mut comments = Vec::new();
        for stretch in stretches {
            let Some(chat) = self.chats.get_mut(&stretch.lane.conversation) else {
                continue;
            };
            self.uses += 1;
            let mut held = chat.lane(stretch.lane.thread).copied().unwrap_or_default();
            if held.take(stretch, around == Some(stretch.lane)) {
                held.used = self.uses;
                *chat.lane_mut(stretch.lane.thread) = held;
            }
        }
        for record in &records {
            self.put_item(record);
        }
        for record in records {
            let is_known = match record.scope() {
                Scope::Conversation { id } => self.chats.contains_key(&id),
                _ => false,
            };
            match record {
                Record::Comment(it) if self.tasks.contains_key(&it.task) => {
                    self.hear(&it);
                    comments.push(it);
                }
                record if is_known => self.put(record),
                _ => {}
            }
        }
        self.drop_loose(needed);
        comments
    }

    /// Whether a message is in the part of a lane that is in view.
    pub fn is_in_lane(&self, lane: Lane, id: MessageId) -> bool {
        let Some((message, chat)) = self.message(id).zip(self.chats.get(&lane.conversation)) else {
            return false;
        };
        let is_there = match lane.thread {
            Some(thread) => message.reply.is_some_and(|it| it.thread == thread),
            None => message.is_in_timeline(),
        };
        let held = chat.lane(lane.thread);
        is_there && held.is_some_and(|held| held.shows(message.position.0))
    }

    /// Lets go of the part that stands alone.
    pub fn leave_island(&mut self, lane: Lane, needed: &HashSet<MessageId>) -> bool {
        let chat = self.chats.get_mut(&lane.conversation);
        let Some(chat) =
            chat.filter(|it| it.lane(lane.thread).is_some_and(|it| it.island.is_some()))
        else {
            return false;
        };
        chat.lane_mut(lane.thread).island = None;
        self.drop_loose(needed);
        true
    }

    /// Lets go of what nobody looks at any more. A lane may begin later at any
    /// time, because then it only says less.
    pub fn trim(&mut self, view: &InView, needed: &HashSet<MessageId>) -> bool {
        let mut is_changed = false;
        let mut closed = Vec::new();
        for (id, chat) in &mut self.chats {
            let lane = |thread| Lane {
                conversation: *id,
                thread,
            };
            if view.lanes.contains(&lane(None)) {
                self.uses += 1;
                chat.timeline.used = self.uses;
            } else {
                is_changed |= chat.timeline.island.take().is_some();
                if let Some(floor) = chat.shorter_floor() {
                    chat.timeline.tail = Some(floor);
                    is_changed = true;
                }
            }
            for (root, held) in &mut chat.threads {
                if view.threads || view.lanes.contains(&lane(Some(*root))) {
                    self.uses += 1;
                    held.used = self.uses;
                } else {
                    is_changed |= held.island.take().is_some();
                    closed.push((held.used, *id, *root));
                }
            }
        }
        closed.sort_unstable();
        let extra = closed.len().saturating_sub(KEPT_THREADS);
        for (_, id, root) in closed.drain(..extra) {
            if let Some(chat) = self.chats.get_mut(&id) {
                chat.threads.remove(&root);
                is_changed = true;
            }
        }
        is_changed |= self.comments.trim(&view.tasks);
        is_changed |= self.drop_loose(needed);
        let has_list = view.saved || !view.pins.is_empty();
        is_changed | (!has_list && self.trim_marked(needed))
    }

    /// The marks stay, and load their messages again.
    fn trim_marked(&mut self, needed: &HashSet<MessageId>) -> bool {
        let mut marked: Vec<_> = Vec::new();
        let asked = self.inbox.messages();
        for chat in self.chats.values() {
            let mut roots: HashSet<_> = chat.threads.keys().copied().collect();
            roots.extend(
                chat.messages
                    .values()
                    .filter_map(|it| Some(it.reply?.thread)),
            );
            let is_only_marked = |it: &&Arc<wire::Message>| {
                let is_needed = needed.contains(&it.id) || asked.contains(&it.id);
                !chat.is_in_lane(it) && !roots.contains(&it.id) && !is_needed
            };
            let messages = chat.messages.values().filter(is_only_marked);
            marked.extend(messages.map(|it| (it.at, it.id)));
        }
        marked.sort_unstable();
        let extra = marked.len().saturating_sub(KEPT_MARKED);
        for (_, id) in marked.drain(..extra) {
            self.remove(RecordKey::Message { id });
        }
        extra > 0
    }

    /// Drops messages that are in no part of a lane, unless something needs
    /// them: a reply that is here or its thread, a pin, a saved mark, the inbox, or
    /// whatever `needed` stands for. Tells whether there were any.
    pub fn drop_loose(&mut self, needed: &HashSet<MessageId>) -> bool {
        let mut is_changed = false;
        let asked = self.inbox.messages();
        for chat in self.chats.values_mut() {
            let is_held = |it: &wire::Message| {
                // A change can bring a single reply without its thread. It is
                // asked for again, and comes with the thread then.
                let has_root = it.reply.is_none_or(|reply| {
                    let root = self.places.get(&reply.thread);
                    root.is_some_and(|(_, at)| chat.messages.contains_key(at))
                });
                let is_marked = chat.pins.contains_key(&it.id)
                    || self.saved.contains_key(&it.id)
                    || needed.contains(&it.id)
                    || asked.contains(&it.id);
                chat.is_in_lane(it) || is_marked && has_root
            };
            let mut loose = Vec::new();
            let mut roots: HashSet<_> = chat.threads.keys().copied().collect();
            for (position, message) in &chat.messages {
                if !is_held(message) {
                    loose.push((*position, message.id));
                } else if let Some(reply) = message.reply {
                    roots.insert(reply.thread);
                }
            }
            loose.retain(|(_, id)| !roots.contains(id));
            is_changed |= !loose.is_empty();
            for (position, id) in loose {
                chat.messages.remove(&position);
                self.places.remove(&id);
            }
        }
        is_changed
    }

    fn gain(&mut self, content: ScopeContent) {
        self.lose(content.scope);
        for record in content.records {
            self.put(record);
        }
        if let (Scope::Conversation { id }, Some(from)) = (content.scope, content.from)
            && let Some(chat) = self.chats.get_mut(&id)
        {
            chat.timeline = Held::from(from.0.max(1));
        }
    }

    fn lose(&mut self, scope: Scope) {
        self.personal.lose(scope);
        let is_in = |it: &wire::InboxItem| it.source.scope() == scope;
        if scope == Scope::Own || self.inbox.items.values().any(is_in) {
            Arc::make_mut(&mut self.inbox).lose(scope);
        }
        self.docs.retain(|_, it| it.home.scope() != scope);
        self.doc_comments.retain(|_, it| it.home.scope() != scope);
        let is_there = |it: &Arc<wire::Rule>| it.plan.home.scope() == scope;
        if self.rules.values().any(is_there) {
            Arc::make_mut(&mut self.rules).retain(|_, it| !is_there(it));
        }
        match scope {
            Scope::Workspace => {
                self.workspace = None;
                self.members.clear();
                self.emoji.clear();
                self.tags.retain(|_, tag| tag.private_in.is_some());
            }
            Scope::Conversation { id } => {
                let chat = self.chats.remove(&id).unwrap_or_default();
                for message in chat.messages.values() {
                    self.places.remove(&message.id);
                }
                self.saved.retain(|_, it| it.conversation != id);
                self.calls.retain(|_, it| it.conversation != id);
                self.meetings.retain(|_, it| it.conversation != id);
            }
            Scope::Project { id } => {
                self.projects.remove(&id);
                self.tasks.retain(|_, task| task.project != id);
                self.tags.retain(|_, tag| tag.private_in != Some(id));
                self.templates.retain(|_, it| it.project != id);
                let tasks = &self.tasks;
                self.comments.keep_only(|id| tasks.contains_key(&id));
            }
            Scope::Goals => self.goals = Arc::default(),
            Scope::Own | Scope::Unknown => {}
        }
    }

    fn remove(&mut self, key: RecordKey) {
        match key {
            RecordKey::Member { id } => _ = self.members.remove(&id),
            RecordKey::Conversation { id } => self.lose(Scope::Conversation { id }),
            RecordKey::Message { id } => {
                if let Some((chat, position)) = self.places.remove(&id)
                    && let Some(chat) = self.chats.get_mut(&chat)
                {
                    chat.messages.remove(&position);
                    chat.threads.remove(&id);
                }
            }
            RecordKey::Project { id } => {
                self.forget_project(id);
                self.lose(Scope::Project { id });
            }
            RecordKey::Task { id } => {
                self.tasks.remove(&id);
                self.comments.keep_only(|other| other != id);
            }
            RecordKey::ReadMark { conversation } => {
                if let Some(chat) = self.chats.get_mut(&conversation) {
                    chat.seen = None;
                }
            }
            RecordKey::ThreadMark { thread } => {
                for chat in self.chats.values_mut() {
                    chat.marks.remove(&thread);
                }
            }
            RecordKey::Pin { message } => {
                for chat in self.chats.values_mut() {
                    chat.pins.remove(&message);
                }
            }
            RecordKey::Saved { message } => _ = self.saved.remove(&message),
            RecordKey::Emoji { id } => _ = self.emoji.remove(&id),
            RecordKey::Tag { id } => _ = self.tags.remove(&id),
            RecordKey::Comment { id } => self.comments.remove(id),
            RecordKey::Template { id } => _ = self.templates.remove(&id),
            RecordKey::Call { id } => _ = self.calls.remove(&id),
            RecordKey::Meeting { id } => _ = self.meetings.remove(&id),
            RecordKey::Team { .. }
            | RecordKey::MeetingRoom { .. }
            | RecordKey::ChatChoice { .. }
            | RecordKey::Settings
            | RecordKey::Section { .. }
            | RecordKey::SavedView { .. }
            | RecordKey::Draft { .. }
            | RecordKey::Approval { .. }
            | RecordKey::Scheduled { .. } => self.personal.remove(key),
            RecordKey::InboxItem { id } => Arc::make_mut(&mut self.inbox).remove(id),
            RecordKey::Doc { id } => {
                self.docs.remove(&id);
                self.doc_comments.retain(|_, it| it.doc != id);
            }
            RecordKey::DocComment { id } => _ = self.doc_comments.remove(&id),
            RecordKey::Goal { id } => _ = Arc::make_mut(&mut self.goals).remove(id),
            RecordKey::CheckIn { id } => {
                _ = Arc::make_mut(&mut self.goals).remove_check_in(id);
            }
            RecordKey::Rule { id } => _ = Arc::make_mut(&mut self.rules).remove(&id),
            RecordKey::Workspace | RecordKey::InboxCounts | RecordKey::Unknown => {}
        }
    }

    fn put(&mut self, record: Record) {
        match record {
            Record::Workspace(it) => self.workspace = Some(it),
            Record::Member(it) => _ = self.members.insert(it.id, it),
            Record::Conversation(it) => {
                let chat = self.chats.entry(it.id).or_default();
                chat.about = Some(Arc::new(it));
            }
            Record::Message(it) => {
                let files: Vec<_> = files_with(&it).collect();
                if files.is_empty() {
                    self.files.remove(&it.id);
                } else {
                    self.files.insert(it.id, files);
                }
                if let Some((chat, position)) =
                    self.places.insert(it.id, (it.conversation, it.position))
                    && let Some(chat) = self.chats.get_mut(&chat)
                {
                    chat.messages.remove(&position);
                }
                let chat = self.chats.entry(it.conversation).or_default();
                chat.messages.insert(it.position, Arc::new(it));
            }
            Record::Project(it) => _ = self.projects.insert(it.id, Arc::new(it)),
            Record::Task(it) => _ = self.tasks.insert(it.id, Arc::new(it)),
            Record::ReadMark(it) => {
                self.chats.entry(it.conversation).or_default().seen = Some(it);
            }
            Record::ThreadMark(it) => {
                let chat = self.chats.entry(it.conversation).or_default();
                chat.marks.insert(it.thread, it);
            }
            Record::Pin(it) => {
                let chat = self.chats.entry(it.conversation).or_default();
                chat.pins.insert(it.message, it);
            }
            Record::Saved(it) => _ = self.saved.insert(it.message, it),
            Record::Emoji(it) => _ = self.emoji.insert(it.id, it),
            Record::Tag(it) => _ = self.tags.insert(it.id, Arc::new(it)),
            Record::Comment(it) => {
                self.hear(&it);
                self.comments.put(it);
            }
            Record::Template(it) => _ = self.templates.insert(it.id, Arc::new(it)),
            // One in a home that this version does not know stays out of sight.
            Record::Doc(it) if it.home == DocHome::Unknown => {}
            Record::DocComment(it) if it.home == DocHome::Unknown => {}
            Record::Doc(it) => _ = self.docs.insert(it.id, Arc::new(it)),
            Record::DocComment(it) => _ = self.doc_comments.insert(it.id, Arc::new(it)),
            Record::Goal(it) => Arc::make_mut(&mut self.goals).put(it),
            Record::CheckIn(it) => Arc::make_mut(&mut self.goals).put_check_in(Arc::new(it)),
            Record::Rule(it) => {
                _ = Arc::make_mut(&mut self.rules).insert(it.id, Arc::new(it));
            }
            Record::Call(it) => _ = self.calls.insert(it.id, it),
            Record::Meeting(it) => _ = self.meetings.insert(it.id, it),
            Record::InboxCounts(it) => Arc::make_mut(&mut self.inbox).counts = Some(it),
            Record::InboxItem(_) => self.put_item(&record),
            other => _ = self.personal.put(other),
        }
    }

    fn put_item(&mut self, record: &Record) {
        if let Record::InboxItem(it) = record {
            Arc::make_mut(&mut self.inbox).put(it.clone());
        }
    }

    fn hear(&mut self, comment: &wire::Comment) {
        if self.inbox.is_about(comment.id) {
            Arc::make_mut(&mut self.inbox).hear(comment);
        }
    }
}

/// See [`Base::forget_project`].
pub(super) fn forget_project_in(details: &mut wire::TaskDetails, id: ProjectId) {
    details.former.retain(|it| it.project != id);
    details.relations.retain(|it| it.project != id);
}
