//! The order of the steps in a task, which people arrange by hand.

use crate::codec::stored;
use std::mem;

use crate::{StepId, TaskId, Workspace, sync::order};

/// Someone put a step in front of another one, or at the end.
#[derive(Clone, Copy, Debug)]
struct Placing {
    step: StepId,
    before: Option<StepId>,
    is_undone: bool,
}

/// Every step that a task ever had. Replaying the moves that still stand gives
/// the order, so they can be taken back one by one, whichever is first.
#[derive(Clone, Debug)]
pub(crate) struct StepLog {
    base: Vec<StepId>,
    moves: Vec<Placing>,
}

impl StepLog {
    fn order(&self) -> Vec<StepId> {
        let mut order = self.base.clone();
        for placing in self.moves.iter().filter(|placing| !placing.is_undone) {
            order.retain(|id| *id != placing.step);
            let place = placing.before;
            let ix = place.and_then(|before| order.iter().position(|id| *id == before));
            order.insert(ix.unwrap_or(order.len()), placing.step);
        }
        order
    }
}

/// One or more moves of steps. [`Workspace::undo_step_move`] takes them back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepMove {
    task: TaskId,
    step: StepId,
    moves: Vec<usize>,
}

impl StepMove {
    pub fn step(&self) -> StepId {
        self.step
    }

    /// Adds an earlier move of the same step, so that both go back at once.
    #[must_use]
    pub fn after(mut self, earlier: Option<Self>) -> Self {
        let same = earlier.filter(|it| (it.task, it.step) == (self.task, self.step));
        self.moves.extend(same.into_iter().flat_map(|it| it.moves));
        self
    }
}

impl Workspace {
    /// Puts a step in front of another one, or at the end.
    pub fn move_step(
        &mut self,
        task: TaskId,
        step: StepId,
        before: Option<StepId>,
    ) -> Option<StepMove> {
        let old = self.step_ids(task);
        if before == Some(step) || !old.contains(&step) || !self.can_change_task(task) {
            return None;
        }
        self.remember_steps(task);
        let log = self.step_log.get_mut(&task)?;
        log.moves.push(Placing {
            step,
            before,
            is_undone: false,
        });
        let ticket = log.moves.len() - 1;
        self.arrange_steps(task);
        if self.step_ids(task) == old {
            self.step_log.get_mut(&task)?.moves.pop();
            return None;
        }
        Some(StepMove {
            task,
            step,
            moves: vec![ticket],
        })
    }

    /// Moves a step past its neighbour.
    pub fn nudge_step(&mut self, task: TaskId, step: StepId, is_up: bool) -> Option<StepMove> {
        let ids = self.step_ids(task);
        let ix = ids.iter().position(|id| *id == step)?;
        let before = if is_up {
            Some(*ids.get(ix.checked_sub(1)?)?)
        } else {
            ids.get(ix + 1)?;
            ids.get(ix + 2).copied()
        };
        self.move_step(task, step, before)
    }

    /// Takes moves back. Newer ones stay, and a deleted task follows when it
    /// returns. This works once, and not while its project is archived.
    pub fn undo_step_move(&mut self, change: &StepMove) -> bool {
        if self.tasks.contains_key(&change.task) && !self.can_change_task(change.task) {
            return false;
        }
        let Some(log) = self.step_log.get_mut(&change.task) else {
            return false;
        };
        let mut is_changed = false;
        for ticket in &change.moves {
            if let Some(placing) = log.moves.get_mut(*ticket) {
                is_changed |= !mem::replace(&mut placing.is_undone, true);
            }
        }
        self.arrange_steps(change.task);
        is_changed
    }

    fn step_ids(&self, task: TaskId) -> Vec<StepId> {
        let steps = self.task(task).map_or(&[][..], |task| &task.steps);
        steps.iter().map(|step| step.id).collect()
    }

    /// Starts to keep places, before the first step moves or goes away.
    pub(crate) fn remember_steps(&mut self, task: TaskId) {
        let base = self.step_ids(task);
        self.step_log.entry(task).or_insert_with(|| StepLog {
            base,
            moves: Vec::new(),
        });
    }

    /// Gives a new step the last place.
    pub(crate) fn remember_new_step(&mut self, task: TaskId, step: StepId) {
        if let Some(log) = self.step_log.get_mut(&task) {
            log.moves.push(Placing {
                step,
                before: None,
                is_undone: false,
            });
        }
    }

    /// Takes over the order of a server. Earlier moves can still be taken back,
    /// as far as nobody moved the same step since.
    pub(crate) fn follow_steps(&mut self, task: TaskId, ids: &[StepId]) {
        let Some(log) = self.step_log.get_mut(&task) else {
            return;
        };
        let now = log.order();
        let now: Vec<_> = now.into_iter().filter(|id| ids.contains(id)).collect();
        if now == ids {
            return;
        }
        let known: Vec<_> = ids.iter().copied().filter(|id| now.contains(id)).collect();
        let moved: Vec<_> = order::moves(&now, &known, |_| false)
            .into_iter()
            .map(|ix| known[ix])
            .collect();
        for (ix, step) in ids.iter().enumerate().rev() {
            if moved.contains(step) || !known.contains(step) {
                log.moves.push(Placing {
                    step: *step,
                    before: ids.get(ix + 1).copied(),
                    is_undone: false,
                });
            }
        }
    }

    /// Puts the steps of a task where they belong.
    pub(crate) fn arrange_steps(&mut self, task: TaskId) {
        if let (Some(log), Some(task)) = (self.step_log.get(&task), self.tasks.get_mut(task)) {
            let order = log.order();
            task.steps
                .sort_by_key(|step| order.iter().position(|id| *id == step.id));
        }
    }
}

stored! {
    struct StepLog { base, moves }
    struct Placing { step, before, is_undone }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    /// Has four steps.
    const TASK: TaskId = TaskId(214);

    #[test]
    fn a_step_moves_past_its_neighbours_until_the_end() {
        let mut workspace = mock::workspace();
        let [a, b, c, d] = workspace.step_ids(TASK)[..] else {
            panic!("the sample has four steps");
        };
        assert!(workspace.nudge_step(TASK, a, true).is_none());
        for expected in [[b, a, c, d], [b, c, a, d], [b, c, d, a]] {
            assert!(workspace.nudge_step(TASK, a, false).is_some());
            assert_eq!(workspace.step_ids(TASK), expected);
        }
        assert!(workspace.nudge_step(TASK, a, false).is_none());
        assert!(workspace.move_step(TASK, a, Some(a)).is_none());
        // It is there already.
        assert!(workspace.move_step(TASK, a, None).is_none());
        assert!(workspace.move_step(TASK, StepId(0), None).is_none());
    }

    #[test]
    fn moves_are_taken_back_in_either_order() {
        for newest_first in [true, false] {
            let mut workspace = mock::workspace();
            let before = workspace.step_ids(TASK);
            let first = workspace.move_step(TASK, before[0], None).expect("moved");
            let second = workspace.move_step(TASK, before[1], None).expect("moved");
            let changes = if newest_first {
                [second, first]
            } else {
                [first, second]
            };
            for change in &changes {
                assert!(workspace.undo_step_move(change));
                assert!(!workspace.undo_step_move(change));
            }
            assert_eq!(workspace.step_ids(TASK), before);
        }
    }

    #[test]
    fn a_run_of_moves_goes_back_at_once() {
        let mut workspace = mock::workspace();
        let before = workspace.step_ids(TASK);
        let first = workspace.nudge_step(TASK, before[3], true);
        let second = workspace.nudge_step(TASK, before[3], true).expect("moved");
        assert!(workspace.undo_step_move(&second.after(first)));
        assert_eq!(workspace.step_ids(TASK), before);
    }

    #[test]
    fn deleted_and_new_steps_keep_their_places_among_moved_ones() {
        let mut workspace = mock::workspace();
        let [a, b, c, d] = workspace.step_ids(TASK)[..] else {
            panic!("the sample has four steps");
        };
        workspace.move_step(TASK, d, Some(a)).expect("moved");
        let deleted = workspace.delete_step(TASK, a).expect("it exists");
        assert!(workspace.add_step(TASK, "Baru"));
        let new = *workspace.step_ids(TASK).last().expect("a step");
        assert!(workspace.restore_step(&deleted));
        assert_eq!(workspace.step_ids(TASK), [d, a, b, c, new]);
    }

    #[test]
    fn a_move_is_taken_back_while_the_task_is_deleted() {
        let mut workspace = mock::workspace();
        let before = workspace.step_ids(TASK);
        let change = workspace.move_step(TASK, before[0], None).expect("moved");
        let task = workspace.delete_task(TASK).expect("it exists");
        assert!(workspace.undo_step_move(&change));
        assert!(workspace.restore_task(&task));
        assert_eq!(workspace.step_ids(TASK), before);
    }
}
