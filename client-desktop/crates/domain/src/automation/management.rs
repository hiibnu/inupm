//! Making, changing, and switching rules.

use std::sync::Arc;

use inupm_protocol::limits;

use super::{
    Condition, Deed, MOST_CONDITIONS, MOST_DEEDS, Rule, RuleHome, RulePlan, RuleProblem, RuleRest,
    RuleTrait, Run, RunsHere, Trigger,
};
use crate::{
    AuditKind, Conversation, NameProblem, Permission, ProjectId, RuleId, RunId, SetupChange,
    StageId, TagId, Workspace, goals::Loaded, setup::check_name,
};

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

    /// Whether the current member sees the rules in a place.
    pub fn sees_rule_home(&self, home: RuleHome) -> bool {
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
                RuleHome::Project(id) => {
                    self.is_project_open(id) && !(self.is_on_server() && self.is_private(id))
                }
            }
    }

    /// Says what a rule lacks, and tidies what it has.
    pub fn check_rule(&self, plan: &RulePlan) -> Result<RulePlan, RuleProblem> {
        if !self.can_make_rules(plan.home) {
            return Err(RuleProblem::NotAllowed);
        }
        tidy(plan)
    }

    /// Says what a server would refuse, apart from what was there before in the
    /// same place. Otherwise nobody could mend the rest.
    pub(super) fn check_reach(
        &self,
        plan: &RulePlan,
        before: Option<&RulePlan>,
    ) -> Result<(), RuleProblem> {
        if !self.is_on_server() {
            return Ok(());
        }
        let trigger = before.filter(|it| it.home == plan.home);
        let is_heard = trigger.is_some_and(|it| it.trigger == plan.trigger)
            || match plan.trigger {
                Trigger::Status(id) => self.is_stage_of(id, project_in(plan.home)),
                Trigger::Tagged(id) => self.is_tag_shared(id),
                _ => true,
            };
        let mut conditions = plan.conditions.iter().enumerate();
        let can_check = conditions.all(|(ix, it)| match it {
            Condition::Tag(id) => {
                let known = before.and_then(|plan| plan.conditions.get(ix));
                known == Some(it) || self.is_tag_shared(*id)
            }
            _ => true,
        });
        if !is_heard || !can_check {
            return Err(RuleProblem::Mismatch);
        }
        // The project of the task that a deed is about, now and before.
        let mut about = project_in(plan.home);
        let mut about_then = before.and_then(|it| project_in(it.home));
        for (ix, deed) in plan.deeds.iter().enumerate() {
            let known = before.and_then(|it| it.deeds.get(ix));
            if let Some(Deed::MakeTask { project, .. }) = known {
                about_then = Some(*project);
            }
            let is_same = known == Some(deed);
            let is_reached = match deed {
                Deed::Post { chat, .. } => {
                    matches!(known, Some(Deed::Post { chat: it, .. }) if it == chat)
                        || self.can_post(*chat)
                }
                Deed::MakeTask { project, .. } => {
                    about = Some(*project);
                    matches!(known, Some(Deed::MakeTask { project: it, .. }) if it == project)
                        || self.is_project_open(*project)
                }
                Deed::Status(id) => is_same && about == about_then || self.is_stage_of(*id, about),
                Deed::Tag(id) => is_same || self.is_tag_shared(*id),
                Deed::Assign(_) | Deed::Ask { .. } | Deed::Tell { .. } => true,
            };
            if !is_reached {
                return Err(RuleProblem::OutOfReach(ix));
            }
        }
        Ok(())
    }

    fn is_tag_shared(&self, id: TagId) -> bool {
        let tag = self.living(id).and_then(|id| self.tag(id));
        tag.is_some_and(|tag| !tag.is_private)
    }

    fn is_stage_of(&self, id: StageId, project: Option<ProjectId>) -> bool {
        project.is_some_and(|project| self.stages(project).any(|it| it.id == id))
    }

    /// Whether there is no room for another rule, not counting one of them.
    pub(super) fn has_all_rules(&self, but: Option<RuleId>) -> bool {
        let rules = self.robots.rules.items.iter();
        let others = rules.filter(|it| !it.is_gone && Some(it.id) != but);
        others.count() >= limits::RULES
    }

    pub(super) fn rule_mut(&mut self, id: RuleId) -> Option<&mut Rule> {
        self.robots.rules.items.iter_mut().find(|it| it.id == id)
    }

    /// Makes a rule that listens from now on.
    pub fn make_rule(&mut self, plan: &RulePlan) -> Result<(RuleId, SetupChange), RuleProblem> {
        let plan = self.check_rule(plan)?;
        self.check_reach(&plan, None)?;
        if self.has_all_rules(None) {
            return Err(RuleProblem::TooMany);
        }
        let id = self.mint_id();
        let id = RuleId(id.unwrap_or_else(|| self.robots.rules.next_id()));
        let at = self.now();
        self.robots.rules.items.push(Rule {
            id,
            plan,
            by: self.me,
            at,
            runs_as: self.me,
            is_on: true,
            last_run: None,
            is_gone: true,
            since: at,
            loaded: Loaded::default(),
        });
        let change = self.robots.rules.change(id, RuleTrait::IsGone(false));
        self.wake_rule(id);
        self.note_audit(AuditKind::RuleMade(id));
        change
            .map(|ticket| (id, SetupChange::Rule(ticket)))
            .ok_or(RuleProblem::NotAllowed)
    }

    /// Changes a rule. Nothing comes back if it is so already. On a server the
    /// rule runs as the current member from then on, also if nothing else
    /// changed, and that alone cannot be taken back.
    pub fn edit_rule(
        &mut self,
        id: RuleId,
        plan: &RulePlan,
    ) -> Result<Option<SetupChange>, RuleProblem> {
        let rule = self.rule(id).ok_or(RuleProblem::NotAllowed)?;
        if !self.can_make_rules(rule.plan.home) {
            return Err(RuleProblem::NotAllowed);
        }
        let plan = self.check_rule(plan)?;
        self.check_reach(&plan, Some(&rule.plan))?;
        let change = self.robots.rules.change(id, RuleTrait::Plan(plan));
        let me = self.me;
        if let Some(rule) = self.rule_mut(id).filter(|it| it.runs_as != me) {
            rule.runs_as = me;
            rule.loaded = Loaded::default();
        }
        if change.is_some() {
            self.wake_rule(id);
            self.note_audit(AuditKind::RuleChanged(id));
        }
        Ok(change.map(SetupChange::Rule))
    }

    /// Why a server lets a rule do nothing, or nothing if it runs. Unless its
    /// home is archived, anyone for whom [`Self::can_make_rules`] holds wakes it
    /// by saving it again with [`Self::edit_rule`].
    pub fn rule_rest(&self, rule: &Rule) -> Option<RuleRest> {
        if !self.is_on_server() {
            return None;
        }
        let who = rule.runs_as;
        let (is_archived, is_outside) = match rule.plan.home {
            RuleHome::Channel(id) => {
                let chat = self.conversation(id)?;
                (chat.is_archived, !chat.members.contains(&who))
            }
            RuleHome::Project(id) => (self.is_put_away(id), !self.sees_project(who, id)),
        };
        if is_archived {
            Some(RuleRest::Archived)
        } else if !self.is_active(who) {
            Some(RuleRest::Left)
        } else if !self.access_of(who).may(Permission::MakeRules) {
            Some(RuleRest::Guest)
        } else {
            is_outside.then_some(RuleRest::Outside)
        }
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

    /// Someone has to be able to clear up in an archived channel.
    pub(super) fn can_delete_rules(&self, home: RuleHome) -> bool {
        self.may(Permission::MakeRules) && self.sees_rule_home(home)
    }

    /// Deletes a rule. What it did stays, with its name.
    pub fn delete_rule(&mut self, id: RuleId) -> Option<SetupChange> {
        let home = self.rule(id)?.plan.home;
        if !self.can_delete_rules(home) {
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

    /// The name of a rule that may be deleted, or out of sight.
    pub fn rule_name(&self, id: RuleId) -> Option<&Arc<str>> {
        let known = self.robots.rules.get(id).map(|rule| &rule.plan.name);
        known.or_else(|| self.robots.names.get(&id))
    }

    /// Whether the current member may learn that a rule is there, also after it
    /// was deleted.
    pub fn may_know_rule(&self, id: RuleId) -> bool {
        let rule = self.robots.rules.get(id);
        rule.is_some_and(|rule| self.sees_rule_home(rule.plan.home))
    }

    // What they did

    pub fn rule_run(&self, id: RunId) -> Option<&Run> {
        let mut loaded = self.windows.sheets.runs.values().flatten();
        let mut own = self.robots.runs.iter().rev();
        own.find(|run| run.id == id)
            .or_else(|| loaded.find(|run| run.id == id))
    }

    /// Everything that a rule did, the newest first. On a server only what
    /// [`Self::runs_here`] says is here.
    pub fn runs_of(&self, rule: RuleId) -> impl Iterator<Item = &Run> {
        let loaded = self.windows.sheets.runs.get(&rule);
        let own = self.robots.runs.iter().rev();
        own.filter(move |run| run.rule == rule)
            .chain(loaded.into_iter().flatten())
    }

    pub fn runs_here(&self, rule: RuleId) -> RunsHere {
        let has_any = || {
            let rule = self.robots.rules.get(rule);
            rule.is_some_and(|it| it.last_run.is_some())
        };
        let sheets = &self.windows.sheets;
        if !self.is_on_server() || sheets.runs.contains_key(&rule) || !has_any() {
            RunsHere::All
        } else if sheets.is_online {
            RunsHere::Loading
        } else {
            RunsHere::Offline
        }
    }
}

fn project_in(home: RuleHome) -> Option<ProjectId> {
    match home {
        RuleHome::Project(id) => Some(id),
        RuleHome::Channel(_) => None,
    }
}

fn is_same_word(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// Says what a plan lacks wherever it is, and tidies what it has. A server does
/// the same.
pub(crate) fn tidy(plan: &RulePlan) -> Result<RulePlan, RuleProblem> {
    // No database can hold the character zero.
    let clean = |text: &str| text.replace('\0', "");
    let name = check_name(&clean(&plan.name), limits::RULE_NAME);
    let name = name.map_err(|problem| match problem {
        NameProblem::TooLong => RuleProblem::LongName,
        _ => RuleProblem::NoName,
    })?;
    let mut plan = plan.clone();
    plan.name = name.into();
    if let Trigger::Words(words) = &mut plan.trigger {
        let mut tidy: Vec<Arc<str>> = Vec::with_capacity(words.len());
        for word in words.iter() {
            let word = limits::clean_title(&clean(word));
            let is_new = !tidy.iter().any(|it| is_same_word(it, &word));
            if is_new && word.contains(char::is_alphanumeric) {
                tidy.push(word.into());
            }
        }
        if tidy.is_empty() {
            return Err(RuleProblem::NoWords);
        }
        if tidy.len() > limits::RULE_WORDS {
            return Err(RuleProblem::ManyWords);
        }
        let mut long = tidy.iter();
        if let Some(ix) = long.position(|it| !limits::fits(it, limits::RULE_WORD)) {
            return Err(RuleProblem::LongWord(ix));
        }
        *words = tidy;
    }
    if plan.deeds.is_empty() {
        return Err(RuleProblem::NoDeed);
    }
    plan.deeds.truncate(MOST_DEEDS);
    plan.conditions.truncate(MOST_CONDITIONS);
    let mut conditions = plan.conditions.iter();
    if !plan.trigger.fits(plan.home) || !conditions.all(|it| it.fits(&plan.trigger)) {
        return Err(RuleProblem::Mismatch);
    }
    let mut has_task = plan.trigger.has_task();
    for (ix, deed) in plan.deeds.iter_mut().enumerate() {
        let most = match deed {
            Deed::Post { text, .. } | Deed::Tell { text, .. } => {
                limits::clean_text(&clean(text)).clone_into(text);
                limits::RULE_TEXT
            }
            Deed::MakeTask { title, .. } | Deed::Ask { title, .. } => {
                *title = limits::clean_title(&clean(title));
                limits::RULE_TITLE
            }
            _ => 0,
        };
        if let Some(text) = deed.text() {
            if text.is_empty() {
                return Err(RuleProblem::Blank(ix));
            }
            if !limits::fits(text, most) {
                return Err(RuleProblem::LongText(ix));
            }
        }
        if deed.needs_task() && !has_task {
            return Err(RuleProblem::NoTask(ix));
        }
        has_task |= matches!(deed, Deed::MakeTask { .. });
    }
    Ok(plan)
}
