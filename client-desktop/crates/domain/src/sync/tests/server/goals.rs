//! Sections 95 to 97: goals with their check-ins, and what the inbox says about
//! them.

use inupm_protocol::{
    CheckIn, CheckInId, Goal, GoalChange, GoalId, GoalStatus, InboxReason, KeyResult, Measure,
    ResultId, ResultValue,
};

use super::{
    inbox::{About, Class},
    *,
};

const FULL: RefusalReason = RefusalReason::Full;

#[derive(Clone, Debug)]
struct Row {
    it: Goal,
    /// Those that were taken out.
    gone: Vec<KeyResult>,
    is_deleted: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Goals {
    pub is_on: bool,
    rows: BTreeMap<GoalId, Row>,
    said: BTreeMap<CheckInId, Kept<CheckIn>>,
}

fn title(typed: &str, most: usize, may_be_empty: bool) -> Outcomes<String> {
    let clean = limits::clean_title(typed);
    let is_fitting = (may_be_empty || !clean.is_empty()) && limits::fits(&clean, most);
    is_fitting.then_some(clean).ok_or(Invalid)
}

fn sound(result: &KeyResult) -> Outcomes<KeyResult> {
    let measure = match &result.measure {
        Measure::Number { from, to, unit } if from != to => Measure::Number {
            from: *from,
            to: *to,
            unit: title(unit, limits::GOAL_UNIT, true)?,
        },
        Measure::Tasks => Measure::Tasks,
        _ => return Err(Invalid),
    };
    Ok(KeyResult {
        id: result.id,
        title: title(&result.title, limits::GOAL_TITLE, false)?,
        measure,
    })
}

fn is_twice<T: Ord + Copy>(ids: &[T]) -> bool {
    ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
}

impl Server {
    /// One that knows everything of step 5, documents, and goals.
    pub fn with_goals() -> Self {
        let mut server = Self::with_docs();
        server.capabilities.push(Capability::Goals);
        server.data.goals.is_on = true;
        server
    }

    /// What an admin does in another application.
    pub fn set_access(&mut self, id: u64, access: Access) {
        let id = member(id);
        let data = &mut self.data;
        let before = data.scopes(id);
        data.seq += 1;
        data.members.get_mut(&id).expect("it").access = access;
        let scope = Some(Scope::Workspace);
        data.note(RecordKey::Member { id }, scope, scope);
        for scope in before.symmetric_difference(&data.scopes(id)) {
            data.note_for(Some(id), What::Access, None, Some(*scope));
        }
    }

    pub fn goal(&self, id: u64) -> Option<&Goal> {
        let row = self.data.goals.rows.get(&GoalId::new(id)?)?;
        (!row.is_deleted).then_some(&row.it)
    }
}

impl Data {
    pub(super) fn goal_record(&self, id: GoalId) -> Option<Goal> {
        let row = self.goals.rows.get(&id).filter(|it| !it.is_deleted)?;
        Some(row.it.clone())
    }

    pub(super) fn check_in_record(&self, id: CheckInId) -> Option<CheckIn> {
        self.has_check_in(id).then(|| self.check_in(id).clone())
    }

    pub(super) fn check_in(&self, id: CheckInId) -> &CheckIn {
        &self.goals.said[&id].it
    }

    pub(super) fn has_check_in(&self, id: CheckInId) -> bool {
        let said = self.goals.said.get(&id).filter(|it| !it.is_deleted);
        said.is_some_and(|it| !self.goals.rows[&it.it.goal].is_deleted)
    }

    pub(super) fn goal_keys(&self) -> Vec<RecordKey> {
        // A check-in before its goal, which is the least handy.
        let said = self.goals.said.keys().rev();
        let said = said.map(|id| RecordKey::CheckIn { id: *id });
        let rows = self.goals.rows.keys();
        said.chain(rows.map(|id| RecordKey::Goal { id: *id }))
            .collect()
    }

    /// `None` if the command is about something else.
    pub(super) fn aim(&mut self, by: MemberId, command: &Command) -> Option<Outcomes> {
        let done = match command {
            Command::CreateGoal { .. } => self.create_goal(command),
            Command::ChangeGoal { goal, change } => self.change_goal(*goal, change),
            Command::LinkGoalTask {
                goal,
                task,
                is_linked,
            } => self.link_goal(by, *goal, *task, *is_linked),
            Command::DeleteGoal { goal } => self.set_goal(*goal, true),
            Command::RestoreGoal { goal } => self.set_goal(*goal, false),
            Command::CheckInGoal {
                id,
                goal,
                status,
                note,
                values,
            } => self.say_how(by, (*id, *goal), *status, note, values),
            Command::DeleteCheckIn { check_in } => self.set_check_in(by, *check_in, true),
            Command::RestoreCheckIn { check_in } => self.set_check_in(by, *check_in, false),
            _ => return None,
        };
        // Whoever sees none does nothing with them.
        Some(if self.sees(by, Scope::Goals) {
            done
        } else {
            Err(Unavailable)
        })
    }

    fn there(&self, id: GoalId) -> Outcomes<&Row> {
        let row = self.goals.rows.get(&id).filter(|it| !it.is_deleted);
        row.ok_or(Unavailable)
    }

    fn living_goals(&self) -> usize {
        self.goals.rows.values().filter(|it| !it.is_deleted).count()
    }

    fn note_goal(&mut self, id: GoalId) {
        let scope = Some(Scope::Goals);
        self.note(RecordKey::Goal { id }, scope, scope);
    }

    fn note_check_in(&mut self, id: CheckInId) {
        let scope = Some(Scope::Goals);
        self.note(RecordKey::CheckIn { id }, scope, scope);
    }

    fn create_goal(&mut self, command: &Command) -> Outcomes {
        let Command::CreateGoal {
            id,
            title,
            owner,
            quarter,
            results,
            projects,
        } = command
        else {
            unreachable!("it was matched");
        };
        if self.goals.rows.contains_key(id) {
            return Err(Unavailable);
        }
        if self.living_goals() >= limits::GOALS {
            return Err(FULL);
        }
        let row = Row {
            it: Goal {
                id: *id,
                title: String::new(),
                owner: *owner,
                quarter: *quarter,
                results: Vec::new(),
                projects: Vec::new(),
                tasks: Vec::new(),
            },
            gone: Vec::new(),
            is_deleted: false,
        };
        let change = GoalChange {
            title: Some(title.clone()),
            owner: Some(*owner),
            quarter: Some(*quarter),
            results: results.clone(),
            projects: projects.clone(),
            ..GoalChange::default()
        };
        let row = self.changed(row, &change)?;
        self.goals.rows.insert(*id, row);
        self.note_goal(*id);
        Ok(())
    }

    fn change_goal(&mut self, id: GoalId, change: &GoalChange) -> Outcomes {
        let before = self.there(id)?.clone();
        let after = self.changed(before.clone(), change)?;
        if after.it != before.it {
            self.goals.rows.insert(id, after);
            self.note_goal(id);
        }
        Ok(())
    }

    fn changed(&self, mut row: Row, to: &GoalChange) -> Outcomes<Row> {
        let goal = &mut row.it;
        if let Some(it) = &to.title {
            goal.title = title(it, limits::GOAL_TITLE, false)?;
        }
        if let Some(quarter) = to.quarter {
            goal.quarter = Some(quarter).filter(|it| it.is_valid()).ok_or(Invalid)?;
        }
        if let Some(owner) = to.owner {
            let known = self.members.get(&owner).filter(|it| it.is_active);
            let is_fine = known.is_some_and(|it| it.access != Access::Guest);
            goal.owner = is_fine.then_some(owner).ok_or(Unavailable)?;
        }
        let results: Vec<_> = to.results.iter().map(|it| it.id).collect();
        let results = [&results[..], &to.without_results].concat();
        let projects = [&to.projects[..], &to.without_projects].concat();
        let is_long = to.results.len().max(to.without_results.len()) > limits::GOAL_RESULTS
            || to.projects.len().max(to.without_projects.len()) > limits::GOAL_PROJECTS;
        if is_long || is_twice(&results) || is_twice(&projects) {
            return Err(Invalid);
        }
        for result in &to.results {
            let result = sound(result)?;
            let others = self.goals.rows.values().filter(|it| it.it.id != goal.id);
            let mut others = others.flat_map(|it| it.it.results.iter().chain(&it.gone));
            if others.any(|it| it.id == result.id) {
                return Err(Unavailable);
            }
            row.gone.retain(|it| it.id != result.id);
            goal.results.retain(|it| it.id != result.id);
            goal.results.push(result);
        }
        let is_out = |it: &mut KeyResult| to.without_results.contains(&it.id);
        row.gone.extend(goal.results.extract_if(.., is_out));
        goal.results.sort_by_key(|it| it.id);
        if goal.results.is_empty() {
            return Err(Unavailable);
        }
        if goal.results.len() > limits::GOAL_RESULTS
            || goal.results.len() + row.gone.len() > limits::GOAL_RESULTS_EVER
        {
            return Err(FULL);
        }
        for id in &to.projects {
            let known = self.projects.get(id).filter(|it| !it.0.is_private);
            known.ok_or(Unavailable)?;
        }
        goal.projects.extend(&to.projects);
        goal.projects.retain(|it| !to.without_projects.contains(it));
        goal.projects.sort_unstable();
        goal.projects.dedup();
        if goal.projects.len() > limits::GOAL_PROJECTS {
            return Err(FULL);
        }
        Ok(row)
    }

    fn link_goal(&mut self, by: MemberId, id: GoalId, task: TaskId, is_linked: bool) -> Outcomes {
        let tasks = &self.there(id)?.it.tasks;
        if is_linked {
            let kept = self.tasks.get(&task).filter(|it| !it.is_deleted);
            let project = kept.ok_or(Unavailable)?.it.project;
            if !self.sees(by, Scope::Project { id: project })
                || self.projects[&project].0.is_private
            {
                return Err(Unavailable);
            }
        }
        if tasks.contains(&task) == is_linked {
            return Ok(());
        }
        if is_linked && tasks.len() >= limits::GOAL_TASKS {
            return Err(FULL);
        }
        let tasks = &mut self.goals.rows.get_mut(&id).expect("it").it.tasks;
        tasks.retain(|it| *it != task);
        tasks.extend(is_linked.then_some(task));
        tasks.sort_unstable();
        self.note_goal(id);
        Ok(())
    }

    fn set_goal(&mut self, id: GoalId, is_deleted: bool) -> Outcomes {
        let living = self.living_goals();
        let row = self.goals.rows.get_mut(&id).ok_or(Unavailable)?;
        if row.is_deleted == is_deleted {
            return Ok(());
        }
        if !is_deleted && living >= limits::GOALS {
            return Err(FULL);
        }
        row.is_deleted = is_deleted;
        self.note_goal(id);
        for news in self.living_news(id) {
            self.note_check_in(news.id);
        }
        Ok(())
    }

    /// The check-ins about a goal that were not taken back.
    fn living_news(&self, goal: GoalId) -> Vec<CheckIn> {
        let said = self.goals.said.values().filter(|it| !it.is_deleted);
        let said = said.filter(|it| it.it.goal == goal);
        said.map(|it| it.it.clone()).collect()
    }

    fn say_how(
        &mut self,
        by: MemberId,
        (id, goal): (CheckInId, GoalId),
        status: GoalStatus,
        note: &str,
        values: &[ResultValue],
    ) -> Outcomes {
        let row = self.there(goal)?;
        let note = limits::clean_text(note);
        let ids: Vec<ResultId> = values.iter().map(|it| it.result).collect();
        if status == GoalStatus::Unknown
            || !limits::fits(note, limits::CHECK_IN_NOTE)
            || ids.len() > limits::GOAL_RESULTS
            || is_twice(&ids)
        {
            return Err(Invalid);
        }
        if self.goals.said.contains_key(&id) {
            return Err(Unavailable);
        }
        if self.living_news(goal).len() >= limits::CHECK_INS {
            return Err(FULL);
        }
        let is_number = |it: &&ResultValue| {
            let mut results = row.it.results.iter();
            results.any(|result| {
                result.id == it.result && matches!(result.measure, Measure::Number { .. })
            })
        };
        let at = real_time();
        let it = CheckIn {
            id,
            goal,
            by,
            at,
            status,
            note: note.to_owned(),
            values: values.iter().filter(is_number).copied().collect(),
        };
        let mut part: BTreeSet<_> = self.living_news(goal).iter().map(|it| it.by).collect();
        part.insert(row.it.owner);
        part.extend(self.working_for(&row.it));
        let is_deleted = false;
        self.goals.said.insert(id, Kept { it, is_deleted });
        self.note_check_in(id);
        part.remove(&by);
        for who in part {
            if self.members[&who].is_active && self.sees(who, Scope::Goals) {
                let about = (About::CheckIn(id), Class::CheckIn);
                self.raise(who, about, InboxReason::CheckIn, by, at);
            }
        }
        Ok(())
    }

    /// The owners of the tasks that count.
    fn working_for(&self, goal: &Goal) -> Vec<MemberId> {
        let tasks = self.tasks.values().filter(|it| !it.is_deleted);
        let counting = tasks.map(|it| &it.it).filter(|it| {
            let is_named = goal.tasks.contains(&it.id) || goal.projects.contains(&it.project);
            is_named && !self.projects[&it.project].0.is_private
        });
        counting.map(|it| it.owner).collect()
    }

    fn set_check_in(&mut self, by: MemberId, id: CheckInId, is_deleted: bool) -> Outcomes {
        let kept = self.goals.said.get(&id).filter(|it| it.it.by == by);
        let kept = kept.ok_or(Unavailable)?;
        let goal = kept.it.goal;
        self.there(goal)?;
        if kept.is_deleted == is_deleted {
            return Ok(());
        }
        if !is_deleted && self.living_news(goal).len() >= limits::CHECK_INS {
            return Err(FULL);
        }
        self.goals.said.get_mut(&id).expect("it").is_deleted = is_deleted;
        self.note_check_in(id);
        Ok(())
    }
}
