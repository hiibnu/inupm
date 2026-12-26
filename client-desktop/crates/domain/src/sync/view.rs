//! What the screen should show: the copy of the server with everything on top
//! that this person changed since.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{Command, MessageContent, ProfileField, RecordKey, TaskField, Timestamp};

use super::{base::Base, bin::Bin, convert};
use crate::{ConversationId, MemberId, MessageId, ProjectId, TaskId};

/// Messages without a position stand behind all others.
const WAITING: u64 = 1 << 63;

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
    pub fn is_shown(&self) -> bool {
        !matches!(
            self.record.content,
            MessageContent::Unknown
                | MessageContent::Line {
                    line: wire::ChatLine::Unknown
                }
        )
    }

    /// The words, if someone said it.
    pub fn body(&self) -> Option<&String> {
        match &self.record.content {
            MessageContent::Text { body, .. } => Some(body),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Chat {
    pub about: Arc<wire::Conversation>,
    pub seen: Option<u64>,
    /// In their order on the screen.
    pub lines: Vec<Line>,
}

impl Chat {
    pub fn has(&self, member: MemberId) -> bool {
        self.about.members.iter().any(|id| id.get() == member.0)
    }

    pub fn last_position(&self) -> u64 {
        let mut lines = self.lines.iter().rev();
        lines.find_map(Line::position).unwrap_or(0)
    }

    /// The first thing that someone else said after the read mark.
    pub fn first_unread(&self, me: MemberId) -> Option<MessageId> {
        let seen = self.seen.filter(|_| self.has(me))?;
        let news = self.lines.iter().rev().take_while(|it| it.place > seen);
        let news = news.filter(|it| it.is_shown() && it.body().is_some());
        let others = news.filter(|it| it.record.author.get() != me.0);
        others.last().map(|it| it.id)
    }
}

#[derive(Clone, Debug)]
pub(super) struct View {
    pub me: MemberId,
    pub workspace: Option<wire::Workspace>,
    pub members: Vec<wire::Member>,
    pub chats: BTreeMap<ConversationId, Chat>,
    pub projects: BTreeMap<ProjectId, Arc<wire::Project>>,
    pub tasks: HashMap<TaskId, Arc<wire::Task>>,
    /// Every task once.
    pub order: Vec<TaskId>,
    /// Tasks whose rank does not say where they stand, because the queue put
    /// them there.
    moved: HashSet<TaskId>,
    /// What the queue deleted.
    gone_lines: HashMap<MessageId, Line>,
    gone_tasks: HashMap<TaskId, Arc<wire::Task>>,
    /// How many messages the queue sent.
    sent: u64,
}

impl View {
    pub fn of(base: &Base, me: MemberId) -> Self {
        let mut chats = BTreeMap::new();
        for (id, chat) in &base.chats {
            let about = chat.about.as_ref();
            let about = about.filter(|it| it.kind == wire::ConversationKind::Channel);
            let Some(about) = about.cloned() else {
                continue;
            };
            let lines = chat.messages.values().cloned().map(Line::new).collect();
            let seen = chat.seen.map(|seen| seen.0);
            chats.insert((*id).into(), Chat { about, seen, lines });
        }
        let is_known = |task: &&Arc<wire::Task>| base.projects.contains_key(&task.project);
        let mut order: Vec<_> = base.tasks.values().filter(is_known).collect();
        order.sort_unstable_by_key(|task| (task.rank, task.id));
        let projects = base.projects.iter();
        Self {
            me,
            workspace: base.workspace.clone(),
            members: base.members.values().cloned().collect(),
            chats,
            projects: projects
                .map(|(id, it)| ((*id).into(), it.clone()))
                .collect(),
            tasks: order
                .iter()
                .map(|it| (it.id.into(), Arc::clone(it)))
                .collect(),
            order: order.iter().map(|task| task.id.into()).collect(),
            moved: HashSet::new(),
            gone_lines: HashMap::new(),
            gone_tasks: HashMap::new(),
            sent: 0,
        }
    }

    /// Whether the queue deleted it.
    pub fn lost_message(&self, id: MessageId) -> bool {
        self.gone_lines.contains_key(&id)
    }

    pub fn lost_task(&self, id: TaskId) -> bool {
        self.gone_tasks.contains_key(&id)
    }

    pub fn line(&self, id: MessageId) -> Option<&Line> {
        let mut chats = self.chats.values();
        chats.find_map(|chat| chat.lines.iter().rev().find(|line| line.id == id))
    }

    fn line_mut(&mut self, id: MessageId) -> Option<&mut Line> {
        let mut chats = self.chats.values_mut();
        chats.find_map(|chat| chat.lines.iter_mut().rev().find(|line| line.id == id))
    }

    /// The present value of the same field.
    pub fn field(&self, task: TaskId, like: &TaskField) -> Option<TaskField> {
        field_of(self.tasks.get(&task)?, like)
    }

    /// Does what the server will do, as far as that can be known here. What is
    /// about something that is not here does nothing.
    pub fn apply(&mut self, command: &Command, made: Timestamp, bin: &Bin) {
        match command {
            Command::SendMessage {
                id,
                conversation,
                body,
            } => self.send(*id, *conversation, body, made),
            Command::EditMessage { message, body } => {
                if let Some(line) = self.line_mut((*message).into())
                    && line.body().is_some_and(|known| known != body)
                {
                    Arc::make_mut(&mut line.record).content = MessageContent::Text {
                        body: body.clone(),
                        is_edited: true,
                    };
                }
            }
            Command::DeleteMessage { message } => self.delete_line((*message).into()),
            Command::RestoreMessage { message } => self.restore_line(*message, bin),
            Command::MarkRead { conversation, seen } => {
                let chat = self.chats.get_mut(&(*conversation).into());
                if let Some(known) = chat.and_then(|chat| chat.seen.as_mut()) {
                    *known = seen.0.max(*known);
                }
            }
            Command::CreateTask(task) => self.create(task, made),
            Command::ChangeTask { task, to, only_if } => {
                let id = (*task).into();
                let is_meant = only_if
                    .as_ref()
                    .is_none_or(|it| self.field(id, it).as_ref() == Some(it));
                if let Some(task) = self.tasks.get_mut(&id).filter(|_| is_meant) {
                    change(Arc::make_mut(task), to);
                }
            }
            Command::PlaceTask { task, after } => {
                self.place((*task).into(), after.map(Into::into));
            }
            Command::DeleteTask { task } => {
                let id = (*task).into();
                if let Some(task) = self.tasks.remove(&id) {
                    self.order.retain(|other| *other != id);
                    self.gone_tasks.insert(id, task);
                }
            }
            Command::RestoreTask { task } => self.restore_task(*task, bin),
            Command::AddToChannel {
                conversation,
                members,
            } => {
                let me = self.me;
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
                if member.get() == self.me.0 {
                    chat.seen = None;
                }
            }
            Command::RenameWorkspace { name } => {
                if let Some(workspace) = &mut self.workspace {
                    workspace.name.clone_from(name);
                }
            }
            Command::ChangeProfile { to } => {
                let me = self.me.0;
                let mut members = self.members.iter_mut();
                if let Some(member) = members.find(|it| it.id.get() == me) {
                    match to {
                        ProfileField::Name { value } => member.name.clone_from(value),
                        ProfileField::Job { value } => member.job.clone_from(value),
                        ProfileField::Unknown => {}
                    }
                }
            }
            // Nobody may believe that someone is out before the server says so.
            Command::SetAccess { .. }
            | Command::DeactivateMember { .. }
            | Command::RestoreMember { .. }
            | Command::Unknown => {}
        }
    }

    fn send(
        &mut self,
        id: wire::MessageId,
        conversation: wire::ConversationId,
        body: &str,
        made: Timestamp,
    ) {
        let Some(author) = self.me.on_wire() else {
            return;
        };
        let Some(chat) = self.chats.get_mut(&conversation.into()) else {
            return;
        };
        // The delivery can come before the answer.
        let is_there = chat.lines.iter().rev().any(|line| line.id.0 == id.get());
        if is_there || self.gone_lines.contains_key(&id.into()) {
            return;
        }
        let record = wire::Message {
            id,
            conversation,
            position: wire::Position(0),
            author,
            at: made,
            content: MessageContent::Text {
                body: body.to_owned(),
                is_edited: false,
            },
        };
        self.sent += 1;
        chat.lines.push(Line {
            id: id.into(),
            place: WAITING + self.sent,
            record: Arc::new(record),
        });
    }

    fn delete_line(&mut self, id: MessageId) {
        for chat in self.chats.values_mut() {
            if let Some(ix) = chat.lines.iter().rposition(|line| line.id == id) {
                self.gone_lines.insert(id, chat.lines.remove(ix));
                return;
            }
        }
    }

    fn restore_line(&mut self, id: wire::MessageId, bin: &Bin) {
        if self.line(id.into()).is_some() {
            return;
        }
        let line = self.gone_lines.remove(&id.into()).or_else(|| {
            let mut line = Line::new(Arc::new(bin.message(id)?.clone()));
            if line.place == 0 {
                // It was deleted before the server said where it stands.
                self.sent += 1;
                line.place = WAITING + self.sent;
            }
            Some(line)
        });
        let Some(line) = line else {
            return;
        };
        if let Some(chat) = self.chats.get_mut(&line.record.conversation.into()) {
            let ix = chat.lines.partition_point(|it| it.place < line.place);
            chat.lines.insert(ix, line);
        }
    }

    fn create(&mut self, new: &wire::NewTask, made: Timestamp) {
        let id: TaskId = new.id.into();
        let is_known = self.tasks.contains_key(&id) || self.gone_tasks.contains_key(&id);
        if is_known || !self.projects.contains_key(&new.project.into()) {
            return;
        }
        let Some(created_by) = self.me.on_wire() else {
            return;
        };
        let others = self.tasks.values().chain(self.gone_tasks.values());
        let others = others.filter(|task| task.project == new.project);
        let last = others.map(|task| task.number).max().unwrap_or(0);
        let task = wire::Task {
            id: new.id,
            project: new.project,
            number: last.saturating_add(1),
            title: new.title.clone(),
            description: new.description.clone(),
            stage: new.stage,
            priority: new.priority,
            owner: new.owner,
            dates: new.dates,
            rank: wire::Rank(0),
            created_by,
            created_at: made,
        };
        self.tasks.insert(id, Arc::new(task));
        self.moved.insert(id);
        let after = new.after.and_then(|after| self.place_of(after.into()));
        self.order.insert(after.map_or(0, |ix| ix + 1), id);
    }

    fn place_of(&self, id: TaskId) -> Option<usize> {
        self.order.iter().position(|other| *other == id)
    }

    fn place(&mut self, id: TaskId, after: Option<TaskId>) {
        let Some(from) = self.place_of(id) else {
            return;
        };
        if after.is_some_and(|after| after == id || !self.tasks.contains_key(&after)) {
            return;
        }
        self.order.remove(from);
        let after = after.and_then(|after| self.place_of(after));
        self.order.insert(after.map_or(0, |ix| ix + 1), id);
        self.moved.insert(id);
    }

    fn restore_task(&mut self, wanted: wire::TaskId, bin: &Bin) {
        let id: TaskId = wanted.into();
        if self.tasks.contains_key(&id) {
            return;
        }
        let gone = self.gone_tasks.remove(&id);
        let task = gone.or_else(|| Some(Arc::new(bin.task(wanted)?.clone())));
        let is_known = |it: &Arc<wire::Task>| self.projects.contains_key(&it.project.into());
        let Some(task) = task.filter(is_known) else {
            return;
        };
        let is_later = |other: &TaskId| {
            let other = self
                .tasks
                .get(other)
                .filter(|_| !self.moved.contains(other));
            other.is_some_and(|other| other.rank > task.rank)
        };
        let ix = self.order.iter().position(is_later);
        self.order.insert(ix.unwrap_or(self.order.len()), id);
        self.tasks.insert(id, task);
    }

    /// The living status of a project, or what stands in for one that is not
    /// known here.
    pub fn status(&self, task: &wire::Task) -> crate::TaskStatus {
        let project = self.projects.get(&task.project.into());
        let mut stages = project.iter().flat_map(|it| &it.stages);
        let stage = stages.find(|stage| stage.id == task.stage);
        convert::status(stage.map_or(wire::StageKind::Unknown, |stage| stage.kind))
    }

    /// What stands at a key, to keep it when it is deleted.
    pub fn record(&self, key: RecordKey) -> Option<wire::Record> {
        match key {
            RecordKey::Message { id } => {
                let line = self.line(id.into())?;
                Some(wire::Record::Message(wire::Message::clone(&line.record)))
            }
            RecordKey::Task { id } => {
                let task = self.tasks.get(&id.into())?;
                Some(wire::Record::Task(wire::Task::clone(task)))
            }
            _ => None,
        }
    }
}

/// What the server knows by the same name, with the present value.
pub(super) fn field_of(task: &wire::Task, like: &TaskField) -> Option<TaskField> {
    Some(match like {
        TaskField::Title { .. } => TaskField::Title {
            value: task.title.clone(),
        },
        TaskField::Description { .. } => TaskField::Description {
            value: task.description.clone(),
        },
        TaskField::Stage { .. } => TaskField::Stage { value: task.stage },
        TaskField::Priority { .. } => TaskField::Priority {
            value: task.priority,
        },
        TaskField::Owner { .. } => TaskField::Owner { value: task.owner },
        TaskField::Dates { .. } => TaskField::Dates { value: task.dates },
        TaskField::Unknown => return None,
    })
}

fn change(task: &mut wire::Task, to: &TaskField) {
    match to {
        TaskField::Title { value } => task.title.clone_from(value),
        TaskField::Description { value } => task.description.clone_from(value),
        TaskField::Stage { value } => task.stage = *value,
        TaskField::Priority { value } => task.priority = *value,
        TaskField::Owner { value } => task.owner = *value,
        TaskField::Dates { value } => task.dates = *value,
        TaskField::Unknown => {}
    }
}
