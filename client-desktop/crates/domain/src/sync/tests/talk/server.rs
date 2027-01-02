//! A server in memory for what people say, after `backend/docs/ARCHITECTURE.md`,
//! sections 3, 4, 5, and 20 to 22. It is written from the contract alone and
//! shares no code with the copy under test. It keeps the workspace as it was at
//! every number, so a delivery is the difference between two of them.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    Answer, Batch, Capability, CommandId, Conversation, ConversationId, Delivery, Epoch, Hello,
    Lane, Load, MemberId, Message, MessageContent, MessageId, Outcome, PROTOCOL, Page, Pin,
    Position, ReadMark, Record, RecordKey, Refusal, Replies, Resume, Saved, Scope, ScopeContent,
    Seq, Snapshot, Stretch, ThreadMark, ThreadPlace, Timestamp, Unread, limits,
};

use super::super::{asked::Asked, server::COMPANY};
use crate::clock::real_time;

pub const CAPABILITIES: [Capability; 20] = [
    Capability::MeetingRooms,
    Capability::Approvals,
    Capability::Meetings,
    Capability::Calls,
    Capability::Messages,
    Capability::ChannelMembers,
    Capability::Tasks,
    Capability::Members,
    Capability::Invitations,
    Capability::Profile,
    Capability::WorkspaceName,
    Capability::Channels,
    Capability::DirectMessages,
    Capability::Threads,
    Capability::Reactions,
    Capability::Pins,
    Capability::Forwarding,
    Capability::Typing,
    Capability::Presence,
    Capability::Contact,
];

#[derive(Clone, Debug)]
pub struct Kept {
    pub it: Message,
    pub is_deleted: bool,
}

/// The place in a thread that one member has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follow {
    pub choice: Option<bool>,
    pub is_involved: bool,
    pub seen: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Data {
    pub members: BTreeMap<MemberId, wire::Member>,
    pub chats: BTreeMap<ConversationId, Conversation>,
    pub last_positions: BTreeMap<ConversationId, u64>,
    pub seen: BTreeMap<(ConversationId, MemberId), u64>,
    pub messages: BTreeMap<MessageId, Kept>,
    pub follows: BTreeMap<(MessageId, MemberId), Follow>,
    pub pins: BTreeMap<MessageId, Pin>,
    pub saved: BTreeMap<(MemberId, MessageId), Saved>,
    pub asked: Asked,
    /// Their names, and whether they were deleted.
    pub rooms: BTreeMap<wire::RoomId, (String, bool)>,
    /// Counts up, so that two marks never have the same time.
    pub time: i64,
}

#[derive(Clone, Debug)]
pub struct Server {
    pub epoch: Epoch,
    /// The workspace at every number.
    pub states: Vec<Arc<Data>>,
    /// Who came into a conversation or left it, and when.
    access: Vec<(u64, MemberId, ConversationId)>,
    answers: HashMap<CommandId, Answer>,
    /// How many messages a page has.
    pub page: usize,
}

/// The server does not notice that a quote lost its way back, because nobody
/// changed the message.
fn is_same(before: &Record, after: &Record) -> bool {
    let mut before = before.clone();
    if let (Record::Message(before), Record::Message(after)) = (&mut before, after)
        && let (Some(before), Some(after)) = (&mut before.quote, &after.quote)
        && after.source.is_none()
    {
        before.source = None;
    }
    before == *after
}

/// The call of a line, while it lives.
fn live_call(line: &Message) -> Option<wire::Call> {
    match &line.content {
        MessageContent::Line {
            line: wire::ChatLine::Call { call },
        } if !call.state.is_over() => Some(call.clone()),
        _ => None,
    }
}

/// The meeting of a line, while it stands and is not long over.
pub fn standing_meeting(line: &Message) -> Option<wire::Meeting> {
    let MessageContent::Line {
        line: wire::ChatLine::Meeting { meeting },
    } = &line.content
    else {
        return None;
    };
    let kept = i64::from(meeting.plan.minutes) + limits::MEETING_DAYS * 24 * 60;
    let is_kept = meeting.plan.at.unix_millis() + kept * 60_000 >= real_time().unix_millis();
    (is_kept && !meeting.is_cancelled).then(|| meeting.clone())
}

impl Server {
    pub fn new(names: &[(u64, &str)], page: usize) -> Self {
        let mut data = Data {
            time: 1_770_000_000_000,
            ..Data::default()
        };
        for (id, name) in names {
            let id = MemberId::new(*id).expect("small");
            let is_first = data.members.is_empty();
            let member = wire::Member {
                id,
                name: (*name).into(),
                job: String::new(),
                access: if is_first {
                    wire::Access::Owner
                } else {
                    wire::Access::Member
                },
                is_active: true,
                profile: wire::Profile::default(),
            };
            data.members.insert(id, member);
        }
        Self {
            epoch: Epoch::from_bytes([1; 16]),
            states: vec![Arc::new(data)],
            access: Vec::new(),
            answers: HashMap::new(),
            page,
        }
    }

    pub fn now(&self) -> &Data {
        self.states.last().expect("at least the first")
    }

    /// The next message gets this time, in milliseconds.
    pub fn set_clock(&mut self, next: i64) {
        let data = self.states.last_mut().expect("at least the first");
        Arc::make_mut(data).time = next - 1000;
    }

    /// They do not work here any more.
    pub fn deactivate(&mut self, id: u64) {
        let mut data = self.now().clone();
        let member = data.members.get_mut(&MemberId::new(id).expect("small"));
        member.expect("they are there").is_active = false;
        self.states.push(Arc::new(data));
    }

    /// What a request about a call does to the workspace.
    pub fn tell_call(&mut self, call: &wire::Call) {
        let mut data = self.now().clone();
        let known = data.messages.get(&call.id).map(|it| it.it.position);
        let position = known.unwrap_or_else(|| {
            let last = data.last_positions.entry(call.conversation).or_default();
            *last += 1;
            Position(*last)
        });
        let line = wire::ChatLine::Call { call: call.clone() };
        let content = MessageContent::Line { line };
        let started = call.started;
        let line = Message::new(
            call.id,
            call.conversation,
            position,
            call.by,
            started,
            content,
        );
        let is_deleted = false;
        data.messages.insert(
            call.id,
            Kept {
                it: line,
                is_deleted,
            },
        );
        self.states.push(Arc::new(data));
    }

    pub fn seq(&self) -> Seq {
        Seq(self.states.len() as u64 - 1)
    }

    pub fn commands_seen(&self) -> usize {
        self.answers.len()
    }

    /// Goes back to a backup from `count` numbers ago.
    pub fn go_back(&mut self, count: usize) {
        let kept = self.states.len().saturating_sub(count).max(1);
        self.states.truncate(kept);
        let last = self.seq().0;
        self.access.retain(|(seq, ..)| *seq <= last);
        self.answers.retain(|_, answer| answer.seq.0 <= last);
        let mut bytes = self.epoch.as_bytes().to_owned();
        bytes[0] += 1;
        self.epoch = Epoch::from_bytes(bytes);
    }

    /// What `POST commands` does. Every command gets a number of its own.
    pub fn take(&mut self, by: MemberId, batch: &Batch) -> Answer {
        if let Some(answer) = self.answers.get(&batch.id) {
            // It is from before a backup, and still counts after it.
            let epoch = self.epoch;
            return Answer {
                epoch,
                ..answer.clone()
            };
        }
        let (states, access) = (self.states.len(), self.access.len());
        let mut replaced = Vec::new();
        let mut outcome = Outcome::Accepted;
        for command in &batch.commands {
            let mut data = self.now().clone();
            data.time += 1000;
            let mut change = super::commands::Change {
                data: &mut data,
                by,
                access: Vec::new(),
                replaced: &mut replaced,
                is_changed: false,
            };
            if let Err(reason) = change.run(command) {
                self.states.truncate(states);
                self.access.truncate(access);
                replaced.clear();
                outcome = Outcome::Refused(Refusal { command: 0, reason });
                break;
            }
            let came = std::mem::take(&mut change.access);
            if change.is_changed {
                self.states.push(Arc::new(data));
                let seq = self.seq().0;
                let came = came.into_iter();
                self.access.extend(came.map(|(who, chat)| (seq, who, chat)));
            }
        }
        let answer = Answer {
            id: batch.id,
            epoch: self.epoch,
            seq: self.seq(),
            outcome,
            replaced,
            replaced_tags: Vec::new(),
            replaced_sections: Vec::new(),
        };
        self.answers.insert(batch.id, answer.clone());
        answer
    }

    pub fn hello(&self, me: MemberId, epoch: Epoch, cursor: Seq) -> Hello {
        let fits = epoch == self.epoch && cursor <= self.seq();
        Hello {
            protocol: PROTOCOL,
            epoch: self.epoch,
            seq: self.seq(),
            me,
            capabilities: CAPABILITIES.to_vec(),
            resume: if fits {
                Resume::Continue
            } else {
                Resume::Reload
            },
        }
    }

    pub fn snapshot(&self, me: MemberId) -> Snapshot {
        let data = self.now();
        let chats = data.chats.keys().map(|id| Scope::Conversation { id: *id });
        let scopes = [Scope::Workspace, Scope::Own].into_iter().chain(chats);
        let scopes = scopes.filter(|scope| data.sees(me, *scope));
        Snapshot {
            epoch: self.epoch,
            seq: self.seq(),
            me,
            capabilities: CAPABILITIES.to_vec(),
            scopes: scopes
                .map(|scope| data.content(me, scope, self.page))
                .collect(),
        }
    }

    /// One reader, from a cursor to now.
    pub fn deliver(&self, me: MemberId, from: Seq) -> Delivery {
        let old = &self.states[usize::try_from(from.0).expect("small")];
        let new = self.now();
        let mut lost = BTreeSet::new();
        let mut gained = BTreeSet::new();
        for (_, _, id) in self
            .access
            .iter()
            .filter(|(seq, who, _)| *seq > from.0 && *who == me)
        {
            let scope = Scope::Conversation { id: *id };
            if new.sees(me, scope) {
                gained.insert(scope);
            } else {
                lost.insert(scope);
            }
        }
        // A channel that became private, or the other way round.
        for id in new.chats.keys() {
            let scope = Scope::Conversation { id: *id };
            let was_there = old.chats.contains_key(id) && old.sees(me, scope);
            match (was_there, new.sees(me, scope)) {
                (true, false) => _ = lost.insert(scope),
                (false, true) => _ = gained.insert(scope),
                _ => {}
            }
        }
        let (before, after) = (old.records(me), new.records(me));
        let is_replaced = |scope: Scope| lost.contains(&scope) || gained.contains(&scope);
        let mut delivery = Delivery {
            from,
            to: self.seq(),
            ..Delivery::default()
        };
        for (key, record) in &after {
            let is_new = before.get(key).is_none_or(|it| !is_same(it, record));
            if is_new && !is_replaced(record.scope()) {
                delivery.records.push(record.clone());
            }
        }
        for (key, record) in &before {
            if !after.contains_key(key) && !is_replaced(record.scope()) {
                delivery.removed.push(*key);
            }
        }
        delivery.lost = lost.into_iter().collect();
        let gained = gained.into_iter();
        delivery.gained = gained
            .map(|scope| new.content(me, scope, self.page))
            .collect();
        delivery
    }

    /// The answer to a request, as the workspace is now.
    pub fn load(&self, me: MemberId, request: u32, load: &Load) -> Page {
        let data = self.now();
        let mut page = Page {
            request,
            at: self.seq(),
            ..Page::default()
        };
        let mut messages = Vec::new();
        let mut marks = Vec::new();
        match load {
            Load::Messages { messages: wanted } => {
                assert!(wanted.len() <= limits::PIECES, "too many at once");
                let wanted = wanted.iter().filter_map(|id| data.shown(me, *id));
                messages.extend(wanted.filter(|it| data.sees_chat(me, it.conversation)));
            }
            Load::Threads { before } => {
                page.next =
                    self.threads(me, *before, &mut page.stretches, &mut messages, &mut marks);
            }
            Load::Comments { .. }
            | Load::CommentPieces { .. }
            | Load::History { .. }
            | Load::LatestChanges { .. }
            | Load::Talk { .. }
            | Load::TasksIn { .. }
            | Load::Inbox { .. }
            | Load::DocVersions { .. }
            | Load::RuleRuns { .. }
            | Load::Unknown => {}
            Load::Latest { lane }
            | Load::Earlier { lane, .. }
            | Load::Later { lane, .. }
            | Load::Around { lane, .. } => {
                if let Some(rows) = data.rows(me, *lane)
                    && let Some((stretch, part)) = part_of(data, *lane, &rows, load, self.page)
                {
                    page.stretches.push(stretch);
                    messages.extend(part);
                }
            }
        }
        page.records = data.with_roots(me, messages);
        page.records.extend(marks);
        page
    }

    fn threads(
        &self,
        me: MemberId,
        before: Option<ThreadPlace>,
        stretches: &mut Vec<Stretch>,
        messages: &mut Vec<Message>,
        marks: &mut Vec<Record>,
    ) -> Option<ThreadPlace> {
        const REPLIES: usize = 2;
        let data = self.now();
        let mut all = Vec::new();
        for (thread, who) in data.follows.keys().filter(|(_, who)| *who == me) {
            let Some(mark) = data.thread_mark(*who, *thread) else {
                continue;
            };
            let chat = &data.chats[&mark.conversation];
            let is_there = chat.members.contains(&me) && !chat.is_archived && mark.is_followed();
            if let Some(at) = mark.last_at.filter(|_| is_there) {
                let place = ThreadPlace {
                    at,
                    thread: *thread,
                };
                all.push((place, mark));
            }
        }
        all.retain(|(place, _)| before.is_none_or(|before| *place < before));
        all.sort_by(|(a, _), (b, _)| b.cmp(a));
        let count = self.page.min(3);
        let next = (all.len() > count).then(|| all[count - 1].0);
        for (place, mark) in all.into_iter().take(count) {
            let lane = Lane {
                conversation: mark.conversation,
                thread: Some(place.thread),
            };
            let rows = data.rows(me, lane).expect("in sight");
            let load = Load::Latest { lane };
            let (stretch, part) = part_of(data, lane, &rows, &load, REPLIES).expect("a tail");
            stretches.push(stretch);
            messages.extend(part);
            messages.extend(data.shown(me, place.thread));
            marks.push(Record::ThreadMark(mark));
        }
        next
    }
}

fn part_of(
    data: &Data,
    lane: Lane,
    rows: &[Message],
    load: &Load,
    page: usize,
) -> Option<(Stretch, Vec<Message>)> {
    let last = data.last_positions[&lane.conversation];
    let around = |position: u64| {
        let ix = rows.partition_point(|it| it.position.0 <= position);
        let from = ix.saturating_sub(page.div_ceil(2));
        (from, (ix + page / 2).min(rows.len()))
    };
    let (from, to, end) = match load {
        Load::Latest { .. } => (rows.len().saturating_sub(page), rows.len(), None),
        Load::Earlier { before, .. } => {
            if before.0 < 1 {
                return None;
            }
            let ix = rows.partition_point(|it| it.position < *before);
            (ix.saturating_sub(page), ix, Some(before.0 - 1))
        }
        Load::Later { after, .. } => {
            if after.0 > last {
                return None;
            }
            let ix = rows.partition_point(|it| it.position <= *after);
            let to = (ix + page).min(rows.len());
            let end = (to < rows.len()).then(|| rows[to - 1].position.0);
            let stretch = Stretch {
                lane,
                from: Position(after.0 + 1),
                to: end.map(Position),
            };
            return Some((stretch, rows[ix..to].to_vec()));
        }
        Load::Around { message, .. } => {
            let kept = data.messages.get(message)?;
            if kept.it.conversation != lane.conversation {
                return None;
            }
            let (from, to) = around(kept.it.position.0);
            let end = (to < rows.len()).then(|| rows[to - 1].position.0);
            (from, to, end)
        }
        _ => return None,
    };
    let first = if from == 0 { 1 } else { rows[from].position.0 };
    let stretch = Stretch {
        lane,
        from: Position(first),
        to: end.map(Position),
    };
    Some((stretch, rows[from..to].to_vec()))
}

impl Data {
    pub fn sees_chat(&self, me: MemberId, id: ConversationId) -> bool {
        self.sees(me, Scope::Conversation { id })
    }

    fn sees(&self, me: MemberId, scope: Scope) -> bool {
        match scope {
            Scope::Workspace | Scope::Own => true,
            Scope::Conversation { id } => self
                .chats
                .get(&id)
                .is_some_and(|chat| chat.members.contains(&me) || !chat.is_private),
            Scope::Project { .. } | Scope::Goals | Scope::Unknown => false,
        }
    }

    /// Living ones and places that are left for their replies, with the
    /// numbers that everyone sees.
    pub fn message(&self, id: MessageId) -> Option<&Message> {
        self.messages
            .get(&id)
            .filter(|it| !it.is_deleted)
            .map(|it| &it.it)
    }

    /// Computes what is derived about a message, after anything changed about
    /// it or its replies.
    pub fn derive(&mut self, root: MessageId) {
        let replies = self
            .messages
            .values()
            .filter(|it| !it.is_deleted && it.it.reply.is_some_and(|reply| reply.thread == root));
        let mut replies: Vec<_> = replies.map(|it| &it.it).collect();
        replies.sort_by_key(|it| it.position);
        let derived = replies.last().map(|last| {
            let mut authors = Vec::new();
            for reply in replies.iter().rev() {
                if !authors.contains(&reply.author) && authors.len() < limits::REPLY_AUTHORS {
                    authors.push(reply.author);
                }
            }
            Replies {
                count: u32::try_from(replies.len()).expect("few"),
                last: last.position,
                last_at: last.at,
                authors,
            }
        });
        if let Some(kept) = self.messages.get_mut(&root) {
            kept.it.replies = derived;
        }
    }

    /// How a message looks to someone. Nothing if it is gone, and only its
    /// place if there are replies to it.
    fn shown(&self, me: MemberId, id: MessageId) -> Option<Message> {
        let kept = self.messages.get(&id)?;
        let mut message = kept.it.clone();
        if kept.is_deleted {
            message.replies.as_ref()?;
            message.content = MessageContent::Deleted;
            message.quote = None;
            message.asks_approval = false;
            message.reactions.clear();
        }
        if let Some(quote) = &mut message.quote {
            quote.source = quote
                .source
                .filter(|it| self.sees_chat(me, it.conversation));
        }
        Some(message)
    }

    fn records(&self, me: MemberId) -> BTreeMap<RecordKey, Record> {
        let mut all: Vec<_> = self.members.values().cloned().map(Record::Member).collect();
        all.push(Record::Workspace(wire::Workspace {
            id: wire::WorkspaceId::new(COMPANY).expect("an ID"),
            name: "Rakit".into(),
            utc_offset_minutes: 420,
            holidays: Vec::new(),
        }));
        for (id, chat) in self.chats.iter().filter(|(id, _)| self.sees_chat(me, **id)) {
            all.push(Record::Conversation(chat.clone()));
            all.extend(self.read_mark(me, *id).map(Record::ReadMark));
        }
        for (id, kept) in &self.messages {
            if self.sees_chat(me, kept.it.conversation) {
                all.extend(self.shown(me, *id).map(Record::Message));
                all.extend(live_call(&kept.it).map(Record::Call));
                all.extend(standing_meeting(&kept.it).map(Record::Meeting));
            }
        }
        all.extend(self.marks(me));
        all.extend(self.told_rooms().map(Record::MeetingRoom));
        all.extend(self.asked.read_by(me).cloned().map(Record::Approval));
        all.into_iter().map(|it| (it.key(), it)).collect()
    }

    /// Pins, what someone saved, and their threads.
    fn marks(&self, me: MemberId) -> Vec<Record> {
        let is_there = |id: &MessageId| self.message(*id).is_some();
        let pins = self.pins.values().filter(|it| is_there(&it.message));
        let pins = pins.filter(|it| self.sees_chat(me, it.conversation));
        let mut all: Vec<_> = pins.copied().map(Record::Pin).collect();
        let saved = self
            .saved
            .iter()
            .filter(|((who, id), _)| *who == me && is_there(id));
        let saved = saved.map(|(_, it)| *it);
        let saved = saved.filter(|it| self.sees_chat(me, it.conversation));
        all.extend(saved.map(Record::Saved));
        let threads = self.follows.keys().filter(|(_, who)| *who == me);
        let marks = threads.filter_map(|(thread, _)| self.thread_mark(me, *thread));
        let is_in = |it: &ThreadMark| self.chats[&it.conversation].members.contains(&me);
        all.extend(marks.filter(is_in).map(Record::ThreadMark));
        all
    }

    /// The rows of a lane, or nothing if it is out of sight.
    pub fn rows(&self, me: MemberId, lane: Lane) -> Option<Vec<Message>> {
        if !self.sees_chat(me, lane.conversation) {
            return None;
        }
        if let Some(thread) = lane.thread {
            let root = self.shown(me, thread)?;
            if root.reply.is_some() || root.conversation != lane.conversation {
                return None;
            }
        }
        let ids = self.messages.iter();
        let ids = ids.filter(|(_, kept)| kept.it.conversation == lane.conversation);
        let shown = ids.filter_map(|(id, _)| self.shown(me, *id));
        let mut rows: Vec<_> = shown
            .filter(|it| match lane.thread {
                Some(thread) => it.reply.is_some_and(|reply| reply.thread == thread),
                None => it.is_in_timeline(),
            })
            .collect();
        rows.sort_by_key(|it| it.position);
        Some(rows)
    }

    /// The messages as everyone may see them, each once, with their roots.
    fn with_roots(&self, me: MemberId, messages: Vec<Message>) -> Vec<Record> {
        let mut all = BTreeMap::new();
        for message in messages {
            if let Some(reply) = message.reply {
                let root = self.shown(me, reply.thread);
                all.extend(root.map(|root| (root.id, root)));
            }
            all.insert(message.id, message);
        }
        all.into_values().map(Record::Message).collect()
    }

    fn unread(&self, me: MemberId, lane: Lane, seen: u64) -> Option<Unread> {
        let news = self.messages.values().filter(|kept| {
            let it = &kept.it;
            let is_in_lane = match lane.thread {
                Some(thread) => it.reply.is_some_and(|reply| reply.thread == thread),
                None => it.is_in_timeline(),
            };
            let is_text = matches!(it.content, MessageContent::Text { .. });
            let is_news = it.position.0 > seen && it.author != me && is_text;
            it.conversation == lane.conversation && is_in_lane && is_news && !kept.is_deleted
        });
        let positions: Vec<_> = news.map(|kept| kept.it.position).collect();
        Some(Unread {
            count: u32::try_from(positions.len()).expect("few"),
            first: positions.into_iter().min()?,
        })
    }

    pub fn read_mark(&self, me: MemberId, id: ConversationId) -> Option<ReadMark> {
        let seen = *self.seen.get(&(id, me))?;
        let lane = Lane {
            conversation: id,
            thread: None,
        };
        Some(ReadMark {
            conversation: id,
            seen: Position(seen),
            unread: self.unread(me, lane, seen),
            mentions: 0,
        })
    }

    pub fn thread_mark(&self, me: MemberId, thread: MessageId) -> Option<ThreadMark> {
        let follow = self.follows.get(&(thread, me))?;
        let root = &self.messages[&thread].it;
        let lane = Lane {
            conversation: root.conversation,
            thread: Some(thread),
        };
        Some(ThreadMark {
            conversation: root.conversation,
            thread,
            choice: follow.choice,
            is_involved: follow.is_involved,
            seen: Position(follow.seen),
            unread: self.unread(me, lane, follow.seen),
            last_at: root.replies.as_ref().map(|it| it.last_at),
        })
    }

    fn content(&self, me: MemberId, scope: Scope, page: usize) -> ScopeContent {
        let is_in_scope = |record: &Record| record.scope() == scope;
        let Scope::Conversation { id } = scope else {
            let records = self.records(me).into_values();
            return ScopeContent {
                scope,
                from: None,
                records: records.filter(is_in_scope).collect(),
            };
        };
        let chat = &self.chats[&id];
        let mut records = vec![Record::Conversation(chat.clone())];
        records.extend(self.read_mark(me, id).map(Record::ReadMark));
        records.extend(self.marks(me).into_iter().filter(is_in_scope));
        let calls = self.records(me).into_values().filter(is_in_scope);
        records.extend(calls.filter(|it| matches!(it, Record::Call(_) | Record::Meeting(_))));
        let mut from = self.last_positions[&id] + 1;
        if chat.members.contains(&me) && !chat.is_archived {
            let lane = Lane {
                conversation: id,
                thread: None,
            };
            let rows = self.rows(me, lane).expect("in sight");
            let load = Load::Latest { lane };
            let (stretch, part) = part_of(self, lane, &rows, &load, page).expect("a tail");
            from = stretch.from.0;
            records.extend(self.with_roots(me, part));
        }
        ScopeContent {
            scope,
            from: Some(Position(from)),
            records,
        }
    }

    pub fn tick(&mut self) -> Timestamp {
        self.time += 1000;
        Timestamp::from_unix_millis(self.time)
    }

    pub fn found(&self, wanted: &BTreeSet<MemberId>) -> Option<ConversationId> {
        let kind = if wanted.len() == 2 {
            wire::ConversationKind::Direct
        } else {
            wire::ConversationKind::Group
        };
        let mut chats = self.chats.values().filter(|chat| chat.kind == kind);
        let chat = chats.find(|chat| {
            let members: BTreeSet<_> = chat.members.iter().copied().collect();
            members == *wanted
        });
        chat.map(|chat| chat.id)
    }
}
