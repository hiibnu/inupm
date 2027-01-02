//! Steps that turn out to be tasks of their own.

use crate::{ChangeKind, DeletedStep, StepId, Task, TaskDraft, TaskId, TaskStatus, Workspace};

/// A step that became a task. [`Workspace::undo_step_task`] takes it back.
#[derive(Clone, Debug)]
pub struct StepTask {
    pub made: TaskId,
    step: DeletedStep,
    /// See `Workspace::undo_stand_alone`.
    stood: Option<usize>,
}

impl Workspace {
    /// Makes a task out of a step, with its person and date. It is a subtask
    /// if `is_part`, which only a task that is no subtask itself can have.
    pub fn make_step_a_task(
        &mut self,
        id: TaskId,
        step: StepId,
        is_part: bool,
    ) -> Option<StepTask> {
        let task = self.task(id)?;
        let found = task.step(step)?.clone();
        let (project, owner) = (task.project, found.owner.unwrap_or(task.owner));
        let (made, stood) = if is_part {
            self.add_part(id, &found.text)?
        } else {
            let made = self.create_task(&TaskDraft {
                title: found.text.to_string(),
                ..TaskDraft::blank(project, owner)
            })?;
            self.put_after(made, id);
            (made, None)
        };
        let done = self.stage_for(project, TaskStatus::Done);
        let can_own = self.can_work_on(made, owner);
        let new: &mut Task = self.tasks.get_mut(made)?;
        new.due = found.due;
        if can_own {
            new.owner = owner;
        }
        if found.is_done {
            (new.stage, new.status) = (done, TaskStatus::Done);
        }
        let step = self.delete_step(id, step)?;
        Some(StepTask { made, step, stood })
    }

    /// Puts the step back in its place and deletes the task again, unless it
    /// was deleted since. Both wait until their projects are open.
    pub fn undo_step_task(&mut self, change: &StepTask) -> bool {
        let is_fixed = |id| self.tasks.contains_key(&id) && !self.can_change_task(id);
        if is_fixed(change.made) || is_fixed(change.step.task) {
            return false;
        }
        let whole = self.parent_of(change.made).map(|whole| whole.id);
        let is_back = self.restore_step(&change.step);
        let deleted = self.delete_task(change.made);
        if let Some(ticket) = change.stood {
            self.undo_stand_alone(ticket);
        }
        self.rejoin_whole(change.step.task);
        let Some(deleted) = deleted else {
            return is_back;
        };
        if let Some(whole) = whole {
            let key = deleted.key().clone();
            self.settle_change(whole, |_| Some(ChangeKind::SubtaskRemoved(key)));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Due, MemberId, mock};

    /// Has four steps, the first of them done, and subtasks.
    const TASK: TaskId = TaskId(214);
    const RANI: MemberId = MemberId(2);

    fn steps(workspace: &Workspace) -> Vec<StepId> {
        let task = workspace.task(TASK).expect("it exists");
        task.steps.iter().map(|step| step.id).collect()
    }

    #[test]
    fn a_step_becomes_a_task_with_its_person_and_date() {
        let mut workspace = mock::workspace();
        let before = steps(&workspace);
        let step = before[3];
        workspace.set_step_owner(TASK, step, Some(RANI));
        workspace.set_step_due(TASK, step, Some(Due::on(120)));
        let text = workspace.task(TASK).and_then(|task| task.step(step));
        let text = text.expect("it exists").text.clone();

        let change = workspace.make_step_a_task(TASK, step, false).expect("made");
        let task = workspace.task(change.made).expect("it exists");
        assert_eq!((&task.title, task.owner), (&text, RANI));
        assert_eq!(task.due, Some(Due::on(120)));
        assert!(workspace.parent_of(change.made).is_none());
        assert_eq!(steps(&workspace), before[..3]);

        assert!(workspace.undo_step_task(&change));
        assert!(!workspace.undo_step_task(&change));
        assert_eq!(steps(&workspace), before);
        assert!(workspace.task(change.made).is_none());
    }

    #[test]
    fn a_subtask_from_a_step_leaves_no_trace_after_undo() {
        let mut workspace = mock::workspace();
        let history = workspace.task(TASK).expect("it exists").history.clone();
        let parts = workspace.subtasks(TASK).count();
        let step = steps(&workspace)[0];
        let change = workspace.make_step_a_task(TASK, step, true).expect("made");
        let made = workspace.task(change.made).expect("it exists");
        assert_eq!(made.status, TaskStatus::Done);
        assert_eq!(workspace.subtasks(TASK).count(), parts + 1);
        assert!(workspace.undo_step_task(&change));
        assert_eq!(workspace.subtasks(TASK).count(), parts);
        let task = workspace.task(TASK).expect("it exists");
        assert_eq!(task.history, history);
    }

    #[test]
    fn a_part_that_got_one_from_a_step_returns_to_its_whole_after_undo() {
        let mut workspace = mock::workspace();
        let parts = |data: &Workspace, id| data.subtasks(id).map(|it| it.id).collect::<Vec<_>>();
        let before = parts(&workspace, TASK);
        let part = before[0];
        workspace.add_step(part, "Hubungi vendor");
        let step = workspace.task(part).expect("it exists").steps[0].id;
        let whole = workspace.delete_task(TASK).expect("it exists");
        let change = workspace.make_step_a_task(part, step, true).expect("made");
        assert!(workspace.restore_task(&whole));
        assert!(workspace.parent_of(part).is_none());
        assert!(workspace.undo_step_task(&change));
        assert_eq!(parts(&workspace, TASK), before);
    }

    #[test]
    fn a_subtask_gives_its_steps_away_only_as_tasks_of_their_own() {
        let mut workspace = mock::workspace();
        let part = workspace.subtasks(TASK).next().expect("a part").id;
        workspace.add_step(part, "Hubungi vendor");
        let step = workspace.task(part).expect("it exists").steps[0].id;
        assert!(workspace.make_step_a_task(part, step, true).is_none());
        assert_eq!(workspace.task(part).expect("it exists").steps.len(), 1);
        assert!(workspace.make_step_a_task(part, step, false).is_some());
    }
}
