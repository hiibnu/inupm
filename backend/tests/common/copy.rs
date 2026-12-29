//! What an application holds, built only from what it was sent. Written from
//! sections 4, 20, and 43 of `docs/ARCHITECTURE.md` alone.

use std::collections::{BTreeMap, BTreeSet};

use inupm_protocol::{
    Access, ChatLine, Comment, CommentId, Conversation, ConversationId, Delivery, Epoch,
    InboxPlace, Lane, Load, MemberId, Message, MessageContent, MessageId, Page, Position, Project,
    Record, RecordKey, Scope, ScopeContent, Seq, ServerFrame, Snapshot, Stretch, TaskId, Template,
    TemplateId,
};

use super::{Live, Person, inbox, timeline};

const FIRST: Position = Position(1);

#[derive(Clone, Debug)]
pub struct Copy {
    pub epoch: Epoch,
    pub me: MemberId,
    pub cursor: Seq,
    pub records: BTreeMap<RecordKey, Record>,
    /// Where the part of each lane begins that reaches its end.
    pub tails: BTreeMap<Lane, Position>,
    /// Another part, with its first and last position.
    pub islands: BTreeMap<Lane, (Position, Position)>,
    /// Single messages that were asked for because of a mark.
    wanted: BTreeSet<MessageId>,
    /// Places that came into sight later than the records that name them.
    late: BTreeSet<Scope>,
    /// From where on the comments of a task are all there.
    pub held: BTreeMap<TaskId, Position>,
    /// How far each list of the inbox is there: down to a row, or whole.
    pub lists: BTreeMap<usize, Option<InboxPlace>>,
}

fn thread_lane(message: &Message) -> Option<Lane> {
    message.reply.map(|it| Lane {
        conversation: message.conversation,
        thread: Some(it.thread),
    })
}

impl Copy {
    pub fn new(snapshot: Snapshot) -> Self {
        let mut copy = Self {
            epoch: snapshot.epoch,
            me: snapshot.me,
            cursor: snapshot.seq,
            records: BTreeMap::new(),
            tails: BTreeMap::new(),
            islands: BTreeMap::new(),
            wanted: BTreeSet::new(),
            late: BTreeSet::new(),
            held: BTreeMap::new(),
            lists: BTreeMap::new(),
        };
        for content in snapshot.scopes {
            copy.gain(content);
        }
        copy.sweep();
        copy
    }

    fn put(&mut self, record: Record) {
        if let Record::Task(task) = &record {
            // Nothing is said about its comments when it moves.
            for other in self.records.values_mut() {
                if let Record::Comment(it) = other
                    && it.task == task.id
                {
                    it.project = task.project;
                }
            }
        }
        self.records.insert(record.key(), record);
    }

    fn drop_scope(&mut self, scope: Scope) {
        for record in self.records.values() {
            if let Record::Task(it) = record
                && record.scope() == scope
            {
                self.held.remove(&it.id);
            }
        }
        self.records.retain(|_, it| it.scope() != scope);
        let is_kept = |lane: &Lane| {
            scope
                != Scope::Conversation {
                    id: lane.conversation,
                }
        };
        self.tails.retain(|lane, _| is_kept(lane));
        self.islands.retain(|lane, _| is_kept(lane));
    }

    fn gain(&mut self, content: ScopeContent) {
        self.drop_scope(content.scope);
        if let Scope::Conversation { id } = content.scope {
            self.tails
                .insert(timeline(id), content.from.unwrap_or(FIRST));
        }
        for record in content.records {
            assert_eq!(record.scope(), content.scope);
            self.put(record);
        }
    }

    pub fn apply(&mut self, delivery: Delivery) {
        assert_eq!(delivery.from, self.cursor, "nothing is missing");
        assert!(delivery.to > delivery.from);
        let mut named = BTreeSet::new();
        for scope in delivery.lost {
            self.drop_scope(scope);
            // An origin that is out of sight is none, as are an old key and a
            // relation.
            for record in self.records.values_mut() {
                if let (Record::Task(it), Scope::Project { id }) = (&mut *record, scope) {
                    it.details.former.retain(|it| it.project != id);
                    it.details.relations.retain(|it| it.project != id);
                }
                if let (Record::Message(it), Scope::Project { id }) = (&mut *record, scope) {
                    it.task.take_if(|it| it.project == id);
                    if let MessageContent::Line {
                        line: ChatLine::Project { project, .. },
                    } = &mut it.content
                    {
                        project.take_if(|it| *it == id);
                    }
                }
                if let Record::Message(it) = &mut *record {
                    it.doc.take_if(|it| it.home.scope() == scope);
                }
                if let Record::Message(it) = record
                    && let Some(quote) = &mut it.quote
                {
                    quote.source.take_if(|it| {
                        let id = it.conversation;
                        scope == Scope::Conversation { id }
                    });
                }
            }
        }
        for content in delivery.gained {
            for record in &content.records {
                assert!(named.insert(record.key()), "each record once");
            }
            self.late.insert(content.scope);
            assert!(content.records.iter().all(|it| !inbox::is_item(it)));
            // It has to ask for the first page again.
            self.lists.clear();
            self.gain(content);
        }
        for key in delivery.removed {
            assert!(named.insert(key), "each record once");
            self.records.remove(&key);
            if let RecordKey::Doc { id } = key {
                let is_on = |it: &Record| matches!(it, Record::DocComment(it) if it.doc == id);
                self.records.retain(|_, it| !is_on(it));
            }
            if let RecordKey::Message { id } = key {
                self.tails.retain(|lane, _| lane.thread != Some(id));
                self.islands.retain(|lane, _| lane.thread != Some(id));
            }
        }
        for record in delivery.records {
            assert!(named.insert(record.key()), "each record once");
            if let Record::Conversation(it) = &record {
                // One that was never named before has nothing before it.
                self.tails.entry(timeline(it.id)).or_insert(FIRST);
            }
            self.put(record);
        }
        self.sweep();
        self.cursor = delivery.to;
    }

    fn is_in_a_stretch(&self, lane: Lane, position: Position) -> bool {
        self.tails.get(&lane).is_some_and(|from| position >= *from)
            || self
                .islands
                .get(&lane)
                .is_some_and(|(from, to)| (*from..=*to).contains(&position))
    }

    /// Forgets every message without a reason, and marks of threads in places
    /// that they are not in any more.
    fn sweep(&mut self) {
        let mut kept = BTreeSet::new();
        let mut roots: BTreeSet<_> = self.tails.keys().filter_map(|it| it.thread).collect();
        roots.extend(self.islands.keys().filter_map(|it| it.thread));
        self.wanted.retain(|id| {
            let marks = [
                RecordKey::Pin { message: *id },
                RecordKey::Saved { message: *id },
            ];
            marks.iter().any(|it| self.records.contains_key(it))
        });
        for message in self.messages() {
            let lanes = [
                message
                    .is_in_timeline()
                    .then(|| timeline(message.conversation)),
                thread_lane(message),
            ];
            let mut lanes = lanes.into_iter().flatten();
            if self.wanted.contains(&message.id)
                || lanes.any(|lane| self.is_in_a_stretch(lane, message.position))
            {
                kept.insert(message.id);
                roots.extend(message.reply.map(|it| it.thread));
            }
        }
        kept.extend(roots);
        let joined = self
            .conversations()
            .filter(|it| it.members.contains(&self.me));
        let joined: BTreeSet<_> = joined.map(|it| it.id).collect();
        self.records.retain(|_, record| match record {
            Record::Message(it) => kept.contains(&it.id),
            Record::ThreadMark(it) => joined.contains(&it.conversation),
            _ => true,
        });
        self.held.retain(|id, _| {
            let task = RecordKey::Task { id: *id };
            self.records.contains_key(&task)
        });
        self.records.retain(|_, record| match record {
            Record::Comment(it) => self
                .held
                .get(&it.task)
                .is_some_and(|from| it.position >= *from),
            _ => true,
        });
    }

    fn holds(&self, id: ConversationId) -> bool {
        self.records.contains_key(&RecordKey::Conversation { id })
    }

    /// Takes the answer to `load`.
    pub fn take(&mut self, load: &Load, page: Page) {
        assert_eq!(page.at, self.cursor, "a page is as the copy is");
        for Stretch { lane, from, to } in page.stretches {
            if !self.holds(lane.conversation) {
                continue;
            }
            self.join(lane, from, to, matches!(load, Load::Around { .. }));
        }
        if let (Load::Comments { task, before }, Some(stretch)) = (load, page.comments) {
            assert_eq!(stretch.task, *task);
            let held = self.held.get(task);
            if before.is_none() || before.as_ref() == held {
                let from = held.map_or(stretch.from, |it| stretch.from.min(*it));
                self.held.insert(*task, from);
            }
        }
        self.take_list(load, page.inbox);
        for record in page.records {
            self.put(record);
        }
        if let Load::Messages { messages } = load {
            self.wanted.extend(messages);
        }
        self.sweep();
    }

    fn join(&mut self, lane: Lane, from: Position, to: Option<Position>, is_new: bool) {
        let floor = self.tails.get(&lane).copied();
        let island = self.islands.get(&lane).copied();
        let next = |it: Position| Position(it.0 + 1);
        match (floor, to) {
            (None, None) => {
                self.tails.insert(lane, from);
            }
            (Some(floor), to) if to.is_none_or(|to| next(to) >= floor) => {
                self.tails.insert(lane, floor.min(from));
            }
            (_, Some(to)) => match island {
                Some((a, b)) if from <= next(b) && a <= next(to) => {
                    self.islands.insert(lane, (a.min(from), b.max(to)));
                }
                _ if is_new => {
                    self.islands.insert(lane, (from, to));
                }
                _ => {}
            },
            (Some(_), None) => unreachable!("it touches the tail"),
        }
        if let (Some(&floor), Some(&(a, b))) = (self.tails.get(&lane), self.islands.get(&lane))
            && next(b) >= floor
        {
            self.tails.insert(lane, floor.min(a));
            self.islands.remove(&lane);
        }
    }

    /// Keeps less of a lane, as an application does with one that nobody looks
    /// at.
    pub fn trim(&mut self, lane: Lane, floor: Position) {
        // It always keeps the last ones.
        let held = self.messages().into_iter();
        let last = held.filter(|it| it.conversation == lane.conversation);
        let last = last.map(|it| it.position).max();
        let floor = last.map_or(FIRST, |it| it.min(floor));
        if let Some(from) = self.tails.get_mut(&lane) {
            *from = floor.max(*from);
        }
        self.islands.remove(&lane);
        self.sweep();
    }

    /// Forgets a part, as an application does when a view closes.
    pub fn close(&mut self, lane: Lane) {
        self.islands.remove(&lane);
        if lane.thread.is_some() {
            self.tails.remove(&lane);
        }
        self.sweep();
    }

    /// Asks and follows until the answer is there.
    pub async fn load(&mut self, live: &mut Live, load: Load) -> Page {
        let request = live.ask(load.clone());
        self.answer(live, request, &load).await
    }

    pub async fn answer(&mut self, live: &mut Live, request: u32, load: &Load) -> Page {
        loop {
            match live.numbered().await {
                Some(ServerFrame::Delivery(delivery)) => self.apply(delivery),
                Some(ServerFrame::Page(page)) => {
                    assert_eq!(page.request, request);
                    self.take(load, page.clone());
                    return page;
                }
                other => panic!("neither news nor an answer: {other:?}"),
            }
        }
    }

    pub fn conversations(&self) -> impl Iterator<Item = &Conversation> {
        self.records.values().filter_map(|it| match it {
            Record::Conversation(it) => Some(it),
            _ => None,
        })
    }

    pub fn projects(&self) -> impl Iterator<Item = &Project> {
        self.records.values().filter_map(|it| match it {
            Record::Project(it) => Some(it),
            _ => None,
        })
    }

    pub fn tasks(&self) -> Vec<&inupm_protocol::Task> {
        let tasks = self.records.values().filter_map(|it| match it {
            Record::Task(it) => Some(it),
            _ => None,
        });
        let mut tasks: Vec<_> = tasks.collect();
        tasks.sort_by_key(|it| it.rank);
        tasks
    }

    pub fn task(&self, id: TaskId) -> Option<&inupm_protocol::Task> {
        match self.records.get(&RecordKey::Task { id })? {
            Record::Task(it) => Some(it),
            _ => None,
        }
    }

    pub fn messages(&self) -> Vec<&inupm_protocol::Message> {
        let messages = self.records.values().filter_map(|it| match it {
            Record::Message(it) => Some(it),
            _ => None,
        });
        let mut messages: Vec<_> = messages.collect();
        messages.sort_by_key(|it| (it.conversation, it.position));
        messages
    }

    /// Those that are held of a task, in their order.
    pub fn comments(&self, task: TaskId) -> Vec<&Comment> {
        let comments = self.records.values().filter_map(|it| match it {
            Record::Comment(it) if it.task == task => Some(it),
            _ => None,
        });
        let mut comments: Vec<_> = comments.collect();
        comments.sort_by_key(|it| it.position);
        comments
    }

    pub fn comment(&self, id: CommentId) -> Option<&Comment> {
        match self.records.get(&RecordKey::Comment { id })? {
            Record::Comment(it) => Some(it),
            _ => None,
        }
    }

    pub fn template(&self, id: TemplateId) -> Option<&Template> {
        match self.records.get(&RecordKey::Template { id })? {
            Record::Template(it) => Some(it),
            _ => None,
        }
    }

    pub fn has(&self, scope: Scope) -> bool {
        self.records.values().any(|it| it.scope() == scope)
    }

    pub fn access(&self, id: MemberId) -> Option<Access> {
        match self.records.get(&RecordKey::Member { id })? {
            Record::Member(it) => Some(it.access),
            _ => None,
        }
    }

    /// Follows the connection until everything up to `seq` arrived.
    pub async fn follow_to(&mut self, live: &mut Live, seq: Seq) {
        while self.cursor < seq {
            let delivery = live.delivery().await;
            self.apply(delivery);
        }
    }

    pub fn message(&self, id: MessageId) -> Option<&Message> {
        match self.records.get(&RecordKey::Message { id })? {
            Record::Message(it) => Some(it),
            _ => None,
        }
    }

    /// Compares with what the server gives to someone who starts anew and asks
    /// for the same parts.
    pub async fn must_match(&self, person: &Person) {
        let mut truth = person.copy().await;
        assert_eq!(self.cursor, truth.cursor);
        let mut live = person.follow(&truth).await;
        // First, because taking an answer drops what is outside the own parts.
        for (task, from) in &self.held {
            let mut before = None;
            loop {
                let load = Load::Comments {
                    task: *task,
                    before,
                };
                let page = truth.load(&mut live, load).await;
                let first = page.comments.expect("the task is there").from;
                if first <= *from {
                    break;
                }
                before = Some(first);
            }
        }
        let tails = self.tails.iter().map(|(lane, from)| (*lane, *from, None));
        let islands = self.islands.iter();
        let islands = islands.map(|(lane, (from, to))| (*lane, *from, Some(*to)));
        let parts: Vec<_> = tails.chain(islands).collect();
        for (lane, from, end) in parts {
            let mut after = Position(from.0 - 1);
            loop {
                let load = Load::Later { lane, after };
                let request = live.ask(load);
                let Some(ServerFrame::Page(page)) = live.numbered().await else {
                    panic!("not a page");
                };
                assert_eq!((page.request, page.at), (request, truth.cursor));
                assert_eq!(page.stretches.len(), 1, "{lane:?} is there");
                let stretch = page.stretches[0];
                assert_eq!((stretch.lane, stretch.from.0), (lane, after.0 + 1));
                for record in page.records {
                    truth.put(record);
                }
                match stretch.to {
                    Some(to) if end.is_none_or(|end| to < end) => after = to,
                    _ => break,
                }
            }
        }
        for messages in self.wanted.iter().copied().collect::<Vec<_>>().chunks(50) {
            let messages = messages.to_vec();
            live.ask(Load::Messages { messages });
            let Some(ServerFrame::Page(page)) = live.numbered().await else {
                panic!("not a page");
            };
            for record in page.records {
                truth.put(record);
            }
        }
        truth.held.clone_from(&self.held);
        truth.tails.clone_from(&self.tails);
        truth.islands.clone_from(&self.islands);
        truth.wanted.clone_from(&self.wanted);
        inbox::must_match(self, person, &mut truth, &mut live).await;
        truth.sweep();
        for (key, record) in &truth.records {
            let held = self.records.get(key);
            let mut record = record.clone();
            // An origin that comes into sight is told with the next page.
            if let (Some(Record::Message(held)), Record::Message(it)) = (held, &mut record)
                && let (Some(held), Some(quote)) = (&held.quote, &mut it.quote)
                && held.source.is_none()
            {
                quote.source = None;
            }
            // So is the task that a message is about.
            if let (Some(Record::Message(held)), Record::Message(it)) = (held, &mut record)
                && held.task.is_none()
            {
                it.task
                    .take_if(|it| self.late.contains(&Scope::Project { id: it.project }));
            }
            // And the document that it shows.
            if let (Some(Record::Message(held)), Record::Message(it)) = (held, &mut record)
                && held.doc.is_none()
            {
                it.doc.take_if(|it| self.late.contains(&it.home.scope()));
            }
            // So do an old key and a relation in such a project.
            if let (Some(Record::Task(held)), Record::Task(it)) = (held, &mut record) {
                let held = &held.details;
                let details = &mut it.details;
                let is_told = |id| !self.late.contains(&Scope::Project { id });
                details
                    .former
                    .retain(|it| is_told(it.project) || held.former.contains(it));
                details
                    .relations
                    .retain(|it| is_told(it.project) || held.relations.contains(it));
            }
            assert_eq!(held, Some(&record), "{key:?}");
        }
        let extra: Vec<_> = self.records.keys().collect();
        let extra: Vec<_> = extra
            .into_iter()
            .filter(|it| !truth.records.contains_key(it))
            .collect();
        assert!(extra.is_empty(), "nothing else is held: {extra:?}");
    }
}
