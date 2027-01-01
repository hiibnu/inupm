//! Rules that people make, and what came of them.

use std::time::Duration;

use inupm_protocol::{
    ConversationId, InboxItem, InboxReason, Load, MemberId, Message, MessageId, MinuteOfDay,
    Priority, ProjectId, Record, RecordKey, Rule, RuleCondition, RuleDeed, RuleHome, RuleId,
    RulePlan, RuleRun, RuleTrigger, RunFailure, RunOutcome, RunStep, RunSubject, StageId, TagId,
    TaskId,
};

use super::{
    Command, Copy, Person, World, fresh,
    own::{ahead, due_at},
};

/// What must stay the same after something that does nothing.
pub const RULE_ROWS: &str = "SELECT (SELECT count(*) FROM rules)
    + 100 * (SELECT count(*) FROM rules WHERE deleted_at IS NULL)
    + 10000 * (SELECT count(*) FROM events WHERE kind = 'rule')
    + 1000000 * (SELECT coalesce(sum(length(name || plan::text || runs_as || is_on)), 0)::bigint
        FROM rules)";
pub const WAITING_CALLS: &str = "SELECT count(*) FROM rule_calls";

/// Never one that the server gives.
pub fn rule_id() -> RuleId {
    RuleId::new(1_000_000 + fresh()).unwrap()
}

pub fn in_chat_home(conversation: ConversationId) -> RuleHome {
    RuleHome::Channel { conversation }
}

pub fn in_project_home(project: ProjectId) -> RuleHome {
    RuleHome::Project { project }
}

pub fn rule_plan(home: RuleHome, trigger: RuleTrigger, deeds: Vec<RuleDeed>) -> RulePlan {
    RulePlan {
        name: "Penjaga".to_owned(),
        home,
        trigger,
        conditions: vec![],
        deeds,
    }
}

pub fn only_if(plan: RulePlan, conditions: Vec<RuleCondition>) -> RulePlan {
    RulePlan { conditions, ..plan }
}

pub fn on_word(word: &str) -> RuleTrigger {
    RuleTrigger::Words {
        words: vec![word.to_owned()],
    }
}

pub fn at_time(days: u8, minute: u16) -> RuleTrigger {
    RuleTrigger::Time {
        days,
        minute: MinuteOfDay::try_from(minute).unwrap(),
    }
}

pub fn tells(member: MemberId, text: &str) -> RuleDeed {
    RuleDeed::Tell {
        member,
        text: text.to_owned(),
    }
}

pub fn posts(conversation: ConversationId, text: &str) -> RuleDeed {
    RuleDeed::Post {
        conversation,
        text: text.to_owned(),
    }
}

pub fn makes(project: ProjectId, title: &str, owner: MemberId) -> RuleDeed {
    RuleDeed::MakeTask {
        project,
        title: title.to_owned(),
        owner,
    }
}

pub fn asks_for(member: MemberId, title: &str) -> RuleDeed {
    RuleDeed::Ask {
        member,
        title: title.to_owned(),
    }
}

pub fn puts_in(stage: StageId) -> RuleDeed {
    RuleDeed::SetStage { stage }
}

pub fn puts_on(tag: TagId) -> RuleDeed {
    RuleDeed::AddTag { tag }
}

pub fn gives_to(member: MemberId) -> RuleDeed {
    RuleDeed::Assign { member }
}

pub fn is_urgent() -> RuleCondition {
    RuleCondition::Priority {
        priority: Priority::Urgent,
    }
}

pub fn fails(why: RunFailure) -> RunStep {
    RunStep::Failed { why }
}

pub fn told(member: MemberId, text: &str) -> RunStep {
    RunStep::Told {
        member,
        text: text.to_owned(),
    }
}

pub fn creates_rule(id: RuleId, plan: &RulePlan) -> Command {
    let plan = plan.clone();
    Command::CreateRule { id, plan }
}

pub fn changes_rule(rule: RuleId, plan: &RulePlan) -> Command {
    let plan = plan.clone();
    Command::ChangeRule { rule, plan }
}

pub fn switches(rule: RuleId, is_on: bool) -> Command {
    Command::SwitchRule { rule, is_on }
}

pub fn deletes_rule(rule: RuleId) -> Command {
    Command::DeleteRule { rule }
}

pub fn restores_rule(rule: RuleId) -> Command {
    Command::RestoreRule { rule }
}

impl Person {
    pub async fn makes_rule(&self, plan: &RulePlan) -> RuleId {
        let id = rule_id();
        self.act(creates_rule(id, plan)).await;
        id
    }

    pub async fn rules(&self) -> Vec<Rule> {
        self.copy().await.rules().cloned().collect()
    }

    /// The newest one is the first.
    pub async fn runs(&self, rule: RuleId) -> Vec<RuleRun> {
        self.look_up(Load::RuleRuns { rule }).await.runs
    }

    /// What the last run did.
    pub async fn steps(&self, rule: RuleId) -> Vec<RunStep> {
        let runs = self.runs(rule).await;
        match runs.into_iter().next().map(|it| it.outcome) {
            Some(RunOutcome::Did { steps }) => steps,
            other => panic!("no steps, but {other:?}"),
        }
    }

    /// Everything that a rule said, as far as they see it.
    pub async fn by_rule(&self, rule: RuleId) -> Vec<Message> {
        let copy = self.full_copy().await;
        let messages = copy.messages().into_iter();
        let said = messages.filter(|it| it.rule.as_ref().is_some_and(|it| it.id == rule));
        said.cloned().collect()
    }

    /// What rules told them, the oldest first.
    pub async fn told(&self) -> Vec<InboxItem> {
        let news = self.news().await.into_iter();
        news.filter(|it| it.reason == InboxReason::Rule).collect()
    }
}

impl Copy {
    pub fn rule(&self, id: RuleId) -> Option<&Rule> {
        match self.records.get(&RecordKey::Rule { id })? {
            Record::Rule(it) => Some(it),
            _ => None,
        }
    }

    pub fn rules(&self) -> impl Iterator<Item = &Rule> {
        self.records.values().filter_map(|it| match it {
            Record::Rule(it) => Some(it),
            _ => None,
        })
    }
}

impl World {
    /// Until nothing waits to be answered. The worker of the server does it too.
    pub async fn answered(&self) {
        for _ in 0..200 {
            due_at(&self.pool, ahead(0)).await;
            if self.number(WAITING_CALLS).await == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("a rule does not answer");
    }
}

impl Person {
    /// What a rule answered, the oldest first.
    pub async fn heard(&self, rule: RuleId) -> Vec<RunSubject> {
        let runs = self.runs(rule).await.into_iter();
        runs.rev().map(|it| it.subject).collect()
    }
}

pub fn of_task(task: TaskId) -> RunSubject {
    RunSubject::Task { task }
}

pub fn of_message(conversation: ConversationId, message: MessageId) -> RunSubject {
    RunSubject::Message {
        conversation,
        message,
        thread: None,
    }
}

pub fn of_person(conversation: ConversationId, member: MemberId) -> RunSubject {
    RunSubject::Person {
        conversation,
        member,
    }
}
