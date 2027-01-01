//! What may have arrived although no answer came, before everything is loaded
//! again. A snapshot does not say which batches are in it, so the server is
//! asked first. See `backend/docs/ARCHITECTURE.md`, section 64, fault b.

use std::collections::HashSet;

use inupm_protocol as wire;
use wire::{Answer, Batch, CommandId, Delivery, Epoch, Outcome};

use super::{
    Replica, Step,
    queue::{self, Entry, Progress, Unsent, UnsentPlace},
};
use crate::{Workspace, clock::real_time};

impl Replica {
    /// The only batch that can have left without an answer. It has to be sent
    /// again before a snapshot is asked for, and its answer goes to
    /// [`Self::settle_doubt`].
    pub fn in_doubt(&self) -> Option<&Batch> {
        if self.epoch.is_none() || self.settled.is_some() {
            return None;
        }
        let leaving = |it: &&Entry| Some(it.batch.id) == self.leaving && it.is_ready();
        let waits = |it: &&Entry| it.progress == Progress::Waiting;
        let leaving = self.queue.iter().filter(waits).find(leaving);
        let first = || {
            let ix = queue::first_ready(&self.queue, Entry::is_ready)?;
            Some(&self.queue[ix])
        };
        let entry = leaving.or_else(first)?;
        (entry.since <= self.saved).then_some(&entry.batch)
    }

    /// Takes in the answer about [`Self::in_doubt`], also from another history
    /// of the server. It counts for that history alone.
    pub fn settle_doubt(&mut self, root: &mut Workspace, answer: &Answer) -> Step {
        self.step(root, |this| {
            this.settled = Some((answer.id, answer.epoch));
            match answer.outcome {
                Outcome::Accepted => {
                    this.accept(answer);
                    this.rebuild();
                    Vec::new()
                }
                Outcome::Refused(refusal) => this.refuse(answer.id, refusal.reason),
            }
        })
    }

    /// Whether the server said in this very history that it has a batch.
    pub(super) fn is_settled_in(&self, id: CommandId, epoch: Epoch) -> bool {
        self.settled == Some((id, epoch))
    }
}

impl Replica {
    /// Which entries of the queue came with a delivery. The server takes all of
    /// one or nothing.
    pub(super) fn note_there(&mut self, news: &Delivery) {
        let came: HashSet<_> = news.records.iter().map(wire::Record::key).collect();
        for entry in self.queue.iter_mut().filter(|it| !it.is_there) {
            let mut commands = entry.batch.commands.iter();
            entry.is_there = commands.any(|it| {
                queue::brings(it).is_some_and(|key| came.contains(&key))
                    || queue::takes(it).is_some_and(|key| news.removed.contains(&key))
            });
        }
    }

    /// Forgets the words of tasks that somebody else took out of sight. What
    /// this person deleted here can still be shown again.
    pub(super) fn lose_tasks(&mut self, gone: impl Iterator<Item = wire::TaskId>) {
        let commands = || self.queue.iter().flat_map(|it| &it.batch.commands);
        let is_own = |id: wire::TaskId| {
            commands().any(|it| matches!(it, wire::Command::DeleteTask { task } if *task == id))
        };
        let lost: Vec<_> = gone.filter(|id| !is_own(*id)).collect();
        self.forget_tasks(&lost);
    }

    /// Forgets the words of tasks here, and on the screen with the next step.
    pub(super) fn forget_tasks(&mut self, lost: &[wire::TaskId]) {
        self.has_lost |= !lost.is_empty();
        self.bin.forget_tasks(lost);
    }

    /// Forgets the names of deleted tasks, which may be out of sight by now.
    pub(super) fn forget(&self, root: &mut Workspace) {
        if let Some(screen) = self.screen(root) {
            screen.last_names.clear();
            screen.forget_setup();
            self.forget_rules(screen);
        }
    }

    // What was not taken

    /// Words that the server did not take, the oldest first.
    pub fn unsent(&self) -> &[Unsent] {
        &self.unsent
    }

    /// Keeps words whose place went away before they became a change.
    pub fn keep_unsent(&mut self, place: UnsentPlace, text: String) -> Unsent {
        let words = Unsent {
            at: real_time(),
            place,
            text,
            files: Vec::new(),
        };
        self.revision += 1;
        self.unsent.push(words.clone());
        words
    }

    /// Hands words back to the person, who decides from here on.
    pub fn take_unsent(&mut self, ix: usize) -> Option<Unsent> {
        if ix >= self.unsent.len() {
            return None;
        }
        self.revision += 1;
        Some(self.unsent.remove(ix))
    }
}
