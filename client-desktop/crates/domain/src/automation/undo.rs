//! Takes back what one edit changed about the plan of a rule, and nothing that
//! somebody changed since.

use std::sync::Arc;

use super::{
    Condition, Deed, IS_GONE, PLAN, Rule, RuleHome, RulePlan, RuleProblem, RuleTrait, Trigger, tidy,
};
use crate::{AuditKind, Permission, RuleId, Workspace, goals::Loaded, setup::Register};

/// Something in a plan that can change alone.
#[derive(Clone, Copy)]
enum Part {
    Name,
    Home,
    Trigger,
    Conditions,
    /// One of them, as long as there are as many as before.
    Deed(usize),
    Deeds,
}

#[derive(PartialEq, Eq)]
enum Value {
    Name(Arc<str>),
    Home(RuleHome),
    Trigger(Trigger),
    Conditions(Vec<Condition>),
    Deed(usize, Option<Deed>),
    Deeds(Vec<Deed>),
}

impl Part {
    fn of(self, plan: &RulePlan) -> Value {
        match self {
            Self::Name => Value::Name(Arc::clone(&plan.name)),
            Self::Home => Value::Home(plan.home),
            Self::Trigger => Value::Trigger(plan.trigger.clone()),
            Self::Conditions => Value::Conditions(plan.conditions.clone()),
            Self::Deed(ix) => Value::Deed(ix, plan.deeds.get(ix).cloned()),
            Self::Deeds => Value::Deeds(plan.deeds.clone()),
        }
    }

    fn all(before: &RulePlan, after: &RulePlan) -> Vec<Self> {
        let mut parts = vec![Self::Name, Self::Home, Self::Trigger, Self::Conditions];
        if before.deeds.len() == after.deeds.len() {
            parts.extend((0..before.deeds.len()).map(Self::Deed));
        } else {
            parts.push(Self::Deeds);
        }
        parts
    }
}

impl Value {
    fn put(self, plan: &mut RulePlan) {
        match self {
            Self::Name(to) => plan.name = to,
            Self::Home(to) => plan.home = to,
            Self::Trigger(to) => plan.trigger = to,
            Self::Conditions(to) => plan.conditions = to,
            Self::Deed(ix, to) => {
                if let Some((deed, to)) = plan.deeds.get_mut(ix).zip(to) {
                    *deed = to;
                }
            }
            Self::Deeds(to) => plan.deeds = to,
        }
    }
}

impl Workspace {
    /// Takes a change of a rule back, once and in any order. The change stays if
    /// the rule would make no sense without it, or if a server would refuse.
    pub(crate) fn undo_rule(&mut self, ticket: usize) -> bool {
        let Some((rule, aspect)) = self.robots.rules.origin_aspect(ticket) else {
            return false;
        };
        let (id, home) = (rule.id, rule.plan.home);
        let (was_gone, was_on) = (rule.is_gone, rule.is_on);
        if aspect == PLAN {
            return self.undo_plan(id, ticket);
        }
        // Making one is taken back by deleting it, which needs less.
        let may_undo = match aspect {
            IS_GONE => self.can_delete_rules(home),
            _ => self.can_make_rules(home),
        };
        if !was_gone && self.is_on_server() && !may_undo {
            return false;
        }
        if self.robots.rules.undo(ticket).is_none() {
            return false;
        }
        let Some(rule) = self.robots.rules.get(id) else {
            return false;
        };
        let (is_gone, is_on) = (rule.is_gone, rule.is_on);
        let is_back = was_gone && !is_gone;
        let is_allowed = !self.is_on_server() || self.can_make_rules(home);
        if is_back && (self.has_all_rules(Some(id)) || !is_allowed) {
            self.robots.rules.log.redo(ticket);
            if let Some(rule) = self.rule_mut(id) {
                rule.is_gone = true;
            }
            return false;
        }
        if was_gone != is_gone {
            self.note_audit(if is_gone {
                AuditKind::RuleDeleted(id)
            } else {
                AuditKind::RuleMade(id)
            });
        } else if was_on != is_on {
            self.note_audit(AuditKind::RuleSwitched(id, is_on));
        }
        self.wake_rule(id);
        true
    }

    fn undo_plan(&mut self, id: RuleId, ticket: usize) -> bool {
        let Some(old) = self.robots.rules.get(id).map(|it| it.plan.clone()) else {
            return false;
        };
        if self.is_on_server() && !self.can_make_rules(old.home) {
            return false;
        }
        let Some(plan) = plan_without(&mut self.robots.rules, id, ticket) else {
            return false;
        };
        let may_save = if self.is_on_server() {
            self.can_make_rules(plan.home)
        } else {
            self.may(Permission::MakeRules)
        };
        let is_sound = match tidy(&plan) {
            Ok(_) => self.check_reach(&plan, Some(&old)).is_ok(),
            // Rules from before there were limits still run here.
            Err(
                RuleProblem::LongName
                | RuleProblem::ManyWords
                | RuleProblem::LongWord(_)
                | RuleProblem::LongText(_),
            ) => !self.is_on_server(),
            Err(_) => false,
        };
        if !may_save || !is_sound {
            self.robots.rules.log.redo(ticket);
            return false;
        }
        let (is_other, me) = (plan != old, self.me);
        if !is_other {
            // A newer change decides alone.
            return true;
        }
        if let Some(rule) = self.rule_mut(id) {
            rule.plan = plan;
            rule.runs_as = me;
            rule.loaded = Loaded::default();
        }
        self.note_audit(AuditKind::RuleChanged(id));
        self.wake_rule(id);
        true
    }
}

fn plan_without(rules: &mut Register<Rule>, id: RuleId, ticket: usize) -> Option<RulePlan> {
    let mut plan = rules.get(id)?.plan.clone();
    let (of, RuleTrait::Plan(before)) = rules.log.origin(ticket)? else {
        return None;
    };
    let RuleTrait::Plan(after) = rules.log.target(ticket)? else {
        return None;
    };
    rules.log.undo(ticket)?;
    for part in Part::all(&before, &after) {
        if part.of(&before) == part.of(&after) {
            continue;
        }
        let outcome = |part: Part| {
            let value = rules.log.outcome_in(of, |it| match it {
                RuleTrait::Plan(plan) => Some(part.of(plan)),
                _ => None,
            });
            value.flatten()
        };
        match outcome(part) {
            // The change that added it was taken back too.
            Some(Value::Deed(ix, None)) => match outcome(Part::Deeds) {
                Some(Value::Deeds(deeds)) if deeds.len() <= ix => plan.deeds = deeds,
                _ if ix < plan.deeds.len() => _ = plan.deeds.remove(ix),
                _ => {}
            },
            Some(value) => value.put(&mut plan),
            None => {}
        }
    }
    Some(plan)
}
