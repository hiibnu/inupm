//! The last known copy of the server. Nothing gets in here but what the server
//! sent.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    ConversationId, Delivery, MemberId, MessageId, Position, ProjectId, Record, RecordKey, Scope,
    ScopeContent, TaskField, TaskId,
};

use super::view::field_of;

#[derive(Clone, Debug, Default)]
pub(super) struct BaseChat {
    /// Missing only while a scope is read, whose records come in any order.
    pub about: Option<Arc<wire::Conversation>>,
    pub seen: Option<Position>,
    pub messages: BTreeMap<Position, Arc<wire::Message>>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Base {
    pub workspace: Option<wire::Workspace>,
    pub members: BTreeMap<MemberId, wire::Member>,
    pub chats: BTreeMap<ConversationId, BaseChat>,
    places: HashMap<MessageId, (ConversationId, Position)>,
    pub projects: BTreeMap<ProjectId, Arc<wire::Project>>,
    pub tasks: BTreeMap<TaskId, Arc<wire::Task>>,
}

impl Base {
    pub fn of(scopes: Vec<ScopeContent>) -> Self {
        let mut base = Self::default();
        for scope in scopes {
            base.gain(scope);
        }
        base
    }

    pub fn from_records(records: Vec<Record>) -> Self {
        let mut base = Self::default();
        for record in records {
            base.put(record);
        }
        base
    }

    /// Everything in it, for the file.
    pub fn records(&self) -> Vec<Record> {
        let mut all = Vec::with_capacity(self.tasks.len() + self.places.len() + 64);
        all.extend(self.workspace.clone().map(Record::Workspace));
        all.extend(self.members.values().cloned().map(Record::Member));
        for (id, chat) in &self.chats {
            let about = chat.about.as_deref().cloned();
            all.extend(about.map(Record::Conversation));
            all.extend(chat.seen.map(|seen| {
                Record::ReadMark(wire::ReadMark {
                    conversation: *id,
                    seen,
                })
            }));
            let messages = chat.messages.values();
            all.extend(messages.map(|it| Record::Message(wire::Message::clone(it))));
        }
        let projects = self.projects.values();
        all.extend(projects.map(|it| Record::Project(wire::Project::clone(it))));
        let tasks = self.tasks.values();
        all.extend(tasks.map(|it| Record::Task(wire::Task::clone(it))));
        all
    }

    /// The present value of the same field of a task.
    pub fn field(&self, task: TaskId, like: &TaskField) -> Option<TaskField> {
        field_of(self.tasks.get(&task)?, like)
    }

    /// Takes in a delivery, in the order of its fields.
    pub fn apply(&mut self, delivery: Delivery) {
        for scope in delivery.lost {
            self.lose(scope);
        }
        for scope in delivery.gained {
            self.gain(scope);
        }
        for key in delivery.removed {
            self.remove(key);
        }
        for record in delivery.records {
            self.put(record);
        }
    }

    fn gain(&mut self, content: ScopeContent) {
        self.lose(content.scope);
        for record in content.records {
            self.put(record);
        }
    }

    fn lose(&mut self, scope: Scope) {
        match scope {
            Scope::Workspace => {
                self.workspace = None;
                self.members.clear();
            }
            Scope::Conversation { id } => {
                let chat = self.chats.remove(&id).unwrap_or_default();
                for message in chat.messages.values() {
                    self.places.remove(&message.id);
                }
            }
            Scope::Project { id } => {
                self.projects.remove(&id);
                self.tasks.retain(|_, task| task.project != id);
            }
            Scope::Unknown => {}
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
                }
            }
            RecordKey::Project { id } => self.lose(Scope::Project { id }),
            RecordKey::Task { id } => _ = self.tasks.remove(&id),
            RecordKey::ReadMark { conversation } => {
                if let Some(chat) = self.chats.get_mut(&conversation) {
                    chat.seen = None;
                }
            }
            RecordKey::Workspace | RecordKey::Unknown => {}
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
                self.remove(RecordKey::Message { id: it.id });
                self.places.insert(it.id, (it.conversation, it.position));
                let chat = self.chats.entry(it.conversation).or_default();
                chat.messages.insert(it.position, Arc::new(it));
            }
            Record::Project(it) => _ = self.projects.insert(it.id, Arc::new(it)),
            Record::Task(it) => _ = self.tasks.insert(it.id, Arc::new(it)),
            Record::ReadMark(it) => {
                self.chats.entry(it.conversation).or_default().seen = Some(it.seen);
            }
            Record::Unknown => {}
        }
    }
}
