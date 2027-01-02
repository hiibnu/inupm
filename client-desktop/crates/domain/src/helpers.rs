//! The people who work on a task with its owner. The owner stays the one who
//! answers for it.

use crate::{ChangeKind, MemberId, Task, TaskId, Workspace};

impl Task {
    /// Whoever helps, in the order they were chosen. Someone the task was handed
    /// to holds it now, and helps again only once it moves on.
    pub fn helpers(&self) -> impl Iterator<Item = MemberId> {
        let owner = self.owner;
        self.helpers.iter().copied().filter(move |id| *id != owner)
    }

    /// Whether someone holds the task or helps with it.
    pub fn is_worked_on_by(&self, id: MemberId) -> bool {
        self.owner == id || self.helpers.contains(&id)
    }
}

impl Workspace {
    /// Says who helps with a task. Leaves out its owner, and anyone new who does
    /// not see the task.
    pub fn set_helpers(&mut self, id: TaskId, people: &[MemberId]) -> bool {
        let mut to: Vec<MemberId> = Vec::new();
        let task = self.task(id);
        let helps = |person| task.is_some_and(|task| task.helpers.contains(&person));
        for person in people {
            let can_help =
                self.can_work_on(id, *person) || self.is_active(*person) && helps(*person);
            if can_help && !to.contains(person) {
                to.push(*person);
            }
        }
        self.change_task(id, |task| {
            to.retain(|person| *person != task.owner);
            let from: Vec<_> = task.helpers().collect();
            if from == to {
                return None;
            }
            task.helpers.clone_from(&to);
            Some(ChangeKind::Helpers { from, to })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const TASK: TaskId = TaskId(220);
    const RANI: MemberId = MemberId(2);
    const AGUS: MemberId = MemberId(6);
    /// Holds the task.
    const NADIA: MemberId = MemberId(11);

    fn helpers(workspace: &Workspace) -> Vec<MemberId> {
        let task = workspace.task(TASK).expect("it exists");
        task.helpers().collect()
    }

    #[test]
    fn helpers_are_known_people_other_than_the_owner() {
        let mut workspace = mock::workspace();
        let chosen = [RANI, NADIA, RANI, MemberId(99), AGUS];
        assert!(workspace.set_helpers(TASK, &chosen));
        assert_eq!(helpers(&workspace), [RANI, AGUS]);
        assert!(!workspace.set_helpers(TASK, &[RANI, AGUS]));
        let task = workspace.task(TASK).expect("it exists");
        assert!(task.is_worked_on_by(AGUS) && task.is_worked_on_by(NADIA));
        assert!(!task.is_worked_on_by(MemberId(1)));
    }

    #[test]
    fn a_helper_who_takes_the_task_over_is_its_owner_only() {
        let mut workspace = mock::workspace();
        workspace.set_helpers(TASK, &[RANI, AGUS]);
        workspace.set_task_owner(TASK, RANI);
        assert_eq!(helpers(&workspace), [AGUS]);
        workspace.set_task_owner(TASK, NADIA);
        assert_eq!(helpers(&workspace), [RANI, AGUS]);
    }

    #[test]
    fn choosing_people_and_taking_that_back_leaves_no_trace() {
        let mut workspace = mock::workspace();
        let before = workspace.task(TASK).expect("it exists").history.clone();
        workspace.set_helpers(TASK, &[RANI]);
        workspace.set_helpers(TASK, &[RANI, AGUS]);
        let history = &workspace.task(TASK).expect("it exists").history;
        assert_eq!(history.len(), before.len() + 1);
        workspace.set_helpers(TASK, &[]);
        assert_eq!(workspace.task(TASK).expect("it exists").history, before);
    }
}
