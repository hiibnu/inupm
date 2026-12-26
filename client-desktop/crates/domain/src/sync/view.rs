//! What the screen should show: the copy of the server with everything on top
//! that this person changed since. What is said is in `talk.rs`.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{Command, ProfileField, RecordKey, TaskField, Timestamp};

use super::{
    base::Base,
    bin::Bin,
    convert,
    talk::{Chat, Line},
};
use crate::{ConversationId, MemberId, MessageId, ProjectId, TaskId};

/// Conversations that have another name on the server than the one that this
/// person made them with.
pub(super) type Aliases = HashMap<wire::ConversationId, wire::ConversationId>;

#[derive(Clone, Debug)]
pub(super) struct View {
    pub me: MemberId,
    pub workspace: Option<wire::Workspace>,
    pub members: Vec<wire::Member>,
    pub emoji: Vec<wire::CustomEmoji>,
    pub chats: BTreeMap<ConversationId, Chat>,
    /// The oldest first.
    pub saved: Vec<wire::Saved>,
    pub projects: BTreeMap<ProjectId, Arc<wire::Project>>,
    pub tasks: HashMap<TaskId, Arc<wire::Task>>,
    /// Every task once.
    pub order: Vec<TaskId>,
    pub aliases: Aliases,
    /// Tasks whose rank does not say where they stand, because the queue put
    /// them there.
    moved: HashSet<TaskId>,
    /// What the queue deleted.
    pub(super) gone_lines: HashMap<MessageId, Line>,
    gone_tasks: HashMap<TaskId, Arc<wire::Task>>,
    /// How many messages the queue sent.
    pub(super) sent: u64,
}

impl View {
    pub fn of(base: &Base, me: MemberId, aliases: Aliases) -> Self {
        let chats = base.chats.iter();
        let chats = chats.filter_map(|(id, chat)| Some(((*id).into(), Chat::of(chat)?)));
        let is_known = |task: &&Arc<wire::Task>| base.projects.contains_key(&task.project);
        let mut order: Vec<_> = base.tasks.values().filter(is_known).collect();
        order.sort_unstable_by_key(|task| (task.rank, task.id));
        let mut saved: Vec<_> = base.saved.values().copied().collect();
        saved.sort_by_key(|it| (it.at, it.message));
        let projects = base.projects.iter();
        Self {
            me,
            workspace: base.workspace.clone(),
            members: base.members.values().cloned().collect(),
            emoji: base.emoji.values().cloned().collect(),
            chats: chats.collect(),
            saved,
            projects: projects
                .map(|(id, it)| ((*id).into(), it.clone()))
                .collect(),
            tasks: order
                .iter()
                .map(|it| (it.id.into(), Arc::clone(it)))
                .collect(),
            order: order.iter().map(|task| task.id.into()).collect(),
            aliases,
            moved: HashSet::new(),
            gone_lines: HashMap::new(),
            gone_tasks: HashMap::new(),
            sent: 0,
        }
    }

    pub fn lost_task(&self, id: TaskId) -> bool {
        self.gone_tasks.contains_key(&id)
    }

    /// The present value of the same field.
    pub fn field(&self, task: TaskId, like: &TaskField) -> Option<TaskField> {
        field_of(self.tasks.get(&task)?, like)
    }

    /// Does what the server will do, as far as that can be known here. What is
    /// about something that is not here does nothing.
    pub fn apply(&mut self, command: &Command, made: Timestamp, bin: &Bin) {
        match command {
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
            Command::RenameWorkspace { name } => {
                if let Some(workspace) = &mut self.workspace {
                    workspace.name.clone_from(name);
                }
            }
            Command::ChangeProfile { to } => self.change_me(to),
            Command::AddEmoji { id, name, file } => self.add_emoji(*id, name, *file),
            Command::DeleteEmoji { emoji } => self.set_deleted(*emoji, true),
            Command::RestoreEmoji { emoji } => self.set_deleted(*emoji, false),
            // Nobody may believe that someone is out before the server says so.
            Command::SetAccess { .. }
            | Command::DeactivateMember { .. }
            | Command::RestoreMember { .. } => {}
            _ => self.apply_talk(command, made, bin),
        }
    }

    fn change_me(&mut self, to: &ProfileField) {
        let me = self.me.0;
        let Some(member) = self.members.iter_mut().find(|it| it.id.get() == me) else {
            return;
        };
        let profile = &mut member.profile;
        match to {
            ProfileField::Name { value } => member.name.clone_from(value),
            ProfileField::Job { value } => member.job.clone_from(value),
            ProfileField::Look { value } => profile.look = Some(*value),
            ProfileField::Photo { file } => profile.photo = *file,
            ProfileField::Contact { value } => profile.contact = Some(value.clone()),
            ProfileField::Availability { value } => profile.availability = *value,
            ProfileField::Status { value } => profile.status.clone_from(value),
            ProfileField::Unknown => {}
        }
    }

    fn add_emoji(&mut self, id: wire::EmojiId, name: &str, file: wire::FileId) {
        let is_known = self.emoji.iter().any(|it| it.id == id);
        if let Some(by) = self.me.on_wire().filter(|_| !is_known) {
            self.emoji.push(wire::CustomEmoji {
                id,
                name: name.to_owned(),
                file,
                by,
                is_deleted: false,
            });
        }
    }

    fn set_deleted(&mut self, id: wire::EmojiId, is_deleted: bool) {
        if let Some(emoji) = self.emoji.iter_mut().find(|it| it.id == id) {
            emoji.is_deleted = is_deleted;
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
