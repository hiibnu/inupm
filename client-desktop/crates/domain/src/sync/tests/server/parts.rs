//! Sections 35 to 38 and 41: what hangs on tasks, and where they belong.

use inupm_protocol::{
    FieldId, FieldValue, KeyIn, NewStep, Relation, RelationIs, RelationKind, Step, StepField,
    StepId, TagId, TaskDetails, ValueIn,
};

use super::{
    work::{KeyRow, StepRow},
    *,
};

const FULL: RefusalReason = RefusalReason::Full;

impl Data {
    pub(super) fn details(&self, me: MemberId, task: &Task) -> TaskDetails {
        let work = &self.work;
        if !work.is_on {
            return TaskDetails::default();
        }
        let is_seen = |id: ProjectId| self.sees(me, Scope::Project { id });
        let keys = work.keys.iter().filter(|((id, project), _)| {
            *id == task.id && *project != task.project && is_seen(*project)
        });
        let mut former: Vec<_> = keys.map(|(key, row)| (row.left_at, key.1, row)).collect();
        former.sort_by_key(|it| it.0);
        let former = former.into_iter().map(|(_, project, row)| KeyIn {
            project,
            number: row.number,
        });
        let fields = work.fields.iter();
        let fields = fields.filter(|it| it.project == task.project && !it.is_deleted);
        let values = fields.filter_map(|row| {
            let value = work.values.get(&(task.id, row.it.id))?.clone();
            let field = row.it.id;
            Some(ValueIn { field, value })
        });
        let relations = work.relations.iter().filter_map(|((one, other), kind)| {
            let (other, kind) = if *one == task.id {
                (*other, *kind)
            } else if *other == task.id {
                (*one, kind.opposite())
            } else {
                return None;
            };
            let project = self.tasks[&other].it.project;
            is_seen(project).then_some(Relation {
                other,
                project,
                kind,
            })
        });
        let steps = work.steps.iter();
        let steps = steps.filter(|it| it.task == task.id && !it.is_deleted);
        let mut details = TaskDetails {
            former: former.collect(),
            whole: work.wholes.get(&task.id).copied(),
            helpers: work.helpers.get(&task.id).cloned().unwrap_or_default(),
            tags: work.task_tags.get(&task.id).cloned().unwrap_or_default(),
            steps: steps.map(|it| it.it.clone()).collect(),
            values: values.collect(),
            relations: relations.collect(),
            only: (task.created_by == me && self.is_only_mine(me, task.id)).then_some(me),
            ..TaskDetails::default()
        };
        self.say_more(task, &mut details);
        details
    }

    /// The record of a task is another one, though its row is not.
    pub(super) fn touch(&mut self, id: TaskId) {
        if let Some(kept) = self.tasks.get(&id).filter(|it| !it.is_deleted) {
            let task = kept.it.clone();
            self.put_task(task);
        }
    }

    pub(super) fn is_there(&self, id: TaskId) -> bool {
        self.tasks.get(&id).is_some_and(|it| !it.is_deleted)
    }

    pub(super) fn living_task(&self, by: MemberId, id: TaskId) -> Outcomes<&Task> {
        let kept = self.open_task(by, id)?;
        (!kept.is_deleted).then_some(&kept.it).ok_or(Unavailable)
    }

    /// One that they see.
    pub(super) fn seen_task(&self, by: MemberId, id: TaskId) -> Outcomes<&Task> {
        let kept = self.tasks.get(&id).filter(|it| !it.is_deleted);
        let kept = kept.ok_or(Unavailable)?;
        self.can_talk(by, kept.it.project)?;
        Ok(&kept.it)
    }

    fn fits_in(&self, project: ProjectId, member: MemberId) -> Outcomes {
        let is_active = self.members.get(&member).is_some_and(|it| it.is_active);
        let is_fitting = is_active && self.sees(member, Scope::Project { id: project });
        is_fitting.then_some(()).ok_or(Unavailable)
    }

    pub(super) fn parts(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::CreateTasks { tasks } => {
                if tasks.is_empty() || tasks.len() > limits::TASKS_AT_ONCE {
                    return Err(Invalid);
                }
                tasks.iter().try_for_each(|it| self.create(by, it))
            }
            Command::TagTask {
                task,
                tag,
                is_on,
                before,
            } => self.tag_task(by, *task, *tag, *is_on, *before),
            Command::SetHelper {
                task,
                member,
                is_helping,
            } => self.set_helper(by, *task, *member, *is_helping),
            Command::AddStep { task, step, after } => {
                self.living_task(by, *task)?;
                self.add_step(*task, step, *after)?;
                self.touch(*task);
                Ok(())
            }
            Command::ChangeStep { step, to, only_if } => {
                self.change_step(by, *step, to, only_if.as_ref())
            }
            Command::PlaceStep { step, after } => self.place_step(by, *step, *after),
            Command::DeleteStep { step } => self.set_step(by, *step, true),
            Command::RestoreStep { step } => self.set_step(by, *step, false),
            Command::Relate {
                task,
                other,
                kind,
                only_if,
            } => self.relate(by, *task, *other, *kind, *only_if),
            Command::MoveTask { task, to, from } => self.move_task(by, *task, *to, *from),
            command => self.said(by, command),
        }
    }

    /// What a new task has from the start.
    pub(super) fn fill(&mut self, by: MemberId, new: &NewTask) -> Outcomes {
        let details = &new.details;
        if self.said.is_on {
            self.fill_more(by, new.id, details)?;
        } else if !details.files.is_empty() || details.repeat.is_some() {
            return Err(Unsupported);
        }
        for member in &details.helpers {
            self.fits_in(new.project, *member)?;
        }
        self.work.helpers.insert(new.id, details.helpers.clone());
        for tag in &details.tags {
            self.put_tag(by, new.id, *tag, None)?;
        }
        let mut last = None;
        for step in &details.steps {
            self.add_step(new.id, step, last)?;
            last = Some(step.id);
        }
        for it in &details.values {
            self.put_value(new.id, it.field, Some(&it.value))?;
        }
        if let Some(whole) = details.whole {
            self.join(by, new.id, whole)?;
        }
        Ok(())
    }

    pub(super) fn change_part(
        &mut self,
        by: MemberId,
        id: TaskId,
        to: &TaskField,
        only_if: Option<&TaskField>,
    ) -> Outcomes {
        self.living_task(by, id)?;
        match to {
            TaskField::Whole { value } => {
                let now = self.work.wholes.get(&id).copied();
                let is_meant = match only_if {
                    Some(TaskField::Whole { value }) => now == *value,
                    _ => true,
                };
                if let Some(whole) = value {
                    self.can_join(by, id, *whole)?;
                }
                if !is_meant || now == *value {
                    return Ok(());
                }
                if let Some(whole) = value {
                    return self.join(by, id, *whole);
                }
                self.work.wholes.remove(&id);
                for id in now.into_iter().chain([id]) {
                    self.touch(id);
                }
                Ok(())
            }
            TaskField::Value { field, value } => {
                let now = self.work.values.get(&(id, *field)).cloned();
                let is_meant = match only_if {
                    Some(TaskField::Value { value, .. }) => now == *value,
                    _ => true,
                };
                let before = self.work.values.clone();
                self.put_value(id, *field, value.as_ref())?;
                if !is_meant {
                    self.work.values = before;
                } else if self.work.values != before {
                    self.touch(id);
                }
                Ok(())
            }
            TaskField::Repeat { value } if self.said.is_on => {
                self.set_repeat(by, id, *value, only_if)
            }
            _ => Err(Unsupported),
        }
    }

    fn put_value(&mut self, id: TaskId, field: FieldId, value: Option<&FieldValue>) -> Outcomes {
        let project = self.tasks[&id].it.project;
        let mut rows = self.work.fields.iter();
        let row = rows.find(|it| it.it.id == field);
        let row = row.filter(|it| it.project == project && !it.is_deleted);
        let row = row.ok_or(Unavailable)?;
        let Some(value) = value else {
            self.work.values.remove(&(id, field));
            return Ok(());
        };
        if value.kind() != row.it.kind {
            return Err(Invalid);
        }
        let mut value = value.clone();
        match &mut value {
            FieldValue::Text { value } => {
                *value = limits::clean_title(value);
                if value.is_empty() || !limits::fits(value, limits::FIELD_TEXT) {
                    return Err(Invalid);
                }
            }
            FieldValue::Choice { option } => {
                let mut options = row.options.iter();
                if !options.any(|it| it.0.id == *option && !it.1) {
                    return Err(Unavailable);
                }
            }
            FieldValue::Person { member }
                if !self.members.get(member).is_some_and(|it| it.is_active) =>
            {
                return Err(Unavailable);
            }
            _ => {}
        }
        self.work.values.insert((id, field), value);
        Ok(())
    }

    // Tags on tasks

    fn put_tag(
        &mut self,
        by: MemberId,
        task: TaskId,
        tag: TagId,
        before: Option<TagId>,
    ) -> Outcomes<bool> {
        let mut tag = self.tag(by, tag)?;
        let means = self.work.meant(tag).ok_or(Unavailable)?;
        let is_private = self.projects[&self.tasks[&task].it.project].1.is_some();
        if !is_private && self.work.tags[&tag].keeper.is_some() {
            self.share_tag(means);
            tag = means;
        }
        let tags = self.work.task_tags.entry(task).or_default();
        let is_there = tags.contains(&tag);
        if is_there && before.is_none() {
            return Ok(false);
        }
        if !is_there && tags.len() >= limits::TASK_TAGS {
            return Err(FULL);
        }
        let old = tags.clone();
        tags.retain(|it| *it != tag);
        let place = tags.iter().position(|it| Some(*it) == before);
        tags.insert(place.unwrap_or(tags.len()), tag);
        Ok(*tags != old)
    }

    fn tag_task(
        &mut self,
        by: MemberId,
        task: TaskId,
        tag: TagId,
        is_on: bool,
        before: Option<TagId>,
    ) -> Outcomes {
        let before = before.map(|it| self.work.named(it));
        if before == Some(self.work.named(tag)) {
            return Err(Invalid);
        }
        self.living_task(by, task)?;
        let is_changed = if is_on {
            self.put_tag(by, task, tag, before)?
        } else {
            let tag = self.tag(by, tag)?;
            let is_kept = self.work.tags[&tag].keeper.is_some();
            let means = self.work.meant(tag).filter(|_| is_kept);
            let tags = self.work.task_tags.entry(task).or_default();
            let count = tags.len();
            tags.retain(|it| *it != tag && Some(*it) != means);
            tags.len() != count
        };
        if is_changed {
            self.touch(task);
        }
        Ok(())
    }

    fn set_helper(
        &mut self,
        by: MemberId,
        task: TaskId,
        member: MemberId,
        is_helping: bool,
    ) -> Outcomes {
        let project = self.living_task(by, task)?.project;
        let helpers = self.work.helpers.get(&task);
        let is_there = helpers.is_some_and(|it| it.contains(&member));
        if is_helping {
            self.fits_in(project, member)?;
        }
        if is_there != is_helping {
            let helpers = self.work.helpers.entry(task).or_default();
            helpers.retain(|it| *it != member);
            helpers.extend(is_helping.then_some(member));
            self.touch(task);
        }
        Ok(())
    }

    // Steps

    fn step_row(&self, by: MemberId, id: StepId) -> Outcomes<usize> {
        let mut rows = self.work.steps.iter();
        let ix = rows.position(|it| it.it.id == id).ok_or(Unavailable)?;
        self.living_task(by, self.work.steps[ix].task)?;
        Ok(ix)
    }

    fn step_place(&self, task: TaskId, after: Option<StepId>) -> Outcomes<usize> {
        let mut rows = self.work.steps.iter();
        if let Some(after) = after {
            let ix = rows.position(|it| it.it.id == after && it.task == task);
            return ix.map(|ix| ix + 1).ok_or(Unavailable);
        }
        let first = rows.position(|it| it.task == task);
        Ok(first.unwrap_or(self.work.steps.len()))
    }

    fn add_step(&mut self, task: TaskId, new: &NewStep, after: Option<StepId>) -> Outcomes {
        let text = step_text(&new.text)?;
        if let Some(owner) = new.owner {
            self.fits_in(self.tasks[&task].it.project, owner)?;
        }
        let ix = self.step_place(task, after)?;
        let mut rows = self.work.steps.iter();
        if rows.any(|it| it.it.id == new.id) {
            return Err(Unavailable);
        }
        let own = self.work.steps.iter();
        let own = own.filter(|it| it.task == task && !it.is_deleted);
        if own.count() >= limits::STEPS {
            return Err(FULL);
        }
        let it = Step {
            id: new.id,
            text,
            is_done: false,
            owner: new.owner,
            due: new.due,
        };
        let is_deleted = false;
        self.work.steps.insert(
            ix,
            StepRow {
                task,
                it,
                is_deleted,
            },
        );
        Ok(())
    }

    fn change_step(
        &mut self,
        by: MemberId,
        id: StepId,
        to: &StepField,
        only_if: Option<&StepField>,
    ) -> Outcomes {
        if only_if.is_some_and(|it| !it.is_same_field(to)) {
            return Err(Invalid);
        }
        let to = match to {
            StepField::Text { value } => StepField::Text {
                value: step_text(value)?,
            },
            StepField::Unknown => return Err(Unsupported),
            to => to.clone(),
        };
        let ix = self.step_row(by, id)?;
        let row = &self.work.steps[ix];
        if row.is_deleted {
            return Err(Unavailable);
        }
        if let StepField::Owner { value: Some(owner) } = &to {
            self.fits_in(self.tasks[&row.task].it.project, *owner)?;
        }
        let put = |step: &mut Step, to: StepField| match to {
            StepField::Text { value } => step.text = value,
            StepField::Done { is_done } => step.is_done = is_done,
            StepField::Owner { value } => step.owner = value,
            StepField::Due { value } => step.due = value,
            StepField::Unknown => {}
        };
        let (task, now) = (row.task, row.it.clone());
        let mut same = now.clone();
        if let Some(only_if) = only_if {
            put(&mut same, only_if.clone());
        }
        let mut new = now.clone();
        put(&mut new, to);
        if same == now && new != now {
            self.work.steps[ix].it = new;
            self.touch(task);
        }
        Ok(())
    }

    fn place_step(&mut self, by: MemberId, id: StepId, after: Option<StepId>) -> Outcomes {
        if after == Some(id) {
            return Err(Invalid);
        }
        let ix = self.step_row(by, id)?;
        if self.work.steps[ix].is_deleted {
            return Err(Unavailable);
        }
        let task = self.work.steps[ix].task;
        self.step_place(task, after)?;
        let row = self.work.steps.remove(ix);
        let to = self.step_place(task, after)?;
        self.work.steps.insert(to, row);
        if to != ix {
            self.touch(task);
        }
        Ok(())
    }

    fn set_step(&mut self, by: MemberId, id: StepId, is_deleted: bool) -> Outcomes {
        let ix = self.step_row(by, id)?;
        let task = self.work.steps[ix].task;
        let project = self.tasks[&task].it.project;
        let owner = self.work.steps[ix].it.owner;
        let is_strange = owner.is_some_and(|it| self.fits_in(project, it).is_err());
        let is_private = self.projects[&project].1.is_some();
        let row = &mut self.work.steps[ix];
        if row.is_deleted != is_deleted {
            row.is_deleted = is_deleted;
            if !is_deleted && is_private && is_strange {
                row.it.owner = None;
            }
            self.touch(task);
        }
        Ok(())
    }

    // Parts

    pub(super) fn living_parts(&self, id: TaskId) -> Vec<TaskId> {
        let parts = self.work.wholes.iter();
        let parts = parts.filter(|(part, whole)| **whole == id && self.is_there(**part));
        let mut parts: Vec<_> = parts.map(|it| *it.0).collect();
        parts.sort_by_key(|it| (self.tasks[it].it.rank, *it));
        parts
    }

    fn can_join(&self, by: MemberId, id: TaskId, whole: TaskId) -> Outcomes {
        if id == whole {
            return Err(Invalid);
        }
        let above = self.living_task(by, whole)?;
        let higher = self.work.wholes.get(&whole);
        let is_part = higher.is_some_and(|it| self.is_there(*it));
        let is_near = above.project == self.tasks[&id].it.project;
        if !is_near || is_part || !self.living_parts(id).is_empty() {
            return Err(Unavailable);
        }
        if self.living_parts(whole).len() >= limits::PARTS {
            return Err(FULL);
        }
        Ok(())
    }

    fn join(&mut self, by: MemberId, id: TaskId, whole: TaskId) -> Outcomes {
        self.can_join(by, id, whole)?;
        // Only deleted ones stand in the way now.
        self.work.wholes.remove(&whole);
        self.work.wholes.retain(|_, it| *it != id);
        let old = self.work.wholes.insert(id, whole);
        for it in [Some(id), Some(whole), old].into_iter().flatten() {
            self.touch(it);
        }
        Ok(())
    }

    // Relations

    /// The one that waits and the one it waits for.
    fn waits(kind: RelationKind, one: TaskId, other: TaskId) -> Option<(TaskId, TaskId)> {
        match kind {
            RelationKind::BlockedBy => Some((one, other)),
            RelationKind::Blocks => Some((other, one)),
            _ => None,
        }
    }

    fn closes_circle(&self, kind: RelationKind, one: TaskId, other: TaskId) -> bool {
        let Some((waiting, blocker)) = Self::waits(kind, one, other) else {
            return false;
        };
        let pair = (one.min(other), one.max(other));
        let mut seen = BTreeSet::from([blocker]);
        let mut open = vec![blocker];
        while let Some(id) = open.pop() {
            for ((one, other), kind) in &self.work.relations {
                let row = Self::waits(*kind, *one, *other);
                let Some((_, next)) = row.filter(|it| it.0 == id && (*one, *other) != pair) else {
                    continue;
                };
                let are_there = self.is_there(*one) && self.is_there(*other);
                if are_there && next == waiting {
                    return true;
                }
                if are_there && seen.insert(next) {
                    open.push(next);
                }
            }
        }
        false
    }

    /// What was decided while a task was away is newer.
    pub(super) fn part_circles(&mut self, id: TaskId) {
        let own = |pair: &(TaskId, TaskId)| pair.0 == id || pair.1 == id;
        let pairs = self.work.relations.keys().copied().filter(own);
        let mut pairs: Vec<_> = pairs.collect();
        pairs.sort_by_key(|it| if it.0 == id { it.1 } else { it.0 });
        for pair in pairs {
            let kind = self.work.relations[&pair];
            if self.is_there(pair.0)
                && self.is_there(pair.1)
                && self.closes_circle(kind, pair.0, pair.1)
            {
                self.work.relations.remove(&pair);
                self.touch(pair.0);
                self.touch(pair.1);
            }
        }
    }

    fn relate(
        &mut self,
        by: MemberId,
        task: TaskId,
        other: TaskId,
        kind: Option<RelationKind>,
        only_if: Option<RelationIs>,
    ) -> Outcomes {
        if task == other {
            return Err(Invalid);
        }
        let is_private = |id: ProjectId| self.projects[&id].1.is_some();
        let one = is_private(self.living_task(by, task)?.project);
        let two = is_private(self.living_task(by, other)?.project);
        if one != two {
            return Err(Unavailable);
        }
        let (pair, turned) = if task < other {
            ((task, other), kind)
        } else {
            ((other, task), kind.map(RelationKind::opposite))
        };
        let now = self.work.relations.get(&pair).copied();
        let seen = if task < other {
            now
        } else {
            now.map(RelationKind::opposite)
        };
        if now == turned || only_if.is_some_and(|it| it.kind != seen) {
            return Ok(());
        }
        if turned.is_some_and(|it| self.closes_circle(it, pair.0, pair.1)) {
            return Err(Unavailable);
        }
        match turned {
            Some(kind) => _ = self.work.relations.insert(pair, kind),
            None => _ = self.work.relations.remove(&pair),
        }
        self.touch(task);
        self.touch(other);
        Ok(())
    }

    // Moving

    fn can_be_private(&self, by: MemberId, id: TaskId) -> bool {
        let task = &self.tasks[&id].it;
        let helpers = self.work.helpers.get(&id);
        let mut steps = self.work.steps.iter();
        let mut pairs = self.work.relations.keys();
        task.owner == by
            && task.created_by == by
            && self.is_only_mine(by, id)
            && helpers.is_none_or(|it| it.iter().all(|it| *it == by))
            && steps.all(|it| {
                let is_mine = it.it.owner.is_none_or(|it| it == by);
                it.task != id || it.is_deleted || is_mine
            })
            && !pairs.any(|(one, other)| {
                (*one == id && self.is_there(*other)) || (*other == id && self.is_there(*one))
            })
    }

    fn move_task(&mut self, by: MemberId, id: TaskId, to: ProjectId, from: ProjectId) -> Outcomes {
        if to == from {
            return Err(Invalid);
        }
        self.can_work(by, to)?;
        if self.living_task(by, id)?.project != from {
            return Ok(());
        }
        let parts = self.living_parts(id);
        let mut moved = vec![id];
        moved.extend(&parts);
        let is_private = self.projects[&to].1.is_some();
        if is_private && !moved.iter().all(|it| self.can_be_private(by, *it)) {
            return Err(Unavailable);
        }
        let whole = self.work.wholes.remove(&id);
        let is_moved = |it: &TaskId| moved.contains(it);
        self.work
            .wholes
            .retain(|part, whole| *whole != id || is_moved(part));
        for id in &moved {
            self.move_one(*id, to);
        }
        if let Some(id) = whole {
            self.touch(id);
        }
        let pairs: Vec<_> = self.work.relations.keys().copied().collect();
        for (one, other) in pairs {
            if !is_moved(&one) && !is_moved(&other) {
                continue;
            }
            let is_private = |id: TaskId| self.projects[&self.tasks[&id].it.project].1.is_some();
            if is_private(one) != is_private(other) {
                self.work.relations.remove(&(one, other));
            }
            self.touch(one);
            self.touch(other);
        }
        Ok(())
    }

    fn move_one(&mut self, id: TaskId, to: ProjectId) {
        let old = self.tasks[&id].it.clone();
        let known = self.work.keys.get(&(id, to)).copied();
        let number = known.map_or_else(
            || {
                let last = self.last_numbers.entry(to).or_insert(0);
                *last += 1;
                *last
            },
            |it| it.number,
        );
        let kind = self.work.kind(old.stage);
        let left = known.and_then(|row| {
            let (left, landed) = (row.left?, row.landed?);
            let is_untouched = self.work.living(landed) == old.stage;
            let is_fitting = is_untouched || self.work.kind(left) == kind;
            is_fitting.then(|| self.work.living(left))
        });
        let stage = left.unwrap_or_else(|| self.near_stage(to, kind));
        let left_at = self.work.keys.values().map(|it| it.left_at).max();
        let row = KeyRow {
            number: old.number,
            left_at: left_at.unwrap_or(0) + 1,
            left: Some(old.stage),
            landed: Some(stage),
        };
        self.work.keys.insert((id, old.project), row);
        let is_out = self.projects[&old.project].1.is_some();
        if is_out {
            let raw = self.work.task_tags.remove(&id).unwrap_or_default();
            let mut tags = Vec::new();
            for tag in raw {
                if let Some(means) = self.work.meant(tag) {
                    self.share_tag(means);
                    if !tags.contains(&means) {
                        tags.push(means);
                    }
                }
            }
            self.work.task_tags.insert(id, tags);
        }
        self.work.leavers.retain(|it| it.task != id);
        let task = &mut self.tasks.get_mut(&id).expect("it").it;
        (task.project, task.number, task.stage) = (to, number, stage);
        let (before, after) = (
            Scope::Project { id: old.project },
            Scope::Project { id: to },
        );
        self.note(RecordKey::Task { id }, Some(before), Some(after));
    }

    pub(super) fn near_stage(&self, project: ProjectId, kind: StageKind) -> StageId {
        let stages = &self.projects[&project].0.stages;
        let is_under_way = |it: StageKind| !matches!(it, StageKind::NotStarted | StageKind::Done);
        let first = |fits: &dyn Fn(StageKind) -> bool| stages.iter().find(|it| fits(it.kind));
        let found = first(&|it| it == kind)
            .or_else(|| first(&|it| is_under_way(kind) && is_under_way(it)))
            .or_else(|| first(&|it| it == StageKind::NotStarted));
        found.expect("every project has one").id
    }
}

fn step_text(typed: &str) -> Outcomes<String> {
    let text = limits::clean_title(typed);
    let is_fitting = !text.is_empty() && limits::fits(&text, limits::STEP);
    is_fitting.then_some(text).ok_or(Invalid)
}
