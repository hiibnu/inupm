//! What people do with goals. Written from sections 95 to 97 of
//! `docs/ARCHITECTURE.md` alone.

use inupm_protocol::{
    Access, CheckIn, CheckInId, Command, Goal, GoalChange, GoalId, GoalStatus, InboxItem,
    InboxSubject, KeyResult, Measure, MemberId, Quarter, Record, RecordKey, ResultId, ResultValue,
    TaskId,
};

use super::{Copy, Person, World, content, inbox::subject};

/// Everything that is stored about goals, so that nothing is left behind by
/// what was refused.
pub const GOAL_ROWS: &str = "SELECT (SELECT count(*) FROM goals)
    + (SELECT count(*) FROM goal_results) + (SELECT count(*) FROM goal_projects)
    + (SELECT count(*) FROM goal_tasks) + (SELECT count(*) FROM check_ins)
    + (SELECT count(*) FROM check_in_values) + (SELECT count(*) FROM inbox_items)";
pub const GOAL_EVENTS: &str =
    "SELECT count(*) FROM events WHERE kind IN ('goal', 'check_in', 'inbox_item')";

pub const QUARTER: Quarter = Quarter {
    year: 2027,
    number: 1,
};

pub fn goal_id() -> GoalId {
    content().into()
}

pub fn result_id() -> ResultId {
    content().into()
}

pub fn check_in_id() -> CheckInId {
    content().into()
}

/// A number from nothing to ten.
pub fn counted(title: &str) -> KeyResult {
    KeyResult {
        id: result_id(),
        title: title.to_owned(),
        measure: Measure::Number {
            from: 0,
            to: 10_000,
            unit: "Rahasia-satuan".to_owned(),
        },
    }
}

/// The share of the linked tasks.
pub fn shared(title: &str) -> KeyResult {
    KeyResult {
        measure: Measure::Tasks,
        ..counted(title)
    }
}

/// Without any link, as it will be read.
pub fn plan_goal(owner: MemberId, results: &[KeyResult]) -> Goal {
    Goal {
        id: goal_id(),
        title: "Rahasia-sasaran".to_owned(),
        owner,
        quarter: QUARTER,
        results: results.to_vec(),
        projects: Vec::new(),
        tasks: Vec::new(),
    }
}

pub fn creates_goal(new: &Goal) -> Command {
    Command::CreateGoal {
        id: new.id,
        title: new.title.clone(),
        owner: new.owner,
        quarter: new.quarter,
        results: new.results.clone(),
        projects: new.projects.clone(),
    }
}

pub fn changes_goal(goal: GoalId, change: GoalChange) -> Command {
    Command::ChangeGoal { goal, change }
}

pub fn names_goal(goal: GoalId, title: &str) -> Command {
    let title = Some(title.to_owned());
    let change = GoalChange {
        title,
        ..GoalChange::default()
    };
    changes_goal(goal, change)
}

pub fn owned_by(goal: GoalId, owner: MemberId) -> Command {
    let change = GoalChange {
        owner: Some(owner),
        ..GoalChange::default()
    };
    changes_goal(goal, change)
}

pub fn writes_results(goal: GoalId, results: &[KeyResult]) -> Command {
    let change = GoalChange {
        results: results.to_vec(),
        ..GoalChange::default()
    };
    changes_goal(goal, change)
}

pub fn takes_out(goal: GoalId, results: &[ResultId]) -> Command {
    let change = GoalChange {
        without_results: results.to_vec(),
        ..GoalChange::default()
    };
    changes_goal(goal, change)
}

pub fn links_task(goal: GoalId, task: TaskId, is_linked: bool) -> Command {
    Command::LinkGoalTask {
        goal,
        task,
        is_linked,
    }
}

pub fn checks_in(id: CheckInId, goal: GoalId, values: &[(ResultId, i64)]) -> Command {
    let values = values.iter();
    Command::CheckInGoal {
        id,
        goal,
        status: GoalStatus::AtRisk,
        note: "Rahasia-catatan".to_owned(),
        values: values
            .map(|&(result, value)| ResultValue { result, value })
            .collect(),
    }
}

pub fn deletes_goal(goal: GoalId) -> Command {
    Command::DeleteGoal { goal }
}

pub fn restores_goal(goal: GoalId) -> Command {
    Command::RestoreGoal { goal }
}

pub fn unsays(check_in: CheckInId) -> Command {
    Command::DeleteCheckIn { check_in }
}

pub fn says_again(check_in: CheckInId) -> Command {
    Command::RestoreCheckIn { check_in }
}

pub fn about_goal(goal: GoalId) -> InboxSubject {
    InboxSubject::Goal { goal }
}

pub fn gives(member: MemberId, to: Access) -> Command {
    Command::SetAccess {
        member,
        to,
        only_if: None,
    }
}

impl Person {
    pub async fn begin_goal(&self, owner: MemberId, results: &[KeyResult]) -> GoalId {
        let new = plan_goal(owner, results);
        self.act(creates_goal(&new)).await;
        new.id
    }

    pub async fn check_in(&self, goal: GoalId, values: &[(ResultId, i64)]) -> CheckInId {
        let id = check_in_id();
        self.act(checks_in(id, goal, values)).await;
        id
    }

    pub async fn reads_goal(&self, id: GoalId) -> Goal {
        self.copy().await.goal(id).expect("they see it").clone()
    }

    pub async fn reads_check_in(&self, id: CheckInId) -> CheckIn {
        self.copy().await.check_in(id).expect("they see it").clone()
    }
}

impl Copy {
    pub fn goal(&self, id: GoalId) -> Option<&Goal> {
        match self.records.get(&RecordKey::Goal { id })? {
            Record::Goal(it) => Some(it),
            _ => None,
        }
    }

    pub fn goals(&self) -> impl Iterator<Item = &Goal> {
        self.records.values().filter_map(|it| match it {
            Record::Goal(it) => Some(it),
            _ => None,
        })
    }

    pub fn check_in(&self, id: CheckInId) -> Option<&CheckIn> {
        match self.records.get(&RecordKey::CheckIn { id })? {
            Record::CheckIn(it) => Some(it),
            _ => None,
        }
    }

    /// Those about a goal. The last one counts.
    pub fn check_ins(&self, goal: GoalId) -> Vec<&CheckIn> {
        let all = self.records.values().filter_map(|it| match it {
            Record::CheckIn(it) if it.goal == goal => Some(it),
            _ => None,
        });
        let mut all: Vec<_> = all.collect();
        all.sort_by_key(|it| (it.at, it.id));
        all
    }

    /// Where a result stands, if anybody said so.
    pub fn stands(&self, goal: GoalId, result: ResultId) -> Option<i64> {
        let all = self.check_ins(goal);
        let mut values = all.iter().rev().flat_map(|it| &it.values);
        values.find(|it| it.result == result).map(|it| it.value)
    }

    pub fn items_of_goal(&self, goal: GoalId) -> Vec<&InboxItem> {
        let items = self.items();
        items
            .filter(|it| subject(it.source) == about_goal(goal))
            .collect()
    }
}

impl World {
    /// What must be the same after something that does nothing.
    pub async fn goal_rows(&self) -> [i64; 2] {
        [self.number(GOAL_ROWS).await, self.number(GOAL_EVENTS).await]
    }

    /// More living goals of Rani with one result each, as if people had made them.
    pub async fn fill_goals(&self, count: i32) {
        let goals = "INSERT INTO goals (workspace_id, id, title, owner_id, year, quarter)
            SELECT workspace_id, 1000 + n, 'Banyak ' || n, id, 2026, 1
            FROM members, generate_series(1, $1) AS n WHERE name = 'Rani'";
        let results = "INSERT INTO goal_results (workspace_id, goal_id, id, title)
            SELECT workspace_id, id, id, 'Hasil' FROM goals WHERE id BETWEEN 1001 AND 1000 + $1";
        for sql in [goals, results] {
            let query = sqlx::query(sql).bind(count);
            query.execute(&self.pool).await.unwrap();
        }
    }
}

/// Every command about a goal, a result, and a check-in of it.
pub fn every_goal_command(
    goal: GoalId,
    result: ResultId,
    check_in: CheckInId,
    task: TaskId,
) -> Vec<Command> {
    vec![
        names_goal(goal, "Lain"),
        // Also what changes nothing or makes no sense.
        changes_goal(goal, GoalChange::default()),
        takes_out(goal, &[result]),
        links_task(goal, task, true),
        links_task(goal, task, false),
        checks_in(check_in_id(), goal, &[(result, 1)]),
        unsays(check_in),
        says_again(check_in),
        deletes_goal(goal),
        restores_goal(goal),
    ]
}
