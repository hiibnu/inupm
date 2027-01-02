//! What commands about projects, tags, and the parts of tasks do in a view.

use std::sync::Arc;

use inupm_protocol as wire;
use wire::{
    Command, FieldTrait, LabelField, ProjectField, RelationKind, StageField, StepField, Timestamp,
    ValueIn,
};

use super::{
    bin::{Bin, Gone},
    convert::status,
    convert_tasks::{is_kind, standard_stages},
    facts::Fact,
    view::View,
    view_comments::put_files,
};
use crate::{ProjectId, TaskId, TaskStatus, numbered_name};

/// Puts something right after another one, or first.
fn put_after<T>(list: &mut Vec<T>, it: T, after: Option<impl Fn(&T) -> bool>) {
    let place = after.map_or(Some(0), |is_it| {
        list.iter().position(is_it).map(|ix| ix + 1)
    });
    list.insert(place.unwrap_or(list.len()), it);
}

/// A name for something that returns, see [`numbered_name`].
fn free_name<'a>(name: &str, others: impl Iterator<Item = &'a str>) -> Option<String> {
    let others: Vec<_> = others.map(str::to_owned).collect();
    numbered_name(name, wire::limits::LABEL_NAME, &others).map(|it| it.to_string())
}

impl View {
    /// Tells whether the command is one of these at all.
    pub(super) fn apply_work(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        if let Some((to, only_if)) = Fact::of(command) {
            let is_there = |it: &Fact| it.now(self).as_ref() == Some(it);
            if only_if.as_ref().is_none_or(is_there) {
                self.set_fact(&to);
            }
            return true;
        }
        self.set_up(command, bin)
            || self.apply_tags(command)
            || self.apply_parts(command, made, bin)
    }

    fn set_up(&mut self, command: &Command, bin: &Bin) -> bool {
        match command {
            Command::CreateProject(new) => self.create_project(new),
            Command::SetProjectMember {
                project,
                member,
                is_in,
            } => {
                if let Some(project) = self.project_mut(*project) {
                    project.members.retain(|it| it != member || *is_in);
                    if *is_in && !project.members.contains(member) {
                        project.members.push(*member);
                    }
                }
            }
            Command::AddStage(new) => {
                let stage = wire::Stage {
                    id: new.id,
                    kind: new.kind,
                    name: Some(new.name.clone()),
                    color: new.color,
                };
                if self.stage(new.id).is_none()
                    && let Some(project) = self.project_mut(new.project)
                {
                    let after = new
                        .after
                        .map(|after| move |it: &wire::Stage| it.id == after);
                    put_after(&mut project.stages, stage, after);
                }
            }
            Command::PlaceStage { stage, after } => {
                let id = *stage;
                if let Some(project) = self.project_with_stage(id)
                    && let Some(ix) = project.stages.iter().position(|it| it.id == id)
                {
                    let stage = project.stages.remove(ix);
                    let after = after.map(|after| move |it: &wire::Stage| it.id == after);
                    put_after(&mut project.stages, stage, after);
                }
            }
            Command::DeleteStage { stage, into } => self.delete_stage(*stage, *into),
            Command::RestoreStage { stage } => self.restore_stage(*stage, bin),
            Command::AddField(new) => {
                let options = new.options.iter().map(option_of);
                let field = wire::Field {
                    id: new.id,
                    name: new.name.clone(),
                    kind: new.kind,
                    is_shown: new.is_shown,
                    options: options.collect(),
                };
                if self.known_field(new.id).is_none()
                    && let Some(project) = self.project_mut(new.project)
                {
                    project.fields.push(field);
                }
            }
            Command::PlaceField { field, after } => {
                let id = *field;
                if let Some(project) = self.project_with_field(id)
                    && let Some(ix) = project.fields.iter().position(|it| it.id == id)
                {
                    let field = project.fields.remove(ix);
                    let after = after.map(|after| move |it: &wire::Field| it.id == after);
                    put_after(&mut project.fields, field, after);
                }
            }
            // The tasks keep what they said in it, and nobody shows it.
            Command::DeleteField { field } => {
                if let Some(project) = self.project_with_field(*field) {
                    project.fields.retain(|it| it.id != *field);
                }
            }
            Command::RestoreField { field } => self.restore_field(*field, bin),
            Command::AddOption { field, option } => {
                let is_known = self.option(option.id).is_some();
                if let Some(field) = self.field_mut(*field).filter(|_| !is_known) {
                    field.options.push(option_of(option));
                }
            }
            Command::DeleteOption { option } => {
                if let Some(field) = self.field_with_option(*option) {
                    field.options.retain(|it| it.id != *option);
                }
            }
            Command::RestoreOption { option } => self.restore_option(*option, bin),
            _ => return false,
        }
        true
    }

    fn apply_parts(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        match command {
            Command::SetHelper {
                task,
                member,
                is_helping,
            } => {
                if let Some(task) = self.task_mut((*task).into()) {
                    let helpers = &mut task.details.helpers;
                    let is_there = helpers.contains(member);
                    if *is_helping && !is_there {
                        helpers.push(*member);
                    } else if !is_helping {
                        helpers.retain(|it| it != member);
                    }
                }
            }
            Command::CreateTasks { tasks } => {
                for task in tasks {
                    self.create(task, made, bin);
                }
            }
            Command::MoveTask { task, to, from } => self.move_task((*task).into(), *to, *from),
            Command::AddStep { task, step, after } => {
                let is_known = self.step(step.id).is_some();
                if let Some(task) = self.task_mut((*task).into()).filter(|_| !is_known) {
                    let after = after.map(|after| move |it: &wire::Step| it.id == after);
                    put_after(&mut task.details.steps, step_of(step), after);
                }
            }
            Command::PlaceStep { step, after } => {
                let id = *step;
                if let Some(steps) = self.steps_with(id)
                    && let Some(ix) = steps.iter().position(|it| it.id == id)
                {
                    let step = steps.remove(ix);
                    let after = after.map(|after| move |it: &wire::Step| it.id == after);
                    put_after(steps, step, after);
                }
            }
            Command::DeleteStep { step } => {
                if let Some(steps) = self.steps_with(*step) {
                    steps.retain(|it| it.id != *step);
                }
            }
            Command::RestoreStep { step } => {
                let known = self.step(*step).is_some();
                if let Some(Gone::Step {
                    task, step, after, ..
                }) = bin.part(step.get()).filter(|_| !known)
                    && let Some(task) = self.task_mut((*task).into())
                {
                    let after = after.map(|after| move |it: &wire::Step| it.id == after);
                    put_after(&mut task.details.steps, step.clone(), after);
                }
            }
            _ => return false,
        }
        true
    }

    /// What a command is about to take out of a record, to show it again if
    /// that is taken back.
    pub fn part_that_goes(&self, command: &Command) -> Option<Gone> {
        match command {
            Command::DeleteStage { stage, into } => {
                let has_it = |it: &&Arc<wire::Project>| it.stages.iter().any(|it| it.id == *stage);
                let project = self.projects.values().find(has_it)?;
                let ix = project.stages.iter().position(|it| it.id == *stage)?;
                let tasks = self.tasks.values().filter(|it| it.stage == *stage);
                Some(Gone::Stage {
                    project: project.id,
                    stage: project.stages[ix].clone(),
                    after: ix.checked_sub(1).map(|ix| project.stages[ix].id),
                    into: *into,
                    tasks: tasks.map(|it| it.id).collect(),
                })
            }
            Command::DeleteField { field } => {
                let has_it = |it: &&Arc<wire::Project>| it.fields.iter().any(|it| it.id == *field);
                let project = self.projects.values().find(has_it)?;
                let ix = project.fields.iter().position(|it| it.id == *field)?;
                let values = self.tasks.values().filter_map(|task| {
                    let mut values = task.details.values.iter();
                    let value = values.find(|it| it.field == *field)?;
                    Some((task.id, value.value.clone()))
                });
                Some(Gone::Field {
                    project: project.id,
                    field: project.fields[ix].clone(),
                    after: ix.checked_sub(1).map(|ix| project.fields[ix].id),
                    values: values.collect(),
                })
            }
            Command::DeleteOption { option } => self.projects.values().find_map(|project| {
                project.fields.iter().find_map(|field| {
                    let known = field.options.iter().find(|it| it.id == *option)?;
                    Some(Gone::Option {
                        project: project.id,
                        field: field.id,
                        option: known.clone(),
                    })
                })
            }),
            Command::DeleteStep { step } => self.tasks.values().find_map(|task| {
                let steps = &task.details.steps;
                let ix = steps.iter().position(|it| it.id == *step)?;
                Some(Gone::Step {
                    project: task.project,
                    task: task.id,
                    step: steps[ix].clone(),
                    after: ix.checked_sub(1).map(|ix| steps[ix].id),
                })
            }),
            Command::RemoveTaskFile { task, file } => self.file_that_goes(*task, *file),
            Command::DeleteGoal { goal } => {
                self.goals.get(*goal).map(|it| it.news_that_goes(*goal))
            }
            _ => None,
        }
    }

    fn set_fact(&mut self, to: &Fact) {
        match to {
            Fact::Project { project, value } => {
                if let Some(project) = self.project_mut(*project) {
                    match value {
                        ProjectField::Name { value } => project.name.clone_from(value),
                        ProjectField::Archived { is_archived } => {
                            project.is_archived = *is_archived;
                        }
                        ProjectField::Restricted { is_restricted } => {
                            project.is_restricted = *is_restricted;
                        }
                        other => project.facts.take(other),
                    }
                }
            }
            Fact::Stage { stage, value } => {
                let id = *stage;
                if let Some(project) = self.project_with_stage(id)
                    && let Some(stage) = project.stages.iter_mut().find(|it| it.id == id)
                {
                    match value {
                        StageField::Name { value } => stage.name.clone_from(value),
                        StageField::Color { value } => stage.color = *value,
                        StageField::Unknown => {}
                    }
                }
            }
            Fact::Field { field, value } => {
                if let Some(field) = self.field_mut(*field) {
                    match value {
                        FieldTrait::Name { value } => field.name.clone_from(value),
                        FieldTrait::Shown { is_shown } => field.is_shown = *is_shown,
                        FieldTrait::Unknown => {}
                    }
                }
            }
            Fact::Option { option, value } => {
                let id = *option;
                if let Some(field) = self.field_with_option(id)
                    && let Some(option) = field.options.iter_mut().find(|it| it.id == id)
                {
                    match value {
                        LabelField::Name { value } => option.name.clone_from(value),
                        LabelField::Color { value } => option.color = *value,
                        LabelField::Unknown => {}
                    }
                }
            }
            Fact::Tag { tag, value } => {
                let id = self.tag_id(*tag);
                if let Some(tag) = self.tags.get_mut(&id).filter(|it| it.fate.is_none()) {
                    let tag = Arc::make_mut(tag);
                    match value {
                        LabelField::Name { value } => tag.name.clone_from(value),
                        LabelField::Color { value } => tag.color = *value,
                        LabelField::Unknown => {}
                    }
                }
            }
            Fact::Step { step, value } => {
                let id = *step;
                if let Some(steps) = self.steps_with(id)
                    && let Some(step) = steps.iter_mut().find(|it| it.id == id)
                {
                    match value {
                        StepField::Text { value } => step.text.clone_from(value),
                        StepField::Done { is_done } => step.is_done = *is_done,
                        StepField::Owner { value } => step.owner = *value,
                        StepField::Due { value } => step.due = *value,
                        StepField::Unknown => {}
                    }
                }
            }
            Fact::Relation { task, other, kind } => self.relate(*task, *other, *kind),
            Fact::Template { template, name } => {
                if let Some(template) = self.templates.get_mut(template) {
                    Arc::make_mut(template).name.clone_from(name);
                }
            }
            Fact::Team { team, name } => {
                if let Some(team) = self.personal.teams.get_mut(team) {
                    team.name.clone_from(name);
                }
            }
            Fact::Link { message, task } => self.link(*message, *task),
        }
    }

    // Projects

    fn project_mut(&mut self, id: wire::ProjectId) -> Option<&mut wire::Project> {
        self.projects.get_mut(&id.into()).map(Arc::make_mut)
    }

    fn project_with_stage(&mut self, id: wire::StageId) -> Option<&mut wire::Project> {
        let mut projects = self.projects.values_mut();
        let found = projects.find(|it| it.stages.iter().any(|stage| stage.id == id));
        found.map(Arc::make_mut)
    }

    fn project_with_field(&mut self, id: wire::FieldId) -> Option<&mut wire::Project> {
        let mut projects = self.projects.values_mut();
        let found = projects.find(|it| it.fields.iter().any(|field| field.id == id));
        found.map(Arc::make_mut)
    }

    fn field_mut(&mut self, id: wire::FieldId) -> Option<&mut wire::Field> {
        let project = self.project_with_field(id)?;
        project.fields.iter_mut().find(|it| it.id == id)
    }

    fn field_with_option(&mut self, id: wire::OptionId) -> Option<&mut wire::Field> {
        let has_it = |it: &wire::Field| it.options.iter().any(|option| option.id == id);
        let mut projects = self.projects.values_mut();
        let project = projects.find(|it| it.fields.iter().any(has_it))?;
        let mut fields = Arc::make_mut(project).fields.iter_mut();
        fields.find(|it| has_it(it))
    }

    pub fn stage(&self, id: wire::StageId) -> Option<&wire::Stage> {
        let mut stages = self.projects.values().flat_map(|it| &it.stages);
        stages.find(|it| it.id == id)
    }

    pub fn known_field(&self, id: wire::FieldId) -> Option<&wire::Field> {
        let mut fields = self.projects.values().flat_map(|it| &it.fields);
        fields.find(|it| it.id == id)
    }

    pub fn option(&self, id: wire::OptionId) -> Option<&wire::FieldOption> {
        let fields = self.projects.values().flat_map(|it| &it.fields);
        let mut options = fields.flat_map(|it| &it.options);
        options.find(|it| it.id == id)
    }

    pub fn is_private(&self, id: wire::ProjectId) -> bool {
        let project = self.projects.get(&id.into());
        project.is_some_and(|it| it.is_private)
    }

    fn create_project(&mut self, new: &wire::NewProject) {
        let id: ProjectId = new.id.into();
        self.projects.entry(id).or_insert_with(|| {
            Arc::new(wire::Project {
                id: new.id,
                name: new.name.clone(),
                prefix: new.prefix.clone(),
                is_private: false,
                is_archived: false,
                is_restricted: false,
                members: Vec::new(),
                stages: standard_stages(id),
                fields: Vec::new(),
                facts: wire::ProjectFacts::default(),
            })
        });
    }

    fn delete_stage(&mut self, id: wire::StageId, into: wire::StageId) {
        let Some(project) = self.project_with_stage(id) else {
            return;
        };
        if id == into || !project.stages.iter().any(|it| it.id == into) {
            return;
        }
        project.stages.retain(|it| it.id != id);
        for task in self.tasks.values_mut().filter(|it| it.stage == id) {
            Arc::make_mut(task).stage = into;
        }
    }

    fn restore_stage(&mut self, id: wire::StageId, bin: &Bin) {
        let Some(Gone::Stage {
            project,
            stage,
            after,
            into,
            tasks,
        }) = bin.part(id.get())
        else {
            return;
        };
        let is_known = self.stage(id).is_some();
        let Some(project) = self.project_mut(*project).filter(|_| !is_known) else {
            return;
        };
        let mut stage = stage.clone();
        if let Some(name) = &stage.name {
            let others = project.stages.iter().filter_map(|it| it.name.as_deref());
            if let Some(name) = free_name(name, others) {
                stage.name = Some(name);
            }
        }
        let after = after.map(|after| move |it: &wire::Stage| it.id == after);
        put_after(&mut project.stages, stage, after);
        for task in tasks {
            if let Some(task) = self.task_mut((*task).into()).filter(|it| it.stage == *into) {
                task.stage = id;
            }
        }
    }

    fn restore_field(&mut self, id: wire::FieldId, bin: &Bin) {
        let Some(Gone::Field {
            project,
            field,
            after,
            values,
        }) = bin.part(id.get())
        else {
            return;
        };
        let is_known = self.known_field(id).is_some();
        let Some(project) = self.project_mut(*project).filter(|_| !is_known) else {
            return;
        };
        let mut field = field.clone();
        let others = project.fields.iter().map(|it| it.name.as_str());
        if let Some(name) = free_name(&field.name, others) {
            field.name = name;
        }
        let after = after.map(|after| move |it: &wire::Field| it.id == after);
        put_after(&mut project.fields, field, after);
        for (task, value) in values {
            if let Some(task) = self.task_mut((*task).into())
                && task.details.values.iter().all(|it| it.field != id)
            {
                task.details.values.push(ValueIn {
                    field: id,
                    value: value.clone(),
                });
            }
        }
    }

    fn restore_option(&mut self, id: wire::OptionId, bin: &Bin) {
        let Some(Gone::Option { field, option, .. }) = bin.part(id.get()) else {
            return;
        };
        let is_known = self.option(id).is_some();
        let Some(field) = self.field_mut(*field).filter(|_| !is_known) else {
            return;
        };
        let mut option = option.clone();
        let others = field.options.iter().map(|it| it.name.as_str());
        if let Some(name) = free_name(&option.name, others) {
            option.name = name;
        }
        // In the order they were added, which is that of the IDs of a device.
        // The server knows the right one.
        let place = field.options.iter().position(|it| it.id > id);
        field
            .options
            .insert(place.unwrap_or(field.options.len()), option);
    }

    /// The stage that work of a kind gets in a project, as `stage_for` in the
    /// domain finds it.
    fn stage_for(&self, project: wire::ProjectId, kind: TaskStatus) -> Option<wire::StageId> {
        let stages = &self.projects.get(&project.into())?.stages;
        let is_under_way =
            |it: TaskStatus| !matches!(it, TaskStatus::NotStarted | TaskStatus::Done);
        let first = |fits: &dyn Fn(&wire::Stage) -> bool| stages.iter().find(|it| fits(it));
        let found = first(&|it| is_kind(it, kind))
            .or_else(|| first(&|it| is_under_way(kind) && is_under_way(status(it.kind))))
            .or_else(|| first(&|it| is_kind(it, TaskStatus::NotStarted)));
        found.map(|it| it.id)
    }

    // Tasks

    pub(super) fn task_mut(&mut self, id: TaskId) -> Option<&mut wire::Task> {
        self.tasks.get_mut(&id).map(Arc::make_mut)
    }

    fn steps_with(&mut self, id: wire::StepId) -> Option<&mut Vec<wire::Step>> {
        let mut tasks = self.tasks.values_mut();
        let task = tasks.find(|it| it.details.steps.iter().any(|step| step.id == id))?;
        Some(&mut Arc::make_mut(task).details.steps)
    }

    pub fn step(&self, id: wire::StepId) -> Option<&wire::Step> {
        let mut steps = self.tasks.values().flat_map(|it| &it.details.steps);
        steps.find(|it| it.id == id)
    }

    /// One more than the highest that is known here. The delivery corrects it.
    pub(super) fn next_number(&self, project: wire::ProjectId) -> u32 {
        let tasks = self.tasks.values().chain(self.gone_tasks.values());
        let numbers = tasks.flat_map(|task| {
            let former = task.details.former.iter();
            let former = former.map(|it| (it.project, it.number));
            former.chain([(task.project, task.number)])
        });
        let own = numbers.filter(|(it, _)| *it == project);
        let last = own.map(|(_, number)| number).max();
        last.unwrap_or(0).saturating_add(1)
    }

    pub(super) fn details_of(
        &mut self,
        new: &wire::NewTask,
        made: Timestamp,
        bin: &Bin,
    ) -> wire::TaskDetails {
        let from = &new.details;
        let is_shared = !self.is_private(new.project);
        let mut tags = Vec::with_capacity(from.tags.len());
        for tag in &from.tags {
            let own = self.tag_id(*tag);
            let is_own = self
                .tags
                .get(&own)
                .is_some_and(|it| it.private_in.is_some());
            let Some(meant) = self.meant_tag(own) else {
                continue;
            };
            let tag = if is_shared && is_own { meant } else { own };
            if is_shared && is_own {
                self.share_tag(meant);
            }
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        let mut files = Vec::new();
        if let Some(me) = self.me.on_wire() {
            let new = from.files.iter().filter_map(|id| self.file(*id, bin));
            put_files(&mut files, new.collect(), me, made);
        }
        wire::TaskDetails {
            files,
            repeat: from.repeat,
            helpers: from.helpers.clone(),
            tags,
            steps: from.steps.iter().map(step_of).collect(),
            values: from.values.clone(),
            only: self.me.on_wire(),
            ..wire::TaskDetails::default()
        }
    }

    /// Whatever stands in the way and is deleted lets go.
    pub(super) fn set_whole(&mut self, id: TaskId, to: Option<wire::TaskId>) {
        if !self.tasks.contains_key(&id) {
            return;
        }
        if let Some(whole) = to {
            let is_there =
                |it: Option<wire::TaskId>| it.is_some_and(|it| self.tasks.contains_key(&it.into()));
            let whole = whole.into();
            let above = self.tasks.get(&whole).map(|it| it.details.whole);
            let is_free = above.is_some_and(|above| !is_there(above));
            if let Some(whole) = self.task_mut(whole).filter(|_| is_free) {
                whole.details.whole = None;
            }
            let wire_id = id.on_wire();
            for part in self.gone_tasks.values_mut() {
                if part.details.whole == wire_id {
                    Arc::make_mut(part).details.whole = None;
                }
            }
        }
        if let Some(task) = self.task_mut(id) {
            task.details.whole = to;
        }
    }

    fn parts_of(&self, id: TaskId) -> Vec<TaskId> {
        let whole = id.on_wire();
        let is_part = |it: &&TaskId| {
            let task = self.tasks.get(it);
            task.is_some_and(|task| whole.is_some() && task.details.whole == whole)
        };
        self.order.iter().filter(is_part).copied().collect()
    }

    fn move_task(&mut self, id: TaskId, to: wire::ProjectId, from: wire::ProjectId) {
        let is_known = self.projects.contains_key(&to.into());
        let Some(task) = self.tasks.get(&id).filter(|it| it.project == from) else {
            return;
        };
        if !is_known || to == from {
            return;
        }
        let whole = task.details.whole;
        let mut moved = vec![id];
        moved.extend(self.parts_of(id));
        if let Some(task) = self.task_mut(id).filter(|_| whole.is_some()) {
            task.details.whole = None;
        }
        for id in &moved {
            self.move_one(*id, to);
        }
        for id in moved {
            self.part_relations(id);
        }
    }

    fn move_one(&mut self, id: TaskId, to: wire::ProjectId) {
        let next = self.next_number(to);
        let Some(task) = self.tasks.get(&id) else {
            return;
        };
        let kind = self.status(task);
        let stage = self.stage_for(to, kind).unwrap_or(task.stage);
        let (from, is_private) = (task.project, self.is_private(to));
        let tags = if self.is_private(from) {
            let tags = self.meant_tags(&task.details.tags);
            for tag in &tags {
                self.share_tag(*tag);
            }
            Some(tags)
        } else {
            None
        };
        let Some(task) = self.task_mut(id) else {
            return;
        };
        let former = &mut task.details.former;
        let known = former.iter().position(|it| it.project == to);
        let number = known.map_or(next, |ix| former.remove(ix).number);
        former.retain(|it| it.project != from);
        former.push(wire::KeyIn {
            project: from,
            number: task.number,
        });
        (task.project, task.number, task.stage) = (to, number, stage);
        if let Some(tags) = tags.filter(|_| !is_private) {
            task.details.tags = tags;
        }
    }

    // Relations

    /// What `other` is to `task`, whichever side says so.
    pub fn relation(&self, task: wire::TaskId, other: wire::TaskId) -> Option<RelationKind> {
        let seen = |from: wire::TaskId, to: wire::TaskId| {
            let relations = &self.tasks.get(&from.into())?.details.relations;
            let found = relations.iter().find(|it| it.other == to)?;
            Some(found.kind)
        };
        seen(task, other).or_else(|| seen(other, task).map(RelationKind::opposite))
    }

    fn relate(&mut self, task: wire::TaskId, other: wire::TaskId, kind: Option<RelationKind>) {
        let is_private = |id: wire::TaskId| {
            let task = self.tasks.get(&id.into())?;
            Some(self.is_private(task.project))
        };
        let (one, two) = (is_private(task), is_private(other));
        if task == other || one.is_none() || one != two {
            return;
        }
        if kind.is_some_and(|kind| self.closes_circle(task, other, kind)) {
            return;
        }
        for (one, two, kind) in [
            (task, other, kind),
            (other, task, kind.map(RelationKind::opposite)),
        ] {
            let project = self.tasks.get(&two.into()).map(|it| it.project);
            let Some((task, project)) = self.task_mut(one.into()).zip(project) else {
                continue;
            };
            let relations = &mut task.details.relations;
            relations.retain(|it| it.other != two);
            relations.extend(kind.map(|kind| wire::Relation {
                other: two,
                project,
                kind,
            }));
        }
    }

    /// Whether two tasks would end up waiting for each other.
    fn closes_circle(&self, task: wire::TaskId, other: wire::TaskId, kind: RelationKind) -> bool {
        let (waiting, blocker) = match kind {
            RelationKind::BlockedBy => (task, other),
            RelationKind::Blocks => (other, task),
            RelationKind::Related | RelationKind::Unknown => return false,
        };
        let mut seen = vec![blocker];
        let mut next = 0;
        while let Some(&id) = seen.get(next) {
            next += 1;
            let Some(task) = self.tasks.get(&id.into()) else {
                continue;
            };
            for relation in &task.details.relations {
                let is_same = id == blocker && relation.other == waiting;
                if relation.kind != RelationKind::BlockedBy || is_same {
                    continue;
                }
                if relation.other == waiting {
                    return true;
                }
                if !seen.contains(&relation.other) {
                    seen.push(relation.other);
                }
            }
        }
        false
    }

    /// Lets go of relations between a private task and one that is not, and
    /// tells the others where this task is by now.
    fn part_relations(&mut self, id: TaskId) {
        let Some((wire_id, project, relations)) = self
            .tasks
            .get(&id)
            .map(|it| (it.id, it.project, it.details.relations.clone()))
        else {
            return;
        };
        let is_private = self.is_private(project);
        for relation in relations {
            let other = self.tasks.get(&relation.other.into());
            let place = other.map_or(relation.project, |it| it.project);
            let may_meet = self.is_private(place) == is_private;
            if let Some(task) = self.task_mut(id).filter(|_| !may_meet) {
                task.details
                    .relations
                    .retain(|it| it.other != relation.other);
            }
            if let Some(other) = self.task_mut(relation.other.into()) {
                let relations = &mut other.details.relations;
                if may_meet {
                    for it in relations.iter_mut().filter(|it| it.other == wire_id) {
                        it.project = project;
                    }
                } else {
                    relations.retain(|it| it.other != wire_id);
                }
            }
        }
    }

    /// Brings a task that returns in line with what was decided meanwhile.
    pub(super) fn settle_details(&mut self, id: TaskId) {
        let Some(task) = self.tasks.get(&id) else {
            return;
        };
        let (wire_id, project, whole) = (task.id, task.project, task.details.whole);
        if self.stage(task.stage).is_none() {
            // Its own was deleted, and its kind is all that is known of it.
            let kind = self.status(task);
            if let Some(stage) = self.stage_for(project, kind)
                && let Some(task) = self.task_mut(id)
            {
                task.stage = stage;
            }
        }
        let above = whole.and_then(|whole| self.tasks.get(&whole.into()));
        let is_part = above.is_some_and(|it| {
            let whole = it.details.whole;
            whole.is_some_and(|whole| self.tasks.contains_key(&whole.into()))
        });
        let has_left = above.is_some_and(|it| it.project != project);
        if (is_part || has_left || whole.is_some() && !self.parts_of(id).is_empty())
            && let Some(task) = self.task_mut(id)
        {
            task.details.whole = None;
        }
        let relations = match self.task_mut(id) {
            Some(task) => std::mem::take(&mut task.details.relations),
            None => return,
        };
        for relation in relations {
            let is_known = self.projects.contains_key(&relation.project.into());
            if self.tasks.contains_key(&relation.other.into()) {
                self.relate(wire_id, relation.other, Some(relation.kind));
            } else if let Some(task) = self.task_mut(id).filter(|_| is_known) {
                task.details.relations.push(relation);
            }
        }
        self.part_relations(id);
    }
}

fn option_of(new: &wire::NewOption) -> wire::FieldOption {
    wire::FieldOption {
        id: new.id,
        name: new.name.clone(),
        color: new.color,
    }
}

fn step_of(new: &wire::NewStep) -> wire::Step {
    wire::Step {
        id: new.id,
        text: new.text.clone(),
        is_done: false,
        owner: new.owner,
        due: new.due,
    }
}
