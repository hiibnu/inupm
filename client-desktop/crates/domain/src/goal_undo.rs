//! Takes back what one edit changed about the plan of a goal, and nothing that
//! somebody changed since.

use std::sync::Arc;

use crate::{
    Goal, GoalId, GoalPlan, KeyResult, MOST_RESULTS, MemberId, ProjectId, Quarter, ResultId,
    TaskId, Workspace,
    goals::{GoalTrait, LINKS, Loaded, PLAN},
    setup::Register,
};

/// Something in a plan that can change alone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Title,
    Owner,
    Quarter,
    Result(ResultId),
    Project(ProjectId),
}

#[derive(PartialEq, Eq)]
enum Value {
    Title(Arc<str>),
    Owner(MemberId),
    Quarter(Quarter),
    Result(ResultId, Option<KeyResult>),
    Project(ProjectId, bool),
}

impl Part {
    fn of(self, plan: &GoalPlan) -> Value {
        match self {
            Self::Title => Value::Title(Arc::clone(&plan.title)),
            Self::Owner => Value::Owner(plan.owner),
            Self::Quarter => Value::Quarter(plan.quarter),
            Self::Result(id) => {
                let result = plan.results.iter().find(|it| it.id == id);
                Value::Result(id, result.cloned())
            }
            Self::Project(id) => Value::Project(id, plan.projects.contains(&id)),
        }
    }

    /// Everything that is in one of two plans.
    fn all(before: &GoalPlan, after: &GoalPlan) -> Vec<Self> {
        let mut parts = vec![Self::Title, Self::Owner, Self::Quarter];
        for plan in [before, after] {
            let results = plan.results.iter().map(|it| Self::Result(it.id));
            let projects = plan.projects.iter().map(|it| Self::Project(*it));
            for part in results.chain(projects) {
                if !parts.contains(&part) {
                    parts.push(part);
                }
            }
        }
        parts
    }
}

impl Value {
    /// What returns gets the place that it had in `before`.
    fn put(self, plan: &mut GoalPlan, before: &GoalPlan) {
        match self {
            Self::Title(to) => plan.title = to,
            Self::Owner(to) => plan.owner = to,
            Self::Quarter(to) => plan.quarter = to,
            Self::Result(id, to) => {
                let results = &mut plan.results;
                let there = results.iter().position(|it| it.id == id);
                match (there, to) {
                    (Some(ix), Some(to)) => results[ix] = to,
                    (Some(ix), None) => _ = results.remove(ix),
                    (None, Some(to)) => {
                        // They got their IDs in the order of the form.
                        let ix = results.partition_point(|it| it.id < id);
                        results.insert(ix, to);
                    }
                    (None, None) => {}
                }
            }
            Self::Project(id, false) => plan.projects.retain(|it| *it != id),
            Self::Project(id, true) => {
                if !plan.projects.contains(&id) {
                    let was = before.projects.iter().position(|it| *it == id);
                    let ix = was.unwrap_or(usize::MAX).min(plan.projects.len());
                    plan.projects.insert(ix, id);
                }
            }
        }
    }
}

impl Workspace {
    /// Takes a change of a goal back, once and in any order. The change stays
    /// if the goal would end up without a result or with too many, or with an
    /// owner who left.
    pub(crate) fn undo_goal(&mut self, ticket: usize) -> bool {
        let goals = &self.setup.goals;
        let Some((goal, aspect)) = goals.origin_aspect(ticket) else {
            return false;
        };
        if aspect != PLAN {
            let task = (aspect & LINKS != 0).then_some(TaskId(aspect & !LINKS));
            let is_back = |id: &TaskId| !goal.plan.tasks.contains(id);
            // A server takes no link to a task that nobody sees.
            if self.is_on_server() && task.filter(is_back).is_some_and(|id| !self.can_count(id)) {
                return false;
            }
            return self.setup.goals.undo(ticket).is_some();
        }
        let (id, owner) = (goal.id, goal.plan.owner);
        let most = goal.plan.results.len().max(MOST_RESULTS);
        let Some(mut plan) = plan_without(&mut self.setup.goals, id, ticket) else {
            return false;
        };
        let is_owner = plan.owner == owner || self.goal_owners().any(|it| it.id == plan.owner);
        if !is_owner || !(1..=most).contains(&plan.results.len()) {
            self.setup.goals.log.redo(ticket);
            return false;
        }
        self.sort_plan(&mut plan);
        let mut goals = self.setup.goals.items.iter_mut();
        if let Some(goal) = goals.find(|it| it.id == id) {
            goal.plan = plan;
            goal.loaded = Loaded::default();
        }
        true
    }
}

fn plan_without(goals: &mut Register<Goal>, id: GoalId, ticket: usize) -> Option<GoalPlan> {
    let mut plan = goals.get(id)?.plan.clone();
    let (of, GoalTrait::Plan(before)) = goals.log.origin(ticket)? else {
        return None;
    };
    let GoalTrait::Plan(after) = goals.log.target(ticket)? else {
        return None;
    };
    goals.log.undo(ticket)?;
    for part in Part::all(&before, &after) {
        if part.of(&before) == part.of(&after) {
            continue;
        }
        let value = goals.log.outcome_in(of, |it| match it {
            GoalTrait::Plan(plan) => Some(part.of(plan)),
            _ => None,
        });
        if let Some(value) = value.flatten() {
            value.put(&mut plan, &before);
        }
    }
    Some(plan)
}

#[cfg(test)]
mod tests {
    use inupm_protocol::limits;

    use super::*;
    use crate::{Amount, CheckIn, GoalProblem, GoalStatus, Measure, SavedFile, SetupChange, mock};

    fn result(title: &str) -> KeyResult {
        KeyResult {
            id: ResultId::NEW,
            title: title.into(),
            measure: Measure::Number {
                from: Amount::whole(0),
                to: Amount::whole(9),
                unit: "".into(),
            },
        }
    }

    fn plan(data: &Workspace) -> GoalPlan {
        GoalPlan {
            title: "Semua gudang".into(),
            owner: data.me(),
            quarter: Quarter::of(data.now()),
            results: vec![result("satu"), result("dua")],
            projects: Vec::new(),
            tasks: Vec::new(),
        }
    }

    fn with_goal() -> (Workspace, GoalId) {
        let mut data = mock::workspace();
        let plan = plan(&data);
        let id = data.save_goal(None, plan).expect("a fine plan").0;
        (data, id)
    }

    fn edit(data: &mut Workspace, id: GoalId, change: impl FnOnce(&mut GoalPlan)) -> SetupChange {
        let mut plan = data.goal(id).expect("it").plan.clone();
        change(&mut plan);
        let saved = data.save_goal(Some(id), plan).expect("a fine plan");
        saved.1.expect("a change")
    }

    fn titles(data: &Workspace, id: GoalId) -> Vec<&str> {
        let results = &data.goal(id).expect("it").plan.results;
        results.iter().map(|it| &*it.title).collect()
    }

    #[test]
    fn edits_of_different_parts_go_back_in_any_order() {
        for newest_first in [true, false] {
            let (mut data, id) = with_goal();
            let first = edit(&mut data, id, |it| {
                it.title = "Lain".into();
                it.results.remove(0);
            });
            let second = edit(&mut data, id, |it| {
                it.title = "Lain lagi".into();
                it.results.push(result("tiga"));
            });
            let (one, two) = if newest_first {
                (second, first)
            } else {
                (first, second)
            };
            assert!(data.undo_setup(one));
            let (title, wanted) = if newest_first {
                ("Lain", vec!["dua"])
            } else {
                ("Lain lagi", vec!["satu", "dua", "tiga"])
            };
            assert_eq!(&*data.goal(id).expect("it").plan.title, title);
            assert_eq!(titles(&data, id), wanted);
            assert!(data.undo_setup(two));
            assert_eq!(&*data.goal(id).expect("it").plan.title, "Semua gudang");
            assert_eq!(titles(&data, id), ["satu", "dua"]);
        }
    }

    #[test]
    fn what_no_goal_may_be_does_not_come_back() {
        let (mut data, id) = with_goal();
        let more = edit(&mut data, id, |it| it.results.push(result("tiga")));
        let fewer = edit(&mut data, id, |it| _ = it.results.drain(..2));
        assert!(!data.undo_setup(more), "no result would be left");
        assert_eq!(titles(&data, id), ["tiga"]);
        assert!(data.undo_setup(fewer) && data.undo_setup(more));
        assert_eq!(titles(&data, id), ["satu", "dua"]);

        let fewer = edit(&mut data, id, |it| _ = it.results.remove(0));
        edit(&mut data, id, |it| {
            it.results.extend(["a", "b", "c", "d"].map(result));
        });
        assert!(!data.undo_setup(fewer), "six would be too many");
        assert_eq!(titles(&data, id).len(), MOST_RESULTS);
    }

    #[test]
    fn a_plan_has_limits() {
        let (mut data, id) = with_goal();
        let good = plan(&data);
        let mut save = |change: &dyn Fn(&mut GoalPlan)| {
            let mut plan = good.clone();
            change(&mut plan);
            data.save_goal(None, plan).err()
        };
        let number = |unit: usize| Measure::Number {
            from: Amount::whole(0),
            to: Amount::whole(1),
            unit: "x".repeat(unit).into(),
        };
        assert_eq!(save(&|it| it.results[1].measure = number(40)), None);
        let problem = save(&|it| it.results[1].measure = number(41));
        assert_eq!(problem, Some(GoalProblem::UnclearResult(1)));
        let problem = save(&|it| it.results = vec![result("a"); 6]);
        assert_eq!(problem, Some(GoalProblem::ManyResults));
        let problem = save(&|it| it.quarter.year = 3000);
        assert_eq!(problem, Some(GoalProblem::WrongQuarter));
        let problem = save(&|it| it.owner = MemberId(9_999));
        assert_eq!(problem, Some(GoalProblem::WrongOwner));
        let long = "x".repeat(limits::GOAL_TITLE + 1);
        let problem = save(&|it| it.title = long.as_str().into());
        assert_eq!(problem, Some(GoalProblem::LongTitle));

        let note = "x".repeat(limits::CHECK_IN_NOTE);
        let mut say = |note: &str| data.check_in(id, GoalStatus::OnTrack, note, &[]);
        assert!(say(&note).is_some() && say(&format!("{note}x")).is_none());
    }

    /// An older version wrote what is too long today.
    #[test]
    fn what_was_allowed_before_can_still_be_changed() {
        let (mut data, id) = with_goal();
        let goal = data.setup.goals.items.iter_mut().find(|it| it.id == id);
        let goal = goal.expect("it");
        let long: Arc<str> = "x".repeat(300).into();
        if let Measure::Number { unit, .. } = &mut goal.plan.results[0].measure {
            *unit = Arc::clone(&long);
        }
        goal.plan.owner = MemberId(9_999);
        goal.check_ins.push(CheckIn {
            id: crate::CheckInId(77),
            by: MemberId(9_999),
            at: crate::Moment::new(200, 9, 0),
            status: GoalStatus::OnTrack,
            note: "x".repeat(limits::CHECK_IN_NOTE + 1).into(),
            values: Vec::new(),
            is_gone: false,
        });
        let (then, files) = (std::time::UNIX_EPOCH, std::path::Path::new("files"));
        let file = data.snapshot(files).to_bytes(then, &[]);
        let file = SavedFile::read(&file, files).expect("it opens");
        let data = &mut file.resume(then).0;
        let change = edit(data, id, |it| it.title = "Baru".into());
        let goal = data.goal(id).expect("it");
        assert_eq!(goal.check_ins().count(), 1);
        assert!(matches!(&goal.plan.results[0].measure,
            Measure::Number { unit, .. } if **unit == *long));
        assert!(data.undo_setup(change));
    }
}
