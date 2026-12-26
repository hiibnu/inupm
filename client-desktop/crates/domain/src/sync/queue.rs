//! What this person did and the copy of the server does not hold yet, in one
//! order for everything.

use std::collections::{HashMap, HashSet};

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{Batch, Command, CommandId, RefusalReason, Seq, TaskField, TaskId, Timestamp, limits};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum Progress {
    /// Only the first one of these may have left this computer.
    Waiting,
    /// The server has it, but the cursor is not there yet.
    Accepted { seq: Seq },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub batch: Batch,
    pub made: Timestamp,
    #[serde(flatten)]
    pub progress: Progress,
    /// The revision of the copy that holds it as it is now.
    #[serde(skip)]
    pub since: u64,
}

/// Something that the server did not take. All of it is gone from the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub reason: RefusalReason,
    /// The refused batch, and the later ones that made no sense without it.
    pub batches: Vec<Batch>,
}

impl Refused {
    /// Whether there is anything to tell. That a read mark did not move is
    /// nobody's concern.
    pub fn is_worth_telling(&self) -> bool {
        let mut commands = self.batches.iter().flat_map(|batch| &batch.commands);
        commands.any(|command| !matches!(command, Command::MarkRead { .. }))
    }
}

/// Words of the person that the server did not take. They stay until the person
/// lets go of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsent {
    pub at: Timestamp,
    pub place: UnsentPlace,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum UnsentPlace {
    Message {
        conversation: wire::ConversationId,
    },
    /// Another text for a message.
    Edit {
        message: wire::MessageId,
    },
    /// The title of a new task.
    NewTask {
        project: wire::ProjectId,
    },
    Title {
        task: TaskId,
    },
    Description {
        task: TaskId,
    },
    #[serde(other)]
    Unknown,
}

impl Entry {
    /// Everything that someone typed for it.
    pub fn texts(&self) -> Vec<Unsent> {
        let mut texts = Vec::new();
        let mut keep = |place, text: &String| {
            if !text.is_empty() {
                texts.push(Unsent {
                    at: self.made,
                    place,
                    text: text.clone(),
                });
            }
        };
        for command in &self.batch.commands {
            match command {
                Command::SendMessage {
                    conversation, body, ..
                } => {
                    let conversation = *conversation;
                    keep(UnsentPlace::Message { conversation }, body);
                }
                Command::EditMessage { message, body } => {
                    keep(UnsentPlace::Edit { message: *message }, body);
                }
                Command::CreateTask(task) => {
                    let project = task.project;
                    keep(UnsentPlace::NewTask { project }, &task.title);
                    keep(
                        UnsentPlace::Description { task: task.id },
                        &task.description,
                    );
                }
                Command::ChangeTask { task, to, .. } => match to {
                    TaskField::Title { value } => keep(UnsentPlace::Title { task: *task }, value),
                    TaskField::Description { value } => {
                        keep(UnsentPlace::Description { task: *task }, value);
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        texts
    }
}

/// Takes a refused entry out together with every later one that is about
/// something it made. None of those ever left this computer, so what only
/// stands next to such a task gets the place above it instead. Returns the
/// removed ones and marks the changed ones with `revision`.
pub(super) fn take_out(queue: &mut Vec<Entry>, ix: usize, revision: u64) -> Vec<Entry> {
    let mut tasks: HashMap<TaskId, Option<TaskId>> = HashMap::new();
    let mut messages = HashSet::new();
    let mut removed = Vec::new();
    let later = queue.split_off(ix);
    for mut entry in later {
        let is_about = |command: &Command| match command {
            Command::EditMessage { message, .. }
            | Command::DeleteMessage { message }
            | Command::RestoreMessage { message } => messages.contains(message),
            Command::ChangeTask { task, .. }
            | Command::PlaceTask { task, .. }
            | Command::DeleteTask { task }
            | Command::RestoreTask { task } => tasks.contains_key(task),
            _ => false,
        };
        if removed.is_empty() || entry.batch.commands.iter().any(is_about) {
            for command in &entry.batch.commands {
                match command {
                    Command::SendMessage { id, .. } => _ = messages.insert(*id),
                    Command::CreateTask(task) => _ = tasks.insert(task.id, task.after),
                    _ => {}
                }
            }
            removed.push(entry);
            continue;
        }
        let mut is_changed = false;
        let mut above = |after: &mut Option<TaskId>| {
            // A task only ever follows one that was there before.
            while let Some(place) = after.and_then(|id| tasks.get(&id)) {
                *after = *place;
                is_changed = true;
            }
        };
        entry.batch.commands.retain_mut(|command| match command {
            Command::CreateTask(task) => {
                above(&mut task.after);
                true
            }
            Command::PlaceTask { task, after } => {
                above(after);
                *after != Some(*task)
            }
            _ => true,
        });
        if is_changed {
            entry.since = revision;
        }
        if !entry.batch.commands.is_empty() {
            queue.push(entry);
        }
    }
    removed
}

/// Every change of a field of a task, in order.
pub(super) fn changes(queue: &[Entry]) -> impl Iterator<Item = (TaskId, &TaskField)> {
    let commands = queue.iter().flat_map(|entry| &entry.batch.commands);
    commands.filter_map(|command| match command {
        Command::ChangeTask { task, to, .. } => Some((*task, to)),
        _ => None,
    })
}

/// Lets whatever goes back to `old` in the queue go back to `new`, and marks it
/// with `revision`. Returns whether anything does. The first batch that waits
/// may have left already and stays as it is.
pub(super) fn rebase(
    queue: &mut [Entry],
    id: TaskId,
    old: &TaskField,
    new: &TaskField,
    revision: u64,
) -> bool {
    let waiting = queue
        .iter_mut()
        .filter(|entry| entry.progress == Progress::Waiting);
    let mut is_any = false;
    for entry in waiting.skip(1) {
        for command in &mut entry.batch.commands {
            let Command::ChangeTask {
                task,
                to,
                only_if: Some(only_if),
            } = command
            else {
                continue;
            };
            if *task != id {
                continue;
            }
            for value in [to, only_if] {
                if value == old {
                    value.clone_from(new);
                    entry.since = revision;
                    is_any = true;
                }
            }
        }
    }
    is_any
}

/// Cuts commands into pieces that the server takes, in the same order.
pub(super) fn pieces(commands: Vec<Command>) -> Vec<Vec<Command>> {
    // Leaves room for the ID and the brackets.
    const MOST_BYTES: usize = limits::BATCH_BYTES - 1024;
    let mut pieces: Vec<Vec<Command>> = Vec::new();
    let mut bytes = 0;
    for command in commands {
        // Nothing here can fail to become JSON, but then it goes alone.
        let size = serde_json::to_vec(&command).map_or(MOST_BYTES, |it| it.len() + 1);
        let has_room = |piece: &&mut Vec<_>| {
            piece.len() < limits::BATCH_COMMANDS && bytes + size <= MOST_BYTES
        };
        if let Some(piece) = pieces.last_mut().filter(has_room) {
            bytes += size;
            piece.push(command);
        } else {
            bytes = size;
            pieces.push(vec![command]);
        }
    }
    pieces
}

/// The IDs of batches. They begin at random bits from the system that no other
/// start of any device has, and count on from there.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Names(pub u128);

impl Names {
    pub fn next(&mut self) -> CommandId {
        self.0 = self.0.wrapping_add(1);
        CommandId::from_bytes(self.0.to_be_bytes())
    }
}
