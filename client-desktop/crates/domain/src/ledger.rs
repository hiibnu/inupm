//! Changes that people can take back in any order, also after the same thing
//! was changed again.

use crate::codec::{Read, Reader, Stored, Writer};
#[derive(Clone, Copy, Debug)]
struct Entry<K, V> {
    of: K,
    before: V,
    after: V,
    is_undone: bool,
}

/// Every change of one kind, the oldest first.
#[derive(Clone, Debug)]
pub(crate) struct Ledger<K, V> {
    entries: Vec<Entry<K, V>>,
}

impl<K, V> Default for Ledger<K, V> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<K: Copy + PartialEq, V: Clone + PartialEq> Ledger<K, V> {
    /// Notes a change and returns its ticket.
    pub fn note(&mut self, of: K, before: V, after: V) -> usize {
        self.entries.push(Entry {
            of,
            before,
            after,
            is_undone: false,
        });
        self.entries.len() - 1
    }

    /// Whether anything about it can still be taken back.
    pub fn knows(&self, of: K) -> bool {
        self.entries.iter().any(|entry| entry.of == of)
    }

    /// Forgets what the changes of some things were about. Tickets of others
    /// keep their meaning, so the entries stay as they are.
    pub fn blur(&mut self, is_kept: impl Fn(K) -> bool, blank: &V) {
        for entry in self.entries.iter_mut().filter(|it| !is_kept(it.of)) {
            (entry.before, entry.after) = (blank.clone(), blank.clone());
            entry.is_undone = true;
        }
    }

    /// What a change was about, and what it was before.
    pub fn origin(&self, ticket: usize) -> Option<(K, V)> {
        let entry = self.entries.get(ticket)?;
        Some((entry.of, entry.before.clone()))
    }

    /// What a change made of it.
    pub fn target(&self, ticket: usize) -> Option<V> {
        self.entries.get(ticket).map(|entry| entry.after.clone())
    }

    /// Takes a change back, and tells what it had changed. That happens once.
    pub fn undo(&mut self, ticket: usize) -> Option<K> {
        let entry = self.entries.get_mut(ticket)?;
        let was_undone = std::mem::replace(&mut entry.is_undone, true);
        (!was_undone).then_some(entry.of)
    }

    /// Lets a change stand again that could not be taken back after all.
    pub fn redo(&mut self, ticket: usize) {
        if let Some(entry) = self.entries.get_mut(ticket) {
            entry.is_undone = false;
        }
    }

    /// What something should be after everything that was taken back. A newer
    /// change that still stands decides alone.
    pub fn outcome(&self, of: K) -> Option<V> {
        self.outcome_in(of, V::clone)
    }

    /// The same for one part of it, where only changes of that part count.
    pub fn outcome_in<P: PartialEq>(&self, of: K, part: impl Fn(&V) -> P) -> Option<P> {
        let entries = self.entries.iter().rev().filter(|entry| entry.of == of);
        let parts = entries.map(|it| (part(&it.before), part(&it.after), it.is_undone));
        let mut parts = parts.filter(|(before, after, _)| before != after);
        let (mut first, after, is_undone) = parts.next()?;
        if !is_undone {
            return Some(after);
        }
        for (before, after, is_undone) in parts {
            // Only a change that the next one was made on top of.
            if !is_undone || after != first {
                break;
            }
            first = before;
        }
        Some(first)
    }
}

impl<K: Stored, V: Stored> Stored for Entry<K, V> {
    fn write(&self, out: &mut Writer) {
        let Self {
            of,
            before,
            after,
            is_undone,
        } = self;
        of.write(out);
        before.write(out);
        after.write(out);
        is_undone.write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            of: K::read(from)?,
            before: V::read(from)?,
            after: V::read(from)?,
            is_undone: bool::read(from)?,
        })
    }
}

impl<K: Stored, V: Stored> Stored for Ledger<K, V> {
    fn write(&self, out: &mut Writer) {
        self.entries.write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        Vec::read(from).map(|entries| Self { entries })
    }

    fn blank() -> Option<Self> {
        Some(Self::default())
    }

    fn is_blank(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_changes_can_be_taken_back_in_either_order() {
        for newest_first in [true, false] {
            let mut ledger = Ledger::default();
            let first = ledger.note('x', 1, 2);
            let second = ledger.note('x', 2, 3);
            ledger.note('y', 8, 9);
            if newest_first {
                assert_eq!(ledger.undo(second), Some('x'));
                assert_eq!(ledger.outcome('x'), Some(2));
                assert_eq!(ledger.undo(first), Some('x'));
            } else {
                assert_eq!(ledger.undo(first), Some('x'));
                assert_eq!(ledger.outcome('x'), Some(3));
                assert_eq!(ledger.undo(second), Some('x'));
            }
            assert_eq!(ledger.outcome('x'), Some(1));
            assert_eq!(ledger.undo(first), None);
        }
    }

    #[test]
    fn a_change_made_after_an_undo_goes_back_to_its_own_start() {
        let mut ledger = Ledger::default();
        let first = ledger.note('x', 1, 2);
        ledger.undo(first);
        // Something that is not noted changed it to 5 in the meantime.
        let second = ledger.note('x', 5, 6);
        ledger.undo(second);
        assert_eq!(ledger.outcome('x'), Some(5));
    }
}
