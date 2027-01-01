//! What the company wants to reach in a quarter, and how people say it goes.

use crate::codec::stored;
use std::sync::Arc;

use inupm_protocol::{Capability, Quarter as WireQuarter, limits};

use crate::{
    Amount, CheckInId, GoalId, InboxReason, InboxSource, Member, MemberId, Moment, Month,
    Permission, ProjectId, Query, ResultId, SetupChange, Task, TaskId, TaskStatus, Workspace,
    setup::{Entry, check_name},
    sync::KnownGoal,
};

/// More than this is a plan, not a goal.
pub const MOST_RESULTS: usize = limits::GOAL_RESULTS;

/// Three months, counted from January.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quarter {
    pub year: u32,
    /// From 1 to 4.
    pub number: u32,
}

impl Quarter {
    pub fn of(moment: Moment) -> Self {
        let (Month { year, number }, _) = moment.date();
        Self {
            year,
            number: (number - 1) / 3 + 1,
        }
    }

    #[must_use]
    pub fn next(self) -> Self {
        match self.number {
            4 => Self {
                year: self.year + 1,
                number: 1,
            },
            number => Self {
                number: number + 1,
                ..self
            },
        }
    }

    #[must_use]
    pub fn previous(self) -> Self {
        match self.number {
            1 => Self {
                year: self.year.saturating_sub(1),
                number: 4,
            },
            number => Self {
                number: number - 1,
                ..self
            },
        }
    }

    /// Nothing if a server would not take it.
    pub(crate) fn on_wire(self) -> Option<WireQuarter> {
        let quarter = WireQuarter {
            year: self.year.try_into().ok()?,
            number: self.number.try_into().ok()?,
        };
        quarter.is_valid().then_some(quarter)
    }
}

/// How people judge a goal. Nothing computes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalStatus {
    OnTrack,
    AtRisk,
    Behind,
}

impl GoalStatus {
    pub const ALL: [Self; 3] = [Self::OnTrack, Self::AtRisk, Self::Behind];
}

/// How a result is measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Measure {
    /// Check-ins say where it stands between the two.
    Number {
        from: Amount,
        to: Amount,
        /// What is counted, such as "gudang". May be empty.
        unit: Arc<str>,
    },
    /// The share of the linked tasks that are finished.
    Tasks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyResult {
    /// [`ResultId::NEW`] until the goal is saved.
    pub id: ResultId,
    pub title: Arc<str>,
    pub measure: Measure,
}

impl ResultId {
    pub const NEW: Self = Self(0);
}

/// Everything about a goal that is written down once and edited as a whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalPlan {
    pub title: Arc<str>,
    pub owner: MemberId,
    pub quarter: Quarter,
    pub results: Vec<KeyResult>,
    pub projects: Vec<ProjectId>,
    pub tasks: Vec<TaskId>,
}

/// What someone said about a goal on a day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckIn {
    pub id: CheckInId,
    pub by: MemberId,
    pub at: Moment,
    pub status: GoalStatus,
    pub note: Arc<str>,
    /// The results that moved, with where they stand now.
    pub values: Vec<(ResultId, Amount)>,
    pub(crate) is_gone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    pub id: GoalId,
    pub plan: GoalPlan,
    /// Also those that were taken back, the oldest first. Ask
    /// [`Goal::check_ins`].
    pub(crate) check_ins: Vec<CheckIn>,
    pub(crate) is_gone: bool,
    pub(crate) loaded: Loaded<KnownGoal>,
}

/// What a goal or a rule on a server was written from, with the time zone, as
/// long as nobody changed it here since. It is not in a file, and two of them
/// are equal whatever it says.
#[derive(Clone, Debug)]
pub(crate) struct Loaded<T>(pub Option<(Arc<T>, i64)>);

impl<T> Loaded<T> {
    /// Whether the screen shows just this, and nobody changed it there.
    pub fn is_from(&self, known: &Arc<T>, utc_offset: i64) -> bool {
        let from = self.0.as_ref();
        from.is_some_and(|(from, offset)| Arc::ptr_eq(from, known) && *offset == utc_offset)
    }
}

impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> PartialEq for Loaded<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T> Eq for Loaded<T> {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalProblem {
    NoTitle,
    LongTitle,
    NoResult,
    /// The result with this place has no words or too many, or its number goes
    /// nowhere.
    UnclearResult(usize),
    ManyResults,
    ManyProjects,
    /// Too long ago, or too far away.
    WrongQuarter,
    /// Only [`Workspace::goal_owners`] can be chosen.
    WrongOwner,
    /// The goal is gone, or the current member sees none any more.
    NotAllowed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GoalTrait {
    /// Without the tasks, which are linked one by one.
    Plan(GoalPlan),
    Link(TaskId, Link),
    IsGone(bool),
    IsCheckInGone(CheckInId, bool),
}

/// The place of a linked task in its goal, or none while it is not linked. Two
/// links are equal in any place, because other tasks move them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    pub place: Option<usize>,
}

impl PartialEq for Link {
    fn eq(&self, other: &Self) -> bool {
        self.place.is_some() == other.place.is_some()
    }
}

impl Eq for Link {}

/// The aspect of [`GoalTrait::Plan`].
pub(crate) const PLAN: u64 = 0;
/// Tells tasks from check-ins, which count from the bottom.
pub(crate) const LINKS: u64 = 1 << 63;

impl Entry for Goal {
    type Id = GoalId;
    type Trait = GoalTrait;

    fn id(&self) -> GoalId {
        self.id
    }

    fn aspect(of: &GoalTrait) -> u64 {
        match of {
            GoalTrait::Plan(_) => PLAN,
            GoalTrait::IsGone(_) => 1,
            GoalTrait::IsCheckInGone(id, _) => 2 + id.0,
            GoalTrait::Link(task, _) => LINKS | task.0,
        }
    }

    fn swap(&mut self, to: GoalTrait) -> Option<GoalTrait> {
        self.loaded = Loaded::default();
        Some(match to {
            GoalTrait::Plan(mut to) => {
                to.tasks = std::mem::take(&mut self.plan.tasks);
                GoalTrait::Plan(std::mem::replace(&mut self.plan, to))
            }
            GoalTrait::Link(task, Link { place: to }) => {
                let tasks = &mut self.plan.tasks;
                let from = tasks.iter().position(|other| *other == task);
                if let Some(ix) = from {
                    tasks.remove(ix);
                }
                if let Some(ix) = to {
                    tasks.insert(ix.min(tasks.len()), task);
                }
                GoalTrait::Link(task, Link { place: from })
            }
            GoalTrait::IsGone(to) => GoalTrait::IsGone(std::mem::replace(&mut self.is_gone, to)),
            GoalTrait::IsCheckInGone(id, to) => {
                let news = self.check_ins.iter_mut().find(|news| news.id == id)?;
                GoalTrait::IsCheckInGone(id, std::mem::replace(&mut news.is_gone, to))
            }
        })
    }
}

impl Goal {
    /// The newest first.
    pub fn check_ins(&self) -> impl Iterator<Item = &CheckIn> {
        self.check_ins.iter().rev().filter(|news| !news.is_gone)
    }

    /// What the last check-in said. A new goal has no status yet.
    pub fn status(&self) -> Option<GoalStatus> {
        self.check_ins().next().map(|news| news.status)
    }

    /// Where a counted result stands.
    pub fn value(&self, result: &KeyResult) -> Option<Amount> {
        let Measure::Number { from, .. } = result.measure else {
            return None;
        };
        let mut said = self.check_ins().flat_map(|news| &news.values);
        let last = said.find(|(id, _)| *id == result.id);
        Some(last.map_or(from, |(_, value)| *value))
    }

    /// Where the results stood before a check-in that is on record.
    pub fn values_before(&self, news: CheckInId, result: ResultId) -> Option<Amount> {
        let older = self.check_ins().skip_while(|it| it.id != news).skip(1);
        let mut said = older.flat_map(|news| &news.values);
        if let Some((_, value)) = said.find(|(id, _)| *id == result) {
            return Some(*value);
        }
        let result = self.plan.results.iter().find(|it| it.id == result)?;
        match result.measure {
            Measure::Number { from, .. } => Some(from),
            Measure::Tasks => None,
        }
    }
}

impl Workspace {
    /// Every goal of a quarter, in the order they were made.
    pub fn goals(&self, quarter: Quarter) -> impl Iterator<Item = &Goal> {
        let goals = self.living_goals();
        goals.filter(move |goal| goal.plan.quarter == quarter)
    }

    /// The goals of this quarter that a project works towards.
    pub fn goals_of(&self, project: ProjectId) -> impl Iterator<Item = &Goal> {
        let goals = self.goals(Quarter::of(self.now()));
        goals.filter(move |goal| goal.plan.projects.contains(&project))
    }

    pub(crate) fn living_goals(&self) -> impl Iterator<Item = &Goal> {
        let may_see = self.can_set_goals();
        let goals = self.setup.goals.items.iter();
        goals.filter(move |goal| may_see && !goal.is_gone)
    }

    pub fn goal(&self, id: GoalId) -> Option<&Goal> {
        let goal = self.setup.goals.get(id)?;
        (!goal.is_gone && self.can_set_goals()).then_some(goal)
    }

    /// Whether the current member sees goals, and so may do everything with
    /// them.
    pub fn can_set_goals(&self) -> bool {
        self.may(Permission::SeeOpenPlaces) && self.offers(Capability::Goals)
    }

    /// The people who can be chosen as the owner of a goal. A guest would not
    /// see it.
    pub fn goal_owners(&self) -> impl Iterator<Item = &Member> {
        let members = self.members.iter();
        members.filter(|it| it.access.may(Permission::SeeOpenPlaces))
    }

    /// Whether a task can count towards a goal for everybody who sees goals.
    pub(crate) fn can_count(&self, task: TaskId) -> bool {
        self.task(task).is_some() && !self.is_private_task(task)
    }

    /// The tasks that count towards a goal, each once. Those of a private or
    /// deleted project stay out.
    pub fn goal_tasks(&self, goal: &Goal) -> Vec<&Task> {
        let plan = &goal.plan;
        self.tasks()
            .filter(|task| plan.tasks.contains(&task.id) || plan.projects.contains(&task.project))
            .filter(|task| !self.is_private(task.project))
            .collect()
    }

    /// Finished tasks out of all linked tasks.
    pub fn goal_task_count(&self, goal: &Goal) -> (usize, usize) {
        let tasks = self.goal_tasks(goal);
        let done = tasks.iter().filter(|it| it.status == TaskStatus::Done);
        (done.count(), tasks.len())
    }

    /// How far a result is, in percent.
    pub fn result_progress(&self, goal: &Goal, result: &KeyResult) -> u32 {
        if let Measure::Number { from, to, .. } = &result.measure
            && let Some(now) = goal.value(result)
        {
            return now.progress(*from, *to);
        }
        let (done, all) = self.goal_task_count(goal);
        let percent = (done * 100).checked_div(all).unwrap_or(0);
        u32::try_from(percent).unwrap_or(100)
    }

    /// How far a goal is, in percent. Every result weighs the same.
    pub fn goal_progress(&self, goal: &Goal) -> u32 {
        let results = &goal.plan.results;
        let sum: u32 = results
            .iter()
            .map(|result| self.result_progress(goal, result))
            .sum();
        let count = u32::try_from(results.len()).unwrap_or(1);
        sum.checked_div(count).unwrap_or(0)
    }

    /// Writes a new goal down, or changes one, which keeps its linked tasks as
    /// they are. Nothing to take back means that nothing changed.
    pub fn save_goal(
        &mut self,
        id: Option<GoalId>,
        plan: GoalPlan,
    ) -> Result<(GoalId, Option<SetupChange>), GoalProblem> {
        if !self.can_set_goals() {
            return Err(GoalProblem::NotAllowed);
        }
        let known = match id {
            Some(id) => Some(self.goal(id).ok_or(GoalProblem::NotAllowed)?.plan.clone()),
            None => None,
        };
        let mut plan = self.check_plan(plan, known.as_ref())?;
        for result in &mut plan.results {
            if result.id == ResultId::NEW {
                result.id = ResultId(self.next_goal_id());
            }
        }
        self.sort_plan(&mut plan);
        if let Some(id) = id {
            plan.tasks.clear();
            let change = self.setup.goals.change(id, GoalTrait::Plan(plan));
            return Ok((id, change.map(SetupChange::Goal)));
        }
        let id = GoalId(self.next_goal_id());
        self.setup.goals.items.push(Goal {
            id,
            plan,
            check_ins: Vec::new(),
            is_gone: true,
            loaded: Loaded::default(),
        });
        let made = self.setup.goals.change(id, GoalTrait::IsGone(false));
        Ok((id, made.map(SetupChange::Goal)))
    }

    fn next_goal_id(&mut self) -> u64 {
        let id = self.mint_id();
        id.unwrap_or_else(|| self.setup.goals.next_id())
    }

    /// A server keeps lists in the order of their IDs.
    pub(crate) fn sort_plan(&self, plan: &mut GoalPlan) {
        if self.is_on_server() {
            plan.results.sort_by_key(|it| it.id);
            plan.projects.sort_unstable();
            plan.tasks.sort_unstable();
        }
    }

    /// Cleans a plan. What it has in common with the one from before stays as
    /// it is, because a file can hold more than is allowed today.
    fn check_plan(
        &self,
        mut plan: GoalPlan,
        known: Option<&GoalPlan>,
    ) -> Result<GoalPlan, GoalProblem> {
        let title = check_name(&plan.title.replace('\0', ""), limits::GOAL_TITLE);
        plan.title = title
            .map_err(|problem| match problem {
                crate::NameProblem::TooLong => GoalProblem::LongTitle,
                _ => GoalProblem::NoTitle,
            })?
            .into();
        if plan.results.is_empty() {
            return Err(GoalProblem::NoResult);
        }
        if plan.results.len() > known.map_or(0, |it| it.results.len()).max(MOST_RESULTS) {
            return Err(GoalProblem::ManyResults);
        }
        for (ix, result) in plan.results.iter_mut().enumerate() {
            if !known.is_some_and(|it| it.results.contains(result)) {
                clean_result(result).ok_or(GoalProblem::UnclearResult(ix))?;
            }
        }
        let wanted = std::mem::take(&mut plan.projects);
        for id in wanted {
            let was_there = known.is_some_and(|it| it.projects.contains(&id));
            let can_count = self.project(id).is_some_and(|it| !it.is_private());
            if (was_there || can_count) && !plan.projects.contains(&id) {
                plan.projects.push(id);
            }
        }
        if let Some(known) = known {
            let before = known.projects.len();
            if plan.projects.len() > before.max(limits::GOAL_PROJECTS) {
                return Err(GoalProblem::ManyProjects);
            }
            // The same ones in another order are no change.
            if plan.projects.len() == before
                && plan.projects.iter().all(|it| known.projects.contains(it))
            {
                plan.projects.clone_from(&known.projects);
            }
        } else if plan.projects.len() > limits::GOAL_PROJECTS {
            return Err(GoalProblem::ManyProjects);
        }
        let mut tasks = Vec::new();
        for id in plan.tasks {
            if self.can_count(id) && !tasks.contains(&id) {
                tasks.push(id);
            }
        }
        plan.tasks = tasks;
        if known.is_none_or(|it| it.quarter != plan.quarter) && plan.quarter.on_wire().is_none() {
            return Err(GoalProblem::WrongQuarter);
        }
        let is_owner = || self.goal_owners().any(|it| it.id == plan.owner);
        if known.is_none_or(|it| it.owner != plan.owner) && !is_owner() {
            return Err(GoalProblem::WrongOwner);
        }
        Ok(plan)
    }

    pub fn delete_goal(&mut self, id: GoalId) -> Option<SetupChange> {
        self.goal(id)?;
        let change = self.setup.goals.change(id, GoalTrait::IsGone(true));
        change.map(SetupChange::Goal)
    }

    /// Tasks that do not count towards a goal yet. A private one would count
    /// for one person only.
    pub fn possible_goal_tasks(&self, id: GoalId, query: &Query) -> Vec<TaskId> {
        let Some(goal) = self.goal(id) else {
            return Vec::new();
        };
        let counted: Vec<_> = self.goal_tasks(goal).iter().map(|task| task.id).collect();
        let mut found = self.find_tasks(query, goal.plan.projects.first().copied());
        found.retain(|id| !counted.contains(id) && !self.is_private_task(*id));
        found
    }

    /// Lets a task count towards a goal, or no longer.
    pub fn link_goal_task(
        &mut self,
        id: GoalId,
        task: TaskId,
        is_linked: bool,
    ) -> Option<SetupChange> {
        let tasks = &self.goal(id)?.plan.tasks;
        if tasks.contains(&task) == is_linked
            || is_linked && (!self.can_count(task) || tasks.len() >= limits::GOAL_TASKS)
        {
            return None;
        }
        let to = Link {
            place: is_linked.then_some(tasks.len()),
        };
        let change = self.setup.goals.change(id, GoalTrait::Link(task, to));
        change.map(SetupChange::Goal)
    }

    /// Says how a goal goes. Only values that moved are kept. A note that is
    /// longer than `limits::CHECK_IN_NOTE` says nothing.
    pub fn check_in(
        &mut self,
        id: GoalId,
        status: GoalStatus,
        note: &str,
        values: &[(ResultId, Amount)],
    ) -> Option<SetupChange> {
        let (by, at) = (self.me, self.now());
        self.check_in_by(id, (by, at), status, note, values)
    }

    pub(crate) fn check_in_by(
        &mut self,
        id: GoalId,
        (by, at): (MemberId, Moment),
        status: GoalStatus,
        note: &str,
        values: &[(ResultId, Amount)],
    ) -> Option<SetupChange> {
        let goal = self.goal(id)?;
        let note = note.replace('\0', "");
        let note = limits::clean_text(&note);
        if !limits::fits(note, limits::CHECK_IN_NOTE) {
            return None;
        }
        let moved = |(result, value): &&(ResultId, Amount)| {
            let result = goal.plan.results.iter().find(|it| it.id == *result);
            let now = result.and_then(|result| goal.value(result));
            now.is_some_and(|now| now != *value)
        };
        let values = values.iter().filter(moved).copied().collect();
        let news = CheckInId(self.next_goal_id());
        let goal = self.setup.goals.items.iter_mut().find(|it| it.id == id)?;
        goal.check_ins.push(CheckIn {
            id: news,
            by,
            at,
            status,
            note: note.into(),
            values,
            is_gone: true,
        });
        let said = GoalTrait::IsCheckInGone(news, false);
        let change = self.setup.goals.change(id, said).map(SetupChange::Goal);
        if self.goal(id).is_some_and(|goal| self.has_part_in(goal)) {
            let source = InboxSource::CheckIn(id, news);
            self.note_news(InboxReason::CheckIn, source, by, at);
        }
        change
    }

    /// Takes one of the current member's own check-ins off the record.
    pub fn delete_check_in(&mut self, goal: GoalId, id: CheckInId) -> Option<SetupChange> {
        let news = self.goal(goal)?.check_ins().find(|news| news.id == id)?;
        if news.by != self.me {
            return None;
        }
        let gone = GoalTrait::IsCheckInGone(id, true);
        self.setup.goals.change(goal, gone).map(SetupChange::Goal)
    }
}

/// Gives a result clean words, if it says something.
fn clean_result(result: &mut KeyResult) -> Option<()> {
    let title = check_name(&result.title.replace('\0', ""), limits::GOAL_TITLE);
    result.title = title.ok()?.into();
    if let Measure::Number { from, to, unit } = &mut result.measure {
        let clean = limits::clean_title(&unit.replace('\0', ""));
        if from == to || !limits::fits(&clean, limits::GOAL_UNIT) {
            return None;
        }
        *unit = clean.into();
    }
    Some(())
}

stored! {
    struct Goal {
        id, plan, check_ins, is_gone,
    } except { loaded = Loaded::default() }
    struct Link { place }
    struct GoalPlan { title, owner, quarter, results, projects, tasks }
    struct Quarter { year, number } if (|it| it.year < 10_000 && (1..=4).contains(&it.number))
    struct KeyResult { id, title, measure }
    struct CheckIn { id, by, at, status, note, values, is_gone }
}

stored! {
    enum Measure { Number { from, to, unit }, Tasks }
    enum GoalStatus { OnTrack, AtRisk, Behind }
    enum GoalTrait { Plan(it), IsGone(it), IsCheckInGone(one, two), Link(task, place) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    #[test]
    fn a_linked_task_counts_and_can_be_taken_back() {
        let mut data = mock::workspace();
        let id = data.save_goal(None, plan(&data)).expect("a fine plan").0;
        let task = data.possible_goal_tasks(id, &Query::default())[0];
        let before = data.goal_task_count(data.goal(id).expect("just made")).1;
        let change = data.link_goal_task(id, task, true).expect("a new link");
        assert!(
            !data
                .possible_goal_tasks(id, &Query::default())
                .contains(&task)
        );
        assert_eq!(
            data.goal_task_count(data.goal(id).expect("a goal")).1,
            before + 1
        );
        assert_eq!(data.link_goal_task(id, task, true), None);
        assert!(data.undo_setup(change));
        assert_eq!(
            data.goal_task_count(data.goal(id).expect("a goal")).1,
            before
        );
    }

    fn plan(data: &Workspace) -> GoalPlan {
        GoalPlan {
            title: "  Semua gudang\nmemakai portal ".into(),
            owner: data.me(),
            quarter: Quarter::of(data.now()),
            results: vec![
                KeyResult {
                    id: ResultId::NEW,
                    title: "Gudang terhubung".into(),
                    measure: Measure::Number {
                        from: Amount::whole(2),
                        to: Amount::whole(12),
                        unit: "gudang".into(),
                    },
                },
                KeyResult {
                    id: ResultId::NEW,
                    title: "Tugas peluncuran selesai".into(),
                    measure: Measure::Tasks,
                },
            ],
            projects: Vec::new(),
            tasks: vec![TaskId(214), TaskId(205)],
        }
    }

    #[test]
    fn quarters_follow_each_other_over_the_year() {
        let first = Quarter::of(Moment::new(mock::TODAY, 0, 0));
        assert_eq!((first.year, first.number), (2027, 1));
        assert_eq!((first.previous().year, first.previous().number), (2026, 4));
        let mut quarter = first;
        for _ in 0..4 {
            assert_eq!(quarter.next().previous(), quarter);
            quarter = quarter.next();
        }
        assert_eq!((quarter.year, quarter.number), (2028, 1));
    }

    #[test]
    fn a_goal_is_as_far_as_its_results() {
        let mut data = mock::workspace();
        let plan = plan(&data);
        let (id, _) = data.save_goal(None, plan).expect("it is complete");
        let goal = data.goal(id).expect("it exists");
        assert_eq!(&*goal.plan.title, "Semua gudang memakai portal");
        assert_eq!((goal.status(), data.goal_progress(goal)), (None, 0));

        let counted = goal.plan.results[0].id;
        data.check_in(
            id,
            GoalStatus::AtRisk,
            " Lambat ",
            &[(counted, Amount::whole(7))],
        );
        data.set_task_status(TaskId(214), TaskStatus::Done);
        let goal = data.goal(id).expect("it exists");
        assert_eq!(goal.status(), Some(GoalStatus::AtRisk));
        let results = &goal.plan.results;
        let progress = [0, 1].map(|ix| data.result_progress(goal, &results[ix]));
        assert_eq!(progress, [50, 50]);
        assert_eq!(data.goal_progress(goal), 50);

        // A deleted task no longer counts.
        data.delete_task(TaskId(205));
        let goal = data.goal(id).expect("it exists");
        assert_eq!(data.goal_task_count(goal), (1, 1));
    }

    #[test]
    fn check_ins_come_back_out_in_any_order() {
        for newest_first in [true, false] {
            let mut data = mock::workspace();
            let plan = plan(&data);
            let (id, _) = data.save_goal(None, plan).expect("it is complete");
            let result = data.goal(id).expect("it exists").plan.results[0].id;
            let mut say = |value| {
                let values = [(result, Amount::whole(value))];
                data.check_in(id, GoalStatus::OnTrack, "", &values)
            };
            let mut news = [say(4), say(6)].map(|change| change.expect("news"));
            let now = |data: &Workspace| {
                let goal = data.goal(id).expect("it exists");
                goal.value(&goal.plan.results[0])
            };
            assert_eq!(now(&data), Some(Amount::whole(6)));
            if newest_first {
                news.reverse();
            }
            assert!(data.undo_setup(news[0]));
            let left = if newest_first { 4 } else { 6 };
            assert_eq!(now(&data), Some(Amount::whole(left)));
            assert!(data.undo_setup(news[1]));
            assert_eq!(now(&data), Some(Amount::whole(2)));
        }
    }

    #[test]
    fn only_what_moved_is_on_record() {
        let mut data = mock::workspace();
        let plan = plan(&data);
        let (id, _) = data.save_goal(None, plan).expect("it is complete");
        let result = data.goal(id).expect("it exists").plan.results[0].id;
        data.check_in(id, GoalStatus::OnTrack, "", &[(result, Amount::whole(2))]);
        let goal = data.goal(id).expect("it exists");
        assert!(goal.check_ins().all(|news| news.values.is_empty()));
        data.check_in(id, GoalStatus::OnTrack, "", &[(result, Amount::whole(5))]);
        let goal = data.goal(id).expect("it exists");
        let news = goal.check_ins().next().expect("news").id;
        assert_eq!(goal.values_before(news, result), Some(Amount::whole(2)));
    }

    #[test]
    fn a_goal_needs_a_title_and_results_that_go_somewhere() {
        let mut data = mock::workspace();
        let whole = plan(&data);
        let mut check = |change: &dyn Fn(&mut GoalPlan)| {
            let mut plan = whole.clone();
            change(&mut plan);
            data.save_goal(None, plan).err()
        };
        assert_eq!(
            check(&|it| it.title = " ".into()),
            Some(GoalProblem::NoTitle)
        );
        let long = check(&|it| it.title = "a".repeat(200).into());
        assert_eq!(long, Some(GoalProblem::LongTitle));
        assert_eq!(check(&|it| it.results.clear()), Some(GoalProblem::NoResult));
        let blank = check(&|it| it.results[1].title = "".into());
        assert_eq!(blank, Some(GoalProblem::UnclearResult(1)));
        let still = check(&|it| {
            it.results[0].measure = Measure::Number {
                from: Amount::whole(2),
                to: Amount::whole(2),
                unit: "".into(),
            };
        });
        assert_eq!(still, Some(GoalProblem::UnclearResult(0)));
    }

    #[test]
    fn making_changing_and_deleting_can_be_taken_back() {
        let mut data = mock::workspace();
        let first = plan(&data);
        let (id, made) = data.save_goal(None, first).expect("it is complete");
        let mut next = data.goal(id).expect("it exists").plan.clone();
        next.title = "Lain".into();
        let (_, changed) = data.save_goal(Some(id), next.clone()).expect("complete");
        assert_eq!(data.save_goal(Some(id), next), Ok((id, None)));
        let deleted = data.delete_goal(id).expect("it was there");
        assert!(data.goal(id).is_none() && data.delete_goal(id).is_none());
        assert!(data.undo_setup(changed.expect("a change")));
        assert!(data.undo_setup(deleted));
        let title = |data: &Workspace| data.goal(id).map(|goal| goal.plan.title.to_string());
        assert_eq!(title(&data).as_deref(), Some("Semua gudang memakai portal"));
        assert!(data.undo_setup(made.expect("a change")));
        assert_eq!(title(&data), None);
    }

    #[test]
    fn nobody_takes_back_what_someone_else_said() {
        let mut data = mock::workspace();
        let goals = data.goals(Quarter::of(data.now()));
        let said = goals.flat_map(|goal| goal.check_ins().map(|news| (goal.id, news.id, news.by)));
        let said: Vec<_> = said.collect();
        assert!(said.iter().any(|(_, _, by)| *by != data.me()));
        for (goal, news, by) in said {
            let is_mine = by == data.me();
            assert_eq!(data.delete_check_in(goal, news).is_some(), is_mine);
        }
    }
}
