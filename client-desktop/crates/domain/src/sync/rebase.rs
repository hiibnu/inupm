//! What happens to changes that wait when someone else changed the same.

use std::{
    collections::{HashMap, hash_map},
    mem::{Discriminant, discriminant},
};

use inupm_protocol as wire;
use wire::TaskField;

use super::{
    Replica,
    facts::Fact,
    queue::{self, Progress},
    rules,
};
use crate::{NextTask, Workspace};

/// See [`Replica::below_queue`].
pub(super) type Below = HashMap<Spot, (TaskField, usize)>;

/// A task and what changed about it. Each of its values is one of its own.
type Spot = (wire::TaskId, Discriminant<TaskField>, Option<wire::FieldId>);

/// See [`Replica::plans_below_queue`].
pub(super) type PlanBelow = (wire::CommandId, wire::RuleId, wire::RulePlan);

fn spot_of(id: wire::TaskId, to: &TaskField) -> Spot {
    let field = match to {
        TaskField::Value { field, .. } => Some(*field),
        _ => None,
    };
    (id, discriminant(to), field)
}

impl Replica {
    /// What the server has where the queue changes a task, and how many
    /// changes there are.
    pub(super) fn below_queue(&self) -> Below {
        let mut below = Below::new();
        for (id, to) in queue::changes(&self.queue) {
            match below.entry(spot_of(id, to)) {
                hash_map::Entry::Occupied(mut known) => known.get_mut().1 += 1,
                hash_map::Entry::Vacant(new) => {
                    if let Some(value) = self.base.field(id, to) {
                        new.insert((value, 1));
                    }
                }
            }
        }
        below
    }

    /// Someone else changed something below a change that waits. Whoever takes
    /// that change back means this new value, not the one they knew.
    pub(super) fn rebase(&mut self, below: Below) {
        for ((id, ..), (old, count)) in below {
            let Some(new) = self.base.field(id, &old).filter(|new| *new != old) else {
                continue;
            };
            let waiting = queue::changes(&self.queue).filter(|(other, _)| *other == id);
            let waiting: Vec<_> = waiting.filter(|(_, to)| to.is_same_field(&old)).collect();
            // Then it is one of these, or later than one of them.
            if waiting.len() < count || waiting.iter().any(|(_, to)| **to == new) {
                continue;
            }
            let is_turned = queue::rebase(&mut self.queue, id, &old, &new, self.revision);
            let own = self.own.iter_mut();
            for own in own.filter(|own| own.task == id && own.after.is_same_field(&old)) {
                if is_turned && own.after == old {
                    own.after = new.clone();
                } else if own.before == old {
                    own.instead = Some(new.clone());
                }
            }
        }
    }

    /// The same as [`Self::below_queue`] for everything else that has one value.
    pub(super) fn facts_below_queue(&self) -> Vec<(Fact, usize)> {
        let mut below: Vec<(Fact, usize)> = Vec::new();
        let mut view = None;
        for fact in queue::facts(&self.queue) {
            if let Some((_, count)) = below.iter_mut().find(|(it, _)| it.is_same_thing(&fact)) {
                *count += 1;
            } else if let Some(now) = fact.now(view.get_or_insert_with(|| self.bare_view())) {
                below.push((now, 1));
            }
        }
        below
    }

    /// The same as [`Self::rebase`].
    pub(super) fn rebase_facts(&mut self, below: Vec<(Fact, usize)>) {
        if below.is_empty() {
            return;
        }
        let view = self.bare_view();
        for (old, count) in below {
            let Some(new) = old.now(&view).filter(|new| *new != old) else {
                continue;
            };
            let waiting = queue::facts(&self.queue).filter(|it| it.is_same_thing(&old));
            let waiting: Vec<_> = waiting.collect();
            if waiting.len() < count || waiting.contains(&new) {
                continue;
            }
            let is_turned = queue::rebase_fact(&mut self.queue, &old, &new, self.revision);
            let own = self.facts.iter_mut();
            for own in own.filter(|own| own.after.is_same_thing(&old)) {
                if is_turned && own.after == old {
                    own.after = new.clone();
                } else if own.before == old {
                    own.instead = Some(new.clone());
                }
            }
        }
    }

    /// Whether the next batch holds a whole plan for a rule, which would take back
    /// what others did with it if it left before one heard of that.
    pub fn wants_news_first(&self) -> bool {
        let is_change = |it: &wire::Command| matches!(it, wire::Command::ChangeRule { .. });
        self.next_batch()
            .is_some_and(|batch| batch.commands.iter().any(is_change))
    }

    /// What each plan for a rule in the queue was made from.
    pub(super) fn plans_below_queue(&self) -> Vec<PlanBelow> {
        let mut below = Vec::new();
        let mut latest: HashMap<wire::RuleId, &wire::RulePlan> = HashMap::new();
        for entry in &self.queue {
            for (rule, plan) in entry.batch.commands.iter().filter_map(rules::saved_plan) {
                let known = || self.base.rules.get(&rule).map(|it| &it.plan);
                if let Some(before) = latest.insert(rule, plan).or_else(known) {
                    below.push((entry.batch.id, rule, before.clone()));
                }
            }
        }
        below
    }

    /// Someone else changed a rule for which a plan waits. Of both, each part
    /// stays that one of them changed. Whoever only wanted to wake the rule is
    /// late, because now it runs as the other one.
    ///
    /// Also the first batch can change, which may have left without an answer:
    /// if the server has it, it only looks at its ID.
    pub(super) fn rebase_plans(&mut self, below: &[PlanBelow]) {
        if below.is_empty() {
            return;
        }
        let (rules, revision) = (&self.base.rules, self.revision);
        let mut latest: HashMap<wire::RuleId, wire::RulePlan> = HashMap::new();
        for entry in &mut self.queue {
            let may_change = entry.progress == Progress::Waiting && !entry.has_left;
            let (batch, since) = (&mut entry.batch, &mut entry.since);
            batch.commands.retain_mut(|command| {
                let Some((rule, _)) = rules::saved_plan(command) else {
                    return true;
                };
                let was = below.iter().find(|it| (it.0, it.1) == (batch.id, rule));
                let now = latest.get(&rule);
                let now = now.or_else(|| rules.get(&rule).map(|it| &it.plan));
                if let wire::Command::ChangeRule { plan, .. } = command
                    && let Some(((.., was), now)) = was.zip(now)
                    && may_change
                    && was != now
                {
                    *since = revision;
                    if plan == was {
                        return false;
                    }
                    // What makes no sense together stays as it was saved.
                    let both = merged(was, plan, now);
                    if rules::is_sound(&both) {
                        *plan = both;
                    }
                }
                latest.extend(rules::saved_plan(command).map(|(id, plan)| (id, plan.clone())));
                true
            });
        }
        self.queue.retain(|entry| !entry.batch.commands.is_empty());
    }

    /// Notes the tasks that repeat and were just finished here.
    pub(super) fn note_finishing(&mut self, commands: &[wire::Command]) {
        for command in commands {
            if let wire::Command::ChangeTask {
                task,
                to: TaskField::Stage { .. },
                ..
            } = command
                && let Some(known) = self.base.tasks.get(task)
                && known.details.repeat.is_some()
            {
                let before = (known.stage, known.details.next);
                self.finishing.entry(*task).or_insert(before);
            }
        }
    }

    /// The server makes the next task. The interface tells whoever finished the
    /// one before, once.
    pub(super) fn tell_next(&mut self, screen: &mut Workspace) {
        let (base, queue) = (&self.base, &self.queue);
        self.finishing.retain(|task, (from, old)| {
            let known = base.tasks.get(task);
            let next = known.and_then(|it| it.details.next);
            let next = next.filter(|it| Some(*it) != *old && base.tasks.contains_key(it));
            if let Some(next) = next {
                screen.note_next(NextTask {
                    finished: (*task).into(),
                    next: next.into(),
                    from: (*from).into(),
                });
            }
            next.is_none() && !queue.is_empty()
        });
    }
}

/// `mine` was made from `was`, which is `now` by now. What both changed is as in
/// `mine`.
fn merged(was: &wire::RulePlan, mine: &wire::RulePlan, now: &wire::RulePlan) -> wire::RulePlan {
    fn part<T: Clone + PartialEq>(was: &T, mine: &T, now: &T) -> T {
        if mine == was { now } else { mine }.clone()
    }
    let count = now.deeds.len();
    let deeds = if [was.deeds.len(), mine.deeds.len()] == [count; 2] {
        let one = |ix: usize| part(&was.deeds[ix], &mine.deeds[ix], &now.deeds[ix]);
        (0..count).map(one).collect()
    } else {
        part(&was.deeds, &mine.deeds, &now.deeds)
    };
    wire::RulePlan {
        name: part(&was.name, &mine.name, &now.name),
        home: part(&was.home, &mine.home, &now.home),
        trigger: part(&was.trigger, &mine.trigger, &now.trigger),
        conditions: part(&was.conditions, &mine.conditions, &now.conditions),
        deeds,
    }
}
