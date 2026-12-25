//! Making, changing, and switching rules.

use std::sync::Arc;

use super::{
    MOST_CONDITIONS, MOST_DEEDS, Rule, RuleHome, RulePlan, RuleProblem, RuleTrait, Run, Trigger,
};
use crate::{
    AuditKind, Conversation, NameProblem, Permission, ProjectId, RuleId, RunId, SetupChange,
    Workspace, setup::check_name,
};

/// In characters. It is also the name above what a rule says.
const LONGEST_NAME: usize = 48;

impl Workspace {
    /// Every rule in a place that the current member may see, the oldest first.
    pub fn rules(&self) -> impl Iterator<Item = &Rule> {
        let rules = self.robots.rules.items.iter();
        rules.filter(|rule| !rule.is_gone && self.sees_rule_home(rule.plan.home))
    }

    pub fn rule(&self, id: RuleId) -> Option<&Rule> {
        let rule = self.robots.rules.get(id)?;
        (!rule.is_gone && self.sees_rule_home(rule.plan.home)).then_some(rule)
    }

    fn sees_rule_home(&self, home: RuleHome) -> bool {
        match home {
            RuleHome::Channel(id) => self.is_visible(id),
            RuleHome::Project(id) => self.project(id).is_some(),
        }
    }

    /// Whether the current member may make rules in a place and change those
    /// that are there.
    pub fn can_make_rules(&self, home: RuleHome) -> bool {
        self.may(Permission::MakeRules)
            && match home {
                RuleHome::Channel(id) => {
                    let chat = self.conversation(id);
                    self.can_write(id) && chat.is_some_and(Conversation::is_channel)
                }
                RuleHome::Project(id) => self.is_project_open(id),
            }
    }

    /// Says what a rule lacks, and tidies what it has.
    pub fn check_rule(&self, plan: &RulePlan) -> Result<RulePlan, RuleProblem> {
        if !self.can_make_rules(plan.home) {
            return Err(RuleProblem::NotAllowed);
        }
        let name = check_name(&plan.name, LONGEST_NAME).map_err(|problem| match problem {
            NameProblem::TooLong => RuleProblem::LongName,
            _ => RuleProblem::NoName,
        })?;
        let mut plan = plan.clone();
        plan.name = name.into();
        if let Trigger::Words(words) = &mut plan.trigger {
            let tidy = words.iter().map(|word| {
                let parts: Vec<_> = word.split_whitespace().collect();
                Arc::<str>::from(parts.join(" "))
            });
            *words = tidy
                .filter(|it| it.contains(char::is_alphanumeric))
                .collect();
            if words.is_empty() {
                return Err(RuleProblem::NoWords);
            }
        }
        if plan.deeds.is_empty() {
            return Err(RuleProblem::NoDeed);
        }
        plan.deeds.truncate(MOST_DEEDS);
        plan.conditions.truncate(MOST_CONDITIONS);
        let mut has_task = plan.trigger.has_task();
        for (ix, deed) in plan.deeds.iter().enumerate() {
            if deed.text().is_some_and(|text| text.trim().is_empty()) {
                return Err(RuleProblem::Blank(ix));
            }
            if deed.needs_task() && !has_task {
                return Err(RuleProblem::NoTask(ix));
            }
            has_task |= matches!(deed, super::Deed::MakeTask { .. });
        }
        Ok(plan)
    }

    /// Makes a rule that listens from now on.
    pub fn make_rule(&mut self, plan: &RulePlan) -> Result<(RuleId, SetupChange), RuleProblem> {
        let plan = self.check_rule(plan)?;
        let (id, at) = (RuleId(self.robots.rules.next_id()), self.now());
        self.robots.rules.items.push(Rule {
            id,
            plan,
            by: self.me,
            at,
            is_on: true,
            is_gone: true,
            since: at,
        });
        let change = self.robots.rules.change(id, RuleTrait::IsGone(false));
        self.wake_rule(id);
        self.note_audit(AuditKind::RuleMade(id));
        change
            .map(|ticket| (id, SetupChange::Rule(ticket)))
            .ok_or(RuleProblem::NotAllowed)
    }

    /// Changes a rule. Nothing comes back if it is so already.
    pub fn edit_rule(
        &mut self,
        id: RuleId,
        plan: &RulePlan,
    ) -> Result<Option<SetupChange>, RuleProblem> {
        let is_own = self
            .rule(id)
            .is_some_and(|it| self.can_make_rules(it.plan.home));
        if !is_own {
            return Err(RuleProblem::NotAllowed);
        }
        let plan = self.check_rule(plan)?;
        let change = self.robots.rules.change(id, RuleTrait::Plan(plan));
        if change.is_some() {
            self.wake_rule(id);
            self.note_audit(AuditKind::RuleChanged(id));
        }
        Ok(change.map(SetupChange::Rule))
    }

    pub fn switch_rule(&mut self, id: RuleId, is_on: bool) -> Option<SetupChange> {
        let home = self.rule(id)?.plan.home;
        if !self.can_make_rules(home) {
            return None;
        }
        let change = self.robots.rules.change(id, RuleTrait::IsOn(is_on))?;
        self.wake_rule(id);
        self.note_audit(AuditKind::RuleSwitched(id, is_on));
        Some(SetupChange::Rule(change))
    }

    /// Deletes a rule. What it did stays, with its name.
    pub fn delete_rule(&mut self, id: RuleId) -> Option<SetupChange> {
        let home = self.rule(id)?.plan.home;
        // Someone has to be able to clear up in an archived channel.
        let is_open = self.may(Permission::MakeRules) && self.sees_rule_home(home);
        if !is_open {
            return None;
        }
        let change = self.robots.rules.change(id, RuleTrait::IsGone(true))?;
        self.note_audit(AuditKind::RuleDeleted(id));
        Some(SetupChange::Rule(change))
    }

    /// The project of the rule that a change was about, if it still has one.
    pub(crate) fn project_of_rule_change(&self, ticket: usize) -> Option<ProjectId> {
        let rule = self.robots.rules.origin(ticket)?;
        match rule.plan.home {
            RuleHome::Project(id) if !rule.is_gone => Some(id),
            _ => None,
        }
    }

    pub(crate) fn undo_rule(&mut self, ticket: usize) -> bool {
        let state = |data: &Self, id| {
            let rule = data.robots.rules.get(id);
            rule.map(|rule| (rule.is_gone, rule.is_on, rule.plan.clone()))
        };
        let before: Vec<_> = self.robots.rules.items.iter().map(|it| it.id).collect();
        let before: Vec<_> = before.iter().map(|id| state(self, *id)).collect();
        let Some(id) = self.robots.rules.undo(ticket) else {
            return false;
        };
        let ix = self.robots.rules.items.iter().position(|it| it.id == id);
        let old = ix.and_then(|ix| before[ix].clone());
        if let (Some(old), Some(new)) = (old, state(self, id)) {
            if old.0 != new.0 {
                self.note_audit(if new.0 {
                    AuditKind::RuleDeleted(id)
                } else {
                    AuditKind::RuleMade(id)
                });
            } else if old.1 != new.1 {
                self.note_audit(AuditKind::RuleSwitched(id, new.1));
            } else if old.2 != new.2 {
                self.note_audit(AuditKind::RuleChanged(id));
            }
        }
        self.wake_rule(id);
        true
    }

    /// The name of a rule that may be deleted.
    pub fn rule_name(&self, id: RuleId) -> Option<&Arc<str>> {
        self.robots.rules.get(id).map(|rule| &rule.plan.name)
    }

    /// Whether the current member may learn that a rule is there, also after it
    /// was deleted.
    pub fn may_know_rule(&self, id: RuleId) -> bool {
        let rule = self.robots.rules.get(id);
        rule.is_some_and(|rule| self.sees_rule_home(rule.plan.home))
    }

    // What they did

    pub fn rule_run(&self, id: RunId) -> Option<&Run> {
        self.robots.runs.iter().rev().find(|run| run.id == id)
    }

    /// Everything that a rule did, the newest first.
    pub fn runs_of(&self, rule: RuleId) -> impl Iterator<Item = &Run> {
        let runs = self.robots.runs.iter().rev();
        runs.filter(move |run| run.rule == rule)
    }
}
