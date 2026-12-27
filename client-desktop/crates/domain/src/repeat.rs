//! Work that comes back. Finishing a task makes the next one, so there is
//! always exactly one of them to do.

use crate::codec::{Damage, Read, Reader, Stored, Writer, stored};
use crate::{ChangeKind, Dates, Due, Moment, StageId, Task, TaskId, TaskStatus, Workspace};

/// Some days of the week, at least one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Weekdays(u8);

impl Weekdays {
    pub const MONDAY: Self = Self(1);
    pub const WORK_DAYS: Self = Self(0b1_1111);

    /// From days where 0 is Monday.
    pub fn new(days: impl IntoIterator<Item = u32>) -> Option<Self> {
        let days = days.into_iter().filter(|day| *day < 7);
        let set = days.fold(0, |set, day| set | 1 << day);
        (set > 0).then_some(Self(set))
    }

    pub fn contains(self, weekday: u32) -> bool {
        self.0 & 1 << weekday != 0
    }

    pub fn iter(self) -> impl Iterator<Item = u32> {
        (0..7).filter(move |day| self.contains(*day))
    }
}

/// How often a task comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Daily,
    /// From Monday to Friday.
    WorkDays,
    Weekly,
    Fortnightly,
    /// On a day of the month from 1, or the last one of a shorter month.
    Monthly(u32),
    On(Weekdays),
}

fn weekday(day: u32) -> u32 {
    Moment::new(day, 0, 0).weekday()
}

impl Repeat {
    /// The first day of the series after a day.
    pub fn next_after(self, day: u32) -> u32 {
        let next = |fits: &dyn Fn(u32) -> bool| {
            let mut days = day + 1..=day + 7;
            days.find(|day| fits(weekday(*day))).unwrap_or(day + 7)
        };
        match self {
            Self::Daily => day + 1,
            Self::WorkDays => next(&|weekday| weekday < 5),
            Self::Weekly => day + 7,
            Self::Fortnightly => day + 14,
            Self::On(days) => next(&|weekday| days.contains(weekday)),
            Self::Monthly(number) => {
                let (month, _) = Moment::new(day, 0, 0).date();
                [month, month.next()]
                    .into_iter()
                    .map(|month| month.first_day() + number.clamp(1, month.days()) - 1)
                    .find(|next| *next > day)
                    .unwrap_or(day + 1)
            }
        }
    }
}

/// What came after a finished task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FollowUp {
    /// The next task, then its parts.
    tasks: Vec<TaskId>,
    /// Returns to the finished task if it is opened again.
    repeat: Repeat,
}

impl FollowUp {
    /// One that a server made. It also takes it back, and knows how often.
    pub(crate) fn by_server(next: TaskId) -> Self {
        Self {
            tasks: vec![next],
            repeat: Repeat::Daily,
        }
    }

    pub(crate) fn next(&self) -> Option<TaskId> {
        self.tasks.first().copied()
    }
}

/// A task that was made because another one was finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextTask {
    pub finished: TaskId,
    pub next: TaskId,
    /// The status before it was finished.
    pub(crate) from: StageId,
}

impl Task {
    /// How often it comes back. A finished task handed that on to the next one.
    pub fn repeat(&self) -> Option<Repeat> {
        self.repeat
    }
}

impl Workspace {
    /// Says how often a task comes back, or stops it. A finished task does not.
    pub fn set_task_repeat(&mut self, id: TaskId, to: Option<Repeat>) -> bool {
        self.change_task(id, |task| {
            if task.status == TaskStatus::Done && to.is_some() {
                return None;
            }
            let from = std::mem::replace(&mut task.repeat, to);
            (from != to).then_some(ChangeKind::Repeat { from, to })
        })
    }

    /// The task that took over when this one was finished.
    pub fn next_of(&self, id: TaskId) -> Option<&Task> {
        let follow = self.task(id)?.follow_up.as_ref()?;
        self.task(*follow.tasks.first()?)
    }

    /// Every task that was made because another one was finished, the newest
    /// last. The interface tells about each once.
    pub fn repeats(&self) -> &[NextTask] {
        &self.setup.repeats
    }

    pub(crate) fn note_next(&mut self, made: NextTask) {
        self.setup.repeats.push(made);
    }

    /// Opens a finished task again, which takes the next one back as long as
    /// nobody worked on it.
    pub fn undo_repeat(&mut self, made: NextTask) -> bool {
        let is_newest = self.next_of(made.finished).map(|task| task.id) == Some(made.next);
        if !is_newest {
            return false;
        }
        let project = self.task(made.finished).map(|task| task.project);
        let from = self.stage(made.from).filter(|stage| {
            let is_live = self.is_stage_live(stage.id);
            is_live && Some(stage.project) == project
        });
        let from = from.map(|stage| stage.id);
        let first = project.map(|project| self.stage_for(project, TaskStatus::NotStarted));
        from.or(first)
            .is_some_and(|stage| self.set_task_stage(made.finished, stage))
    }

    /// Makes or removes the next task when another one is finished or opened
    /// again.
    pub(crate) fn follow_status(&mut self, id: TaskId, before: TaskStatus, from: StageId) {
        let Some(now) = self.task(id).map(|task| task.status) else {
            return;
        };
        match (before, now) {
            (TaskStatus::Done, TaskStatus::Done) => {}
            (_, TaskStatus::Done) => self.make_next(id, from),
            (TaskStatus::Done, _) => self.take_next_back(id),
            _ => {}
        }
    }

    fn make_next(&mut self, id: TaskId, from: StageId) {
        // A server makes the next one itself, or two people would make two.
        if self.is_on_server() || !self.can_change_task(id) {
            return;
        }
        let today = self.now().day();
        let Some(task) = self.tasks.get_mut(id) else {
            return;
        };
        let Some(repeat) = task.repeat.take() else {
            return;
        };
        let (title, key) = (task.title.clone(), task.key.clone());
        let old = task.due.map_or(today, Due::day);
        // What was missed is not made up for.
        let mut day = repeat.next_after(old);
        while day < today {
            day = repeat.next_after(day);
        }
        let later = day - old;
        let tasks = self.duplicate_task(id, &title, true);
        for copy in &tasks {
            if let Some(copy) = self.tasks.get_mut(*copy) {
                copy.put_off(later);
            }
        }
        let Some(next) = tasks.first().copied() else {
            return;
        };
        if let Some(next) = self.tasks.get_mut(next) {
            next.repeat = Some(repeat);
            next.due = next.due.or(Some(Due::on(day)));
            for change in &mut next.history {
                change.what = ChangeKind::Repeated(key.clone());
            }
        }
        if let Some(task) = self.tasks.get_mut(id) {
            task.follow_up = Some(FollowUp { tasks, repeat });
        }
        self.setup.repeats.push(NextTask {
            finished: id,
            next,
            from,
        });
    }

    /// A next task that someone worked on stays, and goes on repeating.
    fn take_next_back(&mut self, id: TaskId) {
        if self.is_on_server() || !self.can_change_task(id) {
            return;
        }
        let Some(follow) = self.tasks.get(&id).and_then(|task| task.follow_up.clone()) else {
            return;
        };
        if !follow.tasks.iter().all(|next| self.is_untouched(*next)) {
            return;
        }
        self.unmake_tasks(&follow.tasks);
        if let Some(task) = self.tasks.get_mut(id) {
            task.follow_up = None;
            task.repeat = Some(follow.repeat);
        }
    }

    /// A series goes on in one place, also when a next task returns after the
    /// finished one took the series back.
    pub(crate) fn settle_series(&mut self, id: TaskId) {
        let pairs = self.setup.repeats.iter();
        let pairs: Vec<_> = pairs
            .filter(|made| made.next == id || made.finished == id)
            .map(|made| (made.finished, made.next))
            .collect();
        for (finished, next) in pairs {
            let Some(repeat) = self.task(next).and_then(Task::repeat) else {
                continue;
            };
            let Some(old) = self.task(finished) else {
                continue;
            };
            let went_on = self.next_of(finished).map(|task| task.id);
            if went_on.is_some_and(|other| other != next) {
                if let Some(next) = self.tasks.get_mut(next) {
                    next.repeat = None;
                }
            } else if old.repeat.is_some() && old.follow_up.is_none() {
                let parts = self.subtasks(next).map(|part| part.id);
                let tasks = [next].into_iter().chain(parts).collect();
                if let Some(old) = self.tasks.get_mut(finished) {
                    old.repeat = None;
                    old.follow_up = Some(FollowUp { tasks, repeat });
                }
            }
        }
    }

    fn is_untouched(&self, id: TaskId) -> bool {
        self.task(id).is_none_or(|task| {
            task.history.len() == 1
                && task.comments.is_empty()
                && self.relations(id).is_empty()
                && !self.is_talked_about(id)
        })
    }
}

impl Task {
    /// Moves every date by some days.
    fn put_off(&mut self, days: u32) {
        let later = |due: Due| due.moved_to(due.day() + days);
        let dates = Dates {
            start: self
                .start
                .map(|start| Moment::new(start.day() + days, 0, 0)),
            due: self.due.map(later),
        };
        (self.start, self.due) = (dates.start, dates.due);
        for step in &mut self.steps {
            step.due = step.due.map(later);
        }
    }
}

stored! {
    struct FollowUp { tasks, repeat }
    struct NextTask { finished, next, from }
}

stored! {
    enum Repeat { Daily, WorkDays, Weekly, Fortnightly, Monthly(it), On(it) }
}

impl Stored for Weekdays {
    fn write(&self, out: &mut Writer) {
        self.0.write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        let days = u8::read(from)?;
        (1..1 << 7)
            .contains(&days)
            .then_some(Self(days))
            .ok_or(Damage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Month, mock, mock::TODAY};

    /// Due today, with steps and three parts. Today is Friday, 8 January 2027.
    const TASK: TaskId = TaskId(214);

    fn task(workspace: &Workspace, id: TaskId) -> &Task {
        workspace.task(id).expect("it exists")
    }

    #[test]
    fn a_series_finds_its_next_day() {
        assert_eq!(Repeat::Daily.next_after(TODAY), TODAY + 1);
        // Friday to Monday.
        assert_eq!(Repeat::WorkDays.next_after(TODAY), TODAY + 3);
        assert_eq!(Repeat::Weekly.next_after(TODAY), TODAY + 7);
        assert_eq!(Repeat::Fortnightly.next_after(TODAY), TODAY + 14);
        let days = Weekdays::new([1, 4]).expect("two days");
        assert_eq!(days.iter().collect::<Vec<_>>(), [1, 4]);
        assert_eq!(Repeat::On(days).next_after(TODAY), TODAY + 4);
        let friday = Weekdays::new([4]).expect("one day");
        assert_eq!(Repeat::On(friday).next_after(TODAY), TODAY + 7);
        assert_eq!(Weekdays::new([]), None);
    }

    #[test]
    fn a_month_without_the_day_ends_earlier_and_the_next_does_not() {
        let month = Month {
            year: 2027,
            number: 1,
        };
        let last = Repeat::Monthly(31);
        let mut day = month.first_day() + 30;
        let mut dates = Vec::new();
        for _ in 0..3 {
            day = last.next_after(day);
            dates.push(Moment::new(day, 0, 0).date().1);
        }
        assert_eq!(dates, [28, 31, 30]);
        // Earlier in the same month still counts.
        assert_eq!(last.next_after(month.first_day()), month.first_day() + 30);
    }

    #[test]
    fn finishing_makes_the_next_one_with_fresh_steps() {
        let mut workspace = mock::workspace();
        workspace.set_task_start(TASK, Some(Moment::new(TODAY - 1, 0, 0)));
        assert!(workspace.set_task_repeat(TASK, Some(Repeat::Weekly)));
        let count = workspace.tasks().count();
        let parts = workspace.subtasks(TASK).count();
        assert!(workspace.set_task_status(TASK, TaskStatus::Done));

        let next = workspace.next_of(TASK).expect("made");
        assert_eq!(workspace.tasks().count(), count + 1 + parts);
        assert_eq!(next.repeat(), Some(Repeat::Weekly));
        assert_eq!(task(&workspace, TASK).repeat(), None);
        assert_eq!(next.due.map(Due::day), Some(TODAY + 7));
        assert_eq!(next.start.map(Moment::day), Some(TODAY + 6));
        assert_eq!(next.status, TaskStatus::NotStarted);
        assert!(next.steps.iter().all(|step| !step.is_done));
        assert_eq!(next.steps[2].due.map(Due::day), Some(TODAY + 8));
        let key = task(&workspace, TASK).key.clone();
        assert_eq!(next.history[0].what, ChangeKind::Repeated(key));
        assert_eq!(workspace.repeats().len(), 1);
    }

    #[test]
    fn undo_of_finishing_removes_the_next_one() {
        let mut workspace = mock::workspace();
        workspace.set_task_repeat(TASK, Some(Repeat::Daily));
        let count = workspace.tasks().count();
        for _ in 0..2 {
            let from = task(&workspace, TASK).stage();
            assert!(workspace.set_task_status(TASK, TaskStatus::Done));
            let made = *workspace.repeats().last().expect("made");
            assert!(workspace.undo_repeat(made));
            assert!(!workspace.undo_repeat(made));
            assert_eq!(task(&workspace, TASK).stage(), from);
            assert_eq!(task(&workspace, TASK).repeat(), Some(Repeat::Daily));
            assert_eq!(workspace.tasks().count(), count);
            assert!(workspace.next_of(TASK).is_none());
        }
    }

    #[test]
    fn a_next_task_that_someone_changed_stays() {
        let mut workspace = mock::workspace();
        workspace.set_task_repeat(TASK, Some(Repeat::Daily));
        workspace.set_task_status(TASK, TaskStatus::Done);
        let next = workspace.next_of(TASK).expect("made").id;
        workspace.add_step(next, "Baru");
        workspace.set_task_status(TASK, TaskStatus::InProgress);
        assert!(workspace.task(next).is_some());
        // The series goes on there, and not twice.
        assert_eq!(task(&workspace, TASK).repeat(), None);
        let count = workspace.tasks().count();
        workspace.set_task_status(TASK, TaskStatus::Done);
        assert_eq!(workspace.tasks().count(), count);
    }

    #[test]
    fn missed_days_are_skipped_and_a_task_without_a_date_gets_one() {
        let mut workspace = mock::workspace();
        // Two days late.
        let late = TaskId(209);
        workspace.set_task_repeat(late, Some(Repeat::Daily));
        workspace.set_task_status(late, TaskStatus::Done);
        let next = workspace.next_of(late).expect("made");
        assert_eq!(next.due.map(Due::day), Some(TODAY));

        let undated = TaskId(220);
        workspace.set_task_repeat(undated, Some(Repeat::Weekly));
        workspace.set_task_status(undated, TaskStatus::Done);
        let next = workspace.next_of(undated).expect("made");
        assert_eq!(next.due.map(Due::day), Some(TODAY + 7));
    }

    #[test]
    fn a_stopped_series_ends() {
        let mut workspace = mock::workspace();
        workspace.set_task_repeat(TASK, Some(Repeat::Daily));
        assert!(workspace.set_task_repeat(TASK, None));
        workspace.set_task_status(TASK, TaskStatus::Done);
        assert!(workspace.next_of(TASK).is_none());
        assert!(!workspace.set_task_repeat(TASK, Some(Repeat::Daily)));
    }

    #[test]
    fn a_next_task_that_returns_does_not_make_two_series() {
        let count = |data: &Workspace| data.tasks().filter(|it| it.repeat().is_some()).count();
        for is_finished_again in [false, true] {
            let mut data = mock::workspace();
            let before = count(&data);
            data.set_task_repeat(TASK, Some(Repeat::Daily));
            data.set_task_status(TASK, TaskStatus::Done);
            let next = data.next_of(TASK).expect("made").id;
            let deleted = data.delete_task(next).expect("it exists");
            data.set_task_status(TASK, TaskStatus::InProgress);
            if is_finished_again {
                data.set_task_status(TASK, TaskStatus::Done);
            }
            assert!(data.restore_task(&deleted));
            assert_eq!(count(&data), before + 1);
        }
    }

    #[test]
    fn a_deleted_next_task_gives_the_series_back() {
        let mut workspace = mock::workspace();
        workspace.set_task_repeat(TASK, Some(Repeat::Daily));
        workspace.set_task_status(TASK, TaskStatus::Done);
        let next = workspace.next_of(TASK).expect("made").id;
        assert!(workspace.delete_task(next).is_some());
        assert!(workspace.next_of(TASK).is_none());
        workspace.set_task_status(TASK, TaskStatus::InProgress);
        assert_eq!(task(&workspace, TASK).repeat(), Some(Repeat::Daily));
    }
}
