//! Drafts on their way to the server and back. They go by the clock and not
//! with every key, and nothing here may take a word from somebody who writes.
//! See `backend/docs/ARCHITECTURE.md`, section 61.

use std::collections::HashMap;

use inupm_protocol as wire;
use wire::{Command, DraftPlace, Seq, Timestamp};

use super::{
    Replica, convert_own,
    queue::{self, Entry, Progress, Unsent, UnsentPlace},
    view::View,
};
use crate::{Moment, OtherWords, Workspace, shared_drafts::DraftMark};

#[derive(Clone, Debug, Default)]
pub(super) struct Drafts {
    /// Which words of the server those on this device go back to.
    pub versions: HashMap<DraftPlace, Seq>,
    /// Where the server did not take the words, until the screen knows.
    refused: Vec<DraftPlace>,
    /// Words in the queue changed without a new entry.
    pub is_redrawn: bool,
}

fn draft_in(command: &Command) -> Option<(DraftPlace, &str)> {
    match command {
        Command::SetDraft { place, text, .. } => Some((*place, text)),
        _ => None,
    }
}

fn holds(entry: &Entry, place: DraftPlace) -> bool {
    let mut drafts = entry.batch.commands.iter().filter_map(draft_in);
    drafts.any(|(it, _)| it == place)
}

/// Where the words of a command stood before it was sent.
fn sent_from(command: &Command) -> Option<DraftPlace> {
    let message = match command {
        Command::SendMessage(message) => message,
        Command::Schedule(new) => &new.message,
        Command::AddComment(new) => return Some(DraftPlace::Task { id: new.task }),
        _ => return None,
    };
    Some(match message.thread {
        Some(id) => DraftPlace::Thread { id },
        None => DraftPlace::Conversation {
            id: message.conversation,
        },
    })
}

impl Replica {
    /// Puts the drafts that are due among the commands, and what was sent away
    /// right behind its message. Returns the others, each of which goes alone.
    pub(super) fn take_drafts(
        &mut self,
        screen: &mut Workspace,
        commands: &mut Vec<Command>,
    ) -> Vec<Command> {
        if !screen.shares_drafts() {
            return Vec::new();
        }
        let sent: Vec<_> = commands.iter().filter_map(sent_from).collect();
        let words = |screen: &Workspace, mark: &DraftMark| {
            let draft = screen.draft(mark.place);
            draft.map_or_default(|it| match it.text.trim() {
                "" => String::new(),
                _ => it.text.to_string(),
            })
        };
        let marks = std::mem::take(&mut screen.draft_marks);
        let mut alone = Vec::new();
        for mark in marks {
            let Some(place) = mark.place.on_wire() else {
                continue;
            };
            let text = words(screen, &mark);
            let is_sent = text.is_empty() && sent.contains(&place);
            if !is_sent && (!mark.is_due || mark.is_refused) {
                screen.draft_marks.push(mark);
                continue;
            }
            let written_at = Timestamp::from_unix_millis(mark.written);
            let Some(command) = self.set_draft(place, text, written_at) else {
                continue;
            };
            let after = commands.iter().rposition(|it| sent_from(it) == Some(place));
            match after.filter(|_| is_sent) {
                Some(ix) => commands.insert(ix + 1, command),
                None => alone.push(command),
            }
        }
        self.note_over(screen);
        alone
    }

    /// Of one that has not left yet only the words change. Nothing if there is
    /// nothing to say.
    fn set_draft(
        &mut self,
        place: DraftPlace,
        text: String,
        written_at: Timestamp,
    ) -> Option<Command> {
        let out = queue::maybe_out(&self.queue);
        let last = self.queue.iter().rposition(|it| holds(it, place));
        let mut over = self.drafts.versions.get(&place).copied();
        let mut is_pending = false;
        if let Some(ix) = last {
            let entry = &mut self.queue[ix];
            let is_free = entry.progress == Progress::Waiting
                // Nothing leaves before it is on the disk.
                && (entry.since > self.saved || !out.contains(&Some(ix)))
                && Some(entry.batch.id) != self.leaving;
            match entry.batch.commands.as_mut_slice() {
                [
                    Command::SetDraft {
                        text: known,
                        written_at: at,
                        over: before,
                        ..
                    },
                ] if is_free => {
                    self.revision += 1;
                    if !text.is_empty() {
                        (*known, *at) = (text, written_at);
                        entry.since = self.revision;
                        // If the old words left after all, before the server
                        // had another history, they are not these.
                        entry.batch.id = self.names.next();
                        self.drafts.is_redrawn = true;
                        return None;
                    }
                    over = *before;
                    self.queue.remove(ix);
                    self.drafts.is_redrawn = true;
                    is_pending = self.queue[..ix].iter().any(|it| holds(it, place));
                }
                _ => {
                    // The answer says what it is called.
                    over = match entry.progress {
                        Progress::Accepted { seq } => Some(seq),
                        Progress::Waiting => None,
                    };
                    is_pending = true;
                }
            }
        }
        if !is_pending {
            let known = self.base.personal.drafts.get(&place);
            let is_there = known.is_some_and(|it| it.text == text && over == Some(it.version));
            if is_there || text.is_empty() && over.is_none() {
                return None;
            }
        }
        Some(Command::SetDraft {
            place,
            text,
            written_at,
            over,
        })
    }

    /// The server took a batch: its words have a version now, and whatever was
    /// written on top of them names it.
    pub(super) fn note_versions(&mut self, ix: usize, seq: Seq) {
        let commands = self.queue[ix].batch.commands.iter();
        let set = commands.filter_map(draft_in);
        let set: Vec<_> = set.map(|(place, text)| (place, text.is_empty())).collect();
        for (place, is_empty) in set {
            if is_empty {
                self.drafts.versions.remove(&place);
            } else {
                self.drafts.versions.insert(place, seq);
            }
            self.write_over(ix + 1, place, Some(seq));
        }
    }

    /// Lets the next words for a place in the queue replace these.
    fn write_over(&mut self, from: usize, place: DraftPlace, version: Option<Seq>) {
        let revision = self.revision;
        let mut later = self.queue.iter_mut().skip(from);
        let Some(entry) = later.find(|it| holds(it, place)) else {
            return;
        };
        for command in &mut entry.batch.commands {
            if let Command::SetDraft {
                place: of, over, ..
            } = command
                && *of == place
            {
                *over = version;
                entry.since = revision;
            }
        }
    }

    /// Batches that were taken out of the queue: words stay on this device, and
    /// what waited for their version gets that of the words below.
    pub(super) fn keep_drafts(&mut self, removed: &[Entry], from: usize) {
        let commands = removed.iter().flat_map(|it| &it.batch.commands);
        let mut set: Vec<(DraftPlace, bool, Option<Seq>)> = Vec::new();
        for command in commands {
            if let Command::SetDraft {
                place, text, over, ..
            } = command
                && set.iter().all(|it| it.0 != *place)
            {
                set.push((*place, text.is_empty(), *over));
            }
        }
        for (place, is_empty, over) in set {
            self.write_over(from, place, over);
            if let Some(over) = over {
                self.drafts.versions.insert(place, over);
            }
            if !is_empty {
                self.drafts.refused.push(place);
            }
        }
    }

    /// Before entries go that the copy holds by now. The server keeps the old
    /// version of words that it had already.
    pub(super) fn settle_versions(&mut self) {
        for entry in &self.queue {
            let Progress::Accepted { seq } = entry.progress else {
                continue;
            };
            if seq > self.cursor {
                continue;
            }
            for (place, text) in entry.batch.commands.iter().filter_map(draft_in) {
                let known = self.base.personal.drafts.get(&place);
                let is_last = self.drafts.versions.get(&place) == Some(&seq);
                if let Some(known) = known.filter(|it| is_last && it.text == text) {
                    self.drafts.versions.insert(place, known.version);
                }
            }
        }
    }

    /// The file of the screen may be older than what went into the queue.
    pub(super) fn drop_old_marks(&mut self, screen: &mut Workspace) {
        let mut marks = std::mem::take(&mut screen.draft_marks);
        marks.retain(|mark| {
            let text = screen.draft(mark.place).map_or("", |it| &*it.text);
            let mut commands = self.queue.iter().flat_map(|it| &it.batch.commands);
            !commands.any(|it| match it {
                Command::SetDraft {
                    place,
                    text: queued,
                    written_at,
                    ..
                } if Some(*place) == mark.place.on_wire() => {
                    let at = written_at.unix_millis();
                    at > mark.written || at == mark.written && *queued == *text
                }
                _ => false,
            })
        });
        for mark in &marks {
            let Some(place) = mark.place.on_wire() else {
                continue;
            };
            // This copy may know words that whoever wrote these never saw.
            match mark.over {
                Some(version) => self.drafts.versions.insert(place, Seq(version)),
                None => self.drafts.versions.remove(&place),
            };
        }
        screen.draft_marks = marks;
    }

    fn note_over(&self, screen: &mut Workspace) {
        for mark in &mut screen.draft_marks {
            let place = mark.place.on_wire();
            let version = place.and_then(|it| self.drafts.versions.get(&it));
            mark.over = version.map(|it| it.0);
        }
    }

    /// Whatever nobody wrote in on this device goes back to what the server has.
    fn follow_versions(&mut self, screen: &Workspace) {
        let marks = screen.draft_marks.iter();
        let marks: Vec<_> = marks.filter_map(|it| it.place.on_wire()).collect();
        let is_free = |place: DraftPlace| {
            !marks.contains(&place) && !self.queue.iter().any(|it| holds(it, place))
        };
        let drafts = &self.base.personal.drafts;
        let mut versions = self.drafts.versions.clone();
        versions.retain(|place, _| drafts.contains_key(place) || !is_free(*place));
        for (place, draft) in drafts {
            if is_free(*place) {
                versions.insert(*place, draft.version);
            }
        }
        self.drafts.versions = versions;
    }

    /// Words that the server has after all are not on this device alone.
    fn forget_known_refusals(&self, screen: &mut Workspace) {
        let mut marks = std::mem::take(&mut screen.draft_marks);
        marks.retain(|mark| {
            let place = mark.place.on_wire();
            let known = place.and_then(|it| self.base.personal.drafts.get(&it));
            let here = screen.draft(mark.place).map(|it| &*it.text);
            !mark.is_refused || known.is_none_or(|it| Some(&*it.text) != here)
        });
        screen.draft_marks = marks;
    }

    /// Shows the drafts, but never in a place where somebody writes.
    pub(super) fn show_drafts(&mut self, screen: &mut Workspace) -> bool {
        for refused in std::mem::take(&mut self.drafts.refused) {
            let of = |place: crate::DraftPlace| place.on_wire() == Some(refused);
            if screen.draft_marks.iter().any(|it| of(it.place)) {
                continue;
            }
            let Some(draft) = screen.drafts.iter().find(|it| of(it.place)) else {
                continue;
            };
            let place = draft.place;
            screen.note_draft(place, false);
            if let Some(mark) = screen.draft_marks.last_mut() {
                mark.is_refused = true;
            }
        }
        if !screen.shares_drafts() {
            return false;
        }
        self.forget_known_refusals(screen);
        self.follow_versions(screen);
        self.note_over(screen);
        write_drafts(screen, &self.view) | write_others(screen, &self.view)
    }
}

/// Drafts in what these entries would have made. No page could show them.
pub(super) fn words_below(removed: &[Entry]) -> Vec<Unsent> {
    let commands = || removed.iter().flat_map(|it| &it.batch.commands);
    let place_of = |place| {
        commands().find_map(|made| match (made, place) {
            (Command::SendMessage(it), DraftPlace::Thread { id }) if it.id == id => {
                Some(UnsentPlace::Reply {
                    conversation: it.conversation,
                    thread: id,
                })
            }
            (Command::PlanMeeting(it), DraftPlace::Thread { id }) if it.id == id => {
                Some(UnsentPlace::Reply {
                    conversation: it.conversation,
                    thread: id,
                })
            }
            (Command::AskApproval(it), DraftPlace::Thread { id }) => {
                let card = it.card.filter(|it| it.id == id)?;
                Some(UnsentPlace::Reply {
                    conversation: card.conversation,
                    thread: id,
                })
            }
            (Command::CreateChannel(it), DraftPlace::Conversation { id }) if it.id == id => {
                Some(UnsentPlace::Message { conversation: id })
            }
            (Command::StartChat { id: it, .. }, DraftPlace::Conversation { id }) if *it == id => {
                Some(UnsentPlace::Message { conversation: id })
            }
            (Command::CreateTask(it), DraftPlace::Task { id }) if it.id == id => {
                Some(UnsentPlace::Comment { task: id })
            }
            (Command::CreateTasks { tasks }, DraftPlace::Task { id })
                if tasks.iter().any(|it| it.id == id) =>
            {
                Some(UnsentPlace::Comment { task: id })
            }
            _ => None,
        })
    };
    let drafts = commands().filter_map(|it| match it {
        Command::SetDraft {
            place,
            text,
            written_at,
            ..
        } if !text.is_empty() => Some(Unsent {
            at: *written_at,
            place: place_of(*place)?,
            text: text.clone(),
            files: Vec::new(),
        }),
        _ => None,
    });
    drafts.collect()
}

/// The place as the screen names it. The conversation of a thread that is not
/// here may still stand with its draft.
fn place_on(screen: &Workspace, draft: &wire::Draft, view: &View) -> Option<crate::DraftPlace> {
    let mut known = screen.drafts.iter().map(|it| it.place);
    let known = known.find(|it| it.on_wire() == Some(draft.place));
    known.or_else(|| {
        let chat = draft.conversation.or_else(|| match draft.place {
            DraftPlace::Thread { id } => Some(view.line(id.into())?.record.conversation),
            _ => None,
        });
        convert_own::draft_place(draft.place, chat.map(|it| view.chat_id(it)))
    })
}

fn write_drafts(screen: &mut Workspace, view: &View) -> bool {
    let mut is_changed = false;
    let is_marked = |screen: &Workspace, place: DraftPlace| {
        let mut marks = screen.draft_marks.iter();
        marks.any(|it| it.place.on_wire() == Some(place))
    };
    let known = &view.personal.drafts;
    let gone = screen.drafts.iter().filter(|it| {
        let place = it.place.on_wire();
        place.is_some_and(|place| !known.contains_key(&place) && !is_marked(screen, place))
    });
    let gone: Vec<_> = gone.map(|it| it.place).collect();
    for place in gone {
        is_changed |= screen.show_draft(place, "", None);
    }
    for draft in known.values() {
        if is_marked(screen, draft.place) {
            continue;
        }
        if let Some(place) = place_on(screen, draft, view) {
            let at = Moment::of(draft.written_at, screen.utc_offset);
            is_changed |= screen.show_draft(place, &draft.text, Some(at));
        }
    }
    if is_changed {
        screen.drafts.sort_by_key(|it| it.at);
    }
    is_changed
}

fn write_others(screen: &mut Workspace, view: &View) -> bool {
    let mut others = Vec::new();
    for draft in view.personal.drafts.values() {
        let Some(place) = place_on(screen, draft, view).filter(|_| !draft.others.is_empty()) else {
            continue;
        };
        others.extend(draft.others.iter().map(|it| OtherWords {
            place,
            version: it.version.0,
            text: it.text.as_str().into(),
        }));
    }
    let is_changed = screen.other_words != others;
    screen.other_words = others;
    is_changed
}
