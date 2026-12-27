//! How a project is doing: what needs someone, who does what, and what was
//! finished.

use std::cmp::Reverse;

use crate::{
    ChangeKind, DueFilter, Filter, MemberId, ProjectId, Scope, Sort, StageId, StatusFilter, Task,
    TaskId, TaskStatus, Workspace, select,
};

/// How many weeks it looks back, with the current one.
const WEEKS: u32 = 8;
/// How many changes it names.
const LATEST: usize = 6;

/// Why a task needs someone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Concern {
    Blocked,
    Late,
    ThisWeek,
}

impl Concern {
    pub const ALL: [Self; 3] = [Self::Blocked, Self::Late, Self::ThisWeek];

    /// The page with exactly these tasks.
    pub fn filter(self) -> Filter {
        let (status, due) = match self {
            Self::Blocked => (StatusFilter::Kind(TaskStatus::Blocked), None),
            // A blocked task is named above, however late it is.
            Self::Late => (StatusFilter::Unblocked, Some(DueFilter::Late)),
            Self::ThisWeek => (StatusFilter::Unblocked, Some(DueFilter::ThisWeek)),
        };
        Filter {
            status: Some(status),
            due,
            ..Filter::default()
        }
    }
}

/// The unfinished work of one person, also what they only help with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Load {
    pub member: MemberId,
    pub open: usize,
}

impl Load {
    pub fn filter(self) -> Filter {
        Filter {
            owner: Some(self.member),
            status: Some(StatusFilter::Open),
            ..Filter::default()
        }
    }
}

/// What was finished between a Monday and the Sunday after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Week {
    pub monday: u32,
    pub finished: usize,
}

impl Week {
    pub fn filter(self) -> Filter {
        Filter {
            finished: Some(self.monday),
            ..Filter::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    /// The tasks of every concern, the most pressing first. Each task is in one
    /// of them at most.
    pub concerns: Vec<(Concern, Vec<TaskId>)>,
    /// Every status of the project, also one without tasks.
    pub stages: Vec<(StageId, usize)>,
    pub done: usize,
    pub total: usize,
    /// The people with work, the busiest first.
    pub loads: Vec<Load>,
    /// The oldest first.
    pub weeks: Vec<Week>,
    /// A task and the place of the change in its history, the newest first.
    pub latest: Vec<(TaskId, usize)>,
}

impl Workspace {
    pub fn overview(&self, project: ProjectId) -> Overview {
        let scope = Scope::Project(project);
        let tasks = select(self, scope, &Filter::default(), Sort::Manual);
        let concerns = Concern::ALL.map(|concern| {
            let sort = match concern {
                Concern::Blocked => Sort::Priority,
                _ => Sort::Due,
            };
            let tasks = select(self, scope, &concern.filter(), sort);
            (concern, tasks.iter().map(|task| task.id).collect())
        });
        let stages = self.stages(project).map(|stage| {
            let there = tasks.iter().filter(|task| task.stage() == stage.id);
            (stage.id, there.count())
        });
        let is_open = |task: &&&Task| task.status != TaskStatus::Done;
        let mut loads: Vec<Load> = Vec::new();
        for task in tasks.iter().filter(is_open) {
            for member in [task.owner].into_iter().chain(task.helpers()) {
                match loads.iter_mut().find(|load| load.member == member) {
                    Some(load) => load.open += 1,
                    None => loads.push(Load { member, open: 1 }),
                }
            }
        }
        loads.sort_by_key(|load| (Reverse(load.open), load.member));
        let monday = self.now().day() - self.now().weekday();
        let mut weeks: Vec<Week> = (0..WEEKS)
            .rev()
            .filter_map(|back| monday.checked_sub(back * 7))
            .map(|monday| Week {
                monday,
                finished: 0,
            })
            .collect();
        for day in tasks.iter().filter_map(|task| self.finished_day(task)) {
            if let Some(week) = weeks.iter_mut().find(|week| is_in_week(day, week.monday)) {
                week.finished += 1;
            }
        }
        let mut latest: Vec<_> = tasks
            .iter()
            .flat_map(|task| {
                let history = task.history.iter().enumerate();
                history.map(|(ix, change)| (change.at, task.id, ix))
            })
            .collect();
        latest.sort_unstable_by_key(|entry| Reverse(*entry));
        latest.truncate(LATEST);
        Overview {
            concerns: concerns.into_iter().collect(),
            stages: stages.collect(),
            done: tasks.iter().filter(|task| !is_open(task)).count(),
            total: tasks.len(),
            loads,
            weeks,
            latest: latest.into_iter().map(|(_, id, ix)| (id, ix)).collect(),
        }
    }

    /// The day a finished task was finished. One that nobody ever saw open was
    /// finished when it was made.
    pub(crate) fn finished_day(&self, task: &Task) -> Option<u32> {
        if task.status != TaskStatus::Done {
            return None;
        }
        if let Some(told) = &task.told {
            return told.finished_at.map(crate::Moment::day);
        }
        let is_done = |id| {
            let stage = self.stage(id);
            stage.is_some_and(|stage| stage.kind == TaskStatus::Done)
        };
        let mut changes = task.history.iter().rev();
        let finished = changes.find(|change| match change.what {
            ChangeKind::Status { from, to } => is_done(to) && !is_done(from),
            _ => false,
        });
        let change = finished.or(task.history.first())?;
        Some(change.at.day())
    }
}

pub(crate) fn is_in_week(day: u32, monday: u32) -> bool {
    (monday..monday + 7).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Priority, mock};

    const PROJECT: ProjectId = ProjectId(1);

    fn count(data: &Workspace, filter: &Filter) -> usize {
        select(data, Scope::Project(PROJECT), filter, Sort::Manual).len()
    }

    #[test]
    fn every_number_is_the_length_of_its_page() {
        let mut data = mock::workspace();
        mock::add_tasks(&mut data, PROJECT, 60);
        let overview = data.overview(PROJECT);
        for (concern, tasks) in &overview.concerns {
            assert_eq!(tasks.len(), count(&data, &concern.filter()), "{concern:?}");
        }
        for load in &overview.loads {
            assert_eq!(load.open, count(&data, &load.filter()), "{load:?}");
        }
        for week in &overview.weeks {
            assert_eq!(week.finished, count(&data, &week.filter()), "{week:?}");
        }
        for (stage, number) in &overview.stages {
            let filter = Filter {
                status: Some(StatusFilter::Stage(*stage)),
                ..Filter::default()
            };
            assert_eq!(*number, count(&data, &filter));
        }
        let sum: usize = overview.stages.iter().map(|(_, number)| number).sum();
        assert_eq!(sum, overview.total);
        assert!(overview.loads.is_sorted_by_key(|load| Reverse(load.open)));
    }

    #[test]
    fn a_task_is_named_once_however_much_is_wrong_with_it() {
        let mut data = mock::workspace();
        let overview = data.overview(PROJECT);
        let late = |overview: &Overview| overview.concerns[1].1.clone();
        let id = *late(&overview).first().expect("a late task");
        assert!(data.set_task_status(id, TaskStatus::Blocked));
        let overview = data.overview(PROJECT);
        assert!(overview.concerns[0].1.contains(&id));
        assert!(!late(&overview).contains(&id));
        let named = overview.concerns.iter().flat_map(|(_, tasks)| tasks);
        let mut named: Vec<_> = named.collect();
        let count = named.len();
        named.sort();
        named.dedup();
        assert_eq!(named.len(), count);
    }

    #[test]
    fn finishing_a_task_counts_in_this_week_until_it_opens_again() {
        let mut data = mock::workspace();
        let this_week = |data: &Workspace| {
            let weeks = data.overview(PROJECT).weeks;
            weeks.last().map(|week| week.finished)
        };
        let before = this_week(&data).expect("a week");
        data.set_task_status(TaskId(214), TaskStatus::Done);
        assert_eq!(this_week(&data), Some(before + 1));
        // A title that changes later does not finish it again.
        data.set_task_priority(TaskId(214), Priority::Urgent);
        assert_eq!(this_week(&data), Some(before + 1));
        data.set_task_status(TaskId(214), TaskStatus::InProgress);
        assert_eq!(this_week(&data), Some(before));
    }

    #[test]
    fn the_latest_changes_come_first() {
        let mut data = mock::workspace();
        data.set_task_priority(TaskId(205), Priority::Urgent);
        let overview = data.overview(PROJECT);
        assert_eq!(overview.latest.len(), LATEST);
        assert_eq!(overview.latest[0].0, TaskId(205));
        let times = overview.latest.iter().filter_map(|(id, ix)| {
            let change = data.task(*id)?.history.get(*ix)?;
            Some(Reverse(change.at))
        });
        assert!(times.is_sorted());
    }

    #[test]
    fn an_empty_project_has_nothing_to_say() {
        let mut data = mock::workspace();
        let tasks = data.tasks().filter(|task| task.project == PROJECT);
        let ids: Vec<_> = tasks.map(|task| task.id).collect();
        for id in ids {
            data.delete_task(id);
        }
        let overview = data.overview(PROJECT);
        assert_eq!(overview.total, 0);
        assert!(overview.loads.is_empty() && overview.latest.is_empty());
        assert!(overview.concerns.iter().all(|(_, tasks)| tasks.is_empty()));
    }
}
