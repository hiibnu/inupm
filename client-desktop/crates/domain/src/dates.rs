//! When a task starts and when it is due.

use crate::codec::stored;
use std::ops::RangeInclusive;

use crate::{ChangeKind, Moment, Task, TaskId, TaskStatus, Workspace};

/// Someone who names no time has until the end of the working day.
const END_OF_WORK: (u32, u32) = (17, 0);

/// A due date, with a time of day only if someone chose one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Due {
    at: Moment,
    has_time: bool,
}

impl Due {
    /// Due some time on a day.
    pub const fn on(day: u32) -> Self {
        let (hour, minute) = END_OF_WORK;
        Self {
            at: Moment::new(day, hour, minute),
            has_time: false,
        }
    }

    /// Due at a time that someone chose.
    pub const fn at(at: Moment) -> Self {
        Self { at, has_time: true }
    }

    pub const fn moment(self) -> Moment {
        self.at
    }

    pub const fn day(self) -> u32 {
        self.at.day()
    }

    /// Hour and minute, if someone chose them.
    pub fn time(self) -> Option<(u32, u32)> {
        self.has_time.then(|| (self.at.hour(), self.at.minute()))
    }

    #[must_use]
    pub fn with_time(self, time: Option<(u32, u32)>) -> Self {
        time.map_or(Self::on(self.day()), |(hour, minute)| {
            Self::at(Moment::new(self.day(), hour, minute))
        })
    }

    /// Whether its day has passed, or the time that someone chose.
    pub fn is_past(self, now: Moment) -> bool {
        self.day() < now.day() || self.has_time && self.at < now
    }

    /// The same time on another day.
    #[must_use]
    pub fn moved_to(self, day: u32) -> Self {
        Self::on(day).with_time(self.time())
    }
}

/// The end of a task that someone pulls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Start,
    Due,
}

/// The days that a task takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dates {
    /// The beginning of a day, never one after the due date.
    pub start: Option<Moment>,
    pub due: Option<Due>,
}

impl Dates {
    pub fn is_possible(self) -> bool {
        match (self.start, self.due) {
            (Some(start), Some(due)) => start.day() <= due.day(),
            _ => true,
        }
    }

    /// Both dates moved so that the task is due on a day. It takes as long as
    /// before.
    #[must_use]
    pub fn moved_to(self, day: u32) -> Self {
        let Some(due) = self.due else {
            return self.due_on(Some(Due::on(day)));
        };
        let start = self.start.map(|start| {
            let length = due.day().saturating_sub(start.day());
            day_start(day.saturating_sub(length))
        });
        let due = Some(due.moved_to(day));
        Self { start, due }
    }

    /// Both dates moved by some days, but not before the first day there is.
    #[must_use]
    pub fn shifted(self, days: i32) -> Self {
        let Some(due) = self.due else {
            return self;
        };
        let first = self.start.map_or(due.day(), Moment::day);
        let days = days.max(first.try_into().map_or(i32::MIN, i32::wrapping_neg));
        self.moved_to(due.day().saturating_add_signed(days))
    }

    /// One end moved by some days, never past the other. A task without a start
    /// takes a single day, and gets one once it takes more.
    #[must_use]
    pub fn stretched(self, end: End, days: i32) -> Self {
        let Some(due) = self.due else {
            return self;
        };
        let start = self.start.map_or(due.day(), Moment::day);
        let (first, last) = match end {
            End::Start => (start.saturating_add_signed(days).min(due.day()), due.day()),
            End::Due => (start, due.day().saturating_add_signed(days).max(start)),
        };
        Self {
            start: (self.start.is_some() || first < last).then(|| day_start(first)),
            due: Some(due.moved_to(last)),
        }
    }

    /// Another due date. A start that would come after it moves to its day.
    #[must_use]
    pub fn due_on(self, due: Option<Due>) -> Self {
        let start = self.start.map(|start| match due {
            Some(due) => day_start(start.day().min(due.day())),
            None => start,
        });
        Self { start, due }
    }
}

const fn day_start(day: u32) -> Moment {
    Moment::new(day, 0, 0)
}

impl Task {
    pub fn dates(&self) -> Dates {
        Dates {
            start: self.start,
            due: self.due,
        }
    }

    /// The days from its start to its due date. Without a start, that is only
    /// the last one.
    pub fn days(&self) -> Option<RangeInclusive<u32>> {
        let due = self.due?.day();
        Some(self.start.map_or(due, |start| start.day().min(due))..=due)
    }

    /// Whole days past the due date. Finished work is never late.
    pub fn days_late(&self, now: Moment) -> u32 {
        match self.due {
            Some(due) if self.status != TaskStatus::Done => now.day().saturating_sub(due.day()),
            _ => 0,
        }
    }

    /// Whether its day has passed, or the time that someone chose.
    pub fn is_late(&self, now: Moment) -> bool {
        self.status != TaskStatus::Done && self.due.is_some_and(|due| due.is_past(now))
    }
}

impl Workspace {
    /// Changes both dates at once. A start after the due date changes nothing.
    pub fn set_task_dates(&mut self, id: TaskId, to: Dates) -> bool {
        let start = to.start.map(|start| day_start(start.day()));
        let to = Dates { start, ..to };
        to.is_possible()
            && self.change_task(id, |task| {
                let from = task.dates();
                (task.start, task.due) = (to.start, to.due);
                (from != to).then_some(ChangeKind::Dates { from, to })
            })
    }

    pub fn set_task_due(&mut self, id: TaskId, to: Option<Due>) -> bool {
        let dates = self.task(id).map(|task| task.dates().due_on(to));
        dates.is_some_and(|dates| self.set_task_dates(id, dates))
    }

    /// Says when work on a task begins. Fails for a day after the due date.
    pub fn set_task_start(&mut self, id: TaskId, start: Option<Moment>) -> bool {
        let dates = self.task(id).map(|task| Dates {
            start,
            ..task.dates()
        });
        dates.is_some_and(|dates| self.set_task_dates(id, dates))
    }

    /// Moves a task as a whole, so that it is due on a day.
    pub fn move_task_to_day(&mut self, id: TaskId, day: u32) -> bool {
        let dates = self.task(id).map(|task| task.dates().moved_to(day));
        dates.is_some_and(|dates| self.set_task_dates(id, dates))
    }
}

stored! {
    struct Due { at, has_time }
    struct Dates { start, due }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    /// Due today, without a start.
    const TASK: TaskId = TaskId(214);

    fn dates(workspace: &Workspace) -> Dates {
        workspace.task(TASK).expect("it exists").dates()
    }

    fn day(day: u32) -> Moment {
        Moment::new(day, 0, 0)
    }

    #[test]
    fn a_start_is_never_after_the_due_date() {
        let mut workspace = mock::workspace();
        workspace.set_task_due(TASK, Some(Due::on(100)));
        assert!(!workspace.set_task_start(TASK, Some(day(101))));
        assert!(workspace.set_task_start(TASK, Some(Moment::new(97, 9, 30))));
        assert_eq!(dates(&workspace).start, Some(day(97)));
        let task = workspace.task(TASK).expect("it exists");
        assert_eq!(task.days(), Some(97..=100));

        assert!(workspace.set_task_due(TASK, Some(Due::on(95))));
        assert_eq!(dates(&workspace).start, Some(day(95)));
        // Without a due date the start stays, and there are no days to draw.
        assert!(workspace.set_task_due(TASK, None));
        assert_eq!(dates(&workspace).start, Some(day(95)));
        assert_eq!(workspace.task(TASK).expect("it exists").days(), None);
    }

    #[test]
    fn a_task_moves_with_its_start_and_its_time() {
        let mut workspace = mock::workspace();
        let due = Due::at(Moment::new(100, 9, 30));
        workspace.set_task_dates(
            TASK,
            Dates {
                start: Some(day(98)),
                due: Some(due),
            },
        );
        assert!(workspace.move_task_to_day(TASK, 110));
        let moved = dates(&workspace);
        assert_eq!(moved.start, Some(day(108)));
        assert_eq!(moved.due.and_then(Due::time), Some((9, 30)));
        assert_eq!(moved.due.map(Due::day), Some(110));
        assert!(!workspace.move_task_to_day(TASK, 110));
    }

    #[test]
    fn an_end_never_passes_the_other() {
        let due = |day| Some(Due::on(day));
        let single = Dates {
            start: None,
            due: due(99),
        };
        let long = Dates {
            start: Some(day(97)),
            due: due(99),
        };
        // Pulled apart, a single day becomes several.
        assert_eq!(single.stretched(End::Start, -2), long);
        let later = single.stretched(End::Due, 2);
        assert_eq!((later.start, later.due), (Some(day(99)), due(101)));
        assert_eq!(single.stretched(End::Start, 3), single);
        assert_eq!(single.stretched(End::Due, -3), single);

        let short = long.stretched(End::Start, 9);
        assert_eq!((short.start, short.due), (Some(day(99)), due(99)));
        let short = long.stretched(End::Due, -9);
        assert_eq!((short.start, short.due), (Some(day(97)), due(97)));
        assert_eq!(Dates::default().stretched(End::Due, 1), Dates::default());
    }

    #[test]
    fn a_shift_keeps_the_length_also_at_the_first_day() {
        let dates = Dates {
            start: Some(day(2)),
            due: Some(Due::on(5)),
        };
        let earlier = dates.shifted(-9);
        assert_eq!(earlier.start, Some(day(0)));
        assert_eq!(earlier.due, Some(Due::on(3)));
        assert_eq!(dates.shifted(4).due, Some(Due::on(9)));
        assert_eq!(Dates::default().shifted(4), Dates::default());
    }

    #[test]
    fn a_time_that_was_chosen_differs_from_the_end_of_the_day() {
        let plain = Due::on(99);
        let chosen = plain.with_time(Some((17, 0)));
        assert_eq!(plain.moment(), chosen.moment());
        assert_ne!(plain, chosen);
        assert_eq!((plain.time(), chosen.time()), (None, Some((17, 0))));
        assert_eq!(chosen.with_time(None), plain);
    }

    #[test]
    fn a_task_is_late_after_its_time_or_its_day() {
        let mut workspace = mock::workspace();
        let now = workspace.now();
        let is_late = |workspace: &mut Workspace, due| {
            workspace.set_task_due(TASK, Some(due));
            workspace.task(TASK).expect("it exists").is_late(now)
        };
        assert!(!is_late(&mut workspace, Due::on(now.day())));
        assert!(is_late(&mut workspace, Due::on(now.day() - 1)));
        let early = Due::at(Moment::new(now.day(), 9, 0));
        assert!(is_late(&mut workspace, early));
        workspace.set_task_status(TASK, TaskStatus::Done);
        assert!(!workspace.task(TASK).expect("it exists").is_late(now));
    }

    #[test]
    fn moving_back_and_forth_leaves_no_trace() {
        let mut workspace = mock::workspace();
        let before = workspace.task(TASK).expect("it exists").history.clone();
        let day = dates(&workspace).due.expect("a due date").day();
        workspace.set_task_start(TASK, Some(Moment::new(day - 2, 0, 0)));
        workspace.move_task_to_day(TASK, day + 3);
        let history = &workspace.task(TASK).expect("it exists").history;
        assert_eq!(history.len(), before.len() + 1);
        workspace.move_task_to_day(TASK, day);
        workspace.set_task_start(TASK, None);
        assert_eq!(workspace.task(TASK).expect("it exists").history, before);
    }
}
