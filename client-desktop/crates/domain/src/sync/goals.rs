//! Goals and their check-ins: what the server will make of a command, which
//! commands say what this person changed, and how the screen shows them.
//! Sections 95 to 99 of `backend/docs/ARCHITECTURE.md`.

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{
    CheckInId, Command, GoalChange, GoalId, Measure, Record, RecordKey, ResultValue, TaskId,
    Timestamp, limits,
};

use super::{
    Replica, UnsentPlace,
    bin::{Bin, Gone},
    convert,
    diff::Diff,
    queue::{Entry, Unsent},
    view::View,
    write::put,
};
use crate::{
    Amount, CheckIn, Goal, GoalPlan, GoalStatus, KeyResult, Moment, Permission, Quarter, Workspace,
    goals::{GoalTrait, Link, Loaded},
};

/// A goal with its living check-ins.
#[derive(Clone, Debug, Default)]
pub(crate) struct KnownGoal {
    /// Missing only while records are read, which come in any order.
    pub(super) goal: Option<wire::Goal>,
    /// By their time and then their ID, the last one says how it goes.
    check_ins: Vec<Arc<wire::CheckIn>>,
}

impl KnownGoal {
    fn has(&self, id: CheckInId) -> bool {
        self.check_ins.iter().any(|it| it.id == id)
    }

    fn put(&mut self, news: Arc<wire::CheckIn>) {
        self.check_ins.retain(|it| it.id != news.id);
        let key = |it: &wire::CheckIn| (it.at, it.id);
        let ix = self.check_ins.partition_point(|it| key(it) < key(&news));
        self.check_ins.insert(ix, news);
    }

    pub(super) fn news_that_goes(&self, goal: GoalId) -> Gone {
        let check_ins = self.check_ins.iter().map(|it| wire::CheckIn::clone(it));
        Gone::CheckIns {
            goal,
            check_ins: check_ins.collect(),
        }
    }
}

/// All goals that are known. Those that nobody changed are shared between the
/// copy, the view, and the screen, so that they can be told apart quickly.
#[derive(Clone, Debug, Default)]
pub(super) struct Goals(BTreeMap<GoalId, Arc<KnownGoal>>);

impl Goals {
    pub fn get(&self, id: GoalId) -> Option<&Arc<KnownGoal>> {
        self.0.get(&id).filter(|it| it.goal.is_some())
    }

    /// The lowest ID first.
    fn iter(&self) -> impl Iterator<Item = (GoalId, &Arc<KnownGoal>)> {
        let goals = self.0.iter().filter(|(_, it)| it.goal.is_some());
        goals.map(|(id, it)| (*id, it))
    }

    pub fn put(&mut self, goal: wire::Goal) {
        let known = self.0.entry(goal.id).or_default();
        Arc::make_mut(known).goal = Some(goal);
    }

    pub fn put_check_in(&mut self, news: Arc<wire::CheckIn>) {
        let known = self.0.entry(news.goal).or_default();
        Arc::make_mut(known).put(news);
    }

    pub fn remove(&mut self, id: GoalId) -> Option<Arc<KnownGoal>> {
        self.0.remove(&id)
    }

    pub fn check_in(&self, id: CheckInId) -> Option<&Arc<wire::CheckIn>> {
        let mut all = self.0.values().flat_map(|it| &it.check_ins);
        all.find(|it| it.id == id)
    }

    pub fn remove_check_in(&mut self, id: CheckInId) -> Option<Arc<wire::CheckIn>> {
        let known = self.0.values_mut().find(|it| it.has(id))?;
        let check_ins = &mut Arc::make_mut(known).check_ins;
        let ix = check_ins.iter().position(|it| it.id == id)?;
        Some(check_ins.remove(ix))
    }

    pub fn records(&self) -> impl Iterator<Item = Record> {
        self.0.values().flat_map(|known| {
            let goal = known.goal.clone().map(Record::Goal);
            let said = known.check_ins.iter();
            let said = said.map(|it| Record::CheckIn(wire::CheckIn::clone(it)));
            goal.into_iter().chain(said)
        })
    }

    /// Changes a goal that is there.
    fn change(&mut self, id: GoalId, change: impl FnOnce(&mut wire::Goal)) {
        if let Some(known) = self.0.get_mut(&id)
            && let Some(goal) = &mut Arc::make_mut(known).goal
        {
            change(goal);
        }
    }
}

// Commands

/// Adds what is missing and keeps the lowest first.
fn add<T: Ord + Copy>(list: &mut Vec<T>, more: impl IntoIterator<Item = T>) {
    list.extend(more);
    list.sort_unstable();
    list.dedup();
}

impl View {
    /// Whether this person sees goals at all.
    fn sees_goals(&self) -> bool {
        let me = self.members.iter().find(|it| it.id.get() == self.me.0);
        me.is_some_and(|it| convert::access(it.access).may(Permission::SeeOpenPlaces))
    }

    /// Whether the tasks of a project count for everybody.
    fn is_shared(&self, project: wire::ProjectId) -> bool {
        let project = self.projects.get(&project.into());
        project.is_some_and(|it| !it.is_private)
    }

    fn can_count(&self, task: TaskId) -> bool {
        let task = self.tasks.get(&task.into());
        task.is_some_and(|it| self.is_shared(it.project))
    }

    pub(super) fn apply_goal(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        let is_about_goals = super::diff::own_needs(command) == Some(wire::Capability::Goals);
        if is_about_goals && !self.sees_goals() {
            return true;
        }
        match command {
            Command::CreateGoal { id, .. } => {
                // The delivery can come before the answer.
                if self.goals.get(*id).is_none()
                    && !self.gone_goals.contains_key(id)
                    && let Some(goal) = self.new_goal(command)
                {
                    self.goals_mut().put(goal);
                }
            }
            Command::ChangeGoal { goal, change } => self.change_goal(*goal, change),
            Command::LinkGoalTask {
                goal,
                task,
                is_linked,
            } => {
                let can_count = self.can_count(*task);
                let is_needed = self.goals.get(*goal).is_some_and(|it| {
                    let tasks = it.goal.iter().flat_map(|it| &it.tasks);
                    let has_room = tasks.clone().count() < limits::GOAL_TASKS;
                    let is_there = tasks.clone().any(|it| it == task);
                    is_there != *is_linked && (!is_linked || can_count && has_room)
                });
                if is_needed {
                    self.goals_mut().change(*goal, |it| {
                        it.tasks.retain(|other| other != task);
                        add(&mut it.tasks, is_linked.then_some(*task));
                    });
                }
            }
            Command::DeleteGoal { goal } => {
                if self.goals.get(*goal).is_some()
                    && let Some(gone) = self.goals_mut().remove(*goal)
                {
                    self.gone_goals.insert(*goal, gone);
                }
            }
            Command::RestoreGoal { goal } => self.restore_goal(*goal, bin),
            Command::CheckInGoal {
                id,
                goal,
                status,
                note,
                values,
            } => self.check_in((*id, *goal), *status, note, values, made),
            Command::DeleteCheckIn { check_in } => {
                let me = self.me.0;
                let known = self.goals.check_in(*check_in);
                if known.is_some_and(|it| it.by.get() == me)
                    && let Some(gone) = self.goals_mut().remove_check_in(*check_in)
                {
                    self.gone_check_ins.insert(*check_in, gone);
                }
            }
            Command::RestoreCheckIn { check_in } => self.restore_check_in(*check_in, bin),
            _ => return false,
        }
        true
    }

    fn goals_mut(&mut self) -> &mut Goals {
        Arc::make_mut(&mut self.goals)
    }

    fn new_goal(&self, command: &Command) -> Option<wire::Goal> {
        let Command::CreateGoal {
            id,
            title,
            owner,
            quarter,
            results,
            projects,
        } = command
        else {
            return None;
        };
        let mut goal = wire::Goal {
            id: *id,
            title: title.clone(),
            owner: *owner,
            quarter: *quarter,
            results: results.clone(),
            projects: Vec::new(),
            tasks: Vec::new(),
        };
        goal.results.sort_by_key(|it| it.id);
        let shared = projects.iter().copied().filter(|it| self.is_shared(*it));
        add(&mut goal.projects, shared);
        Some(goal)
    }

    fn change_goal(&mut self, id: GoalId, to: &GoalChange) {
        let Some(mut goal) = self.goals.get(id).and_then(|it| it.goal.clone()) else {
            return;
        };
        if let Some(title) = &to.title {
            goal.title.clone_from(title);
        }
        goal.owner = to.owner.unwrap_or(goal.owner);
        goal.quarter = to.quarter.unwrap_or(goal.quarter);
        let is_other = |id: wire::ResultId| to.results.iter().all(|it| it.id != id);
        goal.results
            .retain(|it| is_other(it.id) && !to.without_results.contains(&it.id));
        goal.results.extend(to.results.iter().cloned());
        goal.results.sort_by_key(|it| it.id);
        if !(1..=limits::GOAL_RESULTS).contains(&goal.results.len()) {
            // The server takes nothing of it.
            return;
        }
        goal.projects.retain(|it| !to.without_projects.contains(it));
        let shared = to.projects.iter().copied();
        add(&mut goal.projects, shared.filter(|it| self.is_shared(*it)));
        self.goals_mut().put(goal);
    }

    /// It comes back with what was said about it, or only once the server sends
    /// it: a number or an undo would otherwise start from the wrong place.
    fn restore_goal(&mut self, id: GoalId, bin: &Bin) {
        if self.goals.get(id).is_some() {
            return;
        }
        let gone = self.gone_goals.remove(&id).or_else(|| {
            let Some(Gone::CheckIns { check_ins, .. }) = bin.part(id.get()) else {
                return None;
            };
            Some(Arc::new(KnownGoal {
                goal: Some(bin.goal(id)?.clone()),
                check_ins: check_ins.iter().cloned().map(Arc::new).collect(),
            }))
        });
        if let Some(gone) = gone {
            self.goals_mut().0.insert(id, gone);
        }
    }

    fn check_in(
        &mut self,
        (id, goal): (CheckInId, GoalId),
        status: wire::GoalStatus,
        note: &str,
        values: &[ResultValue],
        made: Timestamp,
    ) {
        let Some((known, by)) = self.goals.get(goal).zip(self.me.on_wire()) else {
            return;
        };
        if known.has(id) || self.gone_check_ins.contains_key(&id) {
            return;
        }
        let gone = self.gone_check_ins.values().filter(|it| it.goal == goal);
        let others = known.check_ins.iter().chain(gone).map(|it| it.at);
        // It is the last one when it arrives, whatever the clock here says.
        let after = others.max().map(|it| it.unix_millis() + 1);
        let at = made.unix_millis().max(after.unwrap_or(i64::MIN));
        let is_number = |id: wire::ResultId| {
            let mut results = known.goal.iter().flat_map(|it| &it.results);
            results.any(|it| it.id == id && matches!(it.measure, Measure::Number { .. }))
        };
        let values = values.iter().filter(|it| is_number(it.result));
        let news = wire::CheckIn {
            id,
            goal,
            by,
            at: Timestamp::from_unix_millis(at),
            status,
            note: note.to_owned(),
            values: values.copied().collect(),
        };
        self.goals_mut().put_check_in(Arc::new(news));
    }

    fn restore_check_in(&mut self, id: CheckInId, bin: &Bin) {
        let gone = self.gone_check_ins.get(&id).cloned();
        let gone = gone.or_else(|| Some(Arc::new(bin.check_in(id)?.clone())));
        let Some(news) = gone.filter(|it| self.goals.get(it.goal).is_some()) else {
            return;
        };
        self.gone_check_ins.remove(&id);
        if self.goals.check_in(id).is_none() {
            self.goals_mut().put_check_in(news);
        }
    }
}

// What this person changed

impl Diff<'_> {
    /// Must come after what makes projects and tasks.
    pub(super) fn goals(&mut self, screen: &Workspace) {
        for shown in &screen.setup.goals.items {
            let Some(id) = shown.id.on_wire() else {
                continue;
            };
            let known = self.view.goals.get(id);
            if known.is_some_and(|it| is_from(shown, it, screen.utc_offset)) {
                continue;
            }
            match (known.is_some(), shown.is_gone) {
                (false, true) => {}
                (true, true) => self.push(Command::DeleteGoal { goal: id }),
                (true, false) => {
                    self.changed_goal(shown, id);
                    self.check_ins(shown, id);
                }
                (false, false) => {
                    let is_gone = self.view.gone_goals.contains_key(&id);
                    if is_gone || self.bin.holds(RecordKey::Goal { id }) {
                        self.push(Command::RestoreGoal { goal: id });
                        if self.view.goals.get(id).is_none() {
                            // Only the server knows what it says now.
                            continue;
                        }
                    } else if let Some(new) = self.new_goal(shown, id) {
                        self.push(new);
                    }
                    self.changed_goal(shown, id);
                    self.check_ins(shown, id);
                }
            }
        }
    }

    fn new_goal(&self, shown: &Goal, id: GoalId) -> Option<Command> {
        let plan = &shown.plan;
        let results = plan.results.iter().map(wire_result);
        let projects = plan.projects.iter().filter_map(|it| it.on_wire());
        Some(Command::CreateGoal {
            id,
            title: plan.title.to_string(),
            owner: plan.owner.on_wire()?,
            quarter: plan.quarter.on_wire()?,
            results: results.collect::<Option<_>>()?,
            projects: projects.filter(|it| self.view.is_shared(*it)).collect(),
        })
    }

    fn changed_goal(&mut self, shown: &Goal, id: GoalId) {
        let known = self.view.goals.get(id).and_then(|it| it.goal.as_ref());
        let Some(known) = known else {
            return;
        };
        let (now, then) = (&shown.plan, plan_of(known));
        // Of an owner or a quarter that no server knows, nothing is said.
        let title = (now.title != then.title).then(|| now.title.to_string());
        let owner = (now.owner != then.owner).then(|| now.owner.on_wire());
        let quarter = (now.quarter != then.quarter).then(|| now.quarter.on_wire());
        let results = now.results.iter().filter(|it| !then.results.contains(it));
        let is_gone = |it: &&wire::KeyResult| now.results.iter().all(|new| new.id != it.id.into());
        let new = now.projects.iter().filter(|it| !then.projects.contains(it));
        let new = new.filter_map(|it| it.on_wire());
        let gone = known.projects.iter().copied();
        let change = GoalChange {
            title,
            owner: owner.flatten(),
            quarter: quarter.flatten(),
            results: results.filter_map(wire_result).collect(),
            without_results: known
                .results
                .iter()
                .filter(is_gone)
                .map(|it| it.id)
                .collect(),
            projects: new.filter(|it| self.view.is_shared(*it)).collect(),
            without_projects: gone
                .filter(|it| !now.projects.contains(&(*it).into()))
                .collect(),
        };
        let linked = now.tasks.iter().filter(|it| !then.tasks.contains(it));
        let linked = linked.filter_map(|it| it.on_wire());
        let linked = linked.filter(|it| self.view.can_count(*it));
        let cut = then.tasks.iter().filter(|it| !now.tasks.contains(it));
        let cut = cut.filter_map(|it| it.on_wire());
        let links = linked.map(|it| (it, true)).chain(cut.map(|it| (it, false)));
        let links: Vec<_> = links.collect();
        if change != GoalChange::default() {
            self.push(Command::ChangeGoal { goal: id, change });
        }
        for (task, is_linked) in links {
            self.push(Command::LinkGoalTask {
                goal: id,
                task,
                is_linked,
            });
        }
    }

    fn check_ins(&mut self, shown: &Goal, goal: GoalId) {
        let own = shown.check_ins.iter().filter(|it| it.by == self.view.me);
        let own: Vec<_> = own.collect();
        for news in own {
            let Some(id) = news.id.on_wire() else {
                continue;
            };
            let known = self.view.goals.get(goal);
            let is_known = known.is_some_and(|it| it.has(id));
            let is_gone = self.view.gone_check_ins.contains_key(&id);
            match (is_known, news.is_gone) {
                (true, true) => self.push(Command::DeleteCheckIn { check_in: id }),
                (false, false) if is_gone || self.bin.holds(RecordKey::CheckIn { id }) => {
                    self.push(Command::RestoreCheckIn { check_in: id });
                }
                (false, false) => {
                    let values = news.values.iter().filter_map(|(result, value)| {
                        Some(ResultValue {
                            result: result.on_wire()?,
                            value: value.in_thousandths(),
                        })
                    });
                    self.push(Command::CheckInGoal {
                        id,
                        goal,
                        status: match news.status {
                            GoalStatus::OnTrack => wire::GoalStatus::OnTrack,
                            GoalStatus::AtRisk => wire::GoalStatus::AtRisk,
                            GoalStatus::Behind => wire::GoalStatus::Behind,
                        },
                        note: news.note.to_string(),
                        values: values.collect(),
                    });
                }
                _ => {}
            }
        }
    }
}

fn wire_result(of: &KeyResult) -> Option<wire::KeyResult> {
    Some(wire::KeyResult {
        id: of.id.on_wire()?,
        title: of.title.to_string(),
        measure: match &of.measure {
            crate::Measure::Number { from, to, unit } => Measure::Number {
                from: from.in_thousandths(),
                to: to.in_thousandths(),
                unit: unit.to_string(),
            },
            crate::Measure::Tasks => Measure::Tasks,
        },
    })
}

// The screen

/// Whether the screen shows just this, and nobody changed it there.
fn is_from(shown: &Goal, known: &Arc<KnownGoal>, utc_offset: i64) -> bool {
    let from = shown.loaded.0.as_ref();
    from.is_some_and(|(from, offset)| Arc::ptr_eq(from, known) && *offset == utc_offset)
}

fn plan_of(goal: &wire::Goal) -> GoalPlan {
    let results = goal.results.iter().map(|it| KeyResult {
        id: it.id.into(),
        title: it.title.as_str().into(),
        measure: match &it.measure {
            Measure::Number { from, to, unit } => crate::Measure::Number {
                from: Amount::thousandths(*from),
                to: Amount::thousandths(*to),
                unit: unit.as_str().into(),
            },
            Measure::Tasks | Measure::Unknown => crate::Measure::Tasks,
        },
    });
    GoalPlan {
        title: goal.title.as_str().into(),
        owner: goal.owner.into(),
        quarter: Quarter {
            year: goal.quarter.year.into(),
            number: goal.quarter.number.into(),
        },
        results: results.collect(),
        projects: goal.projects.iter().copied().map(Into::into).collect(),
        tasks: goal.tasks.iter().copied().map(Into::into).collect(),
    }
}

fn check_in_of(news: &wire::CheckIn, utc_offset: i64) -> CheckIn {
    let values = news.values.iter();
    CheckIn {
        id: news.id.into(),
        by: news.by.into(),
        at: Moment::of(news.at, utc_offset),
        status: match news.status {
            wire::GoalStatus::OnTrack => GoalStatus::OnTrack,
            wire::GoalStatus::AtRisk | wire::GoalStatus::Unknown => GoalStatus::AtRisk,
            wire::GoalStatus::Behind => GoalStatus::Behind,
        },
        note: news.note.as_str().into(),
        values: values
            .map(|it| (it.result.into(), Amount::thousandths(it.value)))
            .collect(),
        is_gone: false,
    }
}

/// One that is the same as before is not looked into. What this person deleted
/// stays as long as they see goals, so that they can take that back.
pub(super) fn write_goals(screen: &mut Workspace, view: &View) -> bool {
    let utc_offset = screen.utc_offset;
    let keeps_gone = view.sees_goals();
    let living = |goals: &[Goal]| -> Vec<crate::GoalId> {
        let living = goals.iter().filter(|it| !it.is_gone);
        living.map(|it| it.id).collect()
    };
    let items = &screen.setup.goals.items;
    let mut shown = items.iter().filter(|it| !it.is_gone);
    let is_right = view.goals.iter().all(|(id, known)| {
        let shown = shown.next();
        shown.is_some_and(|it| it.id == id.into() && is_from(it, known, utc_offset))
    });
    if is_right && shown.next().is_none() && (keeps_gone || items.iter().all(|it| !it.is_gone)) {
        return false;
    }
    let before = living(items);
    let items = screen.setup.goals.items.drain(..);
    let mut old: BTreeMap<_, _> = items.map(|it| (it.id, it)).collect();
    let mut is_changed = false;
    for (id, known) in view.goals.iter() {
        let Some(goal) = &known.goal else {
            continue;
        };
        let shown = old.remove(&id.into());
        let is_same = (shown.as_ref()).is_some_and(|it| is_from(it, known, utc_offset));
        let is_new = shown.is_none();
        let mut plan = plan_of(goal);
        if is_same || is_new {
            screen.setup.goals.items.push(shown.unwrap_or_else(|| Goal {
                id: id.into(),
                plan: plan.clone(),
                check_ins: Vec::new(),
                is_gone: false,
                loaded: Loaded::default(),
            }));
        } else if let Some(shown) = shown {
            screen.setup.goals.items.push(shown);
            is_changed |= follow_goal(screen, id.into(), &plan, known);
        }
        if is_same {
            continue;
        }
        if let Some(shown) = screen.setup.goals.items.last_mut() {
            shown.plan.tasks = std::mem::take(&mut plan.tasks);
            let said = known.check_ins.iter().map(|it| check_in_of(it, utc_offset));
            let said = with_gone(&shown.check_ins, said.collect());
            is_changed |= put(&mut shown.check_ins, said);
            shown.loaded = Loaded(Some((Arc::clone(known), utc_offset)));
        }
    }
    let (gone, lost): (Vec<_>, Vec<_>) = old.into_values().partition(|it| it.is_gone && keeps_gone);
    screen.setup.goals.items.extend(gone);
    if !lost.is_empty() {
        // Nobody here hears what others change until one of them returns.
        screen.setup.goals.forget_absent(&GoalTrait::IsGone(false));
    }
    is_changed || living(&screen.setup.goals.items) != before
}

/// Somebody else may have changed a goal that this person can still take
/// something back about.
fn follow_goal(
    screen: &mut Workspace,
    id: crate::GoalId,
    plan: &GoalPlan,
    known: &KnownGoal,
) -> bool {
    let goals = &mut screen.setup.goals;
    let Some(shown) = goals.items.last() else {
        return false;
    };
    let linked = plan.tasks.iter().enumerate();
    let linked = linked.filter(|(_, it)| !shown.plan.tasks.contains(it));
    let linked = linked.map(|(ix, it)| (*it, Some(ix)));
    let cut = shown
        .plan
        .tasks
        .iter()
        .filter(|it| !plan.tasks.contains(it));
    let links = linked.chain(cut.map(|it| (*it, None)));
    let links = links.map(|(task, place)| GoalTrait::Link(task, Link { place }));
    let said: HashSet<crate::CheckInId> = known.check_ins.iter().map(|it| it.id.into()).collect();
    let back = shown.check_ins.iter().filter(|it| it.is_gone);
    let back = back.filter(|it| said.contains(&it.id));
    let back = back.map(|it| GoalTrait::IsCheckInGone(it.id, false));
    let mut traits: Vec<_> = links.chain(back).collect();
    traits.push(GoalTrait::IsGone(false));
    traits.push(GoalTrait::Plan(GoalPlan {
        tasks: Vec::new(),
        ..plan.clone()
    }));
    let mut is_changed = false;
    for it in traits {
        is_changed |= goals.follow(id, it);
    }
    is_changed
}

/// Keeps what this person took back right after what stood before it.
fn with_gone(shown: &[CheckIn], mut said: Vec<CheckIn>) -> Vec<CheckIn> {
    let mut place = 0;
    for old in shown {
        if let Some(ix) = said.iter().position(|it| it.id == old.id) {
            place = ix + 1;
        } else if old.is_gone {
            said.insert(place, old.clone());
            place += 1;
        }
    }
    said
}

// Words that were not taken

impl Replica {
    /// The title of a goal and the notes that the server did not take. Of titles
    /// for one goal only the last, and nothing that it has or that still waits.
    pub(super) fn words_about_goals(&self, removed: &[Entry]) -> Vec<Unsent> {
        let waiting = self.queue.iter().flat_map(|it| &it.batch.commands);
        let waiting: Vec<_> = waiting.filter_map(words_in).collect();
        let is_known = |(place, text): (UnsentPlace, &str)| match place {
            UnsentPlace::Goal { goal } => {
                let known = self.base.goals.get(goal);
                let known = known.and_then(|it| it.goal.as_ref());
                known.is_some_and(|it| it.title == text)
            }
            _ => false,
        };
        let mut words: Vec<Unsent> = Vec::new();
        for entry in removed {
            for command in &entry.batch.commands {
                if let Command::CheckInGoal { id, .. } = command
                    && self.base.goals.check_in(*id).is_some()
                {
                    continue;
                }
                let Some((place, text)) = words_in(command) else {
                    continue;
                };
                if matches!(place, UnsentPlace::Goal { .. }) {
                    words.retain(|it| it.place != place);
                }
                let is_told = words
                    .iter()
                    .any(|it| (it.place, &*it.text) == (place, text));
                if is_told || is_known((place, text)) || waiting.contains(&(place, text)) {
                    continue;
                }
                words.push(Unsent {
                    at: entry.made,
                    place,
                    text: text.to_owned(),
                    files: Vec::new(),
                });
            }
        }
        words
    }
}

fn words_in(command: &Command) -> Option<(UnsentPlace, &str)> {
    match command {
        Command::CreateGoal { id, title, .. } => Some((UnsentPlace::Goal { goal: *id }, title)),
        Command::ChangeGoal { goal, change } => {
            Some((UnsentPlace::Goal { goal: *goal }, change.title.as_ref()?))
        }
        Command::CheckInGoal { goal, note, .. } if !note.is_empty() => {
            Some((UnsentPlace::CheckIn { goal: *goal }, note))
        }
        _ => None,
    }
}
