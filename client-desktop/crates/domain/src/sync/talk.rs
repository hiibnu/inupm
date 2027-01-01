//! The part of a view that people talk in: conversations with what is held of
//! them, and what the queue does to it.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    ChannelField, Command, ConversationKind, MessageContent, ReplyPlace, ThreadMark, Timestamp,
    limits,
};

use super::{base::BaseChat, bin::Bin, lanes::Held, view::View};
use crate::{ConversationId, MemberId, MessageId};

/// Messages without a position stand behind all others.
pub(super) const WAITING: u64 = 1 << 63;

#[derive(Clone, Debug)]
pub(super) struct Line {
    /// The same as in the record, but at hand for a search.
    pub id: MessageId,
    /// The position, or for one without it the order in the queue.
    pub place: u64,
    pub record: Arc<wire::Message>,
}

impl Line {
    fn new(record: Arc<wire::Message>) -> Self {
        Self {
            id: record.id.into(),
            place: record.position.0,
            record,
        }
    }

    /// Whether the server did not say yet where it stands.
    pub fn is_waiting(&self) -> bool {
        self.place >= WAITING
    }

    pub fn position(&self) -> Option<u64> {
        (!self.is_waiting()).then_some(self.place)
    }

    /// Whether this version can show it at all.
    fn is_shown(&self) -> bool {
        match &self.record.content {
            MessageContent::Text { .. } => true,
            MessageContent::Line { line } => *line != wire::ChatLine::Unknown,
            MessageContent::Deleted => self.record.replies.is_some(),
            MessageContent::Unknown => false,
        }
    }

    /// The words, if someone said it.
    pub fn body(&self) -> Option<&String> {
        match &self.record.content {
            MessageContent::Text { body, .. } => Some(body),
            _ => None,
        }
    }

    /// Leaves only the place, for the replies.
    fn empty(&mut self) {
        let record = Arc::make_mut(&mut self.record);
        record.content = MessageContent::Deleted;
        record.quote = None;
        record.task = None;
        record.shares_task = false;
        record.doc = None;
        record.shares_doc = false;
        record.asks_approval = false;
        record.files.clear();
        record.reactions.clear();
    }

    /// Whether someone said it themselves, and no rule as them.
    pub fn is_by(&self, member: MemberId) -> bool {
        self.record.rule.is_none() && self.record.author.get() == member.0
    }

    /// Whether it is news to someone.
    fn is_news(&self, me: MemberId) -> bool {
        self.body().is_some() && !self.is_by(me)
    }

    fn is_in_timeline(&self) -> bool {
        self.record.is_in_timeline()
    }

    /// The message that it replies to.
    pub fn thread(&self) -> Option<wire::MessageId> {
        self.record.reply.map(|it| it.thread)
    }

    /// Its second place on the screen.
    pub fn echo(&self) -> Option<MessageId> {
        Some(self.record.reply?.echo?.into())
    }
}

/// What is not read yet in one lane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct News {
    pub count: u32,
    /// The first of them, if nothing between it and the mark is missing.
    pub first: Option<MessageId>,
}

#[derive(Clone, Debug)]
pub(super) struct Chat {
    pub about: Arc<wire::Conversation>,
    pub seen: Option<u64>,
    /// What the server counted.
    counted: Option<wire::Unread>,
    /// The same for unread mentions in the timeline.
    pub mentions: u32,
    /// The queue read all of them that are not here.
    pub has_read_mentions: bool,
    /// Everything that is held, in its order.
    pub lines: Vec<Line>,
    pub timeline: Held,
    pub threads: BTreeMap<wire::MessageId, Held>,
    pub marks: BTreeMap<wire::MessageId, ThreadMark>,
    /// The oldest first.
    pub pins: Vec<wire::Pin>,
}

/// The lanes that something was asked about and that did not come yet.
#[derive(Clone, Debug, Default)]
pub(super) struct Loading {
    pub lanes: HashSet<wire::Lane>,
    /// The tasks whose comments are on their way.
    pub comments: HashSet<wire::TaskId>,
    pub inbox: HashSet<wire::InboxFilter>,
}

/// Where each line stands on the screen. All of them are in here once, apart
/// from echoes, which are in their second place besides.
pub(super) struct Layout<'a> {
    /// The part in view.
    pub timeline: Vec<&'a Line>,
    /// The parts in view.
    pub threads: HashMap<wire::MessageId, Vec<&'a Line>>,
    /// Held for something else.
    pub apart: Vec<&'a Line>,
}

impl<'a> Layout<'a> {
    /// Every line once, in the order of the screen: a message, then what is
    /// here of its replies.
    pub fn in_order(&self) -> Vec<&'a Line> {
        let mut all = Vec::with_capacity(self.timeline.len() + self.apart.len());
        // An echo is in its thread too, or stands apart.
        let timeline = self.timeline.iter().filter(|it| it.thread().is_none());
        for line in timeline.chain(&self.apart) {
            all.push(*line);
            if let Some(replies) = self.threads.get(&line.record.id) {
                all.extend(replies);
            }
        }
        all
    }
}

/// Whether a line is in the part of a lane that is in view. New ones always
/// are, unless it is an older part.
fn holds(held: &Held, place: u64) -> bool {
    held.shows(place) || place >= WAITING && held.island.is_none()
}

impl Chat {
    /// Nothing for a kind of conversation that this version does not know.
    pub fn of(base: &BaseChat) -> Option<Self> {
        let about = base.about.as_ref()?;
        if about.kind == ConversationKind::Unknown {
            return None;
        }
        let mut pins: Vec<_> = base.pins.values().copied().collect();
        pins.sort_by_key(|it| (it.at, it.message));
        Some(Self {
            about: about.clone(),
            seen: base.seen.map(|it| it.seen.0),
            counted: base.seen.and_then(|it| it.unread),
            mentions: base.seen.map_or(0, |it| it.mentions),
            has_read_mentions: false,
            lines: base.messages.values().cloned().map(Line::new).collect(),
            timeline: base.timeline,
            threads: base.threads.clone(),
            marks: base.marks.clone(),
            pins,
        })
    }

    fn new(about: wire::Conversation) -> Self {
        Self {
            about: Arc::new(about),
            seen: Some(0),
            counted: None,
            mentions: 0,
            has_read_mentions: false,
            lines: Vec::new(),
            timeline: Held::from(1),
            threads: BTreeMap::new(),
            marks: BTreeMap::new(),
            pins: Vec::new(),
        }
    }

    pub fn has(&self, member: MemberId) -> bool {
        self.about.members.iter().any(|id| id.get() == member.0)
    }

    pub fn is_channel(&self) -> bool {
        self.about.kind == ConversationKind::Channel
    }

    /// Whoever is in it besides the current member.
    pub fn others(&self, me: MemberId) -> impl Iterator<Item = wire::MemberId> {
        let members = self.about.members.iter().copied();
        members.filter(move |id| id.get() != me.0)
    }

    pub fn line(&self, id: MessageId) -> Option<&Line> {
        self.lines.iter().rev().find(|line| line.id == id)
    }

    fn line_mut(&mut self, id: MessageId) -> Option<&mut Line> {
        self.lines.iter_mut().rev().find(|line| line.id == id)
    }

    pub fn layout(&self) -> Layout<'_> {
        let mut layout = Layout {
            timeline: Vec::with_capacity(self.lines.len()),
            threads: HashMap::new(),
            apart: Vec::new(),
        };
        let mut roots = HashSet::new();
        let mut parts = HashMap::new();
        if self.lines.iter().any(|it| it.record.reply.is_some()) {
            let shown = self.lines.iter().filter(|it| it.is_shown());
            roots.extend(shown.map(|it| it.record.id));
        }
        for line in self.lines.iter().filter(|it| it.is_shown()) {
            let is_in_timeline = line.is_in_timeline() && holds(&self.timeline, line.place);
            let Some(thread) = line.thread() else {
                if is_in_timeline {
                    layout.timeline.push(line);
                } else {
                    layout.apart.push(line);
                }
                continue;
            };
            if !roots.contains(&thread) {
                // Without its beginning nobody could make sense of it.
                continue;
            }
            if is_in_timeline {
                layout.timeline.push(line);
            }
            let held = parts.entry(thread).or_insert_with(|| self.thread(thread));
            if holds(&held.unwrap_or_default(), line.place) {
                layout.threads.entry(thread).or_default().push(line);
            } else {
                layout.apart.push(line);
            }
        }
        layout
    }

    /// What is held of the replies to a message. Nothing is missing if it says
    /// that there are none.
    pub fn thread(&self, root: wire::MessageId) -> Option<Held> {
        let known = self.threads.get(&root).copied();
        known.or_else(|| {
            let line = self.line(root.into())?;
            line.record.replies.is_none().then(|| Held::from(1))
        })
    }

    /// The last message of the timeline that is held, which is the last one of
    /// all.
    pub fn last_line(&self) -> Option<u64> {
        let mut lines = self.lines.iter().rev().filter(|it| it.is_in_timeline());
        lines.find_map(Line::position)
    }

    /// The highest position that is known here.
    pub fn last_position(&self) -> u64 {
        let mut lines = self.lines.iter().rev();
        lines.find_map(Line::position).unwrap_or(0)
    }

    /// The last reply that is on the screen, unless an older part is.
    pub fn last_reply(&self, root: wire::MessageId) -> Option<u64> {
        let held = self.threads.get(&root)?;
        let floor = held.tail.filter(|_| held.island.is_none())?;
        let mut lines = self.lines.iter().rev();
        lines.find_map(|it| {
            let position = it.position().filter(|position| *position >= floor)?;
            (it.thread() == Some(root)).then_some(position)
        })
    }

    pub fn news(&self, me: MemberId) -> News {
        let Some(seen) = self.seen.filter(|_| self.has(me)) else {
            return News::default();
        };
        let lines = self.lines.iter().filter(|it| it.is_in_timeline());
        news_in(lines, &self.timeline, seen, self.counted, me)
    }

    pub fn thread_news(&self, mark: &ThreadMark, me: MemberId) -> News {
        let held = self.thread(mark.thread).unwrap_or_default();
        let lines = self.lines.iter();
        let lines = lines.filter(|it| it.thread() == Some(mark.thread));
        news_in(lines, &held, mark.seen.0, mark.unread, me)
    }

    /// Changes how many replies a message has, and what it says about them.
    fn count_reply(&mut self, root: wire::MessageId, by: i32, last: Option<(MemberId, Timestamp)>) {
        let floor = self.thread(root);
        let Some(line) = self.line_mut(root.into()) else {
            return;
        };
        let record = Arc::make_mut(&mut line.record);
        let known = record.replies.take();
        let count = known.as_ref().map_or(0, |it| it.count);
        let count = count.saturating_add_signed(by);
        if count > 0 {
            let mut replies = known.unwrap_or(wire::Replies {
                count,
                last: wire::Position(0),
                last_at: record.at,
                authors: Vec::new(),
            });
            replies.count = count;
            if let Some((by, at)) = last {
                replies.last_at = at;
                if let Some(by) = by.on_wire() {
                    replies.authors.retain(|it| *it != by);
                    replies.authors.insert(0, by);
                    replies.authors.truncate(limits::REPLY_AUTHORS);
                }
            }
            record.replies = Some(replies);
        }
        if let Some(held) = floor {
            self.threads.entry(root).or_insert(held);
        }
    }
}

fn news_in<'a>(
    lines: impl DoubleEndedIterator<Item = &'a Line>,
    held: &Held,
    seen: u64,
    counted: Option<wire::Unread>,
    me: MemberId,
) -> News {
    if held.tail.is_some_and(|floor| floor <= seen + 1) {
        let mut first = None;
        let mut count = 0;
        for line in lines.rev().take_while(|it| it.place > seen) {
            if line.is_news(me) {
                first = Some(line.id);
                count += 1;
            }
        }
        let count = limits::COUNTED.min(count);
        // An older part of it is on the screen.
        let first = first.filter(|_| held.island.is_none());
        return News { count, first };
    }
    // Some of it is not here, so only the server can count it.
    let Some(counted) = counted else {
        return News::default();
    };
    let first = counted.first.0;
    let mut lines = lines.filter(|it| holds(held, first) && holds(held, it.place));
    let first = lines.find(|it| it.place >= first && it.is_news(me));
    News {
        count: counted.count,
        first: first.map(|it| it.id),
    }
}

impl View {
    /// Whether the queue deleted it.
    pub fn lost_message(&self, id: MessageId) -> bool {
        self.gone_lines.contains_key(&id)
    }

    pub fn line(&self, id: MessageId) -> Option<&Line> {
        self.chats.values().find_map(|chat| chat.line(id))
    }

    fn chat_of(&mut self, id: wire::MessageId) -> Option<&mut Chat> {
        let mut chats = self.chats.values_mut();
        chats.find(|chat| chat.line(id.into()).is_some())
    }

    pub(super) fn line_mut(&mut self, id: wire::MessageId) -> Option<&mut Line> {
        let mut chats = self.chats.values_mut();
        chats.find_map(|chat| chat.line_mut(id.into()))
    }

    /// The conversation with exactly these people besides the current member.
    pub fn chat_with(&self, others: &[wire::MemberId]) -> Option<wire::ConversationId> {
        let mut chats = self.chats.values();
        let kind = kind_for(others);
        let chat = chats.find(|chat| {
            chat.about.kind == kind
                && chat.has(self.me)
                && chat.others(self.me).count() == others.len()
                && chat.others(self.me).all(|id| others.contains(&id))
        });
        chat.map(|chat| chat.about.id)
    }

    /// The rest of [`View::apply`].
    pub(super) fn apply_talk(&mut self, command: &Command, made: Timestamp, bin: &Bin) {
        match command {
            Command::SendMessage(message) => self.send(message, made, bin),
            Command::EditMessage { message, body } => {
                if let Some(line) = self.line_mut(*message)
                    && line.body().is_some_and(|known| known != body)
                {
                    Arc::make_mut(&mut line.record).content = MessageContent::Text {
                        body: body.clone(),
                        is_edited: true,
                    };
                }
            }
            Command::DeleteMessage { message } => self.delete_line(*message),
            Command::RestoreMessage { message } => self.restore_line(*message, bin),
            Command::React {
                message,
                emoji,
                is_on,
            } => self.react(*message, emoji, *is_on),
            Command::PinMessage { message } => {
                let by = self.me.on_wire();
                if let Some((chat, by)) = self.chat_of(*message).zip(by)
                    && chat.pins.iter().all(|it| it.message != *message)
                {
                    chat.pins.push(wire::Pin {
                        conversation: chat.about.id,
                        message: *message,
                        by,
                        at: made,
                    });
                }
            }
            Command::UnpinMessage { message } => {
                for chat in self.chats.values_mut() {
                    chat.pins.retain(|it| it.message != *message);
                }
            }
            Command::SaveMessage { message } => {
                let conversation = self.chat_of(*message).map(|chat| chat.about.id);
                if let Some(conversation) = conversation
                    && self.saved.iter().all(|it| it.message != *message)
                {
                    self.saved.push(wire::Saved {
                        conversation,
                        message: *message,
                        at: made,
                    });
                }
            }
            Command::UnsaveMessage { message } => {
                self.saved.retain(|it| it.message != *message);
            }
            Command::MarkThreadRead { thread, seen } => {
                let chat = self.chat_of(*thread);
                if let Some(mark) = chat.and_then(|chat| chat.marks.get_mut(thread)) {
                    mark.seen = mark.seen.max(*seen);
                }
            }
            Command::FollowThread {
                thread,
                is_followed,
            } => {
                if let Some(chat) = self.chat_of(*thread) {
                    chat.mark(*thread).choice = Some(*is_followed);
                }
            }
            Command::RemoveFile { message, file } => {
                if let Some(line) = self.line_mut(*message) {
                    let files = &mut Arc::make_mut(&mut line.record).files;
                    files.retain(|it| it.id != *file);
                }
            }
            Command::RestoreFile { message, file } => {
                let file = bin.file(*file).cloned();
                if let Some((line, file)) = self.line_mut(*message).zip(file) {
                    let files = &mut Arc::make_mut(&mut line.record).files;
                    if files.iter().all(|it| it.id != file.id) {
                        files.push(file);
                        files.sort_by_key(|it| it.id);
                    }
                }
            }
            _ => self.apply_to_chat(command),
        }
    }

    fn apply_to_chat(&mut self, command: &Command) {
        let me = self.me;
        match command {
            Command::MarkRead { conversation, seen } => {
                let chat = self.chats.get_mut(&(*conversation).into());
                if let Some(known) = chat.and_then(|chat| chat.seen.as_mut()) {
                    *known = seen.0.max(*known);
                }
            }
            Command::MarkUnread { conversation, from } => {
                let chat = self.chats.get_mut(&(*conversation).into());
                if let Some(known) = chat.and_then(|chat| chat.seen.as_mut()) {
                    *known = from.0.saturating_sub(1);
                }
            }
            Command::CreateChannel(new) => self.create_channel(new),
            Command::StartChat { id, members } => self.start_chat(*id, members),
            Command::ChangeChannel {
                conversation,
                to,
                only_if,
            } => {
                let is_meant = |chat: &&mut Chat| {
                    let mut wanted = only_if.iter();
                    wanted.all(|it| channel_field(&chat.about, it).as_ref() == Some(it))
                };
                let chat = self.chats.get_mut(&(*conversation).into());
                if let Some(chat) = chat.filter(is_meant) {
                    change_channel(Arc::make_mut(&mut chat.about), to);
                }
            }
            Command::SetManager {
                conversation,
                member,
                is_manager,
            } => {
                if let Some(chat) = self.chats.get_mut(&(*conversation).into()) {
                    let about = Arc::make_mut(&mut chat.about);
                    about.managers.retain(|it| it != member);
                    if *is_manager {
                        about.managers.push(*member);
                    }
                }
            }
            Command::AddToChannel {
                conversation,
                members,
            } => {
                let Some(chat) = self.chats.get_mut(&(*conversation).into()) else {
                    return;
                };
                let about = Arc::make_mut(&mut chat.about);
                for member in members {
                    if !about.members.contains(member) {
                        about.members.push(*member);
                    }
                }
                if chat.has(me) && chat.seen.is_none() {
                    // What was said before someone came is no news to them.
                    chat.seen = Some(chat.last_position());
                }
            }
            Command::RemoveFromChannel {
                conversation,
                member,
            } => {
                let Some(chat) = self.chats.get_mut(&(*conversation).into()) else {
                    return;
                };
                let about = Arc::make_mut(&mut chat.about);
                about.members.retain(|other| other != member);
                if member.get() == me.0 {
                    chat.seen = None;
                }
            }
            _ => {}
        }
    }

    fn create_channel(&mut self, new: &wire::NewChannel) {
        let id = ConversationId::from(new.id);
        let Some(me) = self.me.on_wire().filter(|_| !self.chats.contains_key(&id)) else {
            return;
        };
        let mut members = vec![me];
        members.extend(new.members.iter().filter(|it| **it != me));
        let about = wire::Conversation {
            id: new.id,
            kind: ConversationKind::Channel,
            name: new.name.clone(),
            description: new.description.clone(),
            members,
            managers: vec![me],
            posting: wire::Posting::Everyone,
            project: None,
            is_private: new.is_private,
            is_archived: false,
        };
        self.chats.insert(id, Chat::new(about));
    }

    fn start_chat(&mut self, id: wire::ConversationId, others: &[wire::MemberId]) {
        let id = self.aliases.get(&id).copied().unwrap_or(id);
        let is_there = self.chats.contains_key(&id.into()) || self.chat_with(others).is_some();
        let Some(me) = self.me.on_wire().filter(|_| !is_there) else {
            return;
        };
        let mut members = vec![me];
        members.extend(others);
        let about = wire::Conversation {
            id,
            kind: kind_for(others),
            name: String::new(),
            description: String::new(),
            members,
            managers: Vec::new(),
            posting: wire::Posting::Everyone,
            project: None,
            is_private: true,
            is_archived: false,
        };
        self.chats.insert(id.into(), Chat::new(about));
    }

    fn send(&mut self, new: &wire::NewMessage, made: Timestamp, files: &Bin) {
        let (id, me) = (MessageId::from(new.id), self.me);
        let quote = new.forwards.and_then(|id| self.quote(id));
        // A message that shares something shares it again when it is passed on.
        let passed = new.forwards.and_then(|id| self.line(id.into()));
        let passed = passed.map(|it| &it.record);
        let task = passed.filter(|it| it.shares_task);
        let task = task.and_then(|it| it.task.as_ref()).map(|it| it.task);
        let doc = passed.filter(|it| it.shares_doc);
        let doc = doc.and_then(|it| it.doc.as_ref()).map(|it| it.doc);
        let shared = new.shares.or(task.filter(|_| new.shares_doc.is_none()));
        let shared = shared.and_then(|id| self.link_to(id, true));
        let shared_doc = new.shares_doc.or(doc.filter(|_| new.shares.is_none()));
        let shared_doc = shared_doc.and_then(|id| self.link_to_doc(id));
        let Some(author) = me.on_wire() else {
            return;
        };
        let Some(chat) = self.chats.get_mut(&new.conversation.into()) else {
            return;
        };
        // The delivery can come before the answer.
        if chat.line(id).is_some() || self.gone_lines.contains_key(&id) {
            return;
        }
        let content = MessageContent::Text {
            body: new.body.clone(),
            is_edited: false,
        };
        let nowhere = wire::Position(0);
        let mut record =
            wire::Message::new(new.id, new.conversation, nowhere, author, made, content);
        record.quote = quote;
        record.shares_task = shared.is_some();
        record.task = shared;
        record.shares_doc = shared_doc.is_some();
        record.doc = shared_doc;
        let files = new.files.iter().filter_map(|id| files.file(*id));
        record.files = files.cloned().collect();
        record.reply = new.thread.map(|thread| ReplyPlace {
            thread,
            echo: new.echo,
        });
        if let Some(thread) = new.thread {
            chat.count_reply(thread, 1, Some((me, made)));
            // Whoever replies has read what is there.
            let seen = wire::Position(chat.last_position());
            if chat.line(thread.into()).is_some() {
                let mark = chat.mark(thread);
                (mark.is_involved, mark.last_at, mark.unread) = (true, Some(made), None);
                mark.seen = mark.seen.max(seen);
            }
        }
        self.sent += 1;
        chat.lines.push(Line {
            id,
            place: WAITING + self.sent,
            record: Arc::new(record),
        });
    }

    /// Points at a task that is here, with what it is called now for a message
    /// that shares it.
    fn link_to(&self, id: wire::TaskId, is_shared: bool) -> Option<wire::TaskLink> {
        let task = self.tasks.get(&id.into())?;
        let prefix = &self.projects.get(&task.project.into())?.prefix;
        Some(wire::TaskLink {
            task: id,
            project: task.project,
            was: is_shared.then(|| wire::TaskName {
                key: format!("{prefix}-{}", task.number),
                title: task.title.clone(),
            }),
        })
    }

    pub(super) fn link(&mut self, message: wire::MessageId, task: Option<wire::TaskId>) {
        let link = task.and_then(|task| self.link_to(task, false));
        if let Some(line) = self.line_mut(message)
            && !line.record.shares_task
            && link.is_some() == task.is_some()
        {
            Arc::make_mut(&mut line.record).task = link;
        }
    }

    /// The task that a message is about. One that is deleted counts as none.
    pub(super) fn task_of(&self, record: &wire::Message) -> Option<wire::TaskId> {
        let task = record.task.as_ref()?.task;
        self.tasks.contains_key(&task.into()).then_some(task)
    }

    /// What the server will copy, as far as it is here.
    fn quote(&self, id: wire::MessageId) -> Option<wire::Quote> {
        let record = &self.line(id.into())?.record;
        if record.quote.is_some() {
            return record.quote.clone();
        }
        let MessageContent::Text { body, .. } = &record.content else {
            return None;
        };
        // What a card asks for does not go on.
        if record.asks_approval && body.is_empty() && record.files.is_empty() {
            return None;
        }
        Some(wire::Quote {
            author: record.author,
            rule: record.rule.clone(),
            at: record.at,
            body: body.clone(),
            files: record.files.clone(),
            source: Some(wire::MessagePlace {
                conversation: record.conversation,
                message: record.id,
                thread: record.reply.map(|it| it.thread),
            }),
        })
    }

    fn react(&mut self, id: wire::MessageId, emoji: &wire::Emoji, is_on: bool) {
        let Some((line, me)) = self
            .me
            .on_wire()
            .and_then(|me| Some((self.line_mut(id)?, me)))
        else {
            return;
        };
        let reactions = &mut Arc::make_mut(&mut line.record).reactions;
        self::react(reactions, me, emoji, is_on);
    }

    fn delete_line(&mut self, id: wire::MessageId) {
        let Some(chat) = self.chat_of(id) else {
            return;
        };
        let Some(ix) = chat.lines.iter().rposition(|line| line.record.id == id) else {
            return;
        };
        if chat.lines[ix].record.replies.is_some() {
            // The place stays for the replies.
            let line = &mut chat.lines[ix];
            if line.body().is_none() {
                return;
            }
            let gone = line.clone();
            line.empty();
            self.gone_lines.insert(id.into(), gone);
            return;
        }
        let gone = chat.lines.remove(ix);
        let mut place = None;
        if let Some(thread) = gone.thread() {
            chat.count_reply(thread, -1, None);
            // Nor does anything keep an empty place without any.
            let is_empty = |it: &Line| {
                it.record.id == thread
                    && it.record.content == MessageContent::Deleted
                    && it.record.replies.is_none()
            };
            let ix = chat.lines.iter().rposition(is_empty);
            place = ix.map(|ix| chat.lines.remove(ix));
        }
        if let Some(place) = place {
            // What stood there before is worth more.
            self.gone_lines.entry(place.id).or_insert(place);
        }
        self.gone_lines.insert(id.into(), gone);
    }

    fn restore_line(&mut self, id: wire::MessageId, bin: &Bin) {
        let gone = self.gone_lines.remove(&id.into());
        let gone = gone.or_else(|| Some(Line::new(Arc::new(bin.message(id)?.clone()))));
        let Some(mut line) = gone else {
            return;
        };
        if let Some(there) = self.line_mut(id) {
            if there.record.content == MessageContent::Deleted {
                let replies = there.record.replies.clone();
                Arc::make_mut(&mut line.record).replies = replies;
                there.record = line.record;
            }
            return;
        }
        // It only goes with the last reply.
        Arc::make_mut(&mut line.record).replies = None;
        if line.place == 0 {
            // It was deleted before the server said where it stands.
            self.sent += 1;
            line.place = WAITING + self.sent;
        }
        let Some(chat) = self.chats.get_mut(&line.record.conversation.into()) else {
            return;
        };
        let thread = line.thread();
        let place = thread.filter(|it| chat.line((*it).into()).is_none());
        let mut place = place.and_then(|it| self.gone_lines.get(&it.into()).cloned());
        if let Some(place) = &mut place {
            place.empty();
        }
        for line in place.into_iter().chain([line]) {
            let ix = chat.lines.partition_point(|it| it.place < line.place);
            chat.lines.insert(ix, line);
        }
        if let Some(thread) = thread {
            chat.count_reply(thread, 1, None);
        }
    }
}

pub(super) fn react(
    reactions: &mut Vec<wire::Reaction>,
    me: wire::MemberId,
    emoji: &wire::Emoji,
    is_on: bool,
) {
    let known = reactions.iter_mut().find(|it| it.emoji == *emoji);
    match (known, is_on) {
        (Some(known), true) if !known.by.contains(&me) => known.by.push(me),
        (Some(known), false) => known.by.retain(|it| *it != me),
        (None, true) => reactions.push(wire::Reaction {
            emoji: emoji.clone(),
            by: vec![me],
        }),
        _ => {}
    }
    reactions.retain(|it| !it.by.is_empty());
}

impl Chat {
    /// What this person has to do with a thread, from now on.
    fn mark(&mut self, thread: wire::MessageId) -> &mut ThreadMark {
        let seen = wire::Position(self.last_position());
        let last_at = self.line(thread.into()).and_then(|line| {
            let replies = line.record.replies.as_ref();
            replies.map(|it| it.last_at)
        });
        self.marks.entry(thread).or_insert(ThreadMark {
            conversation: self.about.id,
            thread,
            choice: None,
            is_involved: false,
            seen,
            unread: None,
            last_at,
        })
    }
}

fn kind_for(others: &[wire::MemberId]) -> ConversationKind {
    if others.len() == 1 {
        ConversationKind::Direct
    } else {
        ConversationKind::Group
    }
}

/// The present value of the same field of a channel.
pub(super) fn channel_field(
    about: &wire::Conversation,
    like: &ChannelField,
) -> Option<ChannelField> {
    Some(match like {
        ChannelField::Name { .. } => ChannelField::Name {
            value: about.name.clone(),
        },
        ChannelField::Description { .. } => ChannelField::Description {
            value: about.description.clone(),
        },
        ChannelField::Privacy { .. } => ChannelField::Privacy {
            is_private: about.is_private,
        },
        ChannelField::Posting { .. } => ChannelField::Posting {
            value: about.posting,
        },
        ChannelField::Project { .. } => ChannelField::Project {
            value: about.project,
        },
        ChannelField::Archived { .. } => ChannelField::Archived {
            is_archived: about.is_archived,
        },
        ChannelField::Unknown => return None,
    })
}

fn change_channel(about: &mut wire::Conversation, to: &ChannelField) {
    match to {
        ChannelField::Name { value } => about.name.clone_from(value),
        ChannelField::Description { value } => about.description.clone_from(value),
        ChannelField::Privacy { is_private } => about.is_private = *is_private,
        ChannelField::Posting { value } => about.posting = *value,
        ChannelField::Project { value } => about.project = *value,
        ChannelField::Archived { is_archived } => about.is_archived = *is_archived,
        ChannelField::Unknown => {}
    }
}
