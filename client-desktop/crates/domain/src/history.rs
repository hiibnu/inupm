//! What happened to a task, from its first day on.

use crate::codec::stored;
use std::sync::Arc;

use crate::{
    Dates, Due, FieldId, FieldValue, Handoff, MemberId, Moment, Priority, ProjectId, Relation,
    Repeat, StageId, StepId, TagId, Task,
};

/// Second thoughts within this many minutes count as one change.
const SECOND_THOUGHTS: u32 = 5;

/// One entry in the history of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub by: MemberId,
    pub at: Moment,
    pub what: ChangeKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Created,
    Title {
        from: Arc<str>,
        to: Arc<str>,
    },
    Description {
        from: Arc<str>,
        to: Arc<str>,
    },
    Status {
        from: StageId,
        to: StageId,
    },
    Priority {
        from: Priority,
        to: Priority,
    },
    Owner {
        from: MemberId,
        to: MemberId,
    },
    Dates {
        from: Dates,
        to: Dates,
    },
    Tagged(TagId),
    Untagged(TagId),
    /// Steps can share a text, so the ID tells them apart. Also for a step that
    /// undo brought back.
    StepAdded {
        id: StepId,
        text: Arc<str>,
    },
    StepRenamed {
        id: StepId,
        from: Arc<str>,
        to: Arc<str>,
    },
    StepDone {
        id: StepId,
        text: Arc<str>,
    },
    StepReopened {
        id: StepId,
        text: Arc<str>,
    },
    StepRemoved {
        id: StepId,
        text: Arc<str>,
    },
    StepOwner {
        id: StepId,
        text: Arc<str>,
        from: Option<MemberId>,
        to: Option<MemberId>,
    },
    StepDue {
        id: StepId,
        text: Arc<str>,
        from: Option<Due>,
        to: Option<Due>,
    },
    /// Holds the key of the new subtask, which may be deleted later.
    SubtaskAdded(Arc<str>),
    SubtaskRemoved(Arc<str>),
    /// The first entry of a duplicate, with the key of its original.
    Copied(Arc<str>),
    /// The keys of the tasks that it was and is a part of.
    Whole {
        from: Option<Arc<str>>,
        to: Option<Arc<str>>,
    },
    Project {
        from: KeyIn,
        to: KeyIn,
    },
    Helpers {
        from: Vec<MemberId>,
        to: Vec<MemberId>,
    },
    /// What another task was and is to this one.
    Relation {
        other: Arc<str>,
        from: Option<Relation>,
        to: Option<Relation>,
    },
    Field {
        id: FieldId,
        from: Option<FieldValue>,
        to: Option<FieldValue>,
    },
    Repeat {
        from: Option<Repeat>,
        to: Option<Repeat>,
    },
    /// The first entry of a task that followed a finished one, with its key.
    Repeated(Arc<str>),
    /// The first entry of a task from a template, with the name of that one.
    FromTemplate(Arc<str>),
}

/// A project and the key that a task had there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyIn {
    pub project: ProjectId,
    pub key: Arc<str>,
}

/// What two changes in a row amount to.
enum Sum {
    Both,
    One(ChangeKind),
    Nothing,
}

impl ChangeKind {
    fn then(&self, later: &Self) -> Sum {
        match (self, later) {
            (Self::Title { from, .. }, Self::Title { to, .. }) => {
                let (from, to) = (from.clone(), to.clone());
                Sum::of(from == to, Self::Title { from, to })
            }
            (Self::Status { from, .. }, Self::Status { to, .. }) => {
                let (from, to) = (*from, *to);
                Sum::of(from == to, Self::Status { from, to })
            }
            (Self::Priority { from, .. }, Self::Priority { to, .. }) => {
                let (from, to) = (*from, *to);
                Sum::of(from == to, Self::Priority { from, to })
            }
            (Self::Owner { from, .. }, Self::Owner { to, .. }) => {
                let (from, to) = (*from, *to);
                Sum::of(from == to, Self::Owner { from, to })
            }
            (Self::Dates { from, .. }, Self::Dates { to, .. }) => {
                let (from, to) = (*from, *to);
                Sum::of(from == to, Self::Dates { from, to })
            }
            (Self::Description { from, .. }, Self::Description { to, .. }) => {
                let (from, to) = (from.clone(), to.clone());
                Sum::of(from == to, Self::Description { from, to })
            }
            (Self::Tagged(old), Self::Untagged(new)) | (Self::Untagged(old), Self::Tagged(new))
                if old == new =>
            {
                Sum::Nothing
            }
            _ => self.then_in_steps(later),
        }
    }

    /// The same for one step.
    fn then_in_steps(&self, later: &Self) -> Sum {
        match (self, later) {
            (Self::StepRenamed { id, from, .. }, Self::StepRenamed { id: same, to, .. })
                if id == same =>
            {
                let (id, from, to) = (*id, from.clone(), to.clone());
                Sum::of(from == to, Self::StepRenamed { id, from, to })
            }
            (Self::StepAdded { id, .. }, Self::StepRenamed { id: same, to, .. }) if id == same => {
                let (id, text) = (*id, to.clone());
                Sum::One(Self::StepAdded { id, text })
            }
            (
                Self::StepOwner { id, from, .. },
                Self::StepOwner {
                    id: same, text, to, ..
                },
            ) if id == same => {
                let (id, text, from, to) = (*id, text.clone(), *from, *to);
                Sum::of(from == to, Self::StepOwner { id, text, from, to })
            }
            (
                Self::StepDue { id, from, .. },
                Self::StepDue {
                    id: same, text, to, ..
                },
            ) if id == same => {
                let (id, text, from, to) = (*id, text.clone(), *from, *to);
                Sum::of(from == to, Self::StepDue { id, text, from, to })
            }
            (Self::StepDone { id: old, .. }, Self::StepReopened { id: new, .. })
            | (Self::StepReopened { id: old, .. }, Self::StepDone { id: new, .. })
            | (Self::StepAdded { id: old, .. }, Self::StepRemoved { id: new, .. })
            | (Self::StepRemoved { id: old, .. }, Self::StepAdded { id: new, .. })
                if old == new =>
            {
                Sum::Nothing
            }
            _ => self.then_among_tasks(later),
        }
    }

    /// The same for what a task has to do with others.
    fn then_among_tasks(&self, later: &Self) -> Sum {
        match (self, later) {
            (Self::SubtaskAdded(old), Self::SubtaskRemoved(new))
            | (Self::SubtaskRemoved(old), Self::SubtaskAdded(new))
                if old == new =>
            {
                Sum::Nothing
            }
            (Self::Whole { from, .. }, Self::Whole { to, .. }) => {
                let (from, to) = (from.clone(), to.clone());
                Sum::of(from == to, Self::Whole { from, to })
            }
            (Self::Project { from, .. }, Self::Project { to, .. }) => {
                let (from, to) = (from.clone(), to.clone());
                Sum::of(from == to, Self::Project { from, to })
            }
            (Self::Helpers { from, .. }, Self::Helpers { to, .. }) => {
                let (from, to) = (from.clone(), to.clone());
                Sum::of(from == to, Self::Helpers { from, to })
            }
            (
                Self::Relation { other, from, .. },
                Self::Relation {
                    other: same, to, ..
                },
            ) if other == same => {
                let (other, from, to) = (other.clone(), *from, *to);
                Sum::of(from == to, Self::Relation { other, from, to })
            }
            (Self::Field { id, from, .. }, Self::Field { id: same, to, .. }) if id == same => {
                let (id, from, to) = (*id, from.clone(), to.clone());
                Sum::of(from == to, Self::Field { id, from, to })
            }
            (Self::Repeat { from, .. }, Self::Repeat { to, .. }) => {
                let (from, to) = (*from, *to);
                Sum::of(from == to, Self::Repeat { from, to })
            }
            _ => Sum::Both,
        }
    }
}

impl Sum {
    fn of(is_back: bool, change: ChangeKind) -> Self {
        if is_back {
            Self::Nothing
        } else {
            Self::One(change)
        }
    }
}

impl Task {
    /// The last time that it went from one person to another.
    pub fn latest_handoff(&self) -> Option<Handoff> {
        match &self.told {
            Some(told) => told.handoff,
            None => self.handoffs().last(),
        }
    }

    /// Adds an entry. Someone who corrects their own last change right away
    /// leaves one entry, or none when everything is as before.
    pub(crate) fn record(&mut self, by: MemberId, at: Moment, what: ChangeKind) {
        let last = self
            .history
            .last()
            .filter(|last| last.by == by && at.minutes_since(last.at) <= SECOND_THOUGHTS);
        let what = match last.map_or(Sum::Both, |last| last.what.then(&what)) {
            Sum::Both => what,
            Sum::One(sum) => {
                self.history.pop();
                sum
            }
            Sum::Nothing => {
                self.history.pop();
                return;
            }
        };
        self.history.push(Change { by, at, what });
    }

    /// Every transfer from one person to another, the oldest first.
    pub fn handoffs(&self) -> impl DoubleEndedIterator<Item = Handoff> {
        self.history.iter().filter_map(|change| match change.what {
            ChangeKind::Owner { from, to } => Some(Handoff {
                from,
                to,
                at: change.at,
            }),
            _ => None,
        })
    }
}

stored! {
    struct Change { by, at, what }
    struct KeyIn { project, key }
}

stored! {
    enum ChangeKind {
        Created, Title { from, to }, Description { from, to }, Status { from, to },
        Priority { from, to }, Owner { from, to }, Dates { from, to }, Tagged(it), Untagged(it),
        StepAdded { id, text }, StepRenamed { id, from, to }, StepDone { id, text },
        StepReopened { id, text }, StepRemoved { id, text }, StepOwner { id, text, from, to },
        StepDue { id, text, from, to }, SubtaskAdded(it), SubtaskRemoved(it), Copied(it),
        Whole { from, to }, Project { from, to }, Helpers { from, to },
        Relation { other, from, to }, Field { id, from, to }, Repeat { from, to }, Repeated(it),
        FromTemplate(it),
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        ChangeKind, Due, MemberId, Moment, Priority, ProjectId, Task, TaskId, TaskStatus, mock,
        stages::standard_stage,
    };

    const ME: MemberId = MemberId(1);

    /// A task without any history.
    fn blank() -> Task {
        let workspace = mock::workspace();
        let mut task = workspace.task(TaskId(214)).expect("a mock task").clone();
        task.history.clear();
        task
    }

    fn status(from: TaskStatus, to: TaskStatus) -> ChangeKind {
        let [from, to] = [from, to].map(|kind| standard_stage(ProjectId(1), kind));
        ChangeKind::Status { from, to }
    }

    #[test]
    fn second_thoughts_leave_one_entry_or_none() {
        use TaskStatus::{Blocked, Done, NotStarted};
        let mut task = blank();
        let at = Moment::new(3, 9, 0);
        task.record(ME, at, status(NotStarted, Blocked));
        task.record(ME, at.plus_minutes(5), status(Blocked, Done));
        assert_eq!(task.history.len(), 1);
        assert_eq!(task.history[0].what, status(NotStarted, Done));

        task.record(ME, at.plus_minutes(6), status(Done, NotStarted));
        assert_eq!(task.history, []);
    }

    #[test]
    fn later_changes_and_those_of_others_stay_apart() {
        use TaskStatus::{Blocked, Done, NotStarted};
        let mut task = blank();
        let at = Moment::new(3, 9, 0);
        task.record(ME, at, status(NotStarted, Blocked));
        task.record(MemberId(2), at, status(Blocked, NotStarted));
        task.record(MemberId(2), at.plus_minutes(6), status(NotStarted, Done));
        let priority = ChangeKind::Priority {
            from: Priority::Normal,
            to: Priority::High,
        };
        task.record(MemberId(2), at.plus_minutes(6), priority);
        assert_eq!(task.history.len(), 4);
    }

    #[test]
    fn handing_a_task_over_by_mistake_is_no_handoff() {
        let mut workspace = mock::workspace();
        let id = TaskId(207);
        let before = workspace.task(id).expect("it exists").handoffs().count();
        assert!(workspace.set_task_owner(id, MemberId(4)));
        assert!(workspace.set_task_owner(id, ME));
        let task = workspace.task(id).expect("it exists");
        assert_eq!(task.handoffs().count(), before);
        assert_eq!(task.owner, ME);
    }

    #[test]
    fn every_change_of_a_task_is_recorded_once() {
        let mut workspace = mock::workspace();
        let id = TaskId(220);
        let start = workspace.task(id).expect("it exists").history.len();
        assert!(workspace.rename_task(id, "Lain"));
        assert!(workspace.describe_task(id, "Isi"));
        assert!(workspace.set_task_priority(id, Priority::Urgent));
        assert!(workspace.set_task_due(id, Some(Due::on(9))));
        assert!(workspace.add_step(id, "Satu"));
        let step = workspace.task(id).expect("it exists").steps[0].id;
        assert!(workspace.toggle_step(id, step));
        // Nothing changes, so nothing is recorded.
        assert!(!workspace.rename_task(id, "Lain"));
        let task = workspace.task(id).expect("it exists");
        let kinds: Vec<_> = task.history[start..].iter().map(|it| &it.what).collect();
        assert_eq!(kinds.len(), 6);
        let done = ChangeKind::StepDone {
            id: step,
            text: "Satu".into(),
        };
        assert_eq!(kinds[5], &done);
        assert!(task.history.is_sorted_by_key(|change| change.at));
    }

    #[test]
    fn a_description_that_is_taken_back_leaves_no_entry() {
        let mut workspace = mock::workspace();
        let id = TaskId(214);
        let before = workspace.task(id).expect("it exists").clone();
        assert!(workspace.describe_task(id, "Salah"));
        assert!(workspace.describe_task(id, &before.description));
        let task = workspace.task(id).expect("it exists");
        assert_eq!(task.history, before.history);
    }

    #[test]
    fn steps_with_the_same_text_keep_their_own_entries() {
        let mut workspace = mock::workspace();
        let id = TaskId(220);
        for _ in 0..2 {
            assert!(workspace.add_step(id, "Cek"));
        }
        let steps = &workspace.task(id).expect("it exists").steps;
        let [first, second] = [0, 1].map(|ix| steps[ix].id);
        assert!(workspace.toggle_step(id, second));
        assert!(workspace.rename_task(id, "Lain"));
        let before = workspace.task(id).expect("it exists").history.len();
        assert!(workspace.toggle_step(id, first));
        assert!(workspace.toggle_step(id, second));
        let task = workspace.task(id).expect("it exists");
        assert_eq!(task.history.len(), before + 2);
    }
}
