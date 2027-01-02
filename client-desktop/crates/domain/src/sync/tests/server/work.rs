//! Sections 31 to 34: projects, statuses, fields, and tags.

use inupm_protocol::{
    Field, FieldId, FieldKind, FieldOption, FieldTrait, FieldValue, LabelField, OptionId,
    ProjectField, RelationKind, ReplacedTag, StageField, Step, Tag, TagFate, TagId,
};

use super::*;
use crate::numbered_name;

pub(super) const TAKEN: RefusalReason = RefusalReason::Taken;
const FULL: RefusalReason = RefusalReason::Full;

#[derive(Clone, Debug)]
pub(super) struct StageRow {
    pub project: ProjectId,
    pub it: Stage,
    pub is_deleted: bool,
    pub replaced_by: Option<StageId>,
}

#[derive(Clone, Debug)]
pub(super) struct Leaver {
    pub stage: StageId,
    pub task: TaskId,
    pub into: StageId,
}

#[derive(Clone, Debug)]
pub(super) struct FieldRow {
    pub project: ProjectId,
    /// Without its options.
    pub it: Field,
    pub is_deleted: bool,
    pub options: Vec<(FieldOption, bool)>,
}

#[derive(Clone, Debug)]
pub(super) struct TagRow {
    pub it: Tag,
    pub keeper: Option<MemberId>,
}

#[derive(Clone, Debug)]
pub(super) struct StepRow {
    pub task: TaskId,
    pub it: Step,
    pub is_deleted: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct KeyRow {
    pub number: u32,
    pub left_at: u64,
    pub left: Option<StageId>,
    pub landed: Option<StageId>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Work {
    pub is_on: bool,
    /// The order of the list is that of each project.
    pub stages: Vec<StageRow>,
    pub leavers: Vec<Leaver>,
    pub fields: Vec<FieldRow>,
    pub values: BTreeMap<(TaskId, FieldId), FieldValue>,
    pub tags: BTreeMap<TagId, TagRow>,
    pub task_tags: BTreeMap<TaskId, Vec<TagId>>,
    pub helpers: BTreeMap<TaskId, Vec<MemberId>>,
    /// The order of the list is that of each task.
    pub steps: Vec<StepRow>,
    pub wholes: BTreeMap<TaskId, TaskId>,
    /// The lower ID first, and what the other one is to it.
    pub relations: BTreeMap<(TaskId, TaskId), RelationKind>,
    pub keys: BTreeMap<(TaskId, ProjectId), KeyRow>,
    pub batch: Option<CommandId>,
    pub replaced: Vec<(CommandId, ReplacedTag)>,
}

impl Work {
    pub fn begin(&mut self, batch: CommandId) {
        self.batch = Some(batch);
    }

    pub fn replaced_in(&self, batch: CommandId) -> Vec<ReplacedTag> {
        let all = self.replaced.iter().filter(|it| it.0 == batch);
        all.map(|it| it.1).collect()
    }

    /// The ID that a name in this batch stands for.
    pub fn named(&self, id: TagId) -> TagId {
        let mut all = self.replaced.iter();
        let known = all.find(|it| Some(it.0) == self.batch && it.1.from == id);
        known.map_or(id, |it| it.1.to)
    }

    pub fn meant(&self, id: TagId) -> Option<TagId> {
        let mut id = id;
        loop {
            match self.tags.get(&id)?.it.fate {
                None => return Some(id),
                Some(TagFate::MergedInto { tag }) => id = tag,
                Some(_) => return None,
            }
        }
    }

    /// What stands in for a status by now.
    pub fn living(&self, id: StageId) -> StageId {
        let mut id = id;
        while let Some(row) = self.stages.iter().find(|it| it.it.id == id) {
            match row.replaced_by {
                Some(next) if row.is_deleted => id = next,
                _ => break,
            }
        }
        id
    }

    pub fn kind(&self, id: StageId) -> StageKind {
        let row = self.stages.iter().find(|it| it.it.id == id);
        row.expect("every task has one").it.kind
    }
}

/// Whether a value changes, after the check of `only_if`.
pub(super) fn goes<T: PartialEq>(now: &T, to: &T, only_if: Option<&T>) -> bool {
    now != to && only_if.is_none_or(|it| it == now)
}

pub(super) fn name(typed: &str) -> Outcomes<String> {
    let name = limits::clean_title(typed);
    let is_fitting = !name.is_empty() && limits::fits(&name, limits::LABEL_NAME);
    is_fitting.then_some(name).ok_or(Invalid)
}

pub(super) fn is_same_name(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

pub(super) fn free(wanted: &str, others: &[String]) -> String {
    let name = numbered_name(wanted, limits::LABEL_NAME, others);
    name.map_or_else(|| wanted.to_owned(), |it| it.to_string())
}

/// Where something comes to stand in a list: behind `after`, or first among
/// those of its owner, who has them in any places.
pub(super) fn place<T>(
    list: &[T],
    after: Option<impl Fn(&T) -> bool>,
    is_own: impl Fn(&T) -> bool,
) -> usize {
    match after {
        Some(is_it) => list.iter().position(is_it).expect("it was checked") + 1,
        None => list.iter().position(is_own).unwrap_or(list.len()),
    }
}

impl Server {
    /// Lets someone be a guest who sees the shop only through a channel.
    pub fn limit_to_shop(&mut self, id: u64) {
        let (who, lunch) = (member(id), conversation(LUNCH));
        self.data.members.get_mut(&who).expect("it").access = Access::Guest;
        for chat in self.data.chats.values_mut() {
            chat.members.retain(|it| *it != who);
        }
        let chat = self.data.chats.get_mut(&lunch).expect("it");
        chat.project = Some(project(STORE));
        chat.members.push(who);
        self.data.seen.insert((lunch, who), 0);
    }

    /// Lets someone be a guest who sees no project.
    pub fn limit_to_general(&mut self, id: u64) {
        let who = member(id);
        self.data.members.get_mut(&who).expect("it").access = Access::Guest;
    }

    pub fn take_out_of_shop(&mut self, id: u64) {
        let command = Command::RemoveFromChannel {
            conversation: conversation(LUNCH),
            member: member(id),
        };
        let outcome = self.data.run(member(DEWI), &[command]);
        outcome.expect("she manages it");
    }
}

impl Data {
    pub(super) fn begin_work(&mut self) {
        self.work.is_on = true;
        for (id, (project, _)) in &self.projects {
            let rows = project.stages.iter().map(|it| StageRow {
                project: *id,
                it: it.clone(),
                is_deleted: false,
                replaced_by: None,
            });
            self.work.stages.extend(rows);
        }
    }

    pub(super) fn work(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::CreateProject(new) => self.create_project(by, new),
            Command::ChangeProject {
                project,
                to,
                only_if,
            } => self.change_project(by, *project, to, only_if.as_ref()),
            Command::SetProjectMember {
                project,
                member,
                is_in,
            } => self.set_project_member(by, *project, *member, *is_in),
            Command::AddStage(new) => self.add_stage(by, new),
            Command::ChangeStage { stage, to, only_if } => {
                self.change_stage(by, *stage, to, only_if.as_ref())
            }
            Command::PlaceStage { stage, after } => self.place_stage(by, *stage, *after),
            Command::DeleteStage { stage, into } => self.delete_stage(by, *stage, *into),
            Command::RestoreStage { stage } => self.restore_stage(by, *stage),
            Command::AddField(new) => self.add_field(by, new),
            Command::ChangeField { field, to, only_if } => {
                self.change_field(by, *field, to, only_if.as_ref())
            }
            Command::PlaceField { field, after } => self.place_field(by, *field, *after),
            Command::DeleteField { field } => self.set_field(by, *field, true),
            Command::RestoreField { field } => self.set_field(by, *field, false),
            Command::AddOption { field, option } => self.add_option(by, *field, option),
            Command::ChangeOption {
                option,
                to,
                only_if,
            } => self.change_option(by, *option, to, only_if.as_ref()),
            Command::DeleteOption { option } => self.set_option(by, *option, true),
            Command::RestoreOption { option } => self.set_option(by, *option, false),
            Command::CreateTag {
                id,
                name,
                color,
                private_in,
            } => self.create_tag(by, *id, name, *color, *private_in),
            Command::ChangeTag { tag, to, only_if } => {
                self.change_tag(by, *tag, to, only_if.as_ref())
            }
            Command::MergeTag { tag, into } => self.merge_tag(by, *tag, *into),
            Command::DeleteTag { tag } => self.delete_tag(by, *tag),
            Command::RestoreTag { tag, from } => self.restore_tag(by, *tag, *from),
            command => self.parts(by, command),
        }
    }

    // Projects

    pub(super) fn can_set_up(&self, by: MemberId, id: ProjectId) -> Outcomes {
        self.can_work(by, id).map(|_| ())
    }

    pub(super) fn note_project(&mut self, id: ProjectId) {
        let stages = self.work.stages.iter();
        let stages = stages.filter(|it| it.project == id && !it.is_deleted);
        let stages = stages.map(|it| it.it.clone()).collect();
        let fields = self.work.fields.iter();
        let fields = fields.filter(|it| it.project == id && !it.is_deleted);
        let fields = fields.map(|row| {
            let options = row.options.iter().filter(|it| !it.1);
            Field {
                options: options.map(|it| it.0.clone()).collect(),
                ..row.it.clone()
            }
        });
        let fields = fields.collect();
        let project = &mut self.projects.get_mut(&id).expect("it").0;
        (project.stages, project.fields) = (stages, fields);
        let scope = Some(Scope::Project { id });
        self.note(RecordKey::Project { id }, scope, scope);
    }

    fn project_name(&self, typed: &str, except: Option<ProjectId>) -> Outcomes<String> {
        let name = limits::clean_title(typed);
        if name.is_empty() || !limits::fits(&name, limits::PROJECT_NAME) {
            return Err(Invalid);
        }
        let mut shared = self.projects.values().filter(|it| it.1.is_none());
        let is_taken = shared.any(|it| Some(it.0.id) != except && is_same_name(&it.0.name, &name));
        if is_taken { Err(TAKEN) } else { Ok(name) }
    }

    fn create_project(&mut self, by: MemberId, new: &wire::NewProject) -> Outcomes {
        let is_prefix = (2..=5).contains(&new.prefix.len())
            && new.prefix.chars().all(|it| it.is_ascii_uppercase());
        if !is_prefix {
            return Err(Invalid);
        }
        let name = self.project_name(&new.name, None);
        if name == Err(Invalid) {
            return Err(Invalid);
        }
        if self.is_guest(by) || self.projects.contains_key(&new.id) {
            return Err(Unavailable);
        }
        let name = name?;
        let mut all = self.projects.values();
        if all.any(|it| it.0.prefix == new.prefix) {
            return Err(TAKEN);
        }
        self.add_project(new.id.get(), &name, &new.prefix, None);
        let rows = self.projects[&new.id].0.stages.iter().map(|it| StageRow {
            project: new.id,
            it: it.clone(),
            is_deleted: false,
            replaced_by: None,
        });
        let rows: Vec<_> = rows.collect();
        self.work.stages.extend(rows);
        self.note_project(new.id);
        Ok(())
    }

    fn change_project(
        &mut self,
        by: MemberId,
        id: ProjectId,
        to: &ProjectField,
        only_if: Option<&ProjectField>,
    ) -> Outcomes {
        if only_if.is_some_and(|it| !it.is_same_field(to)) {
            return Err(Invalid);
        }
        let (project, keeper) = self.projects.get(&id).ok_or(Unavailable)?;
        let is_seen = self.sees(by, Scope::Project { id });
        if keeper.is_some() || self.is_guest(by) || !is_seen {
            return Err(Unavailable);
        }
        let (now, to) = match to {
            ProjectField::Name { value } => {
                if project.is_archived {
                    return Err(Unavailable);
                }
                let value = self.project_name(value, Some(id))?;
                let now = project.name.clone();
                (
                    ProjectField::Name { value: now },
                    ProjectField::Name { value },
                )
            }
            ProjectField::Archived { .. } => {
                let is_archived = project.is_archived;
                (ProjectField::Archived { is_archived }, to.clone())
            }
            ProjectField::Unknown => return Err(Unsupported),
            _ if project.is_archived => return Err(Unavailable),
            ProjectField::Restricted { .. } => {
                let is_restricted = project.is_restricted;
                (ProjectField::Restricted { is_restricted }, to.clone())
            }
            fact => (project.facts.now(fact).expect("a fact"), to.clone()),
        };
        if !goes(&now, &to, only_if) {
            return Ok(());
        }
        let mut open = self.projects.values();
        let has_other = open.any(|it| it.0.id != id && it.1.is_none() && !it.0.is_archived);
        let is_member = self.members[&by].access == Access::Member;
        let project = &mut self.projects.get_mut(&id).expect("it").0;
        match to {
            ProjectField::Name { value } => project.name = value,
            ProjectField::Archived { is_archived } => {
                if is_archived && !has_other {
                    return Err(Unavailable);
                }
                project.is_archived = is_archived;
            }
            ProjectField::Restricted { is_restricted } => {
                project.is_restricted = is_restricted;
                if is_restricted && is_member && !project.members.contains(&by) {
                    project.members.push(by);
                }
                self.note_named(id);
            }
            fact => project.facts.take(&fact),
        }
        self.note_project(id);
        Ok(())
    }

    fn set_project_member(
        &mut self,
        by: MemberId,
        id: ProjectId,
        member: MemberId,
        is_in: bool,
    ) -> Outcomes {
        let is_active = self.members.get(&member).is_some_and(|it| it.is_active);
        if self.can_work(by, id)?.is_private || is_in && !is_active {
            return Err(Unavailable);
        }
        let members = &mut self.projects.get_mut(&id).expect("it").0.members;
        if members.contains(&member) == is_in {
            return Ok(());
        }
        members.retain(|it| *it != member);
        members.extend(is_in.then_some(member));
        self.note_project(id);
        self.note_named(id);
        Ok(())
    }

    /// What names a project that others begin or stop to see.
    fn note_named(&mut self, id: ProjectId) {
        let chats = self.chats.values().filter(|it| it.project == Some(id));
        for chat in chats.map(|it| it.id).collect::<Vec<_>>() {
            self.note_chat(chat);
        }
        let is_there = |task: &TaskId| self.tasks[task].it.project == id;
        let pairs = self.work.relations.keys();
        let pairs = pairs.filter(|(one, other)| is_there(one) != is_there(other));
        let related = pairs.map(|(one, other)| if is_there(one) { *other } else { *one });
        for task in related.collect::<Vec<_>>() {
            self.touch(task);
        }
    }

    // Statuses

    fn stage_names(&self, project: ProjectId, except: Option<StageId>) -> Vec<String> {
        let rows = self.work.stages.iter();
        let rows = rows.filter(|it| it.project == project && !it.is_deleted);
        let rows = rows.filter(|it| Some(it.it.id) != except);
        rows.filter_map(|it| it.it.name.clone()).collect()
    }

    /// Its place in the list, for whoever may set it up.
    fn stage_row(&self, by: MemberId, id: StageId, is_deleted: bool) -> Outcomes<usize> {
        let mut rows = self.work.stages.iter();
        let ix = rows.position(|it| it.it.id == id).ok_or(Unavailable)?;
        let row = &self.work.stages[ix];
        self.can_set_up(by, row.project)?;
        let is_so = row.is_deleted == is_deleted;
        is_so.then_some(ix).ok_or(Unavailable)
    }

    fn add_stage(&mut self, by: MemberId, new: &wire::NewStage) -> Outcomes {
        let name = name(&new.name)?;
        if new.kind == StageKind::Unknown {
            return Err(Unsupported);
        }
        self.can_set_up(by, new.project)?;
        let is_known = self.work.stages.iter().any(|it| it.it.id == new.id);
        let is_neighbour = |after: StageId| {
            let mut rows = self.work.stages.iter();
            rows.any(|it| it.it.id == after && it.project == new.project && !it.is_deleted)
        };
        if is_known || !new.after.is_none_or(is_neighbour) {
            return Err(Unavailable);
        }
        let names = self.stage_names(new.project, None);
        if names.iter().any(|it| is_same_name(it, &name)) {
            return Err(TAKEN);
        }
        if self.projects[&new.project].0.stages.len() >= limits::STAGES {
            return Err(FULL);
        }
        let row = StageRow {
            project: new.project,
            it: Stage {
                id: new.id,
                kind: new.kind,
                name: Some(name),
                color: new.color,
            },
            is_deleted: false,
            replaced_by: None,
        };
        let after = new.after.map(|id| move |it: &StageRow| it.it.id == id);
        let ix = place(&self.work.stages, after, |it| it.project == new.project);
        self.work.stages.insert(ix, row);
        self.note_project(new.project);
        Ok(())
    }

    fn change_stage(
        &mut self,
        by: MemberId,
        id: StageId,
        to: &StageField,
        only_if: Option<&StageField>,
    ) -> Outcomes {
        if only_if.is_some_and(|it| !it.is_same_field(to)) {
            return Err(Invalid);
        }
        let to = match to {
            StageField::Name { value: Some(value) } => StageField::Name {
                value: Some(name(value)?),
            },
            StageField::Unknown => return Err(Unsupported),
            to => to.clone(),
        };
        let ix = self.stage_row(by, id, false)?;
        let row = &self.work.stages[ix];
        let project = row.project;
        let now = match &to {
            StageField::Name { value } => {
                let others = self.stage_names(project, Some(id));
                let is_taken = |it: &String| others.iter().any(|other| is_same_name(other, it));
                if value.as_ref().is_some_and(is_taken) {
                    return Err(TAKEN);
                }
                StageField::Name {
                    value: row.it.name.clone(),
                }
            }
            _ => StageField::Color {
                value: row.it.color,
            },
        };
        if goes(&now, &to, only_if) {
            let row = &mut self.work.stages[ix].it;
            match to {
                StageField::Name { value } => row.name = value,
                StageField::Color { value } => row.color = value,
                StageField::Unknown => {}
            }
            self.note_project(project);
        }
        Ok(())
    }

    fn place_stage(&mut self, by: MemberId, id: StageId, after: Option<StageId>) -> Outcomes {
        if after == Some(id) {
            return Err(Invalid);
        }
        let ix = self.stage_row(by, id, false)?;
        let project = self.work.stages[ix].project;
        if let Some(after) = after {
            let other = self.stage_row(by, after, false)?;
            if self.work.stages[other].project != project {
                return Err(Unavailable);
            }
        }
        let row = self.work.stages.remove(ix);
        let after = after.map(|id| move |it: &StageRow| it.it.id == id);
        let to = place(&self.work.stages, after, |it| it.project == project);
        self.work.stages.insert(to, row);
        self.note_project(project);
        Ok(())
    }

    /// Puts tasks into another status without asking them.
    fn carry(&mut self, by: MemberId, tasks: &[TaskId], into: StageId) {
        for id in tasks {
            let kept = self.tasks.get_mut(id).expect("it");
            let old = kept.it.clone();
            kept.it.stage = into;
            let (task, is_deleted) = (kept.it.clone(), kept.is_deleted);
            if !is_deleted {
                self.put_task(task);
                self.follow(by, &old);
            }
        }
    }

    fn delete_stage(&mut self, by: MemberId, id: StageId, into: StageId) -> Outcomes {
        if id == into {
            return Err(Invalid);
        }
        let ix = self.stage_row(by, id, false)?;
        let other = self.stage_row(by, into, false)?;
        let (project, kind) = (self.work.stages[ix].project, self.work.stages[ix].it.kind);
        if self.work.stages[other].project != project {
            return Err(Unavailable);
        }
        let mut rows = self.work.stages.iter();
        let is_last = !rows.any(|it| {
            it.project == project && !it.is_deleted && it.it.id != id && it.it.kind == kind
        });
        if is_last && matches!(kind, StageKind::NotStarted | StageKind::Done) {
            return Err(Unavailable);
        }
        let row = &mut self.work.stages[ix];
        (row.is_deleted, row.replaced_by) = (true, Some(into));
        let tasks = self.tasks.values().filter(|it| it.it.stage == id);
        let tasks: Vec<_> = tasks.map(|it| it.it.id).collect();
        let leavers = tasks.iter().map(|task| Leaver {
            stage: id,
            task: *task,
            into,
        });
        self.work.leavers.extend(leavers);
        self.note_project(project);
        self.carry(by, &tasks, into);
        Ok(())
    }

    fn restore_stage(&mut self, by: MemberId, id: StageId) -> Outcomes {
        let ix = self.stage_row(by, id, true)?;
        let project = self.work.stages[ix].project;
        let others = self.stage_names(project, Some(id));
        let row = &mut self.work.stages[ix];
        (row.is_deleted, row.replaced_by) = (false, None);
        if let Some(name) = &mut row.it.name {
            *name = free(name, &others);
        }
        let (own, rest) = std::mem::take(&mut self.work.leavers)
            .into_iter()
            .partition::<Vec<_>, _>(|it| it.stage == id);
        self.work.leavers = rest;
        let back = own.iter();
        let back = back.filter(|it| self.tasks[&it.task].it.stage == it.into);
        let back: Vec<_> = back.map(|it| it.task).collect();
        self.note_project(project);
        self.carry(by, &back, id);
        Ok(())
    }

    // Fields

    fn field_row(&self, by: MemberId, id: FieldId, is_deleted: bool) -> Outcomes<usize> {
        let mut rows = self.work.fields.iter();
        let ix = rows.position(|it| it.it.id == id).ok_or(Unavailable)?;
        let row = &self.work.fields[ix];
        self.can_set_up(by, row.project)?;
        let is_so = row.is_deleted == is_deleted;
        is_so.then_some(ix).ok_or(Unavailable)
    }

    fn field_names(&self, project: ProjectId, except: Option<FieldId>) -> Vec<String> {
        let rows = self.work.fields.iter();
        let rows = rows.filter(|it| it.project == project && !it.is_deleted);
        let rows = rows.filter(|it| Some(it.it.id) != except);
        rows.map(|it| it.it.name.clone()).collect()
    }

    fn knows_option(&self, id: OptionId) -> bool {
        let mut options = self.work.fields.iter().flat_map(|it| &it.options);
        options.any(|it| it.0.id == id)
    }

    fn add_field(&mut self, by: MemberId, new: &wire::NewField) -> Outcomes {
        let field_name = name(&new.name)?;
        if new.kind == FieldKind::Unknown {
            return Err(Unsupported);
        }
        if new.kind != FieldKind::Choice && !new.options.is_empty() {
            return Err(Invalid);
        }
        let mut options: Vec<(FieldOption, bool)> = Vec::new();
        let mut is_double = false;
        for option in &new.options {
            let name = name(&option.name)?;
            is_double |= options.iter().any(|it| is_same_name(&it.0.name, &name));
            let (id, color) = (option.id, option.color);
            options.push((FieldOption { id, name, color }, false));
        }
        self.can_set_up(by, new.project)?;
        let is_known = self.work.fields.iter().any(|it| it.it.id == new.id);
        if is_known || options.iter().any(|it| self.knows_option(it.0.id)) {
            return Err(Unavailable);
        }
        let others = self.field_names(new.project, None);
        if is_double || others.iter().any(|it| is_same_name(it, &field_name)) {
            return Err(TAKEN);
        }
        self.work.fields.push(FieldRow {
            project: new.project,
            it: Field {
                id: new.id,
                name: field_name,
                kind: new.kind,
                is_shown: new.is_shown,
                options: Vec::new(),
            },
            is_deleted: false,
            options,
        });
        self.note_project(new.project);
        Ok(())
    }

    fn change_field(
        &mut self,
        by: MemberId,
        id: FieldId,
        to: &FieldTrait,
        only_if: Option<&FieldTrait>,
    ) -> Outcomes {
        if only_if.is_some_and(|it| !it.is_same_field(to)) {
            return Err(Invalid);
        }
        let to = match to {
            FieldTrait::Name { value } => FieldTrait::Name {
                value: name(value)?,
            },
            FieldTrait::Unknown => return Err(Unsupported),
            FieldTrait::Shown { .. } => to.clone(),
        };
        let ix = self.field_row(by, id, false)?;
        let project = self.work.fields[ix].project;
        let now = match &to {
            FieldTrait::Name { value } => {
                let others = self.field_names(project, Some(id));
                if others.iter().any(|it| is_same_name(it, value)) {
                    return Err(TAKEN);
                }
                FieldTrait::Name {
                    value: self.work.fields[ix].it.name.clone(),
                }
            }
            _ => FieldTrait::Shown {
                is_shown: self.work.fields[ix].it.is_shown,
            },
        };
        if goes(&now, &to, only_if) {
            let field = &mut self.work.fields[ix].it;
            match to {
                FieldTrait::Name { value } => field.name = value,
                FieldTrait::Shown { is_shown } => field.is_shown = is_shown,
                FieldTrait::Unknown => {}
            }
            self.note_project(project);
        }
        Ok(())
    }

    fn place_field(&mut self, by: MemberId, id: FieldId, after: Option<FieldId>) -> Outcomes {
        if after == Some(id) {
            return Err(Invalid);
        }
        let ix = self.field_row(by, id, false)?;
        let project = self.work.fields[ix].project;
        if let Some(after) = after {
            let mut rows = self.work.fields.iter();
            if !rows.any(|it| it.it.id == after && it.project == project) {
                return Err(Unavailable);
            }
        }
        let row = self.work.fields.remove(ix);
        let after = after.map(|id| move |it: &FieldRow| it.it.id == id);
        let to = place(&self.work.fields, after, |it| it.project == project);
        self.work.fields.insert(to, row);
        self.note_project(project);
        Ok(())
    }

    fn set_field(&mut self, by: MemberId, id: FieldId, is_deleted: bool) -> Outcomes {
        let ix = self.field_row(by, id, !is_deleted)?;
        let project = self.work.fields[ix].project;
        let others = self.field_names(project, Some(id));
        let row = &mut self.work.fields[ix];
        row.is_deleted = is_deleted;
        if !is_deleted {
            row.it.name = free(&row.it.name, &others);
        }
        let tasks = self.work.values.keys().filter(|it| it.1 == id);
        let tasks: Vec<_> = tasks.map(|it| it.0).collect();
        for task in tasks {
            self.touch(task);
        }
        self.note_project(project);
        Ok(())
    }

    fn option_row(&self, by: MemberId, id: OptionId) -> Outcomes<(usize, usize)> {
        let rows = self.work.fields.iter().enumerate();
        let mut places = rows.filter_map(|(ix, row)| {
            let at = row.options.iter().position(|it| it.0.id == id)?;
            Some((ix, at))
        });
        let (ix, at) = places.next().ok_or(Unavailable)?;
        self.field_row(by, self.work.fields[ix].it.id, false)?;
        Ok((ix, at))
    }

    fn option_names(&self, ix: usize, except: Option<OptionId>) -> Vec<String> {
        let options = self.work.fields[ix].options.iter();
        let options = options.filter(|it| !it.1 && Some(it.0.id) != except);
        options.map(|it| it.0.name.clone()).collect()
    }

    fn add_option(&mut self, by: MemberId, field: FieldId, new: &wire::NewOption) -> Outcomes {
        let name = name(&new.name)?;
        let ix = self.field_row(by, field, false)?;
        if self.work.fields[ix].it.kind != FieldKind::Choice {
            return Err(Invalid);
        }
        if self.knows_option(new.id) {
            return Err(Unavailable);
        }
        let others = self.option_names(ix, None);
        if others.iter().any(|it| is_same_name(it, &name)) {
            return Err(TAKEN);
        }
        let (id, color) = (new.id, new.color);
        let option = FieldOption { id, name, color };
        self.work.fields[ix].options.push((option, false));
        self.note_project(self.work.fields[ix].project);
        Ok(())
    }

    fn change_option(
        &mut self,
        by: MemberId,
        id: OptionId,
        to: &LabelField,
        only_if: Option<&LabelField>,
    ) -> Outcomes {
        let to = label(to, only_if)?;
        let (ix, at) = self.option_row(by, id)?;
        let (option, is_deleted) = &self.work.fields[ix].options[at];
        if *is_deleted {
            return Err(Unavailable);
        }
        let now = label_now(&to, &option.name, option.color);
        if let LabelField::Name { value } = &to {
            let others = self.option_names(ix, Some(id));
            if others.iter().any(|it| is_same_name(it, value)) {
                return Err(TAKEN);
            }
        }
        if goes(&now, &to, only_if) {
            let option = &mut self.work.fields[ix].options[at].0;
            put_label(to, &mut option.name, &mut option.color);
            self.note_project(self.work.fields[ix].project);
        }
        Ok(())
    }

    fn set_option(&mut self, by: MemberId, id: OptionId, is_deleted: bool) -> Outcomes {
        let (ix, at) = self.option_row(by, id)?;
        let others = self.option_names(ix, Some(id));
        let option = &mut self.work.fields[ix].options[at];
        if option.1 == is_deleted {
            return Err(Unavailable);
        }
        option.1 = is_deleted;
        if !is_deleted {
            option.0.name = free(&option.0.name, &others);
        }
        self.note_project(self.work.fields[ix].project);
        Ok(())
    }
}

pub(super) fn label(to: &LabelField, only_if: Option<&LabelField>) -> Outcomes<LabelField> {
    if only_if.is_some_and(|it| !it.is_same_field(to)) {
        return Err(Invalid);
    }
    match to {
        LabelField::Name { value } => Ok(LabelField::Name {
            value: name(value)?,
        }),
        LabelField::Color { .. } => Ok(to.clone()),
        LabelField::Unknown => Err(Unsupported),
    }
}

pub(super) fn label_now(like: &LabelField, name: &str, color: u64) -> LabelField {
    match like {
        LabelField::Name { .. } => LabelField::Name { value: name.into() },
        _ => LabelField::Color { value: color },
    }
}

pub(super) fn put_label(to: LabelField, name: &mut String, color: &mut u64) {
    match to {
        LabelField::Name { value } => *name = value,
        LabelField::Color { value } => *color = value,
        LabelField::Unknown => {}
    }
}
