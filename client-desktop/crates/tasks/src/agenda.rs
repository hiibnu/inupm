//! Tasks by the day they are due, and the weeks they are drawn in.

use std::{
    collections::BTreeMap,
    iter,
    ops::{Range, RangeInclusive},
};

use inupm_domain::{Moment, Month, Task, TaskId, TaskStatus};

/// Where a task stands in the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// As in [`Moment::day`].
    Day(u32),
    Undated,
}

#[derive(Default)]
pub struct Agenda {
    days: BTreeMap<u32, Vec<TaskId>>,
    undated: Vec<TaskId>,
    /// The tasks that take more than one day.
    spans: BTreeMap<TaskId, RangeInclusive<u32>>,
}

impl Agenda {
    /// Keeps the order of the tasks within a day, except that finished work
    /// comes last.
    pub fn new(tasks: &[&Task]) -> Self {
        let mut agenda = Self::default();
        let is_done = |task: &&&Task| task.status == TaskStatus::Done;
        let open = tasks.iter().filter(|task| !is_done(task));
        for task in open.chain(tasks.iter().filter(is_done)) {
            match task.due {
                Some(due) => agenda.days.entry(due.day()).or_default().push(task.id),
                None => agenda.undated.push(task.id),
            }
            if let Some(days) = task.days().filter(|days| days.start() < days.end()) {
                agenda.spans.insert(task.id, days);
            }
        }
        agenda
    }

    pub fn is_empty(&self) -> bool {
        self.days.is_empty() && self.undated.is_empty()
    }

    pub fn tasks(&self, slot: Slot) -> &[TaskId] {
        match slot {
            Slot::Day(day) => self.days.get(&day).map_or(&[], Vec::as_slice),
            Slot::Undated => &self.undated,
        }
    }

    /// The tasks of a slot that are not drawn across several days.
    pub fn singles(&self, slot: Slot) -> Vec<TaskId> {
        let tasks = self.tasks(slot).iter().copied();
        tasks.filter(|id| !self.spans.contains_key(id)).collect()
    }

    pub fn spans(&self) -> impl Iterator<Item = (TaskId, &RangeInclusive<u32>)> {
        self.spans.iter().map(|(id, days)| (*id, days))
    }

    /// The days that a task takes, if it is due.
    pub fn days_of(&self, id: TaskId) -> Option<RangeInclusive<u32>> {
        let span = self.spans.get(&id).cloned();
        span.or_else(|| match self.find(id)?.0 {
            Slot::Day(day) => Some(day..=day),
            Slot::Undated => None,
        })
    }

    /// How many tasks take a day, due then or later.
    pub fn on(&self, day: u32) -> usize {
        let across = self.spans.values().filter(|days| days.contains(&day));
        self.singles(Slot::Day(day)).len() + across.count()
    }

    /// Every slot with tasks: the days in order, then the tasks without one.
    fn slots(&self) -> impl Iterator<Item = (Slot, &[TaskId])> {
        let days = self.days.iter();
        let undated = (!self.undated.is_empty()).then_some(self.undated.as_slice());
        days.map(|(day, tasks)| (Slot::Day(*day), tasks.as_slice()))
            .chain(undated.map(|tasks| (Slot::Undated, tasks)))
    }

    /// The slot of a task, and its position there.
    pub fn find(&self, id: TaskId) -> Option<(Slot, usize)> {
        self.slots()
            .find_map(|(slot, tasks)| Some((slot, tasks.iter().position(|other| *other == id)?)))
    }

    pub fn all(&self) -> impl Iterator<Item = TaskId> {
        self.slots().flat_map(|(_, tasks)| tasks.iter().copied())
    }

    /// The tasks that take one of these days, by due date, then those without
    /// a date.
    pub fn within(&self, days: Range<u32>) -> impl Iterator<Item = TaskId> {
        let (last, until) = (days.end, days.end);
        let dated = self.days.range(days).flat_map(|(_, tasks)| tasks);
        let later = self.days.range(until..).flat_map(|(_, tasks)| tasks);
        let started = later.filter(move |id| {
            let span = self.spans.get(id);
            span.is_some_and(|span| *span.start() < last)
        });
        dated.chain(started).chain(&self.undated).copied()
    }

    /// How many tasks take one of these days.
    pub fn count(&self, days: Range<u32>) -> usize {
        self.within(days).count() - self.undated.len()
    }

    /// The tasks of the nearest slot before or after this one that has any.
    pub fn beside(&self, slot: Slot, forward: bool) -> Option<&[TaskId]> {
        let mut slots = self.slots();
        if forward {
            slots.find(|(other, _)| *other == slot)?;
            slots.next()
        } else {
            slots.take_while(|(other, _)| *other != slot).last()
        }
        .map(|(_, tasks)| tasks)
    }

    /// The tasks of the last of these days that has any.
    pub fn last_within(&self, days: Range<u32>) -> Option<&[TaskId]> {
        let last = self.days.range(days).next_back();
        last.map(|(_, tasks)| tasks.as_slice())
    }

    /// The day with tasks that is closest to this one.
    pub fn nearest(&self, day: u32) -> Option<u32> {
        let days = self.days.keys().copied();
        days.min_by_key(|other| other.abs_diff(day))
    }
}

/// What the calendar shows at once: whole weeks from Monday, either those that
/// a month touches or a single one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Weeks {
    /// The first day it is about.
    first: u32,
    /// The days before that one in its week.
    lead: u32,
    /// How many days it is about.
    length: u32,
    month: Option<Month>,
}

impl Weeks {
    pub fn of(month: Month) -> Self {
        let first = month.first_day();
        Self {
            first,
            lead: Moment::new(first, 0, 0).weekday(),
            length: month.days(),
            month: Some(month),
        }
    }

    /// The week that a day is in.
    pub fn around(day: u32) -> Self {
        let weekday = Moment::new(day, 0, 0).weekday();
        // The calendar begins in the middle of a week.
        let first = day.saturating_sub(weekday);
        let lead = weekday - (day - first);
        Self {
            first,
            lead,
            length: 7 - lead,
            month: None,
        }
    }

    pub fn is_month(self) -> bool {
        self.month.is_some()
    }

    /// The month shown, or the one that most of the week is in.
    pub fn month(self) -> Month {
        let middle = (self.first + 3).saturating_sub(self.lead);
        self.month
            .unwrap_or_else(|| Moment::new(middle, 0, 0).date().0)
    }

    /// The page after or before this one, unless the calendar begins here.
    pub fn turned(self, forward: bool) -> Option<Self> {
        match self.month {
            Some(month) if forward => Some(Self::of(month.next())),
            Some(month) => month.previous().map(Self::of),
            None if forward => Some(Self::around(self.first + self.length)),
            None => self.first.checked_sub(1).map(Self::around),
        }
    }

    pub fn count(self) -> u32 {
        (self.lead + self.length).div_ceil(7)
    }

    /// Nothing for days before the calendar begins.
    pub fn day(self, week: u32, weekday: u32) -> Option<u32> {
        (self.first + week * 7 + weekday).checked_sub(self.lead)
    }

    /// Every day on screen.
    pub fn days(self) -> Range<u32> {
        self.first.saturating_sub(self.lead)..self.first + self.count() * 7 - self.lead
    }

    /// A number for every week on screen, the same in a month and alone.
    pub fn rows(self) -> impl Iterator<Item = u64> {
        let first = u64::from(self.days().start);
        (0..self.count()).map(move |week| first + u64::from(week) * 7)
    }

    /// Without the days of other months around it.
    pub fn own_days(self) -> Range<u32> {
        self.first..self.first + self.length
    }

    pub fn week_of(self, day: u32) -> Option<u32> {
        let is_shown = self.days().contains(&day);
        is_shown.then(|| (day + self.lead - self.first) / 7)
    }
}

/// The tasks to draw where `room` rows fit, and how many are left out. The
/// note about the rest takes a row itself. The selected task is always drawn.
pub fn fit(tasks: &[TaskId], room: usize, selected: Option<TaskId>) -> (Vec<TaskId>, usize) {
    if tasks.len() <= room {
        return (tasks.to_vec(), 0);
    }
    let (shown, rest) = tasks.split_at(room.saturating_sub(1).max(1));
    let selected = selected.filter(|id| rest.contains(id));
    let kept = shown.len() - usize::from(selected.is_some());
    let shown = shown[..kept].iter().copied().chain(selected);
    (shown.collect(), rest.len())
}

/// The days of the week, from Monday.
pub fn weekdays() -> impl Iterator<Item = u32> {
    iter::successors(Some(0), |day| (*day < 6).then_some(day + 1))
}

#[cfg(test)]
mod tests {
    use inupm_domain::{Month, TaskId, TaskStatus, mock};

    use super::{Agenda, Slot, Weeks, fit};

    fn weeks(year: u32, number: u32) -> Weeks {
        Weeks::of(Month { year, number })
    }

    #[test]
    fn a_month_is_drawn_in_whole_weeks() {
        // January 2027 begins on a Friday, which is day 92.
        let january = weeks(2027, 1);
        assert_eq!((january.count(), january.days()), (5, 88..123));
        assert_eq!(january.day(0, 4), Some(92));
        assert_eq!(january.own_days(), 92..123);
        assert_eq!(january.week_of(92), Some(0));
        assert_eq!(january.week_of(122), Some(4));
        assert_eq!(january.week_of(123), None);
        assert_eq!(january.week_of(87), None);
        // February 2027 begins on a Monday and has exactly four weeks.
        assert_eq!(weeks(2027, 2).count(), 4);
        assert_eq!(weeks(2027, 5).count(), 6);
    }

    #[test]
    fn nothing_comes_before_the_first_day_of_the_calendar() {
        // October 2026 begins on a Thursday.
        let october = weeks(2026, 10);
        assert_eq!((october.day(0, 2), october.day(0, 3)), (None, Some(0)));
        assert_eq!(october.days(), 0..32);
        assert_eq!((october.week_of(0), october.week_of(4)), (Some(0), Some(1)));
    }

    #[test]
    fn a_week_is_a_page_of_its_own() {
        let week = Weeks::around(99);
        assert_eq!((week.count(), week.days()), (1, 95..102));
        assert_eq!(week, Weeks::around(95));
        assert_eq!(week, Weeks::around(101));
        assert_eq!(week.turned(true), Some(Weeks::around(102)));
        assert_eq!(week.turned(false), Some(Weeks::around(94)));
        assert_eq!(
            week.month(),
            Month {
                year: 2027,
                number: 1
            }
        );
        // The very first one begins on its Thursday.
        let first = Weeks::around(1);
        assert_eq!((first.days(), first.own_days()), (0..4, 0..4));
        assert_eq!((first.day(0, 2), first.day(0, 3)), (None, Some(0)));
        assert_eq!(first.turned(false), None);
        assert_eq!(first.turned(true), Some(Weeks::around(4)));
    }

    #[test]
    fn a_long_task_is_there_on_all_its_days() {
        let workspace = mock::workspace();
        let tasks: Vec<_> = workspace.tasks().collect();
        let agenda = Agenda::new(&tasks);
        let (id, days) = agenda.spans().next().expect("a task with a start");
        let (start, due) = (*days.start(), *days.end());
        assert_eq!(agenda.find(id).map(|it| it.0), Some(Slot::Day(due)));
        assert_eq!(agenda.days_of(id), Some(start..=due));
        assert!(!agenda.singles(Slot::Day(due)).contains(&id));
        // It is on screen before it is due, and only once.
        let shown = agenda.within(start..start + 1);
        assert_eq!(shown.filter(|other| *other == id).count(), 1);
        let shown = agenda.within(start..due + 1);
        assert_eq!(shown.filter(|other| *other == id).count(), 1);
    }

    #[test]
    fn every_task_has_one_slot_and_finished_work_comes_last() {
        let workspace = mock::workspace();
        let tasks: Vec<_> = workspace.tasks().collect();
        let agenda = Agenda::new(&tasks);
        assert_eq!(agenda.all().count(), tasks.len());
        for task in &tasks {
            let (slot, ix) = agenda.find(task.id).expect("in the calendar");
            let due = task.due.map_or(Slot::Undated, |due| Slot::Day(due.day()));
            assert_eq!(slot, due);
            assert_eq!(agenda.tasks(slot)[ix], task.id);
        }
        for (_, ids) in agenda.slots() {
            let is_done = |id: &TaskId| {
                let task = workspace.task(*id).expect("there");
                task.status == TaskStatus::Done
            };
            assert!(ids.is_sorted_by_key(is_done));
        }
    }

    #[test]
    fn neighbours_skip_empty_days() {
        let [a, b, c] = [1, 2, 3].map(TaskId);
        let agenda = Agenda {
            days: [(4, vec![a]), (9, vec![b])].into(),
            undated: vec![c],
            ..Agenda::default()
        };
        assert_eq!(agenda.beside(Slot::Day(4), true), Some(&[b][..]));
        assert_eq!(agenda.beside(Slot::Day(9), true), Some(&[c][..]));
        assert_eq!(agenda.beside(Slot::Undated, true), None);
        assert_eq!(agenda.beside(Slot::Undated, false), Some(&[b][..]));
        assert_eq!(agenda.beside(Slot::Day(4), false), None);
        assert_eq!((agenda.nearest(5), agenda.nearest(30)), (Some(4), Some(9)));
        assert_eq!(agenda.within(5..10).collect::<Vec<_>>(), [b, c]);
        assert_eq!(agenda.count(0..9), 1);
        assert_eq!(agenda.last_within(0..9), Some(&[a][..]));
        assert_eq!(agenda.last_within(5..9), None);
    }

    #[test]
    fn a_full_day_says_how_much_is_left_out() {
        let ids: Vec<_> = (1..=5).map(TaskId).collect();
        assert_eq!(fit(&ids, 5, None), (ids.clone(), 0));
        assert_eq!(fit(&ids, 3, None), (ids[..2].to_vec(), 3));
        assert_eq!(fit(&ids, 3, Some(ids[0])), (ids[..2].to_vec(), 3));
        assert_eq!(fit(&ids, 3, Some(ids[4])), (vec![ids[0], ids[4]], 3));
        assert_eq!(fit(&ids, 0, None), (vec![ids[0]], 4));
        assert_eq!(fit(&ids, 1, Some(ids[2])), (vec![ids[2]], 4));
    }
}
