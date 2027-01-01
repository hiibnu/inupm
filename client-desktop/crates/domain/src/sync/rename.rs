//! Lets everything in the queue mean something else that somebody else made
//! first.

use std::collections::HashSet;

use inupm_protocol as wire;
use wire::{Command, ConversationId};

use super::{
    queue::{Entry, chat_of},
    rules::{Name, turn_name},
};

/// Lets everything that waits mean another conversation, and marks what
/// changed with `revision`. The command that starts the conversation keeps
/// its own name for it.
pub(super) fn rename(queue: &mut [Entry], from: ConversationId, to: ConversationId, revision: u64) {
    for entry in queue {
        for command in &mut entry.batch.commands {
            if let Some(chat) = chat_of(command).filter(|chat| **chat == from) {
                *chat = to;
                entry.since = revision;
            }
            let mut turn = |it: &mut ConversationId| {
                if *it == from {
                    *it = to;
                    entry.since = revision;
                }
            };
            match command {
                Command::OrderRows { rows } => turn_rows(rows, &mut turn),
                Command::TakeOver(kept) => {
                    let choices = kept.choices.iter_mut();
                    choices.for_each(|it| turn(&mut it.conversation));
                    turn_rows(&mut kept.settings.rows, &mut turn);
                }
                command => {
                    if turn_name(command, Name::Chat(from), Name::Chat(to)) {
                        entry.since = revision;
                    }
                }
            }
        }
    }
}

/// None may be named twice.
fn turn_rows(rows: &mut Vec<ConversationId>, turn: &mut impl FnMut(&mut ConversationId)) {
    rows.iter_mut().for_each(turn);
    let mut seen = HashSet::new();
    rows.retain(|it| seen.insert(*it));
}

/// The same for a section. The command that makes it keeps its own name for it.
pub(super) fn rename_section(
    queue: &mut Vec<Entry>,
    from: wire::SectionId,
    to: wire::SectionId,
    revision: u64,
) {
    for entry in queue.iter_mut() {
        let mut is_changed = false;
        let mut turn = |it: &mut wire::SectionId| {
            if *it == from {
                *it = to;
                is_changed = true;
            }
        };
        entry.batch.commands.retain_mut(|command| {
            match command {
                Command::PutInSection { section, .. } => section.iter_mut().for_each(&mut turn),
                Command::RenameSection { section, .. }
                | Command::DeleteSection { section }
                | Command::RestoreSection { section }
                | Command::SortShelf {
                    shelf: wire::Shelf::Section { id: section },
                    ..
                } => turn(section),
                Command::PlaceSection { section, after } => {
                    turn(section);
                    after.iter_mut().for_each(&mut turn);
                    return *after != Some(*section);
                }
                _ => {}
            }
            true
        });
        if is_changed {
            entry.since = revision;
        }
    }
    queue.retain(|entry| !entry.batch.commands.is_empty());
}

/// Lets everything that waits mean another tag. The command that makes it keeps
/// its own name for it.
pub(super) fn rename_tag(
    queue: &mut Vec<Entry>,
    from: wire::TagId,
    to: wire::TagId,
    revision: u64,
) {
    for entry in queue.iter_mut() {
        let mut is_changed = false;
        let mut is_plan_changed = false;
        let mut turn = |it: &mut wire::TagId| {
            if *it == from {
                *it = to;
                is_changed = true;
            }
        };
        entry.batch.commands.retain_mut(|command| {
            match command {
                Command::ChangeTag { tag, .. } | Command::DeleteTag { tag } => turn(tag),
                Command::MergeTag { tag, into } => {
                    turn(tag);
                    turn(into);
                    // Both have become one, which is what someone wanted.
                    return tag != into;
                }
                Command::RestoreTag { tag, from } => {
                    turn(tag);
                    from.iter_mut().for_each(&mut turn);
                }
                Command::TagTask { tag, before, .. } => {
                    turn(tag);
                    before.iter_mut().for_each(&mut turn);
                    before.take_if(|it| it == tag);
                }
                Command::CreateTask(task) => turn_tags(task, &mut turn),
                Command::CreateTasks { tasks } => {
                    for task in tasks {
                        turn_tags(task, &mut turn);
                    }
                }
                command => {
                    is_plan_changed |= turn_name(command, Name::Tag(from), Name::Tag(to));
                }
            }
            true
        });
        if is_changed || is_plan_changed {
            entry.since = revision;
        }
    }
    queue.retain(|entry| !entry.batch.commands.is_empty());
}

fn turn_tags(task: &mut wire::NewTask, turn: &mut impl FnMut(&mut wire::TagId)) {
    let tags = &mut task.details.tags;
    tags.iter_mut().for_each(&mut *turn);
    let mut seen = HashSet::new();
    tags.retain(|it| seen.insert(*it));
}
