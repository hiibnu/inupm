//! Tasks that have to do with each other, and tasks that wait for others.

use crate::codec::{Read, Reader, Stored, Writer, stored};
use crate::{ChangeKind, Query, Task, TaskId, TaskStatus, Workspace};

/// What another task is to this one. The other task sees the opposite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Relation {
    BlockedBy,
    Blocks,
    Related,
}

impl Relation {
    pub const ALL: [Self; 3] = [Self::BlockedBy, Self::Blocks, Self::Related];

    pub fn opposite(self) -> Self {
        match self {
            Self::BlockedBy => Self::Blocks,
            Self::Blocks => Self::BlockedBy,
            Self::Related => Self::Related,
        }
    }
}

/// Two tasks in a fixed order, so they have one relation at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pair(TaskId, TaskId);

/// What the second task of a pair is to the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bond {
    pair: Pair,
    relation: Relation,
}

impl Bond {
    /// `relation` is what `other` is to `task`.
    pub(crate) fn between(task: TaskId, other: TaskId, relation: Relation) -> Self {
        let is_ordered = task < other;
        Self {
            pair: pair(task, other, None).0,
            relation: if is_ordered {
                relation
            } else {
                relation.opposite()
            },
        }
    }

    /// The one with the lower ID, the other, and what the other is to it.
    pub(crate) fn parts(self) -> (TaskId, TaskId, Relation) {
        let Pair(first, second) = self.pair;
        (first, second, self.relation)
    }

    /// The other task and what it is, seen from one of the two.
    fn seen_from(self, id: TaskId) -> Option<(Relation, TaskId)> {
        let Pair(first, second) = self.pair;
        if id == first {
            Some((self.relation, second))
        } else if id == second {
            Some((self.relation.opposite(), first))
        } else {
            None
        }
    }
}

/// Orders two tasks, and turns a relation around with them.
fn pair(id: TaskId, other: TaskId, to: Option<Relation>) -> (Pair, Option<Relation>) {
    if id < other {
        (Pair(id, other), to)
    } else {
        (Pair(other, id), to.map(Relation::opposite))
    }
}

/// A change that [`Workspace::undo_relation`] takes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelationChange {
    ticket: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationProblem {
    /// Both tasks would wait for each other, directly or through others.
    Circle,
    /// It is like that already, or one of the tasks is gone or archived.
    Nothing,
}

impl Workspace {
    /// The tasks that have to do with this one: first what it waits for, then
    /// what waits for it, then the rest. Leaves out deleted ones.
    pub fn relations(&self, id: TaskId) -> Vec<(Relation, &Task)> {
        let mut found: Vec<_> = self
            .known_relations(id)
            .filter_map(|(relation, other)| Some((relation, self.task(other)?)))
            .collect();
        found.sort_by_key(|(relation, _)| *relation);
        found
    }

    pub fn relation(&self, id: TaskId, other: TaskId) -> Option<Relation> {
        let mut related = self.known_relations(id);
        related.find_map(|(relation, found)| (found == other).then_some(relation))
    }

    /// Leaves out what a private task has to do with one that others see, which
    /// happens when only one of two private tasks moves. It counts again once
    /// both are on the same side.
    fn known_relations(&self, id: TaskId) -> impl Iterator<Item = (Relation, TaskId)> {
        self.related_ids(id)
            .filter(move |(_, other)| self.may_meet(id, *other))
    }

    /// The unfinished tasks that hold this one up. Finished work waits for
    /// nothing.
    pub fn blockers(&self, id: TaskId) -> impl Iterator<Item = &Task> {
        let is_open = |task: &&Task| task.status != TaskStatus::Done;
        let waits = self.task(id).as_ref().is_some_and(is_open);
        self.known_relations(id)
            .filter(move |(relation, _)| waits && *relation == Relation::BlockedBy)
            .filter_map(|(_, other)| self.task(other))
            .filter(is_open)
    }

    /// Says what another task is to this one, or that they have nothing to do
    /// with each other.
    pub fn set_relation(
        &mut self,
        id: TaskId,
        other: TaskId,
        to: Option<Relation>,
    ) -> Result<RelationChange, RelationProblem> {
        let before = self.relation(id, other);
        let is_there = self.task(id).is_some() && self.task(other).is_some();
        let is_open = self.can_change_task(id) && self.can_change_task(other);
        if id == other || !is_there || !is_open || before == to || !self.may_meet(id, other) {
            return Err(RelationProblem::Nothing);
        }
        let (tasks, after) = pair(id, other, to);
        self.settle_relation(tasks, after)?;
        let (_, before) = pair(id, other, before);
        let ticket = self.bond_log.note(tasks, before, after);
        Ok(RelationChange { ticket })
    }

    /// Takes a change back. A newer one between the same tasks stays.
    pub fn undo_relation(&mut self, change: RelationChange) -> Result<(), RelationProblem> {
        let origin = self.bond_log.origin(change.ticket);
        let is_closed = |id| self.tasks.contains_key(&id) && !self.can_change_task(id);
        if origin.is_some_and(|(Pair(one, two), _)| is_closed(one) || is_closed(two)) {
            return Err(RelationProblem::Nothing);
        }
        let undone = self.bond_log.undo(change.ticket);
        let outcome = undone.and_then(|pair| Some((pair, self.bond_log.outcome(pair)?)));
        let (pair, to) = outcome.ok_or(RelationProblem::Nothing)?;
        self.settle_relation(pair, to)
    }

    /// Tasks that could get this relation, the likeliest first. It also offers
    /// those that would close a circle, so that someone learns why not.
    pub fn possible_relations(&self, id: TaskId, to: Relation, query: &Query) -> Vec<TaskId> {
        let project = self.task(id).map(|task| task.project);
        let mut found = self.find_tasks(query, project);
        found.retain(|other| {
            *other != id && self.may_meet(id, *other) && self.relation(id, *other) != Some(to)
        });
        found
    }

    fn related_ids(&self, id: TaskId) -> impl Iterator<Item = (Relation, TaskId)> {
        self.bonds.iter().filter_map(move |bond| bond.seen_from(id))
    }

    fn settle_relation(&mut self, pair: Pair, to: Option<Relation>) -> Result<(), RelationProblem> {
        let Pair(first, second) = pair;
        let place = self.bonds.iter().position(|bond| bond.pair == pair);
        let from = place.map(|ix| self.bonds[ix].relation);
        if from == to {
            return Ok(());
        }
        if to.is_some_and(|to| self.closes_circle(pair, to)) {
            return Err(RelationProblem::Circle);
        }
        match (place, to) {
            (Some(ix), Some(relation)) => self.bonds[ix].relation = relation,
            (Some(ix), None) => {
                self.bonds.remove(ix);
            }
            (None, Some(relation)) => self.bonds.push(Bond { pair, relation }),
            (None, None) => {}
        }
        if !self.may_meet(first, second) {
            // The history would name the private one.
            return Ok(());
        }
        for (id, other, turn) in [(first, second, false), (second, first, true)] {
            let Some(other) = self.task(other).map(|other| other.key.clone()) else {
                continue;
            };
            let seen = |side: Option<Relation>| {
                if turn {
                    side.map(Relation::opposite)
                } else {
                    side
                }
            };
            let (from, to) = (seen(from), seen(to));
            self.settle_change(id, |_| Some(ChangeKind::Relation { other, from, to }));
        }
        Ok(())
    }

    /// Whether two tasks would end up waiting for each other.
    fn closes_circle(&self, Pair(first, second): Pair, to: Relation) -> bool {
        let (waiting, blocker) = match to {
            Relation::BlockedBy => (first, second),
            Relation::Blocks => (second, first),
            Relation::Related => return false,
        };
        let mut seen = vec![blocker];
        let mut next = 0;
        while let Some(&id) = seen.get(next) {
            next += 1;
            for (relation, other) in self.known_relations(id) {
                // The old relation of the two makes way for the new one.
                let is_same = id == blocker && other == waiting;
                if relation != Relation::BlockedBy || is_same || self.task(other).is_none() {
                    continue;
                }
                if other == waiting {
                    return true;
                }
                if !seen.contains(&other) {
                    seen.push(other);
                }
            }
        }
        false
    }

    /// Drops what would close a circle now that a task is back from being deleted
    /// or private. What was decided in the meantime is newer.
    pub(crate) fn break_circles(&mut self, id: TaskId) {
        let mut ix = 0;
        while let Some(&bond) = self.bonds.get(ix) {
            if bond.seen_from(id).is_some() && self.closes_circle(bond.pair, bond.relation) {
                self.bonds.remove(ix);
            } else {
                ix += 1;
            }
        }
    }

    /// Takes over what a server says about all pairs. What can still be taken
    /// back learns of it.
    pub(crate) fn follow_bonds(&mut self, bonds: Vec<Bond>) -> bool {
        if self.bonds == bonds {
            return false;
        }
        let of = |all: &[Bond], pair: Pair| {
            let found = all.iter().find(|bond| bond.pair == pair);
            found.map(|bond| bond.relation)
        };
        let pairs = self.bonds.iter().chain(&bonds).map(|bond| bond.pair);
        let mut pairs: Vec<_> = pairs.filter(|it| self.bond_log.knows(*it)).collect();
        pairs.dedup();
        for pair in pairs {
            let (from, to) = (of(&self.bonds, pair), of(&bonds, pair));
            if from != to {
                self.bond_log.note(pair, from, to);
            }
        }
        self.bonds = bonds;
        true
    }

    /// Relates two sample tasks without a trace in their history.
    pub(crate) fn relate_quietly(&mut self, id: TaskId, other: TaskId, relation: Relation) {
        if let (pair, Some(relation)) = pair(id, other, Some(relation)) {
            self.bonds.push(Bond { pair, relation });
        }
    }
}

stored! {
    struct Bond { pair, relation }
}

stored! {
    enum Relation { BlockedBy, Blocks, Related }
}

impl Stored for Pair {
    fn write(&self, out: &mut Writer) {
        (self.0, self.1).write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        <(TaskId, TaskId)>::read(from).map(|(one, other)| Self(one, other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const A: TaskId = TaskId(201);
    const B: TaskId = TaskId(198);
    const C: TaskId = TaskId(220);

    fn set(
        workspace: &mut Workspace,
        (id, other): (TaskId, TaskId),
        to: Relation,
    ) -> Result<RelationChange, RelationProblem> {
        workspace.set_relation(id, other, Some(to))
    }

    fn seen(workspace: &Workspace, id: TaskId) -> Vec<(Relation, TaskId)> {
        let relations = workspace.relations(id).into_iter();
        relations
            .map(|(relation, task)| (relation, task.id))
            .collect()
    }

    fn blockers(workspace: &Workspace, id: TaskId) -> Vec<TaskId> {
        workspace.blockers(id).map(|task| task.id).collect()
    }

    /// Without the relations of the sample data.
    fn workspace() -> Workspace {
        let mut workspace = mock::workspace();
        workspace.bonds.clear();
        workspace
    }

    #[test]
    fn both_tasks_know_of_their_relation() {
        for (id, other) in [(A, B), (B, A)] {
            let mut workspace = workspace();
            assert!(set(&mut workspace, (id, other), Relation::BlockedBy).is_ok());
            assert_eq!(seen(&workspace, id), [(Relation::BlockedBy, other)]);
            assert_eq!(seen(&workspace, other), [(Relation::Blocks, id)]);
            let again = set(&mut workspace, (other, id), Relation::Blocks);
            assert_eq!(again, Err(RelationProblem::Nothing));
            // Two tasks have one relation, and the newer choice counts.
            assert!(set(&mut workspace, (other, id), Relation::Related).is_ok());
            assert_eq!(seen(&workspace, id), [(Relation::Related, other)]);
        }
        let mut workspace = workspace();
        let own = set(&mut workspace, (A, A), Relation::Related);
        assert_eq!(own, Err(RelationProblem::Nothing));
    }

    #[test]
    fn a_task_waits_until_its_blocker_is_done() {
        let mut workspace = workspace();
        set(&mut workspace, (A, B), Relation::BlockedBy).expect("no circle");
        set(&mut workspace, (A, C), Relation::Related).expect("no circle");
        assert_eq!(blockers(&workspace, A), [B]);
        assert_eq!(blockers(&workspace, B), []);
        workspace.set_task_status(B, TaskStatus::Done);
        assert_eq!(blockers(&workspace, A), []);
        workspace.set_task_status(B, TaskStatus::InProgress);
        workspace.set_task_status(A, TaskStatus::Done);
        assert_eq!(blockers(&workspace, A), []);
    }

    #[test]
    fn tasks_never_wait_in_a_circle() {
        let mut workspace = workspace();
        set(&mut workspace, (A, B), Relation::Blocks).expect("no circle");
        set(&mut workspace, (B, C), Relation::Blocks).expect("no circle");
        let circle = Err(RelationProblem::Circle);
        assert_eq!(set(&mut workspace, (C, A), Relation::Blocks), circle);
        assert_eq!(set(&mut workspace, (A, C), Relation::BlockedBy), circle);
        assert_eq!(seen(&workspace, C), [(Relation::BlockedBy, B)]);
        assert!(set(&mut workspace, (A, C), Relation::Blocks).is_ok());
        // Without a third task the direction simply turns.
        let mut workspace = self::workspace();
        set(&mut workspace, (A, B), Relation::Blocks).expect("no circle");
        assert!(set(&mut workspace, (A, B), Relation::BlockedBy).is_ok());
    }

    #[test]
    fn a_deleted_task_takes_its_relations_along_and_back() {
        let mut workspace = workspace();
        set(&mut workspace, (A, B), Relation::Blocks).expect("no circle");
        let deleted = workspace.delete_task(A).expect("it exists");
        assert_eq!(seen(&workspace, B), []);
        assert_eq!(blockers(&workspace, B), []);
        workspace.restore_task(&deleted);
        assert_eq!(blockers(&workspace, B), [A]);
    }

    #[test]
    fn what_was_decided_meanwhile_wins_over_a_returning_task() {
        let mut workspace = workspace();
        set(&mut workspace, (A, B), Relation::Blocks).expect("no circle");
        set(&mut workspace, (B, C), Relation::Blocks).expect("no circle");
        let deleted = workspace.delete_task(B).expect("it exists");
        set(&mut workspace, (C, A), Relation::Blocks).expect("nothing between them");
        workspace.restore_task(&deleted);
        assert_eq!(blockers(&workspace, A), [C]);
        assert_eq!(seen(&workspace, B).len(), 1);
    }

    #[test]
    fn relations_are_taken_back_in_any_order() {
        for newest_first in [true, false] {
            let mut workspace = workspace();
            let before = workspace.task(A).expect("it exists").history.clone();
            let mut changes = [
                set(&mut workspace, (A, B), Relation::Related).expect("new"),
                set(&mut workspace, (A, B), Relation::Blocks).expect("changed"),
            ];
            if newest_first {
                changes.reverse();
            }
            for change in changes {
                assert_eq!(workspace.undo_relation(change), Ok(()));
            }
            assert_eq!(seen(&workspace, A), []);
            assert_eq!(workspace.task(A).expect("it exists").history, before);
            let again = workspace.undo_relation(changes[0]);
            assert_eq!(again, Err(RelationProblem::Nothing));
        }
    }

    #[test]
    fn undo_reaches_a_deleted_task_but_closes_no_circle() {
        let mut workspace = workspace();
        set(&mut workspace, (A, B), Relation::Blocks).expect("no circle");
        let removed = workspace.set_relation(A, B, None).expect("it was there");
        let deleted = workspace.delete_task(B).expect("it exists");
        assert_eq!(workspace.undo_relation(removed), Ok(()));
        workspace.restore_task(&deleted);
        assert_eq!(blockers(&workspace, B), [A]);

        let removed = workspace.set_relation(A, B, None).expect("it was there");
        set(&mut workspace, (B, A), Relation::Blocks).expect("no circle");
        assert_eq!(workspace.undo_relation(removed), Ok(()));
        assert_eq!(blockers(&workspace, A), [B]);

        let removed = workspace.set_relation(A, B, None).expect("it was there");
        set(&mut workspace, (A, C), Relation::Blocks).expect("no circle");
        set(&mut workspace, (C, B), Relation::Blocks).expect("no circle");
        let refused = workspace.undo_relation(removed);
        assert_eq!(refused, Err(RelationProblem::Circle));
    }

    #[test]
    fn the_search_leaves_out_what_is_there_already() {
        let mut workspace = workspace();
        set(&mut workspace, (A, B), Relation::Related).expect("new");
        let found = |to, words: &str| {
            let query = Query::new(words);
            workspace.possible_relations(A, to, &query)
        };
        assert!(!found(Relation::Related, "").contains(&A));
        assert!(!found(Relation::Related, "PG-198").contains(&B));
        assert_eq!(found(Relation::Blocks, "PG-198"), [B]);
    }
}
