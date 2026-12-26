//! Finds what this person changed on the screen, and says it in commands. Only
//! what is named here is ever sent. What people say is in `diff_talk.rs`.

use std::collections::{HashMap, HashSet};

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{Capability, ChannelField, Command, RecordKey, TaskField, Timestamp};

use super::{bin::Bin, convert, order, uploads::Upload, view::View};
use crate::{Task, TaskId, Workspace};

/// The last change that this person made to a field of a task. Whoever goes
/// back exactly wants to take it back, not to decide again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Own {
    pub task: wire::TaskId,
    pub before: TaskField,
    pub after: TaskField,
    /// What someone else made of `before` while the change was still on its
    /// way. Whoever takes the change back gets this.
    #[serde(default)]
    pub instead: Option<TaskField>,
}

/// The same for something that is set about a channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OwnSetting {
    pub conversation: wire::ConversationId,
    pub before: ChannelField,
    pub after: ChannelField,
}

/// Older changes can still be taken back, but then nobody asks whether someone
/// else changed the same meanwhile.
pub(super) const MOST_OWN: usize = 500;

/// Collects commands, and does each one in the view at once.
pub(super) struct Diff<'a> {
    pub view: &'a mut View,
    pub bin: &'a mut Bin,
    pub own: &'a mut Vec<Own>,
    pub settings: &'a mut Vec<OwnSetting>,
    /// What the server can do.
    pub offers: &'a [Capability],
    pub made: Timestamp,
    pub commands: Vec<Command>,
    /// The files that they name and that only this computer has.
    pub files: HashMap<wire::FileId, Upload>,
}

impl Diff<'_> {
    /// Afterwards the view holds everything on the screen that can be sent.
    pub fn find(&mut self, screen: &Workspace) {
        let restored = self.new_tasks(screen);
        self.changed_tasks(screen);
        self.placed_tasks(screen, &restored);
        self.deleted_tasks(screen);
        self.talk(screen);
    }

    pub(super) fn push(&mut self, command: Command) {
        if needs(&command).any(|it| !self.offers.contains(&it)) {
            return;
        }
        let deleted = match &command {
            Command::DeleteTask { task } => Some(RecordKey::Task { id: *task }),
            Command::DeleteMessage { message } => Some(RecordKey::Message { id: *message }),
            _ => None,
        };
        if let Some(record) = deleted.and_then(|key| self.view.record(key)) {
            self.bin.put(record);
        }
        self.view.apply(&command, self.made, self.bin);
        self.commands.push(command);
    }

    // Tasks

    /// Also what returned. Tells which ones did.
    fn new_tasks(&mut self, screen: &Workspace) -> HashSet<TaskId> {
        if screen.task_order == self.view.order {
            return HashSet::new();
        }
        let mut after = None;
        let mut new = Vec::new();
        let mut returned = Vec::new();
        for id in &screen.task_order {
            if self.view.tasks.contains_key(id) {
                after = id.on_wire();
                continue;
            }
            let (Some(task), Some(wire_id)) = (screen.tasks.get(id), id.on_wire()) else {
                continue;
            };
            if self.view.lost_task(*id) || self.bin.holds(RecordKey::Task { id: wire_id }) {
                returned.push(wire_id);
            } else if let Some(task) = self.new_task(task, after) {
                new.push(Command::CreateTask(task));
                after = Some(wire_id);
            }
        }
        for command in new {
            self.push(command);
        }
        for task in &returned {
            self.push(Command::RestoreTask { task: *task });
        }
        returned.into_iter().map(Into::into).collect()
    }

    fn new_task(&self, task: &Task, after: Option<wire::TaskId>) -> Option<wire::NewTask> {
        let project = self.view.projects.get(&task.project)?;
        if project.is_archived || task.title.is_empty() {
            return None;
        }
        Some(wire::NewTask {
            id: task.id.on_wire()?,
            project: project.id,
            title: task.title.to_string(),
            description: task.description.to_string(),
            stage: task.stage.on_wire()?,
            priority: convert::wire_priority(task.priority),
            owner: task.owner.on_wire()?,
            dates: convert::wire_dates(task.dates())?,
            after,
        })
    }

    fn changed_tasks(&mut self, screen: &Workspace) {
        let mut found = Vec::new();
        for id in &self.view.order {
            let (Some(known), Some(task)) = (self.view.tasks.get(id), screen.tasks.get(id)) else {
                continue;
            };
            if *task.title != *known.title && !task.title.is_empty() {
                let value = task.title.to_string();
                found.push((known.id, TaskField::Title { value }));
            }
            if *task.description != *known.description {
                let value = task.description.to_string();
                found.push((known.id, TaskField::Description { value }));
            }
            if task.stage.0 != known.stage.get()
                && let Some(value) = task.stage.on_wire()
            {
                found.push((known.id, TaskField::Stage { value }));
            }
            if task.priority != convert::priority(known.priority) {
                let value = convert::wire_priority(task.priority);
                found.push((known.id, TaskField::Priority { value }));
            }
            if task.owner.0 != known.owner.get()
                && let Some(value) = task.owner.on_wire()
            {
                found.push((known.id, TaskField::Owner { value }));
            }
            // Compared as the screen shows them, which may be less exact.
            if task.dates() != convert::dates(known.dates)
                && let Some(value) = convert::wire_dates(task.dates())
            {
                found.push((known.id, TaskField::Dates { value }));
            }
        }
        for (task, to) in found {
            self.change(task, to);
        }
    }

    fn change(&mut self, task: wire::TaskId, mut to: TaskField) {
        let Some(before) = self.view.field(task.into(), &to) else {
            return;
        };
        let own = self
            .own
            .iter()
            .position(|own| own.task == task && own.after.is_same_field(&to));
        let own = own.map(|ix| self.own.remove(ix));
        let own = own.filter(|own| own.before == to && own.after == before);
        let goes_back = own.is_some();
        if let Some(instead) = own.and_then(|own| own.instead) {
            to = instead;
        }
        if to == before {
            return;
        }
        self.own.push(Own {
            task,
            before: before.clone(),
            after: to.clone(),
            instead: None,
        });
        let extra = self.own.len().saturating_sub(MOST_OWN);
        self.own.drain(..extra);
        self.push(Command::ChangeTask {
            task,
            to,
            only_if: goes_back.then_some(before),
        });
    }

    /// What returned goes to where the server kept its place.
    fn placed_tasks(&mut self, screen: &Workspace, returned: &HashSet<TaskId>) {
        if screen.task_order == self.view.order {
            return;
        }
        let is_there = |id: &&TaskId| screen.tasks.contains_key(id) && !returned.contains(id);
        let is_in_both = |id: &&TaskId| self.view.tasks.contains_key(id) && is_there(id);
        let now: Vec<_> = self.view.order.iter().filter(is_there).copied().collect();
        let wanted = screen.task_order.iter().filter(is_in_both);
        let wanted: Vec<_> = wanted.copied().collect();
        let has_fixed = screen.projects.iter().any(|project| project.is_archived);
        let is_fixed = |id| {
            let is_put_away = |task: &Task| screen.is_put_away(task.project);
            has_fixed && screen.tasks.get(&id).is_some_and(is_put_away)
        };
        for ix in order::moves(&now, &wanted, is_fixed) {
            let after = ix.checked_sub(1).and_then(|ix| wanted[ix].on_wire());
            if let Some(task) = wanted[ix].on_wire() {
                self.push(Command::PlaceTask { task, after });
            }
        }
    }

    fn deleted_tasks(&mut self, screen: &Workspace) {
        let tasks = self.view.order.iter();
        let gone = tasks.filter(|id| !screen.tasks.contains_key(id));
        let gone: Vec<_> = gone.filter_map(|id| id.on_wire()).collect();
        for task in gone {
            self.push(Command::DeleteTask { task });
        }
    }
}

/// What a server has to be able to do for a command. What it cannot do is put
/// back on the screen like any other mistake.
fn needs(command: &Command) -> impl Iterator<Item = Capability> + use<> {
    let has_files = match command {
        Command::SendMessage(message) => !message.files.is_empty(),
        Command::RemoveFile { .. } | Command::RestoreFile { .. } => true,
        _ => false,
    };
    let (first, second) = match command {
        Command::SendMessage(message) => (
            message.thread.map(|_| Capability::Threads),
            message.forwards.map(|_| Capability::Forwarding),
        ),
        Command::CreateChannel(_) | Command::ChangeChannel { .. } | Command::SetManager { .. } => {
            (Some(Capability::Channels), None)
        }
        Command::StartChat { .. } => (Some(Capability::DirectMessages), None),
        Command::React { .. } => (Some(Capability::Reactions), None),
        Command::PinMessage { .. }
        | Command::UnpinMessage { .. }
        | Command::SaveMessage { .. }
        | Command::UnsaveMessage { .. } => (Some(Capability::Pins), None),
        Command::MarkThreadRead { .. } | Command::FollowThread { .. } => {
            (Some(Capability::Threads), None)
        }
        _ => (None, None),
    };
    let third = has_files.then_some(Capability::Files);
    first.into_iter().chain(second).chain(third)
}
