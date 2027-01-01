//! Rules and apps that do something in the workspace. They are no members, and
//! what they do carries their own name.

use crate::codec::stored;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use crate::{
    App, AppId, MemberId, Rule, RuleId, RunId, TaskId, Workspace,
    automation::{Heard, Run},
    setup::Register,
};

/// Above every member, also those of a server, so nobody is ever mistaken for a
/// robot.
const RULES: u64 = inupm_protocol::MemberId::LIMIT;
const APPS: u64 = RULES << 1;
/// Rules on a server have IDs as large as any. Above those of apps, and below
/// the largest number that a file keeps.
const SERVER_RULES: u64 = 1 << 55;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Robot {
    Rule(RuleId),
    App(AppId),
}

impl Robot {
    /// What stands where a member would: the author of a message, or whoever
    /// changed a task.
    pub const fn actor(self) -> MemberId {
        match self {
            Self::Rule(id) if id.0 < RULES => MemberId(RULES + id.0),
            Self::Rule(id) => MemberId(SERVER_RULES + id.0),
            Self::App(id) => MemberId(APPS + id.0),
        }
    }
}

impl MemberId {
    pub const fn robot(self) -> Option<Robot> {
        if self.0 >= SERVER_RULES {
            Some(Robot::Rule(RuleId(self.0 - SERVER_RULES)))
        } else if self.0 >= APPS {
            Some(Robot::App(AppId(self.0 - APPS)))
        } else if self.0 >= RULES {
            Some(Robot::Rule(RuleId(self.0 - RULES)))
        } else {
            None
        }
    }
}

/// Everything that rules and apps need to know.
#[derive(Clone, Debug)]
pub(crate) struct Robots {
    pub rules: Register<Rule>,
    pub apps: Register<App>,
    /// Who acts instead of the current member, while a rule runs.
    pub acting: Option<MemberId>,
    /// The rules that led to what happens now, the first one first.
    pub chain: Vec<RuleId>,
    /// What rules wait to answer.
    pub heard: VecDeque<Heard>,
    /// The newest last.
    pub runs: Vec<Run>,
    pub next_run: u64,
    /// Which late tasks a rule already knows.
    pub late: Vec<(RuleId, TaskId)>,
    /// Whether a due date changed since someone looked for late tasks.
    pub has_new_dates: bool,
    /// What a server calls rules, also those that are gone or out of sight. The
    /// latest name that came.
    pub names: HashMap<RuleId, Arc<str>>,
}

impl Default for Robots {
    fn default() -> Self {
        Self {
            rules: Register::new(Vec::new(), 1),
            apps: Register::new(Vec::new(), 1),
            acting: None,
            chain: Vec::new(),
            heard: VecDeque::new(),
            runs: Vec::new(),
            next_run: 1,
            late: Vec::new(),
            has_new_dates: false,
            names: HashMap::new(),
        }
    }
}

impl Robots {
    pub fn next_run(&mut self) -> RunId {
        self.next_run += 1;
        RunId(self.next_run - 1)
    }
}

impl Workspace {
    /// Whoever does what happens now: the current member, or a rule.
    pub(crate) fn actor(&self) -> MemberId {
        self.robots.acting.unwrap_or(self.me)
    }

    /// The name of a person, a rule, or an app, also of one that is gone.
    pub fn actor_name(&self, id: MemberId) -> Option<&Arc<str>> {
        match id.robot() {
            Some(Robot::Rule(id)) => self.rule_name(id),
            Some(Robot::App(id)) => self.robots.apps.get(id).map(|app| &app.name),
            None => self.member(id).map(|member| &member.name),
        }
    }
}

stored! {
    struct Robots { rules, apps, heard, runs, next_run, late, has_new_dates, names } except { acting = None, chain = Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_robot_is_told_apart_from_people() {
        let largest = RuleId(inupm_protocol::RuleId::LIMIT - 1);
        for robot in [
            Robot::Rule(RuleId(7)),
            Robot::App(AppId(3)),
            Robot::Rule(RuleId(RULES - 1)),
            Robot::Rule(RuleId(RULES)),
            Robot::Rule(largest),
        ] {
            assert_eq!(robot.actor().robot(), Some(robot));
            assert_eq!(robot.actor().on_wire(), None, "{robot:?}");
        }
        assert_eq!(MemberId(16).robot(), None);
    }
}
