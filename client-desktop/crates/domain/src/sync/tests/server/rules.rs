//! Sections 100 to 105: rules, who may save them, and what the inbox and the
//! messages say about what they did. The tests say when one runs.

use inupm_protocol::{
    ByRule, InboxReason, InboxSource, Rule, RuleCondition, RuleDeed, RuleHome, RuleId, RulePlan,
    RuleRun, RuleTrigger, RunId, RunOutcome, RunStep, RunSubject, TagId,
};

use super::{
    inbox::{About, Class},
    *,
};

#[derive(Clone, Debug, Default)]
pub(super) struct Rules {
    pub is_on: bool,
    rows: BTreeMap<RuleId, Kept<Rule>>,
    runs: Vec<RuleRun>,
}

impl Server {
    /// One that knows everything of step 5, documents, goals, and rules.
    pub fn with_rules() -> Self {
        let mut server = Self::with_goals();
        server.capabilities.push(Capability::Automation);
        server.data.rules.is_on = true;
        server
    }

    pub fn rule(&self, id: RuleId) -> Option<&Rule> {
        let kept = self.data.rules.rows.get(&id)?;
        (!kept.is_deleted).then_some(&kept.it)
    }

    /// What someone with a newer version saves.
    pub fn replan(&mut self, id: RuleId, change: impl FnOnce(&mut RulePlan)) {
        self.data.seq += 1;
        let kept = self.data.rules.rows.get_mut(&id).expect("it");
        let before = kept.it.plan.home.scope();
        change(&mut kept.it.plan);
        let after = kept.it.plan.home.scope();
        self.data
            .note(RecordKey::Rule { id }, Some(before), Some(after));
    }

    /// As if a rule had asked that and done the last thing in the history of a
    /// task.
    pub fn credit(&mut self, rule: RuleId, asked: wire::ApprovalId, task: TaskId) {
        let data = &mut self.data;
        data.seq += 1;
        let by = Some(data.by_rule(rule));
        let approval = data.asked.all.get_mut(&asked).expect("it");
        approval.rule.clone_from(&by);
        let approval = approval.clone();
        data.note_approval(&approval);
        data.said.credit(task, by);
    }

    /// Lets a rule do what its plan says, as far as the tests need it, and
    /// returns what it said and the run.
    pub fn run(&mut self, id: RuleId, subject: RunSubject) -> (Vec<MessageId>, RunId) {
        let data = &mut self.data;
        data.seq += 1;
        let rule = data.rules.rows[&id].it.clone();
        let by = rule.runs_as;
        let count = data.rules.runs.len() as u64;
        let run = RunId::new((1 << 43) + count).expect("an ID");
        let mut steps = Vec::new();
        let mut said = Vec::new();
        for deed in &rule.plan.deeds {
            match deed {
                RuleDeed::Post { conversation, text } => {
                    let message = (1 << 52) + data.messages.len() as u64;
                    let message = MessageId::new(message).expect("an ID");
                    let content = MessageContent::Text {
                        body: text.clone(),
                        is_edited: false,
                    };
                    data.say(by, message, *conversation, content);
                    let kept = data.messages.get_mut(&message).expect("it");
                    kept.it.rule = Some(ByRule {
                        id,
                        name: String::new(),
                    });
                    steps.push(RunStep::Posted {
                        conversation: *conversation,
                        text: text.clone(),
                        message,
                    });
                    said.push(message);
                    // Also the person that it runs as, who did not write it.
                    let people = data.chats[conversation].members.clone();
                    for who in data.called(member(999), text, &people) {
                        let about = (About::Message(message), Class::Words);
                        data.raise(who, about, InboxReason::Mention, by, real_time());
                    }
                }
                RuleDeed::Tell { member, text } => steps.push(RunStep::Told {
                    member: *member,
                    text: text.clone(),
                }),
                _ => steps.push(RunStep::Unknown),
            }
        }
        let told: BTreeSet<_> = steps.iter().filter_map(told).map(|it| it.0).collect();
        data.rules.runs.push(RuleRun {
            id: run,
            rule: id,
            at: real_time(),
            subject,
            outcome: RunOutcome::Did { steps },
        });
        for who in told {
            let about = (About::Run(run), Class::Told);
            data.raise(who, about, InboxReason::Rule, by, real_time());
        }
        data.rules.rows.get_mut(&id).expect("it").it.last_run = Some(run);
        data.note_rule(id, rule.plan.home);
        (said, run)
    }
}

fn told(step: &RunStep) -> Option<(MemberId, &str)> {
    match step {
        RunStep::Told { member, text } => Some((*member, text)),
        _ => None,
    }
}

impl Data {
    pub(super) fn rule_record(&self, id: RuleId) -> Option<Rule> {
        let kept = self.rules.rows.get(&id).filter(|it| !it.is_deleted)?;
        Some(kept.it.clone())
    }

    /// With the name that it has now.
    pub(super) fn by_rule(&self, id: RuleId) -> ByRule {
        ByRule {
            id,
            name: self.rules.rows[&id].it.plan.name.clone(),
        }
    }

    pub(super) fn rule_keys(&self, scope: Scope) -> Vec<RecordKey> {
        let rows = self.rules.rows.iter();
        let rows = rows.filter(|(_, it)| it.it.plan.home.scope() == scope);
        rows.map(|(id, _)| RecordKey::Rule { id: *id }).collect()
    }

    fn run_of(&self, id: RunId) -> &RuleRun {
        let mut runs = self.rules.runs.iter();
        runs.find(|it| it.id == id).expect("it")
    }

    /// The source, the rule, and the text of an item.
    pub(super) fn told_in(&self, of: MemberId, run: RunId) -> (InboxSource, ByRule, String) {
        let run = self.run_of(run);
        let source = InboxSource::Rule {
            rule: run.rule,
            run: run.id,
            subject: run.subject,
        };
        let RunOutcome::Did { steps } = &run.outcome else {
            unreachable!("it told someone");
        };
        let texts = steps.iter().filter_map(told).filter(|it| it.0 == of);
        let texts: Vec<_> = texts.map(|it| it.1).collect();
        (source, self.by_rule(run.rule), texts.join("\n"))
    }

    pub(super) fn runs_for(&self, me: MemberId, rule: RuleId) -> Vec<RuleRun> {
        let rule = self.rule_record(rule);
        let Some(rule) = rule.filter(|it| self.sees(me, it.plan.home.scope())) else {
            return Vec::new();
        };
        let runs = self.rules.runs.iter().rev();
        let runs = runs.filter(|it| it.rule == rule.id);
        runs.take(limits::RULE_RUNS).cloned().collect()
    }

    /// `None` if the command is about something else.
    pub(super) fn automate(&mut self, by: MemberId, command: &Command) -> Option<Outcomes> {
        let done = match command {
            Command::CreateRule { id, plan } => self.create_rule(by, *id, plan),
            Command::ChangeRule { rule, plan } => self.change_rule(by, *rule, plan),
            Command::SwitchRule { rule, is_on } => self.switch_rule(by, *rule, *is_on),
            Command::DeleteRule { rule } => self.delete_rule(by, *rule),
            Command::RestoreRule { rule } => self.restore_rule(by, *rule),
            _ => return None,
        };
        Some(if self.rules.is_on {
            done
        } else {
            Err(Unsupported)
        })
    }

    fn note_rule(&mut self, id: RuleId, before: RuleHome) {
        let after = self.rules.rows[&id].it.plan.home.scope();
        self.note(RecordKey::Rule { id }, Some(before.scope()), Some(after));
    }

    fn may_save_rule(&self, by: MemberId, home: RuleHome) -> Outcomes {
        if self.is_guest(by) {
            return Err(Unavailable);
        }
        match home {
            RuleHome::Channel { conversation } => self.can_write(by, conversation).map(|_| ()),
            RuleHome::Project { project } => {
                let known = self.can_work(by, project)?;
                (!known.is_private).then_some(()).ok_or(Unavailable)
            }
            RuleHome::Unknown => Err(Invalid),
        }
    }

    fn has_rule_room(&self) -> Outcomes {
        let living = self.rules.rows.values().filter(|it| !it.is_deleted);
        let has = living.count() < limits::RULES;
        has.then_some(()).ok_or(RefusalReason::Full)
    }

    fn there_rule(&self, by: MemberId, id: RuleId) -> Outcomes<&Rule> {
        let kept = self.rules.rows.get(&id).filter(|it| !it.is_deleted);
        let rule = &kept.ok_or(Unavailable)?.it;
        let sees = self.sees(by, rule.plan.home.scope());
        sees.then_some(rule).ok_or(Unavailable)
    }

    /// What was in the plan already may be out of reach by now.
    fn sound_rule(
        &self,
        by: MemberId,
        plan: &RulePlan,
        known: Option<&RulePlan>,
    ) -> Outcomes<RulePlan> {
        let mut plan = plan.clone();
        if let RuleTrigger::Tagged { tag } = &mut plan.trigger {
            *tag = self.work.named(*tag);
        }
        for deed in &mut plan.deeds {
            if let RuleDeed::AddTag { tag } = deed {
                *tag = self.work.named(*tag);
            }
        }
        let name = limits::clean_title(&plan.name);
        let has_unknown = plan.trigger == RuleTrigger::Unknown
            || plan.conditions.contains(&RuleCondition::Unknown)
            || plan.deeds.contains(&RuleDeed::Unknown);
        if name.is_empty()
            || !limits::fits(&name, limits::RULE_NAME)
            || has_unknown
            || plan.deeds.is_empty()
            || plan.deeds.len() > limits::RULE_DEEDS
            || plan.conditions.len() > limits::RULE_CONDITIONS
        {
            return Err(Invalid);
        }
        if let RuleTrigger::Words { words } = &plan.trigger
            && (words.is_empty() || words.len() > limits::RULE_WORDS)
        {
            return Err(Invalid);
        }
        let is_new = |ix: usize, deed: &RuleDeed| {
            let place = known.and_then(|it| it.deeds.get(ix));
            match (deed, place) {
                (
                    RuleDeed::Post { conversation, .. },
                    Some(RuleDeed::Post {
                        conversation: known,
                        ..
                    }),
                ) => conversation != known,
                (
                    RuleDeed::MakeTask { project, .. },
                    Some(RuleDeed::MakeTask { project: known, .. }),
                ) => project != known,
                (deed, place) => place != Some(deed),
            }
        };
        for (ix, deed) in plan.deeds.iter().enumerate() {
            let is_fine = match deed {
                RuleDeed::Post { conversation, text } => {
                    let clean = limits::clean_text(text);
                    if clean.is_empty() || !limits::fits(clean, limits::RULE_TEXT) {
                        return Err(Invalid);
                    }
                    self.can_write(by, *conversation).is_ok()
                }
                RuleDeed::MakeTask { project, .. } => self.can_work(by, *project).is_ok(),
                RuleDeed::AddTag { tag } => self.is_tag_shared(*tag),
                _ => true,
            };
            if !is_fine && is_new(ix, deed) {
                return Err(Unavailable);
            }
        }
        let is_heard_already =
            known.is_some_and(|it| (&it.trigger, it.home) == (&plan.trigger, plan.home));
        if let RuleTrigger::Tagged { tag } = plan.trigger
            && !is_heard_already
            && !self.is_tag_shared(tag)
        {
            return Err(Unavailable);
        }
        for (ix, condition) in plan.conditions.iter().enumerate() {
            let is_known = known.and_then(|it| it.conditions.get(ix)) == Some(condition);
            if let RuleCondition::Tag { tag } = condition
                && !is_known
                && !self.is_tag_shared(*tag)
            {
                return Err(Unavailable);
            }
        }
        Ok(RulePlan { name, ..plan })
    }

    fn is_tag_shared(&self, id: TagId) -> bool {
        let tag = self.tag_record(id);
        tag.is_some_and(|it| it.private_in.is_none())
    }

    fn create_rule(&mut self, by: MemberId, id: RuleId, plan: &RulePlan) -> Outcomes {
        self.may_save_rule(by, plan.home)?;
        if self.rules.rows.contains_key(&id) {
            return Err(Unavailable);
        }
        self.has_rule_room()?;
        let it = Rule {
            id,
            plan: self.sound_rule(by, plan, None)?,
            by,
            at: real_time(),
            runs_as: by,
            is_on: true,
            last_run: None,
        };
        let is_deleted = false;
        self.rules.rows.insert(id, Kept { it, is_deleted });
        self.note_rule(id, plan.home);
        Ok(())
    }

    fn change_rule(&mut self, by: MemberId, id: RuleId, plan: &RulePlan) -> Outcomes {
        let known = self.there_rule(by, id)?.clone();
        self.may_save_rule(by, known.plan.home)?;
        self.may_save_rule(by, plan.home)?;
        let plan = self.sound_rule(by, plan, Some(&known.plan))?;
        if plan != known.plan || known.runs_as != by {
            let rule = &mut self.rules.rows.get_mut(&id).expect("it").it;
            (rule.plan, rule.runs_as) = (plan, by);
            self.note_rule(id, known.plan.home);
        }
        Ok(())
    }

    fn switch_rule(&mut self, by: MemberId, id: RuleId, is_on: bool) -> Outcomes {
        let known = self.there_rule(by, id)?;
        let (home, was_on) = (known.plan.home, known.is_on);
        self.may_save_rule(by, home)?;
        if was_on != is_on {
            self.rules.rows.get_mut(&id).expect("it").it.is_on = is_on;
            self.note_rule(id, home);
        }
        Ok(())
    }

    fn delete_rule(&mut self, by: MemberId, id: RuleId) -> Outcomes {
        let kept = self.rules.rows.get(&id).ok_or(Unavailable)?;
        let home = kept.it.plan.home;
        if self.is_guest(by) || !self.sees(by, home.scope()) {
            return Err(Unavailable);
        }
        if !kept.is_deleted {
            self.rules.rows.get_mut(&id).expect("it").is_deleted = true;
            self.note_rule(id, home);
        }
        Ok(())
    }

    fn restore_rule(&mut self, by: MemberId, id: RuleId) -> Outcomes {
        let kept = self.rules.rows.get(&id).ok_or(Unavailable)?;
        let (home, is_deleted) = (kept.it.plan.home, kept.is_deleted);
        self.may_save_rule(by, home)?;
        if is_deleted {
            self.has_rule_room()?;
            self.rules.rows.get_mut(&id).expect("it").is_deleted = false;
            self.note_rule(id, home);
        }
        Ok(())
    }
}
