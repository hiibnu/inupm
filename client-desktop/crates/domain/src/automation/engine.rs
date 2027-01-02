//! Notices what rules wait for, and lets them answer.

use std::sync::Arc;

use super::{Condition, Heard, Outcome, Rehearsal, Rule, RuleHome, RuleSubject, Run, Trigger};
use crate::{
    Change, ChangeKind, ConversationId, MemberId, Message, MessagePath, Moment, RuleId, Task,
    TaskId, Workspace, quiet::has_word,
};

/// So many rules can set each other off in a row.
const LONGEST_CHAIN: usize = 3;
/// So often rules can answer at once.
const MOST_AT_ONCE: usize = 40;
/// Older runs are forgotten.
const MOST_RUNS: usize = 400;

impl Workspace {
    // Noticing

    /// Lets every rule that waits for something know that it happened. Nothing
    /// that a rule does is news to itself. A server runs its rules itself.
    fn hear(&mut self, subject: RuleSubject, is_wanted: impl Fn(&Self, &Rule) -> bool) {
        if self.is_on_server() {
            return;
        }
        let rules = self.robots.rules.items.iter();
        let acting = self.robots.chain.last();
        let rules = rules.filter(|rule| Some(&rule.id) != acting);
        let rules = rules.filter(|rule| rule.is_awake() && !self.is_home_archived(rule));
        let rules = rules.filter(|rule| is_wanted(self, rule));
        let heard: Vec<_> = rules
            .map(|rule| Heard {
                rule: rule.id,
                subject,
                chain: self.robots.chain.clone(),
            })
            .collect();
        self.robots.heard.extend(heard);
    }

    /// Nothing happens any more in what is archived, also not by the clock.
    fn is_home_archived(&self, rule: &Rule) -> bool {
        match rule.plan.home {
            RuleHome::Channel(id) => self.conversation(id).is_none_or(|chat| chat.is_archived),
            RuleHome::Project(id) => self.is_put_away(id),
        }
    }

    pub(crate) fn hear_task(&mut self, id: TaskId, change: &ChangeKind) {
        if self.is_on_server() {
            return;
        }
        if matches!(change, ChangeKind::Dates { .. }) {
            self.robots.has_new_dates = true;
        }
        let Some(project) = self.tasks.get(&id).map(|task| task.project) else {
            return;
        };
        self.hear(RuleSubject::Task(id), |data, rule| {
            rule.plan.home == RuleHome::Project(project)
                && match (&rule.plan.trigger, change) {
                    (Trigger::Created, ChangeKind::Created) => true,
                    (Trigger::Status(wanted), ChangeKind::Status { to, .. }) => {
                        data.living_stage(*wanted) == *to
                    }
                    (Trigger::Tagged(wanted), ChangeKind::Tagged(tag)) => {
                        data.living_tags(&[*wanted]).contains(tag)
                    }
                    _ => false,
                }
        });
    }

    pub(crate) fn hear_message(&mut self, path: MessagePath) {
        self.hear(RuleSubject::Message(path), |data, rule| {
            rule.plan.home == RuleHome::Channel(path.chat)
                && data.fits_words(&rule.plan.trigger, path)
        });
    }

    fn fits_words(&self, trigger: &Trigger, path: MessagePath) -> bool {
        let Trigger::Words(words) = trigger else {
            return false;
        };
        let message = self.message_at(path).filter(|it| it.is_said());
        message.is_some_and(|message| words.iter().any(|word| has_word(&message.body, word)))
    }

    pub(crate) fn hear_arrival(&mut self, chat: ConversationId, member: MemberId) {
        self.hear(RuleSubject::Person(chat, member), |_, rule| {
            rule.plan.home == RuleHome::Channel(chat) && rule.plan.trigger == Trigger::Joined
        });
    }

    /// Notices what happened by the clock since the last time.
    pub(crate) fn hear_clock(&mut self) {
        if self.is_on_server() {
            return;
        }
        let now = self.now();
        let due: Vec<_> = self
            .robots
            .rules
            .items
            .iter()
            .filter(|rule| rule.is_awake())
            .filter_map(|rule| {
                let last = last_time(&rule.plan.trigger, now)?;
                (last > rule.since).then_some((rule.id, last))
            })
            .collect();
        for (id, at) in due {
            self.hear(RuleSubject::Clock(at), |_, rule| rule.id == id);
            if let Some(rule) = self.robots.rules.items.iter_mut().find(|it| it.id == id) {
                rule.since = now;
            }
        }
        self.hear_late();
    }

    /// Notices tasks that became late, each once until it has more time again.
    fn hear_late(&mut self) {
        self.robots.has_new_dates = false;
        let rules: Vec<_> = self.awake_late_rules().collect();
        for id in rules {
            let late = self.late_for(id);
            let known = &self.robots.late;
            let fresh: Vec<_> = late
                .iter()
                .copied()
                .filter(|task| !known.contains(&(id, *task)))
                .collect();
            let now = self.now();
            let tasks = &self.tasks;
            // Finished or deleted, it can come back as late as it was.
            let has_no_time = |id: &TaskId| {
                let task = tasks.get(id);
                task.is_none_or(|task| task.due.is_some_and(|due| due.is_past(now)))
            };
            self.robots
                .late
                .retain(|(rule, task)| *rule != id || has_no_time(task));
            for task in fresh {
                self.robots.late.push((id, task));
                self.hear(RuleSubject::Task(task), |_, rule| rule.id == id);
            }
        }
    }

    fn awake_late_rules(&self) -> impl Iterator<Item = RuleId> {
        let rules = self.robots.rules.items.iter();
        rules
            .filter(|rule| rule.is_awake() && rule.plan.trigger == Trigger::Late)
            .map(|rule| rule.id)
    }

    fn late_for(&self, id: RuleId) -> Vec<TaskId> {
        let rule = self.robots.rules.get(id);
        let Some(RuleHome::Project(project)) = rule.map(|rule| rule.plan.home) else {
            return Vec::new();
        };
        let now = self.now();
        let late = self.tasks();
        late.filter(|task| task.project == project && task.is_late(now))
            .map(|task| task.id)
            .collect()
    }

    /// Lets a rule begin now: what is late already, or was due today, is no
    /// news to it.
    pub(super) fn wake_rule(&mut self, id: RuleId) {
        if self.is_on_server() {
            return;
        }
        let now = self.now();
        self.robots.late.retain(|(rule, _)| *rule != id);
        let late = self.late_for(id).into_iter().map(|task| (id, task));
        self.robots.late.extend(late);
        if let Some(rule) = self.robots.rules.items.iter_mut().find(|it| it.id == id) {
            rule.since = now;
        }
    }

    /// When rules wait for the clock next.
    pub(crate) fn rule_times(&self) -> impl Iterator<Item = Moment> {
        let now = self.now();
        let rules = self.robots.rules.items.iter();
        rules
            .filter(|rule| !self.is_on_server() && rule.is_awake())
            .filter_map(move |rule| next_time(&rule.plan.trigger, now))
    }

    // Answering

    /// Whether a rule has something to answer.
    pub fn has_rules_to_run(&self) -> bool {
        !self.is_on_server() && (!self.robots.heard.is_empty() || self.robots.has_new_dates)
    }

    /// Lets every rule answer what it noticed. A rule never answers what it
    /// caused itself, also not through others, so this always ends.
    pub fn run_rules(&mut self) {
        if self.is_on_server() {
            return;
        }
        if self.robots.has_new_dates {
            self.hear_late();
        }
        let mut count = 0;
        while let Some(heard) = self.robots.heard.pop_front() {
            let Some(rule) = self.rule_for(&heard) else {
                continue;
            };
            count += 1;
            let is_circle = heard.chain.contains(&heard.rule);
            if is_circle || heard.chain.len() >= LONGEST_CHAIN || count > MOST_AT_ONCE {
                self.note_stop(&heard);
            } else {
                self.answer(&rule, heard);
            }
        }
    }

    /// The rule that heard something, if it still has anything to do with it.
    fn rule_for(&self, heard: &Heard) -> Option<Rule> {
        let rule = self.rule(heard.rule).filter(|rule| rule.is_awake())?;
        let holds = |condition: &Condition| self.holds(*condition, heard.subject);
        let is_meant = self.is_there(heard.subject) && rule.plan.conditions.iter().all(holds);
        is_meant.then(|| rule.clone())
    }

    fn answer(&mut self, rule: &Rule, heard: Heard) {
        let mut chain = heard.chain;
        chain.push(rule.id);
        self.robots.chain = chain;
        self.robots.acting = Some(crate::Robot::Rule(rule.id).actor());
        let id = self.robots.next_run();
        let done = self.act(&rule.plan, heard.subject);
        self.robots.acting = None;
        self.robots.chain.clear();
        self.note_run(Run {
            id,
            rule: rule.id,
            at: self.now(),
            subject: heard.subject,
            outcome: Outcome::Did(done.clone()),
        });
        self.tell_others(id, rule, heard.subject, &done);
    }

    /// Notes once that a rule was kept from going round in circles.
    fn note_stop(&mut self, heard: &Heard) {
        let now = self.now();
        let is_known = self.runs_of(heard.rule).next().is_some_and(|run| {
            run.outcome == Outcome::Stopped && run.at == now && run.subject == heard.subject
        });
        if is_known {
            return;
        }
        let id = self.robots.next_run();
        self.note_run(Run {
            id,
            rule: heard.rule,
            at: now,
            subject: heard.subject,
            outcome: Outcome::Stopped,
        });
    }

    fn note_run(&mut self, run: Run) {
        self.robots.runs.push(run);
        let extra = self.robots.runs.len().saturating_sub(MOST_RUNS);
        self.robots.runs.drain(..extra);
    }

    /// Whether what set a rule off still exists.
    pub(super) fn is_there(&self, subject: RuleSubject) -> bool {
        match subject {
            RuleSubject::Task(id) => self.task(id).is_some(),
            RuleSubject::Message(path) => self.message_at(path).is_some_and(Message::is_said),
            RuleSubject::Person(chat, member) => {
                let chat = self.conversation(chat);
                chat.is_some_and(|chat| chat.members.contains(&member))
            }
            RuleSubject::Clock(_) => true,
        }
    }

    fn holds(&self, condition: Condition, subject: RuleSubject) -> bool {
        let task = match subject {
            RuleSubject::Task(id) => self.task(id),
            _ => None,
        };
        match condition {
            Condition::Owner(id) => task.is_some_and(|task| task.owner == id),
            Condition::Priority(it) => task.is_some_and(|task| task.priority == it),
            Condition::Tag(tag) => {
                let wanted = self.living_tags(&[tag]);
                let has = |task: &Task| self.tags_on(task).iter().any(|it| wanted.contains(it));
                task.is_some_and(has)
            }
            Condition::Author(id) => match subject {
                RuleSubject::Message(path) => {
                    self.message_at(path).is_some_and(|it| it.author == id)
                }
                _ => false,
            },
        }
    }

    // Trying out

    /// Shows what a plan would do with the latest thing that fits it, or with
    /// the nearest thing if nothing does. Changes nothing. `rule` is the one that
    /// has the plan, which never hears itself.
    pub fn rehearse(&self, plan: &super::RulePlan, rule: Option<RuleId>) -> Option<Rehearsal> {
        let (subject, is_real) = self.example_for(plan, rule)?;
        let conditions = plan.conditions.iter();
        Some(Rehearsal {
            subject,
            is_real,
            conditions: conditions.map(|it| self.holds(*it, subject)).collect(),
            deeds: self.foresee(plan, subject),
        })
    }

    fn example_for(
        &self,
        plan: &super::RulePlan,
        rule: Option<RuleId>,
    ) -> Option<(RuleSubject, bool)> {
        match plan.home {
            RuleHome::Project(project) => {
                if let Trigger::Time { .. } = plan.trigger {
                    return self.example_time(plan);
                }
                let mut tasks: Vec<_> = self.tasks().filter(|it| it.project == project).collect();
                let changed = |task: &&Task| task.history.last().map(|it: &Change| it.at);
                tasks.sort_by_key(|task| std::cmp::Reverse(changed(task)));
                let now = self.now();
                let fits = |task: &Task| match &plan.trigger {
                    Trigger::Created => true,
                    Trigger::Status(id) => task.stage() == self.living_stage(*id),
                    Trigger::Late => task.is_late(now),
                    Trigger::Tagged(tag) => {
                        self.holds(Condition::Tag(*tag), RuleSubject::Task(task.id))
                    }
                    _ => false,
                };
                let holds = |task: &Task| {
                    let mut conditions = plan.conditions.iter();
                    conditions.all(|it| self.holds(*it, RuleSubject::Task(task.id)))
                };
                let real = tasks.iter().find(|task| fits(task) && holds(task));
                let real = real.or_else(|| tasks.iter().find(|task| fits(task)));
                let subject = |task: &&Task| RuleSubject::Task(task.id);
                real.map(|task| (subject(task), true))
                    .or_else(|| tasks.first().map(|task| (subject(task), false)))
            }
            RuleHome::Channel(id) => match &plan.trigger {
                Trigger::Joined => {
                    let chat = self.conversation(id)?;
                    let last = chat.members.iter().rev().find(|it| **it != self.me);
                    let last = last.copied().unwrap_or(self.me);
                    Some((RuleSubject::Person(id, last), true))
                }
                Trigger::Words(_) => {
                    let own = rule.map(|id| crate::Robot::Rule(id).actor());
                    let messages = self.conversation(id)?.messages.iter().rev();
                    let said = messages.filter(|it| it.is_said() && !it.body.is_empty());
                    let said = said.filter(|it| Some(it.author) != own);
                    let mut paths = said.map(|it| MessagePath::in_chat(id, it.id));
                    let real = paths.clone().find(|it| self.fits_words(&plan.trigger, *it));
                    let subject = RuleSubject::Message;
                    real.map(|path| (subject(path), true))
                        .or_else(|| paths.next().map(|path| (subject(path), false)))
                }
                _ => self.example_time(plan),
            },
        }
    }

    fn example_time(&self, plan: &super::RulePlan) -> Option<(RuleSubject, bool)> {
        let next = next_time(&plan.trigger, self.now())?;
        Some((RuleSubject::Clock(next), true))
    }

    /// What the words of a rule say about a place.
    pub(super) fn rule_place(&self, home: RuleHome) -> Arc<str> {
        match home {
            RuleHome::Channel(id) => {
                let chat = self.conversation(id);
                chat.map_or_default(|chat| format!("#{}", chat.name).into())
            }
            RuleHome::Project(id) => self.project(id).map_or_default(|it| it.name.clone()),
        }
    }
}

/// The time on a day, if the rule wants that day.
fn time_on(trigger: &Trigger, day: u32) -> Option<Moment> {
    let Trigger::Time { days, minute } = trigger else {
        return None;
    };
    let at = Moment::new(day, 0, 0).plus_minutes(*minute);
    days.contains(at.weekday()).then_some(at)
}

fn last_time(trigger: &Trigger, now: Moment) -> Option<Moment> {
    let days = (now.day().saturating_sub(7)..=now.day()).rev();
    let mut times = days.filter_map(|day| time_on(trigger, day));
    times.find(|at| *at <= now)
}

fn next_time(trigger: &Trigger, now: Moment) -> Option<Moment> {
    let mut times = (now.day()..=now.day() + 7).filter_map(|day| time_on(trigger, day));
    times.find(|at| *at > now)
}
