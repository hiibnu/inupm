//! The checklist inside a task. Everyone can change it, like the rest of the
//! task.

use crate::codec::stored;
use std::sync::Arc;

use crate::{ChangeKind, Due, MemberId, StepId, Task, TaskId, Workspace};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub id: StepId,
    /// One line.
    pub text: Arc<str>,
    pub is_done: bool,
    /// Who does it, if that is not simply whoever has the task.
    pub owner: Option<MemberId>,
    pub due: Option<Due>,
}

impl Step {
    pub(crate) fn new(id: StepId, text: Arc<str>) -> Self {
        Self {
            id,
            text,
            is_done: false,
            owner: None,
            due: None,
        }
    }
}

/// Everything needed to put a step back.
#[derive(Clone, Debug)]
pub struct DeletedStep {
    pub(crate) task: TaskId,
    step: Step,
}

fn one_line(text: &str) -> Option<Arc<str>> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| text.into())
}

impl Task {
    pub fn step(&self, id: StepId) -> Option<&Step> {
        self.steps.iter().find(|step| step.id == id)
    }

    fn step_mut(&mut self, id: StepId) -> Option<&mut Step> {
        self.steps.iter_mut().find(|step| step.id == id)
    }
}

impl Workspace {
    /// Blank text is ignored.
    pub fn add_step(&mut self, task: TaskId, text: &str) -> bool {
        let Some(text) = one_line(text) else {
            return false;
        };
        if !self.can_change_task(task) {
            return false;
        }
        let id = StepId(self.next_entry());
        let is_added = self.change_task(task, |task| {
            task.steps.push(Step::new(id, text.clone()));
            Some(ChangeKind::StepAdded { id, text })
        });
        self.remember_new_step(task, id);
        is_added
    }

    /// Says who does a step. Nobody means whoever has the task.
    pub fn set_step_owner(&mut self, task: TaskId, id: StepId, to: Option<MemberId>) -> bool {
        if to.is_some_and(|member| !self.can_work_on(task, member)) {
            return false;
        }
        self.change_task(task, |task| {
            let step = task.step_mut(id).filter(|step| step.owner != to)?;
            let from = std::mem::replace(&mut step.owner, to);
            let text = step.text.clone();
            Some(ChangeKind::StepOwner { id, text, from, to })
        })
    }

    pub fn set_step_due(&mut self, task: TaskId, id: StepId, to: Option<Due>) -> bool {
        self.change_task(task, |task| {
            let step = task.step_mut(id).filter(|step| step.due != to)?;
            let from = std::mem::replace(&mut step.due, to);
            let text = step.text.clone();
            Some(ChangeKind::StepDue { id, text, from, to })
        })
    }

    pub fn toggle_step(&mut self, task: TaskId, id: StepId) -> bool {
        self.change_task(task, |task| {
            let step = task.step_mut(id)?;
            step.is_done = !step.is_done;
            let text = step.text.clone();
            Some(if step.is_done {
                ChangeKind::StepDone { id, text }
            } else {
                ChangeKind::StepReopened { id, text }
            })
        })
    }

    /// Blank text changes nothing.
    pub fn rename_step(&mut self, task: TaskId, id: StepId, text: &str) -> bool {
        let Some(to) = one_line(text) else {
            return false;
        };
        self.change_task(task, |task| {
            let step = task.step_mut(id).filter(|step| step.text != to)?;
            let from = std::mem::replace(&mut step.text, to.clone());
            Some(ChangeKind::StepRenamed { id, from, to })
        })
    }

    pub fn delete_step(&mut self, task: TaskId, id: StepId) -> Option<DeletedStep> {
        let mut deleted = None;
        self.remember_steps(task);
        self.change_task(task, |found| {
            let ix = found.steps.iter().position(|step| step.id == id)?;
            let step = found.steps.remove(ix);
            let text = step.text.clone();
            deleted = Some(DeletedStep { task, step });
            Some(ChangeKind::StepRemoved { id, text })
        });
        deleted
    }

    /// Puts a deleted step back in its place. Fails if it is already back. If
    /// the task is deleted, the step returns together with it.
    pub fn restore_step(&mut self, deleted: &DeletedStep) -> bool {
        if !self.tasks.contains_key(&deleted.task) {
            self.late_steps.push(deleted.clone());
            return false;
        }
        let step = &deleted.step;
        let is_back = self.settle_change(deleted.task, |task| {
            if task.step(step.id).is_some() {
                return None;
            }
            task.steps.push(step.clone());
            Some(ChangeKind::StepAdded {
                id: step.id,
                text: step.text.clone(),
            })
        });
        self.arrange_steps(deleted.task);
        is_back
    }
}

stored! {
    struct Step { id, text, is_done, owner, due }
    struct DeletedStep { task, step }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    /// Has four steps, the first two done.
    const TASK: TaskId = TaskId(214);

    fn texts(workspace: &Workspace) -> Vec<Arc<str>> {
        let task = workspace.task(TASK).expect("it exists");
        task.steps.iter().map(|step| step.text.clone()).collect()
    }

    fn step(workspace: &Workspace, ix: usize) -> Step {
        workspace.task(TASK).expect("it exists").steps[ix].clone()
    }

    #[test]
    fn a_step_changes_its_text_and_nothing_else() {
        let mut workspace = mock::workspace();
        let before = step(&workspace, 1);
        assert!(workspace.rename_step(TASK, before.id, "  Hasil\nlebih cepat "));
        let after = step(&workspace, 1);
        assert_eq!(&*after.text, "Hasil lebih cepat");
        assert_eq!((after.id, after.is_done), (before.id, before.is_done));

        assert!(!workspace.rename_step(TASK, before.id, " \n "));
        assert!(!workspace.rename_step(TASK, before.id, "Hasil lebih cepat"));
        assert!(!workspace.rename_step(TASK, StepId(0), "Lain"));
    }

    #[test]
    fn a_step_can_have_a_person_and_a_date() {
        let mut workspace = mock::workspace();
        let before = workspace.task(TASK).expect("it exists").history.clone();
        let id = step(&workspace, 1).id;
        let rani = Some(MemberId(2));
        let friday = Some(Due::on(106));
        assert!(workspace.set_step_owner(TASK, id, rani));
        assert!(!workspace.set_step_owner(TASK, id, rani));
        assert!(!workspace.set_step_owner(TASK, id, Some(MemberId(999))));
        assert!(workspace.set_step_due(TASK, id, friday));
        let changed = step(&workspace, 1);
        assert_eq!((changed.owner, changed.due), (rani, friday));

        assert!(workspace.set_step_due(TASK, id, None));
        assert!(workspace.set_step_owner(TASK, id, None));
        assert_eq!(workspace.task(TASK).expect("it exists").history, before);
    }

    #[test]
    fn deleted_steps_return_to_their_places_in_any_order() {
        let mut workspace = mock::workspace();
        let before = texts(&workspace);
        let ids = [1, 2].map(|ix| step(&workspace, ix).id);
        let deleted = ids.map(|id| workspace.delete_step(TASK, id).expect("it exists"));
        assert_eq!(texts(&workspace).len(), 2);
        assert!(workspace.add_step(TASK, "Baru"));
        for deleted in &deleted {
            assert!(workspace.restore_step(deleted));
            assert!(!workspace.restore_step(deleted));
        }
        let mut expected = before;
        expected.push("Baru".into());
        assert_eq!(texts(&workspace), expected);
        assert!(step(&workspace, 1).is_done);
    }

    #[test]
    fn a_step_returns_together_with_its_deleted_task() {
        let mut workspace = mock::workspace();
        let before = texts(&workspace);
        let id = step(&workspace, 0).id;
        let deleted = workspace.delete_step(TASK, id).expect("it exists");
        let task = workspace.delete_task(TASK).expect("it exists");
        let other = workspace.delete_task(TaskId(209)).expect("it exists");
        assert!(!workspace.restore_step(&deleted));
        assert!(workspace.restore_task(&other));
        assert!(workspace.restore_task(&task));
        assert_eq!(texts(&workspace), before);
    }

    #[test]
    fn undoing_right_away_leaves_no_trace_in_the_history() {
        let mut workspace = mock::workspace();
        let before = workspace.task(TASK).expect("it exists").history.clone();
        let first = step(&workspace, 0);
        let deleted = workspace.delete_step(TASK, first.id).expect("it exists");
        assert!(workspace.restore_step(&deleted));
        assert!(workspace.rename_step(TASK, first.id, "Salah"));
        assert!(workspace.rename_step(TASK, first.id, &first.text));
        assert_eq!(workspace.task(TASK).expect("it exists").history, before);
    }

    #[test]
    fn a_new_step_that_is_corrected_is_added_once() {
        let mut workspace = mock::workspace();
        let count = workspace.task(TASK).expect("it exists").history.len();
        assert!(workspace.add_step(TASK, "Salah ketk"));
        let id = step(&workspace, 4).id;
        assert!(workspace.rename_step(TASK, id, "Salah ketik"));
        let history = &workspace.task(TASK).expect("it exists").history;
        assert_eq!(history.len(), count + 1);
        let added = ChangeKind::StepAdded {
            id,
            text: "Salah ketik".into(),
        };
        assert_eq!(history[count].what, added);
        assert!(workspace.delete_step(TASK, id).is_some());
        assert_eq!(
            workspace.task(TASK).expect("it exists").history.len(),
            count
        );
    }
}
