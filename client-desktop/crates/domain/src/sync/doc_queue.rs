//! How the texts of documents wait for the server. They are long and change
//! every few seconds, so one that waits takes in the next. Section 94 of
//! `backend/docs/ARCHITECTURE.md`.

use std::collections::{HashMap, HashSet};

use inupm_protocol as wire;
use wire::{Command, DocId, DocText, GuessedKey, Record, Timestamp};

use super::{
    Replica, UnsentPlace,
    docs::{MOST_GUESSED, corrected, text_of},
    queue::{self, Entry, MOST_BYTES, Progress, Unsent},
    write::put,
};
use crate::Workspace;

/// The document whose text or place a command is about.
pub(super) fn doc_of(command: &Command) -> Option<DocId> {
    match command {
        Command::CreateDoc { id, .. } => Some(*id),
        Command::WriteDoc { doc, .. }
        | Command::DeleteDoc { doc, .. }
        | Command::RestoreDoc { doc }
        | Command::CommentDoc { doc, .. } => Some(*doc),
        _ => None,
    }
}

/// What a document says after a command that waits, and which keys in it are a
/// guess. Not of one that brings a version back, because that says which.
fn text_in(command: &mut Command) -> Option<(&mut DocText, Option<&mut Vec<GuessedKey>>)> {
    match command {
        Command::CreateDoc { text, .. } => Some((text, None)),
        Command::WriteDoc {
            to,
            guessed,
            restores: None,
            ..
        } => Some((to, Some(guessed))),
        _ => None,
    }
}

fn makes(command: &Command, id: wire::TaskId) -> bool {
    match command {
        Command::CreateTask(new) => new.id == id,
        Command::CreateTasks { tasks } => tasks.iter().any(|it| it.id == id),
        _ => false,
    }
}

/// Whether a text goes on from what someone made of `old`, by the words that
/// they added: others may have changed some of them since.
fn has_words_of(new: &DocText, made: &DocText, old: &DocText) -> bool {
    if new == made {
        return new != old;
    }
    let [new, made, old] = [new, made, old].map(|text| {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let words = [&text.title, &text.body].into_iter();
        for word in words.flat_map(|it| it.split(|it: char| !it.is_alphanumeric())) {
            *counts.entry(word).or_default() += 1;
        }
        counts
    });
    let mut added = made;
    added.retain(|word, times| !word.is_empty() && old.get(word).is_none_or(|it| *times > *it));
    // A word that the text did not have says more than one that it had.
    if added.keys().any(|it| !old.contains_key(it)) {
        added.retain(|word, _| !old.contains_key(word));
    }
    let found = added
        .iter()
        .filter(|(word, times)| new.get(*word).is_some_and(|it| it >= *times));
    found.count() * 2 > added.len()
}

impl Replica {
    /// Tells the screen whose text the server has not confirmed.
    pub(super) fn show_waiting_docs(&self, screen: &mut Workspace) -> bool {
        let commands = self.queue.iter().flat_map(|it| &it.batch.commands);
        let writes = commands.filter(|it| {
            matches!(
                it,
                Command::CreateDoc { .. } | Command::WriteDoc { .. } | Command::RestoreDoc { .. }
            )
        });
        let waiting: HashSet<_> = writes.filter_map(doc_of).map(crate::DocId::from).collect();
        let mut is_changed = false;
        for doc in &mut screen.docs {
            is_changed |= put(&mut doc.loaded.is_waiting, waiting.contains(&doc.id));
        }
        is_changed
    }

    /// Puts new texts into those that wait and never left this computer. One
    /// that goes on from something else stays apart: others wrote in between,
    /// and the server has to see what this person had. Returns whether any
    /// did.
    pub(super) fn join_texts(&mut self, commands: &mut Vec<Command>, made: Timestamp) -> bool {
        let mut is_any = false;
        let mut ix = 0;
        while let Some(command) = commands.get(ix) {
            let is_new = |it: &GuessedKey| commands.iter().any(|other| makes(other, it.task));
            if let Command::WriteDoc {
                doc,
                from,
                to,
                guessed,
                restores: None,
            } = command
                && !guessed.iter().any(is_new)
                && self.join_text(*doc, [from, to], guessed, made)
            {
                commands.remove(ix);
                is_any = true;
            } else {
                ix += 1;
            }
        }
        is_any
    }

    fn join_text(
        &mut self,
        doc: DocId,
        [from, to]: [&DocText; 2],
        guessed: &[GuessedKey],
        made: Timestamp,
    ) -> bool {
        let out = queue::maybe_out(&self.queue);
        let places = self.queue.iter().enumerate().rev().flat_map(|(ix, entry)| {
            let commands = entry.batch.commands.iter().enumerate().rev();
            commands.map(move |(nth, command)| (ix, nth, command))
        });
        // The last one about this document, and nothing that has to be there
        // for the new text may come after it.
        let mut target = None;
        for (ix, nth, command) in places {
            if doc_of(command) == Some(doc) {
                target = Some((ix, nth));
                break;
            }
            if guessed.iter().any(|it| makes(command, it.task)) {
                return false;
            }
        }
        let Some((ix, nth)) = target else {
            return false;
        };
        let entry = &mut self.queue[ix];
        let is_free = entry.progress == Progress::Waiting
            && !out.contains(&ix)
            && self.leaving != Some(entry.batch.id);
        if !is_free {
            return false;
        }
        let mut joined = entry.batch.commands.clone();
        let Some((text, keys)) = text_in(&mut joined[nth]).filter(|(text, _)| *text == from) else {
            return false;
        };
        text.clone_from(to);
        if let Some(keys) = keys {
            let new = guessed.iter().filter(|it| !keys.contains(it));
            let new: Vec<_> = new.cloned().collect();
            keys.extend(new);
            if keys.len() > MOST_GUESSED {
                return false;
            }
        } else if !guessed.is_empty() {
            return false;
        }
        if matches!(&joined[nth], Command::WriteDoc { from, to, .. } if from == to) {
            joined.remove(nth);
        }
        let size = serde_json::to_vec(&joined).map_or(usize::MAX, |it| it.len());
        if size > MOST_BYTES {
            return false;
        }
        if joined.is_empty() && entry.files.is_empty() {
            self.queue.remove(ix);
            return true;
        }
        if joined.len() == 1 {
            entry.made = made;
        }
        entry.batch.commands = joined;
        entry.since = self.revision;
        true
    }

    /// The server gave numbers to new tasks. What waits says the real keys from
    /// here on, or taking a key out of a text again would miss it.
    pub(super) fn settle_keys(&mut self) {
        let out = queue::maybe_out(&self.queue);
        for (ix, entry) in self.queue.iter_mut().enumerate() {
            let is_free = entry.progress == Progress::Waiting
                && !out.contains(&ix)
                && self.leaving != Some(entry.batch.id);
            if !is_free {
                continue;
            }
            for command in &mut entry.batch.commands {
                let Command::WriteDoc {
                    from, to, guessed, ..
                } = command
                else {
                    continue;
                };
                let real = |it: &GuessedKey| {
                    let task = self.base.tasks.get(&it.task)?;
                    let project = self.base.projects.get(&task.project)?;
                    Some(format!("{}-{}", project.prefix, task.number))
                };
                let keys = guessed.iter();
                let keys: Vec<_> = keys
                    .filter_map(|it| Some((it.key.as_str(), real(it)?)))
                    .collect();
                if keys.is_empty() {
                    continue;
                }
                for text in [from, to] {
                    text.body = corrected("", &text.body, &keys);
                }
                guessed.retain(|it| real(it).is_none());
                entry.since = self.revision;
            }
        }
    }

    /// Notes which batches about documents came with a delivery before their
    /// answer did. An answer to a comment would stand there twice, and so would
    /// a line next to one that somebody else added. Call before the copy takes
    /// the records in.
    pub(super) fn note_docs_there<'a>(&mut self, records: impl Iterator<Item = &'a Record>) {
        let (mut docs, mut comments) = (HashMap::new(), HashMap::new());
        for record in records {
            match record {
                Record::Doc(it) => _ = docs.insert(it.id, it),
                Record::DocComment(it) => _ = comments.insert(it.id, it),
                _ => {}
            }
        }
        if docs.is_empty() && comments.is_empty() {
            return;
        }
        let (base, view, me) = (&self.base, &self.view, self.me);
        let mut answered = HashSet::new();
        let mut is_there = |command: &Command| match command {
            Command::CreateDoc { id, .. } | Command::RestoreDoc { doc: id } => {
                docs.contains_key(id) && !base.docs.contains_key(id)
            }
            Command::CommentDoc { id, .. } | Command::RestoreDocComment { comment: id } => {
                comments.contains_key(id) && !base.doc_comments.contains_key(id)
            }
            Command::AnswerDocComment { comment, body } => {
                let count = |it: &wire::DocComment| {
                    let own = it.answers.iter();
                    own.filter(|it| it.author == me && it.body == *body).count()
                };
                let before = base.doc_comments.get(comment).map_or(0, |it| count(it));
                let now = comments.get(comment).map_or(0, |it| count(it));
                now > before && answered.insert(*comment)
            }
            Command::WriteDoc {
                doc,
                from,
                to,
                guessed,
                ..
            } => {
                let known = docs.get(doc).zip(base.docs.get(doc));
                known.is_some_and(|(new, old)| {
                    let (new, old) = (&new.now, text_of(&old.now));
                    let to = view.with_keys(from, to, guessed);
                    let made = crate::merge::write(from, &to, &old).text;
                    has_words_of(&text_of(new), &made, &old)
                })
            }
            _ => false,
        };
        let out = queue::maybe_out(&self.queue);
        for (ix, entry) in self.queue.iter_mut().enumerate() {
            let is_out = entry.progress != Progress::Waiting || out.contains(&ix);
            if is_out && !entry.is_there {
                entry.is_there = entry.batch.commands.iter().any(&mut is_there);
            }
        }
    }

    /// What someone typed for documents that the server did not take. Of a text
    /// only the last one, because it holds the others.
    pub(super) fn words_about_docs(&self, removed: &[Entry]) -> Vec<Unsent> {
        let mut words: Vec<Unsent> = Vec::new();
        for entry in removed {
            for command in &entry.batch.commands {
                let (place, text) = match command {
                    Command::CreateDoc { id: doc, text, .. }
                    | Command::WriteDoc { doc, to: text, .. } => {
                        let place = UnsentPlace::Doc { doc: *doc };
                        words.retain(|it| it.place != place);
                        let known = self.base.docs.get(doc);
                        if known.is_some_and(|it| text_of(&it.now) == *text) {
                            continue;
                        }
                        let text = format!("{}\n{}", text.title, text.body);
                        (place, text.trim().to_owned())
                    }
                    Command::CommentDoc { doc, body, .. } => {
                        (UnsentPlace::DocComment { doc: *doc }, body.clone())
                    }
                    Command::AnswerDocComment { comment, body } => {
                        let comment = *comment;
                        (UnsentPlace::DocAnswer { comment }, body.clone())
                    }
                    _ => continue,
                };
                if !text.is_empty() {
                    words.push(Unsent {
                        at: entry.made,
                        place,
                        text,
                        files: Vec::new(),
                    });
                }
            }
        }
        words
    }
}
