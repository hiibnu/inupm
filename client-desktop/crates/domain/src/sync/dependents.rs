//! What a refused batch about projects and tasks takes along, and what only
//! loses a word of itself.

use std::collections::{HashMap, HashSet};

use inupm_protocol as wire;
use wire::{Command, FieldValue, NewTask, TaskField, TaskId};

use super::rules::{Name, names_in};
use crate::{ProjectId, TaskStatus, stages::standard_stage};

/// Everything that was made in batches which the server did not take. None of
/// it ever left this computer.
#[derive(Default)]
pub(super) struct Work {
    /// With the one above, which takes its place in an order.
    tasks: HashMap<TaskId, Option<TaskId>>,
    steps: HashMap<wire::StepId, Option<wire::StepId>>,
    stages: HashMap<wire::StageId, Option<wire::StageId>>,
    projects: HashSet<wire::ProjectId>,
    fields: HashSet<wire::FieldId>,
    options: HashSet<wire::OptionId>,
    tags: HashSet<wire::TagId>,
    comments: HashSet<wire::CommentId>,
    templates: HashSet<wire::TemplateId>,
    sections: HashSet<wire::SectionId>,
    views: HashSet<wire::ViewId>,
    teams: HashSet<wire::TeamId>,
    rooms: HashSet<wire::RoomId>,
    approvals: HashSet<wire::ApprovalId>,
    /// Taking one back would hit an answer from another computer.
    answers: HashSet<wire::ApprovalId>,
    docs: HashSet<wire::DocId>,
    /// Documents with a text that was not taken. The next one goes on from it.
    texts: HashSet<wire::DocId>,
    doc_comments: HashSet<wire::DocCommentId>,
    goals: HashSet<wire::GoalId>,
    check_ins: HashSet<wire::CheckInId>,
    rules: HashSet<wire::RuleId>,
    /// They never arrived.
    files: HashSet<wire::FileId>,
}

impl Work {
    pub fn add(&mut self, command: &Command) {
        match command {
            Command::AddComment(new) => {
                self.comments.insert(new.id);
                self.files.extend(&new.files);
            }
            Command::AddTaskFiles { files, .. } => self.files.extend(files),
            Command::SaveTemplate(new) => _ = self.templates.insert(new.id),
            Command::CreateProject(new) => {
                self.projects.insert(new.id);
                let project = ProjectId::from(new.id);
                let stages = TaskStatus::ALL.into_iter();
                let stages = stages.filter_map(|kind| standard_stage(project, kind).on_wire());
                self.stages.extend(stages.map(|it| (it, None)));
            }
            Command::AddStage(new) => _ = self.stages.insert(new.id, new.after),
            Command::AddField(new) => {
                self.fields.insert(new.id);
                self.options.extend(new.options.iter().map(|it| it.id));
            }
            Command::AddOption { option, .. } => _ = self.options.insert(option.id),
            Command::CreateSection { id, .. } => _ = self.sections.insert(*id),
            Command::SaveView(new) => _ = self.views.insert(new.id),
            Command::CreateTeam(new) => _ = self.teams.insert(new.id),
            Command::CreateRoom { id, .. } => _ = self.rooms.insert(*id),
            Command::AskApproval(new) => _ = self.approvals.insert(new.id),
            Command::AnswerApproval { approval, .. } => _ = self.answers.insert(*approval),
            Command::TakeBackAnswer { approval } => _ = self.answers.remove(approval),
            Command::CreateDoc { id, .. } | Command::RestoreDoc { doc: id } => {
                self.docs.insert(*id);
                self.texts.insert(*id);
            }
            Command::WriteDoc { doc, .. } => _ = self.texts.insert(*doc),
            Command::CommentDoc { id, .. } | Command::RestoreDocComment { comment: id } => {
                self.doc_comments.insert(*id);
            }
            Command::CreateGoal { id, .. } | Command::RestoreGoal { goal: id } => {
                self.goals.insert(*id);
            }
            Command::CheckInGoal { id, .. } | Command::RestoreCheckIn { check_in: id } => {
                self.check_ins.insert(*id);
            }
            Command::CreateRule { id, .. } | Command::RestoreRule { rule: id } => {
                self.rules.insert(*id);
            }
            Command::CreateTag { id, .. } => _ = self.tags.insert(*id),
            Command::CreateTask(new) => self.add_task(new),
            Command::CreateTasks { tasks } => tasks.iter().for_each(|it| self.add_task(it)),
            Command::AddStep { step, after, .. } => _ = self.steps.insert(step.id, *after),
            _ => {}
        }
    }

    fn add_task(&mut self, new: &NewTask) {
        self.tasks.insert(new.id, new.after);
        let steps = new.details.steps.iter();
        self.steps.extend(steps.map(|it| (it.id, None)));
    }

    /// Whether a later command makes no sense without it.
    pub fn is_needed_by(&self, command: &Command) -> bool {
        let project = |id: &wire::ProjectId| self.projects.contains(id);
        let stage = |id: &wire::StageId| self.stages.contains_key(id);
        let field = |id: &wire::FieldId| self.fields.contains(id);
        let option = |id: &wire::OptionId| self.options.contains(id);
        let tag = |id: &wire::TagId| self.tags.contains(id);
        let task = |id: &TaskId| self.tasks.contains_key(id);
        let step = |id: &wire::StepId| self.steps.contains_key(id);
        let comment = |id: &wire::CommentId| self.comments.contains(id);
        let template = |id: &wire::TemplateId| self.templates.contains(id);
        let new_task = |new: &NewTask| {
            project(&new.project)
                || stage(&new.stage)
                || new.details.whole.is_some_and(|it| task(&it))
        };
        match command {
            Command::ChangeProject { project: id, .. }
            | Command::SetProjectMember { project: id, .. } => project(id),
            Command::AddStage(new) => project(&new.project),
            Command::ChangeStage { stage: id, .. }
            | Command::PlaceStage { stage: id, .. }
            | Command::RestoreStage { stage: id } => stage(id),
            Command::DeleteStage { stage: id, into } => stage(id) || stage(into),
            Command::AddField(new) => project(&new.project),
            Command::ChangeField { field: id, .. }
            | Command::PlaceField { field: id, .. }
            | Command::DeleteField { field: id }
            | Command::RestoreField { field: id }
            | Command::AddOption { field: id, .. } => field(id),
            Command::ChangeOption { option: id, .. }
            | Command::DeleteOption { option: id }
            | Command::RestoreOption { option: id } => option(id),
            Command::ChangeTag { tag: id, .. }
            | Command::DeleteTag { tag: id }
            | Command::RestoreTag { tag: id, .. } => tag(id),
            Command::MergeTag { tag: id, into } => tag(id) || tag(into),
            Command::CreateTask(new) => new_task(new),
            Command::CreateTasks { tasks } => tasks.iter().any(new_task),
            Command::ChangeTask {
                task: id,
                to,
                only_if,
            } => {
                let is_about = |to: &TaskField| match to {
                    TaskField::Stage { value } => stage(value),
                    TaskField::Whole { value } => value.is_some_and(|it| task(&it)),
                    _ => false,
                };
                task(id) || is_about(to) || only_if.as_ref().is_some_and(is_about)
            }
            Command::MoveTask {
                task: id, to, from, ..
            } => task(id) || project(to) || project(from),
            Command::Relate {
                task: id, other, ..
            } => task(id) || task(other),
            Command::AddTaskFiles { task: id, .. }
            | Command::PlaceTask { task: id, .. }
            | Command::DeleteTask { task: id }
            | Command::RestoreTask { task: id }
            | Command::TagTask { task: id, .. }
            | Command::SetHelper { task: id, .. }
            | Command::AddStep { task: id, .. } => task(id),
            Command::ChangeStep { step: id, .. }
            | Command::PlaceStep { step: id, .. }
            | Command::DeleteStep { step: id }
            | Command::RestoreStep { step: id } => step(id),
            Command::AddComment(new) => task(&new.task),
            Command::EditComment { comment: id, .. }
            | Command::DeleteComment { comment: id }
            | Command::RestoreComment { comment: id }
            | Command::ReactToComment { comment: id, .. } => comment(id),
            Command::RemoveTaskFile { task: id, file }
            | Command::RestoreTaskFile { task: id, file } => task(id) || self.files.contains(file),
            Command::SaveTemplate(new) => project(&new.project),
            Command::RenameTemplate { template: id, .. }
            | Command::DeleteTemplate { template: id }
            | Command::RestoreTemplate { template: id } => template(id),
            Command::LinkMessage {
                task: to, only_if, ..
            } => {
                let before = only_if.and_then(|it| it.task);
                to.is_some_and(|it| task(&it)) || before.is_some_and(|it| task(&it))
            }
            Command::SendMessage(message) => {
                message.shares.is_some_and(|it| task(&it))
                    || message.shares_doc.is_some_and(|it| self.docs.contains(&it))
            }
            command => self.is_needed_by_own(command),
        }
    }

    fn is_needed_by_own(&self, command: &Command) -> bool {
        let section = |id: &wire::SectionId| self.sections.contains(id);
        let view = |id: &wire::ViewId| self.views.contains(id);
        let team = |id: &wire::TeamId| self.teams.contains(id);
        match command {
            Command::PutInSection { section: id, .. } => id.is_some_and(|it| section(&it)),
            Command::RenameSection { section: id, .. }
            | Command::DeleteSection { section: id }
            | Command::RestoreSection { section: id }
            | Command::SortShelf {
                shelf: wire::Shelf::Section { id },
                ..
            } => section(id),
            // The others stay in the order that the server knows.
            Command::PlaceSection { section: id, after } => {
                section(id) || after.is_some_and(|it| section(&it))
            }
            Command::SaveView(new) => match new.place {
                wire::ViewPlace::Project { id } => self.projects.contains(&id),
                _ => false,
            },
            Command::RenameView { view: id, .. }
            | Command::ChangeView { view: id, .. }
            | Command::DeleteView { view: id }
            | Command::RestoreView { view: id } => view(id),
            Command::RenameTeam { team: id, .. }
            | Command::SetTeamMember { team: id, .. }
            | Command::DeleteTeam { team: id }
            | Command::RestoreTeam { team: id } => team(id),
            // A meeting in one that never was goes on without it.
            Command::RenameRoom { room, .. }
            | Command::DeleteRoom { room }
            | Command::RestoreRoom { room } => self.rooms.contains(room),
            Command::AskApproval(new) => new.task.is_some_and(|it| self.tasks.contains_key(&it)),
            Command::TakeBackAnswer { approval } => {
                self.answers.contains(approval) || self.approvals.contains(approval)
            }
            Command::AnswerApproval { approval, .. }
            | Command::WithdrawApproval { approval, .. }
            | Command::DeleteApproval { approval } => self.approvals.contains(approval),
            Command::CreateDoc {
                home: wire::DocHome::Project { project },
                ..
            } => self.projects.contains(project),
            Command::WriteDoc { doc, .. } => self.texts.contains(doc),
            Command::DeleteDoc { doc, .. }
            | Command::RestoreDoc { doc }
            | Command::CommentDoc { doc, .. } => self.docs.contains(doc),
            Command::AnswerDocComment { comment, .. }
            | Command::ResolveDocComment { comment, .. }
            | Command::DeleteDocComment { comment }
            | Command::RestoreDocComment { comment } => self.doc_comments.contains(comment),
            Command::ChangeGoal { goal, .. }
            | Command::LinkGoalTask { goal, .. }
            | Command::DeleteGoal { goal }
            | Command::RestoreGoal { goal }
            | Command::CheckInGoal { goal, .. } => self.goals.contains(goal),
            Command::DeleteCheckIn { check_in } | Command::RestoreCheckIn { check_in } => {
                self.check_ins.contains(check_in)
            }
            Command::CreateRule { .. } => self.has_named(command),
            Command::ChangeRule { rule, .. } => {
                self.rules.contains(rule) || self.has_named(command)
            }
            Command::SwitchRule { rule, .. }
            | Command::DeleteRule { rule }
            | Command::RestoreRule { rule } => self.rules.contains(rule),
            Command::SetDraft {
                place: wire::DraftPlace::Task { id },
                ..
            } => self.tasks.contains_key(id),
            _ => false,
        }
    }

    /// Whether a plan for a rule names something that was not taken. Half a
    /// plan would do something else than what someone wanted.
    fn has_named(&self, command: &Command) -> bool {
        names_in(command).into_iter().any(|name| match name {
            Name::Project(id) => self.projects.contains(&id),
            Name::Stage(id) => self.stages.contains_key(&id),
            Name::Tag(id) => self.tags.contains(&id),
            Name::Chat(_) => false,
        })
    }

    /// Takes a tag, a value, a place, or what counts towards a goal and is no more out of commands that do
    /// without it. Returns whether that changed anything.
    pub fn leave_out(&self, commands: &mut Vec<Command>) -> bool {
        let count = commands.len();
        let mut is_changed = false;
        commands.retain_mut(|command| match command {
            Command::CreateTask(new) => {
                is_changed |= self.trim(new);
                true
            }
            Command::CreateTasks { tasks } => {
                for new in tasks {
                    is_changed |= self.trim(new);
                }
                true
            }
            Command::PlaceTask { task, after } => {
                is_changed |= above(&self.tasks, after);
                *after != Some(*task)
            }
            Command::AddStep { after, .. } => {
                is_changed |= above(&self.steps, after);
                true
            }
            Command::PlaceStep { step, after } => {
                is_changed |= above(&self.steps, after);
                *after != Some(*step)
            }
            Command::AddStage(new) => {
                is_changed |= above(&self.stages, &mut new.after);
                true
            }
            Command::PlaceStage { stage, after } => {
                is_changed |= above(&self.stages, after);
                *after != Some(*stage)
            }
            Command::PlaceField { after, .. } => !after.is_some_and(|it| self.fields.contains(&it)),
            Command::TagTask { tag, before, .. } => {
                let is_gone = before.take_if(|it| self.tags.contains(it)).is_some();
                is_changed |= is_gone;
                !self.tags.contains(tag)
            }
            Command::ChangeTask {
                to: TaskField::Value { field, value },
                ..
            } => self.has_value(*field, value.as_ref()),
            Command::AddComment(new) => {
                let gone = new.answers.take_if(|it| self.comments.contains(it));
                is_changed |= gone.is_some();
                true
            }
            Command::CreateGoal { projects, .. } => {
                is_changed |= self.forget_projects(projects);
                true
            }
            Command::ChangeGoal { change, .. } => {
                let is_less = self.forget_projects(&mut change.projects)
                    | self.forget_projects(&mut change.without_projects);
                is_changed |= is_less;
                !is_less || *change != wire::GoalChange::default()
            }
            Command::LinkGoalTask { task, .. } => !self.tasks.contains_key(task),
            _ => true,
        });
        is_changed || commands.len() != count
    }

    fn forget_projects(&self, projects: &mut Vec<wire::ProjectId>) -> bool {
        let count = projects.len();
        projects.retain(|it| !self.projects.contains(it));
        projects.len() != count
    }

    fn has_value(&self, field: wire::FieldId, value: Option<&FieldValue>) -> bool {
        let is_gone = match value {
            Some(FieldValue::Choice { option }) => self.options.contains(option),
            _ => false,
        };
        !is_gone && !self.fields.contains(&field)
    }

    fn trim(&self, new: &mut NewTask) -> bool {
        let mut is_changed = above(&self.tasks, &mut new.after);
        let details = &mut new.details;
        let counts = (details.tags.len(), details.values.len());
        let files = details.files.len();
        details.files.retain(|it| !self.files.contains(it));
        is_changed |= details.files.len() != files;
        // Without it the task is a new one with the same content.
        let origin = details.origin.take_if(|it| match it {
            wire::Origin::Task { task } => self.tasks.contains_key(task),
            wire::Origin::Template { template } => self.templates.contains(template),
            wire::Origin::Unknown => false,
        });
        is_changed |= origin.is_some();
        details.tags.retain(|it| !self.tags.contains(it));
        details
            .values
            .retain(|it| self.has_value(it.field, Some(&it.value)));
        is_changed |= counts != (details.tags.len(), details.values.len());
        is_changed
    }
}

/// What stands next to something that is gone gets the place above it instead.
fn above<T: Copy + Eq + std::hash::Hash>(
    gone: &HashMap<T, Option<T>>,
    after: &mut Option<T>,
) -> bool {
    let mut is_changed = false;
    // Something only ever follows what was there before.
    while let Some(place) = after.and_then(|id| gone.get(&id)) {
        *after = *place;
        is_changed = true;
    }
    is_changed
}
