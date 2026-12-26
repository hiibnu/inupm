//! Finds what this person changed on the screen, and says it in commands. Only
//! what is named here is ever sent.

use std::collections::{HashMap, HashSet};

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{Command, RecordKey, TaskField, Timestamp, limits};

use super::{bin::Bin, convert, order, view::View};
use crate::{Conversation, Message, MessageId, Task, TaskId, Workspace};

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

/// Older changes can still be taken back, but then nobody asks whether someone
/// else changed the same meanwhile.
const MOST_OWN: usize = 500;

/// Collects commands, and does each one in the view at once.
pub(super) struct Diff<'a> {
    pub view: &'a mut View,
    pub bin: &'a mut Bin,
    pub own: &'a mut Vec<Own>,
    pub made: Timestamp,
    pub commands: Vec<Command>,
}

impl Diff<'_> {
    /// Afterwards the view holds everything on the screen that can be sent.
    pub fn find(&mut self, screen: &Workspace) {
        let restored = self.new_tasks(screen);
        self.changed_tasks(screen);
        self.placed_tasks(screen, &restored);
        self.deleted_tasks(screen);
        for chat in &screen.conversations {
            self.messages(chat);
        }
        for chat in &screen.conversations {
            self.read_mark(chat);
        }
        for chat in &screen.conversations {
            self.members(chat);
        }
    }

    fn push(&mut self, command: Command) {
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

    // Conversations

    fn messages(&mut self, screen: &Conversation) {
        let Some(chat) = self.view.chats.get(&screen.id) else {
            return;
        };
        let me = self.view.me;
        let mut known = chat.lines.iter().filter(|line| line.is_shown()).peekable();
        let mut there = screen.messages.iter().peekable();
        let mut edits = Vec::new();
        let mut compare = |line: &super::view::Line, message: &Message| {
            let is_own = message.author == me && line.record.author.get() == me.0;
            if let Some(body) = line.body()
                && *message.body != **body
                && is_own
                && message.event.is_none()
                && !message.body.is_empty()
            {
                edits.push((line.record.id, message.body.to_string()));
            }
        };
        // Nearly always both are the same, except for something at the end.
        while let (Some(line), Some(message)) = (known.peek(), there.peek()) {
            if line.id != message.id || message.is_deleted {
                break;
            }
            compare(line, message);
            known.next();
            there.next();
        }
        let mut rest: HashMap<MessageId, &Message> = HashMap::new();
        let mut new = Vec::new();
        for message in there.filter(|it| !it.is_deleted) {
            rest.insert(message.id, message);
            new.push(message);
        }
        let mut gone = Vec::new();
        let mut kept = HashSet::new();
        for line in known {
            if let Some(message) = rest.get(&line.id) {
                kept.insert(line.id);
                compare(line, message);
            } else if line.body().is_some() && line.record.author.get() == me.0 {
                gone.push(line.record.id);
            }
        }
        new.retain(|message| !kept.contains(&message.id));

        let conversation = chat.about.id;
        let mut commands = Vec::new();
        for message in new {
            let is_mine = message.author == me && message.event.is_none();
            // What a message brings along has no server yet.
            let is_plain = !message.brings_something() && !message.body.is_empty();
            let Some(id) = message.id.on_wire().filter(|_| is_mine && is_plain) else {
                continue;
            };
            let is_known = self.bin.holds(RecordKey::Message { id });
            commands.push(if is_known || self.view.lost_message(message.id) {
                Command::RestoreMessage { message: id }
            } else {
                Command::SendMessage {
                    id,
                    conversation,
                    body: message.body.to_string(),
                }
            });
        }
        let edits = edits.into_iter();
        commands.extend(edits.map(|(message, body)| Command::EditMessage { message, body }));
        let gone = gone.into_iter();
        commands.extend(gone.map(|message| Command::DeleteMessage { message }));
        for command in commands {
            self.push(command);
        }
    }

    /// The person saw everything that is here now.
    fn read_mark(&mut self, screen: &Conversation) {
        if screen.first_unread.is_some() || screen.mine.is_kept_unread {
            return;
        }
        let me = self.view.me;
        let chat = self.view.chats.get(&screen.id);
        let Some(chat) = chat.filter(|chat| chat.first_unread(me).is_some()) else {
            return;
        };
        let command = Command::MarkRead {
            conversation: chat.about.id,
            seen: wire::Position(chat.last_position()),
        };
        self.push(command);
    }

    fn members(&mut self, screen: &Conversation) {
        let Some(chat) = self.view.chats.get(&screen.id) else {
            return;
        };
        if convert::are_same(&screen.members, &chat.about.members) {
            return;
        }
        let me = self.view.me;
        let conversation = chat.about.id;
        let new = screen.members.iter().filter(|id| !chat.has(**id));
        let (own, others): (Vec<_>, Vec<_>) = new
            .filter_map(|id| id.on_wire())
            .partition(|id| id.get() == me.0);
        let gone = chat.about.members.iter().copied();
        let gone = gone.filter(|id| !screen.members.contains(&(*id).into()));
        let mut gone: Vec<_> = gone.collect();
        // Whoever left can take nobody else out.
        gone.sort_by_key(|id| id.get() == me.0);
        let own = own.chunks(limits::ADDED_MEMBERS);
        for members in own.chain(others.chunks(limits::ADDED_MEMBERS)) {
            self.push(Command::AddToChannel {
                conversation,
                members: members.to_vec(),
            });
        }
        for member in gone {
            self.push(Command::RemoveFromChannel {
                conversation,
                member,
            });
        }
    }
}
