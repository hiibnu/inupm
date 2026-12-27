//! Finds what this person changed about what hangs on tasks: where they belong,
//! their values, helpers, tags, steps, parts, and relations.

use std::collections::{BTreeMap, HashSet};

use inupm_protocol as wire;
use wire::{Command, NewDetails, Origin, StepField, TaskField, ValueIn};

use super::{convert_tasks, diff::Diff, diff_comments::template_called, facts::Fact, order};
use crate::{ChangeKind, Step, StepId, Task, TaskId, Workspace};

impl Diff<'_> {
    /// What a new task has from the start. `earlier` are made before it.
    pub(super) fn new_details(
        &mut self,
        screen: &Workspace,
        task: &Task,
        earlier: &[wire::TaskId],
    ) -> NewDetails {
        let private_in = Some(task.project).filter(|it| screen.is_private(*it));
        let mut tags = Vec::new();
        for tag in screen.tags_on(task) {
            let tag = self.known_tag(screen, tag, private_in);
            tags.extend(tag.filter(|it| !tags.contains(it)));
        }
        let whole = task.parent.and_then(TaskId::on_wire).filter(|whole| {
            let is_there = self.view.tasks.contains_key(&(*whole).into());
            is_there || earlier.contains(whole)
        });
        let values = task.fields.iter().filter_map(|(field, _)| {
            Some(ValueIn {
                field: field.on_wire()?,
                value: convert_tasks::wire_value(screen.field_value(task, *field)?)?,
            })
        });
        let has = |it| self.offers.contains(&it);
        let (has_files, repeats) = (
            has(wire::Capability::TaskFiles) && has(wire::Capability::Files),
            has(wire::Capability::Repeating),
        );
        let files = task.files.iter().filter(|_| has_files);
        let files = files.filter_map(|it| self.bring_file(&it.file)).collect();
        NewDetails {
            whole,
            helpers: task
                .helpers()
                .filter_map(crate::MemberId::on_wire)
                .collect(),
            tags,
            steps: task
                .steps
                .iter()
                .filter_map(convert_tasks::new_step)
                .collect(),
            values: values.collect(),
            files,
            repeat: task
                .repeat()
                .filter(|_| repeats)
                .map(convert_tasks::wire_repeat),
            // Without it the server makes a new task with the same content.
            origin: self
                .offers
                .contains(&wire::Capability::Templates)
                .then(|| origin(screen, task))
                .flatten(),
        }
    }

    /// Tells whether any did.
    pub(super) fn moved_tasks(&mut self, screen: &Workspace, unlike: &[TaskId]) -> bool {
        let mut found = Vec::new();
        for id in unlike {
            let (Some(known), Some(task)) = (self.view.tasks.get(id), screen.tasks.get(id)) else {
                continue;
            };
            if task.project.0 != known.project.get() {
                found.push((known.details.whole.is_some(), *id));
            }
        }
        // The parts go along with their whole.
        found.sort_by_key(|(is_part, _)| *is_part);
        let is_any = !found.is_empty();
        for (_, id) in found {
            let from = self.view.tasks.get(&id).map(|it| it.project);
            let to = screen.tasks.get(&id).and_then(|it| it.project.on_wire());
            self.settled.insert(id);
            if let (Some(task), Some(to), Some(from)) = (id.on_wire(), to, from)
                && to != from
            {
                self.push(Command::MoveTask { task, to, from });
            }
        }
        is_any
    }

    pub(super) fn task_parts(
        &mut self,
        screen: &Workspace,
        unlike: &[TaskId],
        returned: &HashSet<TaskId>,
    ) {
        let mut joining = Vec::new();
        for id in unlike {
            let Some((known, task)) = self.to_compare(screen, *id) else {
                continue;
            };
            let (wire_id, details) = (known.id, &known.details);
            if task.project.0 != known.project.get() {
                continue;
            }
            let is_other = task.parent.map(|it| it.0) != details.whole.map(wire::TaskId::get);
            if is_other && !returned.contains(id) {
                joining.push((wire_id, task.parent));
            }
            let has_values = !convert_tasks::is_same_values(&task.fields, &details.values);
            let helpers = details.helpers.iter().filter(|it| **it != known.owner);
            let has_helpers = !task.helpers().map(|it| it.0).eq(helpers.map(|it| it.get()));
            let has_tags = !task
                .tags
                .iter()
                .map(|it| it.0)
                .eq(details.tags.iter().map(|it| it.get()));
            let has_steps = task.steps.len() != details.steps.len()
                || !task
                    .steps
                    .iter()
                    .zip(&details.steps)
                    .all(|(shown, known)| convert_tasks::is_same_step(shown, known));
            if has_values {
                self.values(screen, task, wire_id);
            }
            if has_helpers {
                self.helpers(task, wire_id);
            }
            if has_tags {
                self.tags_of(screen, task, wire_id);
            }
            if has_steps {
                self.steps(task, wire_id);
            }
        }
        self.wholes(screen, joining);
    }

    /// First those that leave, so that nothing they stood in the way of fails.
    fn wholes(&mut self, screen: &Workspace, mut joining: Vec<(wire::TaskId, Option<TaskId>)>) {
        joining.sort_by_key(|(_, whole)| whole.is_some());
        for (task, whole) in joining {
            let known = self.view.tasks.get(&task.into());
            let now = known.and_then(|it| it.details.whole);
            let is_there = |id: TaskId| self.view.tasks.contains_key(&id);
            let is_meant = match whole {
                Some(whole) => is_there(whole) && screen.parent_of(task.into()).is_some(),
                // One that is gone lets go by itself.
                None => now.is_some_and(|it| is_there(it.into())),
            };
            if is_meant {
                let value = whole.and_then(TaskId::on_wire);
                self.change(task, TaskField::Whole { value });
            }
        }
    }

    fn values(&mut self, screen: &Workspace, task: &Task, id: wire::TaskId) {
        let mut found = Vec::new();
        for field in screen.fields(task.project) {
            let known = field.id.on_wire().and_then(|it| self.view.known_field(it));
            let (Some(field), Some(known_task)) = (known, self.view.tasks.get(&task.id)) else {
                continue;
            };
            let shown = screen.field_value(task, field.id.into());
            let mut values = known_task.details.values.iter();
            let known = values.find(|it| it.field == field.id).map(|it| &it.value);
            let is_same = match (shown, known) {
                (None, None) => true,
                (Some(shown), Some(known)) => convert_tasks::is_same_value(shown, known),
                (None, Some(known)) => !is_shown(field, known),
                (Some(_), None) => false,
            };
            if is_same {
                continue;
            }
            let value = shown.and_then(convert_tasks::wire_value);
            if value.is_some() == shown.is_some() {
                let field = field.id;
                found.push(TaskField::Value { field, value });
            }
        }
        for to in found {
            self.change(id, to);
        }
    }

    fn helpers(&mut self, task: &Task, id: wire::TaskId) {
        let Some(known) = self.view.tasks.get(&task.id) else {
            return;
        };
        let owner = known.owner;
        let known: Vec<_> = known
            .details
            .helpers
            .iter()
            .copied()
            .filter(|it| *it != owner)
            .collect();
        let shown: Vec<_> = task
            .helpers()
            .filter_map(crate::MemberId::on_wire)
            .collect();
        let left = known.iter().filter(|it| !shown.contains(it));
        let came = shown.iter().filter(|it| !known.contains(it));
        let all = left
            .map(|it| (*it, false))
            .chain(came.map(|it| (*it, true)));
        for (member, is_helping) in all.collect::<Vec<_>>() {
            self.push(Command::SetHelper {
                task: id,
                member,
                is_helping,
            });
        }
    }

    fn tags_of(&mut self, screen: &Workspace, task: &Task, id: wire::TaskId) {
        let private_in = Some(task.project).filter(|it| screen.is_private(*it));
        let mut wanted = Vec::new();
        for tag in screen.tags_on(task) {
            let tag = self.known_tag(screen, tag, private_in);
            wanted.extend(tag.filter(|it| !wanted.contains(it)));
        }
        // The task may say the old name of something that was merged since.
        let on = |diff: &Self| {
            let task = diff.view.tasks.get(&task.id);
            let raw = task.map_or(&[][..], |it| &it.details.tags);
            let meant = raw.iter().map(|it| (*it, diff.view.meant_tag(*it)));
            meant
                .filter_map(|(raw, meant)| Some((raw, meant?)))
                .collect::<Vec<_>>()
        };
        for (tag, meant) in on(self) {
            if !wanted.contains(&meant) {
                self.push(Command::TagTask {
                    task: id,
                    tag,
                    is_on: false,
                    before: None,
                });
            }
        }
        let mut now = Vec::new();
        for (raw, meant) in on(self) {
            if now.iter().all(|(_, it)| *it != meant) {
                now.push((raw, meant));
            }
        }
        let raw_of = |id: wire::TagId| {
            let known = now.iter().find(|(_, it)| *it == id);
            known.map_or(id, |(raw, _)| *raw)
        };
        let shown: Vec<_> = wanted.iter().map(|it| raw_of(*it)).collect();
        let mut below = None;
        for tag in shown.iter().rev() {
            if now.iter().all(|(raw, _)| raw != tag) {
                self.push(Command::TagTask {
                    task: id,
                    tag: *tag,
                    is_on: true,
                    before: below,
                });
            }
            below = Some(*tag);
        }
        // The last one stays, because nothing can be put behind all others.
        let last = shown.last().copied();
        let now: Vec<_> = on(self)
            .into_iter()
            .map(|(raw, _)| raw)
            .filter(|it| shown.contains(it))
            .collect();
        // One that the server refuses to know keeps the rest as it is.
        let shown: Vec<_> = shown.into_iter().filter(|it| now.contains(it)).collect();
        let moves = order::moves(&now, &shown, |it| Some(it) == last);
        for ix in moves.into_iter().rev() {
            if let Some(before) = shown.get(ix + 1) {
                self.push(Command::TagTask {
                    task: id,
                    tag: shown[ix],
                    is_on: true,
                    before: Some(*before),
                });
            }
        }
    }

    fn steps(&mut self, task: &Task, id: wire::TaskId) {
        let steps_now = |diff: &Self| {
            let task = diff.view.tasks.get(&task.id);
            task.map_or_default(|it| it.details.steps.clone())
        };
        let known = steps_now(self);
        let mut after = None;
        let mut returned = Vec::new();
        for step in &task.steps {
            let Some(step_id) = step.id.on_wire() else {
                continue;
            };
            if known.iter().all(|it| it.id != step_id) {
                if self.bin.part(step_id.get()).is_some() {
                    returned.push(step_id);
                    self.push(Command::RestoreStep { step: step_id });
                } else if let Some(step) = convert_tasks::new_step(step) {
                    self.push(Command::AddStep {
                        task: id,
                        step,
                        after,
                    });
                }
            }
            let Some(known) = self.view.step(step_id).cloned() else {
                continue;
            };
            after = Some(step_id);
            self.step(step, &known);
        }
        let now: Vec<_> = steps_now(self).iter().map(|it| it.id).collect();
        let is_shown = |it: &wire::StepId| task.step(StepId(it.get())).is_some();
        self.gone_steps
            .extend(now.iter().copied().filter(|it| !is_shown(it)));
        // What returned goes to where the server kept its place.
        let now = now.into_iter().filter(is_shown);
        let now: Vec<_> = now.filter(|it| !returned.contains(it)).collect();
        let shown = task.steps.iter().filter_map(|it| it.id.on_wire());
        let shown: Vec<_> = shown.filter(|it| now.contains(it)).collect();
        for ix in order::moves(&now, &shown, |_| false) {
            self.push(Command::PlaceStep {
                step: shown[ix],
                after: ix.checked_sub(1).map(|ix| shown[ix]),
            });
        }
    }

    fn step(&mut self, shown: &Step, known: &wire::Step) {
        if convert_tasks::is_same_step(shown, known) {
            return;
        }
        let mut found = Vec::new();
        if *shown.text != *known.text {
            let value = shown.text.to_string();
            found.push(StepField::Text { value });
        }
        if shown.is_done != known.is_done {
            let is_done = shown.is_done;
            found.push(StepField::Done { is_done });
        }
        let owner = shown.owner.map(crate::MemberId::on_wire);
        if let Some(value) = owner.map_or(Some(None), |it| it.map(Some))
            && value != known.owner
        {
            found.push(StepField::Owner { value });
        }
        if shown.due != convert_tasks::due(known.due)
            && let Some(wire::Dates { due: value, .. }) = convert_tasks::dates_until(shown.due)
        {
            found.push(StepField::Due { value });
        }
        for value in found {
            let step = known.id;
            self.set_fact(Fact::Step { step, value });
        }
    }

    /// What the two of a pair may not say of each other is only kept aside on
    /// the screen, see `Workspace::may_meet`.
    pub(super) fn relations(&mut self, screen: &Workspace) {
        let shown = screen.bonds.iter().filter_map(|bond| {
            let (one, other, relation) = bond.parts();
            let pair = (one.on_wire()?, other.on_wire()?);
            Some((pair, convert_tasks::wire_relation(relation)))
        });
        let mut shown: Vec<_> = shown.collect();
        let mut known = Vec::with_capacity(shown.len());
        for task in self.view.tasks.values() {
            for relation in &task.details.relations {
                if convert_tasks::relation(relation.kind).is_none() {
                    continue;
                }
                known.push(if task.id < relation.other {
                    ((task.id, relation.other), relation.kind)
                } else {
                    ((relation.other, task.id), relation.kind.opposite())
                });
            }
        }
        // Compared as they are before anything is looked up, because this runs
        // after every change.
        shown.sort_unstable_by_key(|(pair, _)| *pair);
        known.sort_unstable_by_key(|(pair, _)| *pair);
        known.dedup_by_key(|(pair, _)| *pair);
        if shown == known {
            return;
        }
        let is_there = |id: wire::TaskId| {
            let id = id.into();
            screen.tasks.contains_key(&id) && self.view.tasks.contains_key(&id)
        };
        shown.retain(|((one, other), _)| screen.may_meet((*one).into(), (*other).into()));
        let are_there = |((one, other), _): &((wire::TaskId, wire::TaskId), _)| {
            is_there(*one) && is_there(*other)
        };
        let shown: BTreeMap<_, _> = shown.into_iter().filter(are_there).collect();
        let known: BTreeMap<_, _> = known.into_iter().filter(are_there).collect();
        // First what goes, because it may be what closes a circle.
        let gone = known.keys().filter(|it| !shown.contains_key(it));
        let gone = gone.map(|it| (*it, None));
        let new = shown
            .iter()
            .filter(|(pair, kind)| known.get(pair) != Some(kind));
        let new = new.map(|(pair, kind)| (*pair, Some(*kind)));
        for ((task, other), kind) in gone.chain(new) {
            self.set_fact(Fact::Relation { task, other, kind });
        }
    }
}

/// Whether a value means something in its field.
fn is_shown(field: &wire::Field, value: &wire::FieldValue) -> bool {
    match value {
        wire::FieldValue::Choice { option } => field.options.iter().any(|it| it.id == *option),
        value => convert_tasks::value(value).is_some() && value.kind() == field.kind,
    }
}

/// What a new task was made from, if it is still here.
fn origin(screen: &Workspace, task: &Task) -> Option<Origin> {
    let [made] = &task.history[..] else {
        return None;
    };
    match &made.what {
        ChangeKind::Copied(key) => {
            let mut tasks = screen.tasks.values();
            let of = tasks.find(|it| it.key == *key && it.id != task.id)?;
            Some(Origin::Task {
                task: of.id.on_wire()?,
            })
        }
        ChangeKind::FromTemplate(name) => Some(Origin::Template {
            template: template_called(screen, task.project, name)?,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Due;

    #[test]
    fn a_day_of_a_step_survives_the_way_there_and_back() {
        let due = Some(Due::on(120));
        let there = convert_tasks::dates_until(due)
            .expect("in the calendar")
            .due;
        assert_eq!(convert_tasks::due(there), due);
    }
}
