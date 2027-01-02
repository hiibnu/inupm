//! A server in memory that follows `backend/docs/ARCHITECTURE.md`, sections 3
//! to 5. It is written from the contract alone, and shares no code with the
//! copy under test.

mod approvals;
mod commands;
mod docs;
mod goals;
mod inbox;
mod own;
mod parts;
mod rules;
mod said;
mod tags;
mod taking;
mod threads;
mod work;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use inupm_protocol as wire;
use wire::{
    Access, Answer, Batch, Capability, ChatLine, Command, CommandId, Conversation, ConversationId,
    ConversationKind, Dates, Delivery, Epoch, Hello, Member, MemberId, Message, MessageContent,
    MessageId, NewTask, Outcome, PROTOCOL, Position, Posting, Priority, Project, ProjectFacts,
    ProjectId, Rank, ReadMark, Record, RecordKey, Refusal, RefusalReason, Resume, Scope,
    ScopeContent, Seq, Snapshot, Stage, StageId, StageKind, Task, TaskField, TaskId, limits,
};

use super::asked::{Asked, is_waiting, was_turn};
use crate::clock::real_time;

pub const RANI: u64 = 1;
pub const DEWI: u64 = 2;
pub const BUDI: u64 = 3;
/// Open, all three are in, and Rani manages it.
pub const GENERAL: u64 = 1;
/// Private, with Rani and Dewi, and Rani manages it.
pub const MONEY: u64 = 2;
/// Open, and only Dewi is in.
pub const LUNCH: u64 = 3;
/// For everyone.
pub const STORE: u64 = 1;
/// Only for Rani.
pub const OWN: u64 = 2;
pub const COMPANY: u64 = (1 << 31) + 7;

type Outcomes<T = ()> = Result<T, RefusalReason>;
use RefusalReason::{Invalid, Unavailable, Unsupported};

pub fn member(id: u64) -> MemberId {
    MemberId::new(id).expect("small")
}

pub fn conversation(id: u64) -> ConversationId {
    ConversationId::new(id).expect("small")
}

pub fn project(id: u64) -> ProjectId {
    ProjectId::new(id).expect("small")
}

/// `kind` counts from "not started" to "done".
pub fn stage(project: u64, kind: u64) -> StageId {
    StageId::new(project * 10 + kind).expect("small")
}

#[derive(Clone, Debug)]
struct Kept<T> {
    it: T,
    is_deleted: bool,
}

#[derive(Clone, Copy, Debug)]
enum What {
    Record(RecordKey),
    /// The scope is in `after`.
    Access,
}

#[derive(Clone, Copy, Debug)]
struct Event {
    seq: u64,
    what: What,
    /// Whom it is about, if only they may hear of it.
    member: Option<MemberId>,
    before: Option<Scope>,
    after: Option<Scope>,
}

#[derive(Clone, Debug, Default)]
struct Data {
    seq: u64,
    members: BTreeMap<MemberId, Member>,
    chats: BTreeMap<ConversationId, Conversation>,
    last_positions: BTreeMap<ConversationId, u64>,
    seen: BTreeMap<(ConversationId, MemberId), u64>,
    messages: BTreeMap<MessageId, Kept<Message>>,
    projects: BTreeMap<ProjectId, (Project, Option<MemberId>)>,
    last_numbers: BTreeMap<ProjectId, u32>,
    tasks: BTreeMap<TaskId, Kept<Task>>,
    events: Vec<Event>,
    answers: HashMap<CommandId, (u64, Outcome)>,
    /// What the server of step 4 knows besides.
    work: work::Work,
    said: said::Said,
    own: own::Own,
    post: inbox::Post,
    asked: Asked,
    docs: docs::Docs,
    goals: goals::Goals,
    rules: rules::Rules,
    follows: BTreeMap<(MessageId, MemberId), threads::Mark>,
}

#[derive(Clone, Debug)]
pub struct Server {
    pub epoch: Epoch,
    pub capabilities: Vec<Capability>,
    /// How many rows a page of the inbox has.
    pub rows_in_page: usize,
    data: Data,
}

impl Server {
    pub fn new() -> Self {
        let mut data = Data::default();
        let names = [
            (RANI, "Rani", Access::Owner),
            (DEWI, "Dewi", Access::Member),
            (BUDI, "Budi", Access::Member),
        ];
        for (id, name, access) in names {
            let id = member(id);
            let member = Member {
                id,
                name: name.into(),
                job: String::new(),
                access,
                is_active: true,
                profile: wire::Profile::default(),
            };
            data.members.insert(id, member);
        }
        data.add_chat(GENERAL, "umum", &[RANI, DEWI, BUDI], false);
        data.add_chat(MONEY, "keuangan", &[RANI, DEWI], true);
        data.add_chat(LUNCH, "makan", &[DEWI], false);
        data.add_project(STORE, "Gudang", "GD", None);
        data.add_project(OWN, "Pribadi", "PR", Some(RANI));
        Self {
            epoch: Epoch::from_bytes([1; 16]),
            capabilities: Capability::STEP_1.to_vec(),
            rows_in_page: limits::INBOX_ROWS,
            data,
        }
    }

    /// One that knows everything that this part of step 4 sends.
    pub fn with_work() -> Self {
        let mut server = Self::new();
        server.capabilities.extend([
            Capability::Projects,
            Capability::TaskDetails,
            Capability::ProjectFacts,
            Capability::ProjectCategories,
            Capability::ProjectMembers,
        ]);
        server.data.begin_work();
        server
    }

    pub fn seq(&self) -> Seq {
        Seq(self.data.seq)
    }

    /// What `POST commands` does.
    pub fn take(&mut self, by: u64, batch: &Batch) -> Answer {
        let by = member(by);
        let known = self.data.answers.get(&batch.id).copied();
        let (seq, outcome) = known.unwrap_or_else(|| {
            let mut data = self.data.clone();
            data.work.begin(batch.id);
            let outcome = match data.run(by, &batch.commands) {
                Ok(()) => {
                    self.data = data;
                    Outcome::Accepted
                }
                Err(refusal) => Outcome::Refused(refusal),
            };
            let kept = (self.data.seq, outcome);
            self.data.answers.insert(batch.id, kept);
            kept
        });
        Answer {
            id: batch.id,
            epoch: self.epoch,
            seq: Seq(seq),
            outcome,
            replaced: Vec::new(),
            replaced_tags: self.data.work.replaced_in(batch.id),
            replaced_sections: self.data.own.replaced_in(batch.id),
        }
    }

    pub fn hello(&self, me: u64, epoch: Epoch, cursor: Seq) -> Hello {
        let fits = epoch == self.epoch && cursor <= self.seq();
        Hello {
            protocol: PROTOCOL,
            epoch: self.epoch,
            seq: self.seq(),
            me: member(me),
            capabilities: self.capabilities.clone(),
            resume: if fits {
                Resume::Continue
            } else {
                Resume::Reload
            },
        }
    }

    /// One reader, from a cursor to now.
    pub fn deliver(&self, to: u64, from: Seq) -> Delivery {
        let me = member(to);
        let data = &self.data;
        let mut delivery = Delivery {
            from,
            to: self.seq(),
            ..Delivery::default()
        };
        let news = data.events.iter().filter(|event| event.seq > from.0);
        let news: Vec<_> = news.collect();
        let mut gained = BTreeSet::new();
        let mut lost = BTreeSet::new();
        for event in &news {
            if matches!(event.what, What::Access) && event.member == Some(me) {
                let scope = event.after.expect("a scope");
                if data.sees(me, scope) {
                    gained.insert(scope);
                } else {
                    lost.insert(scope);
                }
            }
        }
        let mut records = BTreeMap::new();
        for event in &news {
            let What::Record(key) = event.what else {
                continue;
            };
            if matches!(key, RecordKey::InboxItem { .. }) {
                continue;
            }
            if event.member.is_some_and(|member| member != me) {
                continue;
            }
            let was_seen = [event.before, event.after]
                .into_iter()
                .flatten()
                .any(|scope| data.sees(me, scope));
            *records.entry(key).or_insert(false) |= was_seen;
        }
        for (key, was_seen) in records {
            let record = data.load(me, key);
            match record.filter(|it| data.sees(me, it.scope())) {
                Some(record) => {
                    // No content of a project holds its comments.
                    let is_comment = matches!(record, Record::Comment(_));
                    if is_comment || !gained.contains(&record.scope()) {
                        delivery.records.push(record);
                    }
                }
                None if was_seen => delivery.removed.push(key),
                None => {}
            }
        }
        if data.post.is_on {
            self.tell_items(me, &news, &mut delivery);
        }
        delivery.lost = lost.into_iter().collect();
        let gained = gained.into_iter();
        delivery.gained = gained.map(|scope| data.content(me, scope)).collect();
        delivery
    }

    pub fn snapshot(&self, me: u64) -> Snapshot {
        let me = member(me);
        let data = &self.data;
        let scopes = data.scopes(me).into_iter();
        Snapshot {
            epoch: self.epoch,
            seq: self.seq(),
            me,
            capabilities: self.capabilities.clone(),
            scopes: scopes.map(|scope| data.content(me, scope)).collect(),
        }
    }

    // What no command of this version does, but someone with another one may

    pub fn archive_project(&mut self, id: u64, is_archived: bool) {
        let id = project(id);
        self.data.projects.get_mut(&id).expect("it").0.is_archived = is_archived;
        self.data.seq += 1;
        let scope = Some(Scope::Project { id });
        self.data.note(RecordKey::Project { id }, scope, scope);
    }

    pub fn let_only_managers_post(&mut self, id: u64) {
        let id = conversation(id);
        self.data.chats.get_mut(&id).expect("it").posting = Posting::Managers;
        self.data.seq += 1;
        let scope = Some(Scope::Conversation { id });
        self.data.note(RecordKey::Conversation { id }, scope, scope);
    }

    pub fn rename_channel(&mut self, id: u64, name: &str) {
        let id = conversation(id);
        self.data.chats.get_mut(&id).expect("it").name = name.into();
        self.data.seq += 1;
        let scope = Some(Scope::Conversation { id });
        self.data.note(RecordKey::Conversation { id }, scope, scope);
    }

    /// Someone called someone else in a conversation, and nobody answered.
    pub fn miss_call(&mut self, by: u64, of: u64, chat: u64) {
        let (by, of) = (member(by), member(of));
        self.data.seq += 1;
        self.data.miss_call(by, of, conversation(chat));
    }

    /// Puts something into it that no command makes.
    pub fn put(&mut self, record: Record) {
        let key = record.key();
        self.data.seq += 1;
        match record {
            Record::Message(message) => {
                let scope = Some(Scope::Conversation {
                    id: message.conversation,
                });
                self.data
                    .last_positions
                    .insert(message.conversation, message.position.0);
                let is_deleted = false;
                let kept = Kept {
                    it: message,
                    is_deleted,
                };
                self.data.messages.insert(kept.it.id, kept);
                self.data.note(key, None, scope);
            }
            other => panic!("no test needs {other:?}"),
        }
    }

    // Questions of the tests

    /// Whether it ever arrived, deleted or not.
    pub fn knows(&self, key: RecordKey) -> bool {
        match key {
            RecordKey::Message { id } => self.data.messages.contains_key(&id),
            RecordKey::Task { id } => self.data.tasks.contains_key(&id),
            RecordKey::Comment { id } => self.data.has_comment(id),
            RecordKey::Scheduled { message } => self.data.is_waiting(message),
            RecordKey::Doc { id } => self.data.knows_doc(id),
            RecordKey::DocComment { id } => self.data.knows_doc_comment(id),
            _ => false,
        }
    }

    /// Texts of a conversation in their order.
    pub fn texts(&self, chat: u64) -> Vec<String> {
        let messages = self.data.messages.values().filter(|kept| !kept.is_deleted);
        let messages = messages.filter(|kept| kept.it.conversation.get() == chat);
        let mut texts: Vec<_> = messages
            .filter_map(|kept| match &kept.it.content {
                MessageContent::Text { body, .. } => Some((kept.it.position, body.clone())),
                _ => None,
            })
            .collect();
        texts.sort();
        texts.into_iter().map(|(_, body)| body).collect()
    }

    pub fn task(&self, id: u64) -> Option<&Task> {
        let kept = self.data.tasks.get(&TaskId::new(id)?)?;
        (!kept.is_deleted).then_some(&kept.it)
    }

    /// Titles of all tasks in their order.
    pub fn titles(&self) -> Vec<String> {
        let tasks = self.data.tasks.values().filter(|kept| !kept.is_deleted);
        let mut tasks: Vec<_> = tasks.map(|kept| &kept.it).collect();
        tasks.sort_by_key(|task| (task.rank, task.id));
        tasks.into_iter().map(|task| task.title.clone()).collect()
    }

    pub fn members(&self, chat: u64) -> Vec<u64> {
        let chat = &self.data.chats[&conversation(chat)];
        chat.members.iter().map(|id| id.get()).collect()
    }

    pub fn commands_seen(&self) -> usize {
        self.data.answers.len()
    }
}

impl Data {
    fn add_chat(&mut self, id: u64, name: &str, members: &[u64], is_private: bool) {
        let id = conversation(id);
        let members: Vec<_> = members.iter().copied().map(member).collect();
        for member in &members {
            self.seen.insert((id, *member), 0);
        }
        let chat = Conversation {
            id,
            kind: ConversationKind::Channel,
            name: name.into(),
            description: String::new(),
            managers: vec![members[0]],
            members,
            posting: Posting::Everyone,
            project: None,
            is_private,
            is_archived: false,
        };
        self.chats.insert(id, chat);
    }

    fn add_project(&mut self, id: u64, name: &str, prefix: &str, keeper: Option<u64>) {
        let kinds = [
            StageKind::NotStarted,
            StageKind::InProgress,
            StageKind::InReview,
            StageKind::Blocked,
            StageKind::Done,
        ];
        let stages = (0..).zip(kinds).map(|(ix, kind)| Stage {
            id: stage(id, ix),
            kind,
            name: None,
            color: None,
        });
        let project = Project {
            id: project(id),
            name: name.into(),
            prefix: prefix.into(),
            is_private: keeper.is_some(),
            is_archived: false,
            is_restricted: false,
            members: Vec::new(),
            stages: stages.collect(),
            fields: Vec::new(),
            facts: ProjectFacts::default(),
        };
        self.projects
            .insert(project.id, (project, keeper.map(member)));
    }

    // Rights

    fn is_guest(&self, me: MemberId) -> bool {
        self.members[&me].access == Access::Guest
    }

    fn sees(&self, me: MemberId, scope: Scope) -> bool {
        match scope {
            Scope::Workspace => true,
            Scope::Conversation { id } => {
                let chat = &self.chats[&id];
                chat.members.contains(&me) || !chat.is_private && !self.is_guest(me)
            }
            Scope::Project { id } => {
                let mut linked = self.chats.values().filter(|it| it.project == Some(id));
                let is_open = !self.is_guest(me) || linked.any(|it| it.members.contains(&me));
                let (project, keeper) = &self.projects[&id];
                let is_open = matches!(self.members[&me].access, Access::Owner | Access::Admin)
                    || project.members.contains(&me)
                    || !project.is_restricted && is_open;
                keeper.map_or(is_open, |keeper| keeper == me)
            }
            Scope::Own => self.own.is_on,
            Scope::Goals => self.goals.is_on && !self.is_guest(me),
            Scope::Unknown => false,
        }
    }

    fn scopes(&self, me: MemberId) -> BTreeSet<Scope> {
        let chats = self.chats.keys().map(|id| Scope::Conversation { id: *id });
        let projects = self.projects.keys().map(|id| Scope::Project { id: *id });
        let all = [Scope::Workspace, Scope::Goals, Scope::Own]
            .into_iter()
            .chain(chats)
            .chain(projects);
        all.filter(|scope| self.sees(me, *scope)).collect()
    }

    fn can_write(&self, me: MemberId, chat: ConversationId) -> Outcomes<&Conversation> {
        let chat = self.chats.get(&chat).ok_or(Unavailable)?;
        let is_open = chat.members.contains(&me) && !chat.is_archived;
        is_open.then_some(chat).ok_or(Unavailable)
    }

    fn can_work(&self, me: MemberId, id: ProjectId) -> Outcomes<&Project> {
        let project = self.can_talk(me, id)?;
        let can = !self.is_guest(me) || project.is_private;
        can.then_some(project).ok_or(Unavailable)
    }

    /// Guests may say something about what they see.
    fn can_talk(&self, me: MemberId, id: ProjectId) -> Outcomes<&Project> {
        let (project, _) = self.projects.get(&id).ok_or(Unavailable)?;
        let can = self.sees(me, Scope::Project { id }) && !project.is_archived;
        can.then_some(project).ok_or(Unavailable)
    }

    // Reading

    fn load(&self, me: MemberId, key: RecordKey) -> Option<Record> {
        Some(match key {
            RecordKey::Workspace => Record::Workspace(wire::Workspace {
                id: wire::WorkspaceId::new(COMPANY)?,
                name: "Rakit".into(),
                utc_offset_minutes: 420,
                holidays: Vec::new(),
            }),
            RecordKey::Member { id } => Record::Member(self.members.get(&id)?.clone()),
            RecordKey::Conversation { id } => {
                let mut chat = self.chats.get(&id)?.clone();
                chat.project = chat
                    .project
                    .filter(|id| self.sees(me, Scope::Project { id: *id }));
                Record::Conversation(chat)
            }
            RecordKey::Message { id } => {
                let kept = self.messages.get(&id)?;
                let replies = self.replies(id).filter(|_| self.post.is_on);
                if kept.is_deleted && replies.is_none() {
                    return None;
                }
                let mut message = self.message_for(me, kept.it.clone());
                message.replies = replies;
                message.rule = message.rule.map(|it| self.by_rule(it.id));
                if kept.is_deleted {
                    message.content = MessageContent::Deleted;
                    message.reactions.clear();
                    message.asks_approval = false;
                }
                Record::Message(message)
            }
            RecordKey::Project { id } => Record::Project(self.projects.get(&id)?.0.clone()),
            RecordKey::Task { id } => {
                let kept = self.tasks.get(&id).filter(|kept| !kept.is_deleted)?;
                let mut task = kept.it.clone();
                task.details = self.details(me, &task);
                Record::Task(task)
            }
            RecordKey::ReadMark { conversation } => Record::ReadMark(ReadMark {
                conversation,
                seen: Position(*self.seen.get(&(conversation, me))?),
                unread: None,
                mentions: self.mentions_in(me, conversation),
            }),
            RecordKey::InboxCounts if self.post.is_on => Record::InboxCounts(self.counts(me)),
            RecordKey::ThreadMark { thread } => Record::ThreadMark(self.thread_record(me, thread)?),
            RecordKey::Tag { id } => Record::Tag(self.tag_record(id)?),
            RecordKey::Comment { id } => Record::Comment(self.comment_record(id)?),
            RecordKey::Template { id } => Record::Template(self.template_record(id)?),
            RecordKey::Approval { id } => self.approval_record(me, id)?,
            RecordKey::Doc { id } => Record::Doc(self.doc_record(id)?),
            RecordKey::DocComment { id } => Record::DocComment(self.doc_comment_record(id)?),
            RecordKey::Goal { id } => Record::Goal(self.goal_record(id)?),
            RecordKey::Rule { id } => Record::Rule(self.rule_record(id)?),
            RecordKey::CheckIn { id } => Record::CheckIn(self.check_in_record(id)?),
            _ => return self.own_record(me, key),
        })
    }

    fn content(&self, me: MemberId, scope: Scope) -> ScopeContent {
        let mut keys = Vec::new();
        match scope {
            Scope::Workspace => {
                keys.push(RecordKey::Workspace);
                keys.extend(self.members.keys().map(|id| RecordKey::Member { id: *id }));
                keys.extend(self.tag_keys(scope));
            }
            Scope::Conversation { id } => {
                // The order means nothing, so this one is the least handy.
                let messages = self.messages.values();
                let messages = messages.filter(|kept| kept.it.conversation == id);
                keys.extend(messages.map(|kept| RecordKey::Message { id: kept.it.id }));
                keys.push(RecordKey::ReadMark { conversation: id });
                keys.push(RecordKey::Conversation { id });
                keys.extend(self.thread_keys(me, id));
            }
            Scope::Project { id } => {
                let tasks = self.tasks.values();
                let tasks = tasks.filter(|kept| kept.it.project == id);
                keys.extend(tasks.map(|kept| RecordKey::Task { id: kept.it.id }));
                keys.push(RecordKey::Project { id });
                keys.extend(self.tag_keys(scope));
                keys.extend(self.template_keys(id));
            }
            Scope::Own => {
                keys.push(RecordKey::InboxCounts);
                let approvals = self.asked.read_by(me);
                keys.extend(approvals.map(|it| RecordKey::Approval { id: it.id }));
            }
            Scope::Goals => keys.extend(self.goal_keys()),
            Scope::Unknown => {}
        }
        keys.extend(self.doc_keys(scope));
        keys.extend(self.rule_keys(scope));
        keys.extend(self.own_keys(me, scope));
        let records = keys.into_iter().filter_map(|key| self.load(me, key));
        ScopeContent {
            scope,
            from: None,
            records: records.collect(),
        }
    }
}
