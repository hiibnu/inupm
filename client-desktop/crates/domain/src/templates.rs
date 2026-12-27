//! Work that people plan the same way again and again: one task with its steps
//! and parts, or everything that a project starts with.

use crate::{clock::MOST_DAYS, codec::stored};
use std::sync::Arc;

use crate::{
    ChangeKind, Due, FieldId, FieldValue, MemberId, Moment, NameProblem, Priority, ProjectId,
    Repeat, SetupChange, Step, TagId, Task, TaskDraft, TaskId, TaskStatus, TemplateId, Workspace,
    setup::{Entry, check_free_name, numbered_name},
};

/// In characters.
const LONGEST_NAME: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub id: TemplateId,
    pub project: ProjectId,
    pub name: Arc<str>,
    /// Every whole comes before its parts.
    pub(crate) plans: Vec<TaskPlan>,
    pub(crate) is_gone: bool,
}

/// A task that does not exist yet. Its days count from the day it is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TaskPlan {
    pub(crate) title: Arc<str>,
    pub(crate) description: Arc<str>,
    pub(crate) priority: Priority,
    pub(crate) owner: MemberId,
    pub(crate) helpers: Vec<MemberId>,
    pub(crate) start: Option<u32>,
    pub(crate) due: Option<PlannedDue>,
    pub(crate) tags: Vec<TagId>,
    pub(crate) fields: Vec<(FieldId, FieldValue)>,
    pub(crate) steps: Vec<(Step, Option<PlannedDue>)>,
    pub(crate) repeat: Option<Repeat>,
    /// The place of the whole that it is part of.
    pub(crate) whole: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlannedDue {
    pub(crate) after: u32,
    pub(crate) time: Option<(u32, u32)>,
}

impl PlannedDue {
    fn of(due: Due, first: u32) -> Self {
        Self {
            after: due.day().saturating_sub(first),
            time: due.time(),
        }
    }

    fn from(self, first: u32) -> Due {
        Due::on(first + self.after).with_time(self.time)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TemplateTrait {
    Name(Arc<str>),
    IsGone(bool),
}

impl Entry for Template {
    type Id = TemplateId;
    type Trait = TemplateTrait;

    fn id(&self) -> TemplateId {
        self.id
    }

    fn aspect(of: &TemplateTrait) -> u64 {
        match of {
            TemplateTrait::Name(_) => 0,
            TemplateTrait::IsGone(_) => 1,
        }
    }

    fn swap(&mut self, to: TemplateTrait) -> Option<TemplateTrait> {
        Some(match to {
            TemplateTrait::Name(to) => TemplateTrait::Name(std::mem::replace(&mut self.name, to)),
            TemplateTrait::IsGone(to) => {
                TemplateTrait::IsGone(std::mem::replace(&mut self.is_gone, to))
            }
        })
    }
}

impl Template {
    /// How many tasks it makes, without their parts.
    pub fn tasks(&self) -> usize {
        self.plans
            .iter()
            .filter(|plan| plan.whole.is_none())
            .count()
    }

    pub fn parts(&self) -> usize {
        self.plans.len() - self.tasks()
    }

    pub fn steps(&self) -> usize {
        self.plans.iter().map(|plan| plan.steps.len()).sum()
    }

    /// Whether it makes one task, which the form can show before it exists.
    pub fn is_single(&self) -> bool {
        self.tasks() == 1
    }
}

impl TaskPlan {
    fn of(task: &Task, data: &Workspace, first: u32, whole: Option<usize>) -> Self {
        let planned = |due| PlannedDue::of(due, first);
        let new_step = |step: &Step| Step {
            is_done: false,
            due: None,
            ..step.clone()
        };
        let fields = data.fields(task.project);
        Self {
            title: task.title.clone(),
            description: task.description.clone(),
            priority: task.priority,
            owner: task.owner,
            helpers: task.helpers().collect(),
            start: task.start.map(|start| start.day().saturating_sub(first)),
            due: task.due.map(planned),
            tags: data.tags_on(task),
            fields: fields
                .filter_map(|it| Some((it.id, data.field_value(task, it.id)?.clone())))
                .collect(),
            steps: task
                .steps
                .iter()
                .map(|step| (new_step(step), step.due.map(planned)))
                .collect(),
            repeat: task.repeat(),
            whole,
        }
    }

    fn draft(&self, template: &Template, today: u32) -> TaskDraft {
        TaskDraft {
            title: self.title.to_string(),
            description: self.description.to_string(),
            priority: self.priority,
            start: self.start.map(|after| Moment::new(today + after, 0, 0)),
            due: self.due.map(|due| due.from(today)),
            tags: self.tags.clone(),
            fields: self.fields.clone(),
            repeat: self.repeat,
            ..TaskDraft::blank(template.project, self.owner)
        }
    }
}

impl Workspace {
    /// Takes over what a server has.
    pub(crate) fn follow_templates(&mut self, project: ProjectId, wanted: &[Template]) -> bool {
        let templates = &mut self.setup.templates;
        let known = templates.items.iter().filter(|it| it.project == project);
        let gone = known.filter(|it| !it.is_gone && wanted.iter().all(|other| other.id != it.id));
        let gone: Vec<_> = gone.map(|it| it.id).collect();
        let mut is_changed = !gone.is_empty();
        for template in wanted {
            if templates.get(template.id).is_none() {
                templates.items.push(template.clone());
                is_changed = true;
                continue;
            }
            let name = TemplateTrait::Name(template.name.clone());
            is_changed |= templates.follow(template.id, name);
            is_changed |= templates.follow(template.id, TemplateTrait::IsGone(false));
        }
        for id in gone {
            templates.follow(id, TemplateTrait::IsGone(true));
        }
        is_changed
    }

    /// The templates of a project, the oldest first.
    pub fn templates(&self, project: ProjectId) -> impl Iterator<Item = &Template> {
        let templates = self.setup.templates.items.iter();
        templates.filter(move |it| it.project == project && !it.is_gone)
    }

    pub fn template(&self, id: TemplateId) -> Option<&Template> {
        let template = self.setup.templates.get(id)?;
        (!template.is_gone && self.project(template.project).is_some()).then_some(template)
    }

    pub fn check_template_name(
        &self,
        project: ProjectId,
        typed: &str,
        except: Option<TemplateId>,
    ) -> Result<String, NameProblem> {
        self.check_set_up_in(project)?;
        let others = self.templates(project).filter(|it| Some(it.id) != except);
        check_free_name(typed, LONGEST_NAME, others.map(|it| &*it.name))
    }

    /// Keeps a task with its steps and parts as a template of its project.
    pub fn save_task_as_template(
        &mut self,
        id: TaskId,
        typed: &str,
    ) -> Result<Option<TemplateId>, NameProblem> {
        let Some(project) = self.task(id).map(|task| task.project) else {
            return Ok(None);
        };
        self.save_template(project, &[id], typed)
    }

    /// The tasks that a template of a whole project would hold: what is not
    /// finished yet.
    pub fn open_tasks(&self, project: ProjectId) -> Vec<TaskId> {
        self.tasks()
            .filter(|task| task.project == project && task.status != TaskStatus::Done)
            .filter(|task| self.parent_of(task.id).is_none())
            .map(|task| task.id)
            .collect()
    }

    /// Keeps the open tasks of a project as one template.
    pub fn save_project_as_template(
        &mut self,
        project: ProjectId,
        typed: &str,
    ) -> Result<Option<TemplateId>, NameProblem> {
        let tasks = self.open_tasks(project);
        self.save_template(project, &tasks, typed)
    }

    fn save_template(
        &mut self,
        project: ProjectId,
        wholes: &[TaskId],
        typed: &str,
    ) -> Result<Option<TemplateId>, NameProblem> {
        let name = self.check_template_name(project, typed, None)?.into();
        let wholes: Vec<&Task> = wholes.iter().filter_map(|id| self.task(*id)).collect();
        // The plan begins where the earliest of its tasks did.
        let begin = |task: &&Task| {
            let made = task.history.first().map(|made| made.at.day());
            let begin = task.start.map(Moment::day).or(made)?;
            Some(task.due.map_or(begin, |due| begin.min(due.day())))
        };
        let Some(first) = wholes.iter().filter_map(begin).min() else {
            return Ok(None);
        };
        let mut plans = Vec::new();
        for task in wholes {
            let whole = plans.len();
            plans.push(TaskPlan::of(task, self, first, None));
            let parts = self.subtasks(task.id);
            plans.extend(parts.map(|part| TaskPlan::of(part, self, first, Some(whole))));
        }
        let id = self.mint_id();
        let id = TemplateId(id.unwrap_or_else(|| self.setup.templates.next_id()));
        self.setup.templates.items.push(Template {
            id,
            project,
            name,
            plans,
            is_gone: false,
        });
        Ok(Some(id))
    }

    pub fn rename_template(
        &mut self,
        id: TemplateId,
        typed: &str,
    ) -> Result<Option<SetupChange>, NameProblem> {
        let Some(project) = self.template(id).map(|template| template.project) else {
            return Ok(None);
        };
        let name = self.check_template_name(project, typed, Some(id))?;
        let to = TemplateTrait::Name(name.into());
        let ticket = self.setup.templates.change(id, to);
        Ok(ticket.map(SetupChange::Template))
    }

    pub(crate) fn undo_template(&mut self, ticket: usize) -> bool {
        let Some(id) = self.setup.templates.undo(ticket) else {
            return false;
        };
        let Some(template) = self.template(id) else {
            return true;
        };
        let others = self
            .templates(template.project)
            .filter(|other| other.id != id);
        let others: Vec<_> = others.map(|other| other.name.to_string()).collect();
        if let Some(name) = numbered_name(&template.name, LONGEST_NAME, &others) {
            self.setup.templates.change(id, TemplateTrait::Name(name));
        }
        true
    }

    pub fn delete_template(&mut self, id: TemplateId) -> Option<SetupChange> {
        self.check_set_up_in(self.template(id)?.project).ok()?;
        let ticket = self
            .setup
            .templates
            .change(id, TemplateTrait::IsGone(true))?;
        Some(SetupChange::Template(ticket))
    }

    /// What a template says about its first task. Creating it also adds the
    /// steps, the helpers, and the parts.
    pub fn draft_from(&self, id: TemplateId) -> Option<TaskDraft> {
        let template = self.template(id)?;
        let first = template.plans.first()?;
        Some(TaskDraft {
            template: Some(id),
            ..first.draft(template, self.now().day())
        })
    }

    /// Makes every task of a template. Returns the tasks, then their parts.
    pub fn use_template(&mut self, id: TemplateId) -> Vec<TaskId> {
        let Some(template) = self.template(id).cloned() else {
            return Vec::new();
        };
        let today = self.now().day();
        let (mut made, mut parts) = (Vec::new(), Vec::new());
        for (ix, plan) in template.plans.iter().enumerate() {
            if plan.whole.is_some() {
                continue;
            }
            let Some(task) = self.create_task(&plan.draft(&template, today)) else {
                continue;
            };
            if let Some(last) = parts.last().or(made.last()) {
                self.put_after(task, *last);
            }
            parts.extend(self.fill_from(task, &template, ix));
            made.push(task);
        }
        made.append(&mut parts);
        made
    }

    /// Adds what a draft does not hold to a task that was just made.
    pub(crate) fn fill_from_template(&mut self, id: TaskId, template: TemplateId) {
        if let Some(template) = self.template(template).cloned() {
            self.fill_from(id, &template, 0);
        }
    }

    /// Returns the parts that it made.
    fn fill_from(&mut self, id: TaskId, template: &Template, ix: usize) -> Vec<TaskId> {
        let today = self.now().day();
        self.add_planned(id, template, &template.plans[ix]);
        let mut parts = Vec::new();
        for plan in template.plans.iter().filter(|plan| plan.whole == Some(ix)) {
            let mut draft = plan.draft(template, today);
            let Some(project) = self.task(id).map(|task| task.project) else {
                break;
            };
            draft.project = project;
            let Some(part) = self.create_task(&draft) else {
                continue;
            };
            self.put_after(part, parts.last().copied().unwrap_or(id));
            self.adopt(id, part);
            self.add_planned(part, template, plan);
            parts.push(part);
        }
        parts
    }

    /// Adds the steps and the helpers, and says where the task comes from.
    fn add_planned(&mut self, id: TaskId, template: &Template, plan: &TaskPlan) {
        let today = self.now().day();
        let can_help = |person: &MemberId| self.can_work_on(id, *person);
        let helpers: Vec<_> = plan.helpers.iter().copied().filter(can_help).collect();
        let steps: Vec<_> = plan
            .steps
            .iter()
            .map(|(step, due)| Step {
                id: self.next_step_id(),
                due: due.map(|due| due.from(today)),
                owner: step.owner.filter(|owner| self.can_work_on(id, *owner)),
                ..step.clone()
            })
            .collect();
        let Some(task) = self.tasks.get_mut(id) else {
            return;
        };
        (task.steps, task.helpers) = (steps, helpers);
        for change in &mut task.history {
            change.what = ChangeKind::FromTemplate(template.name.clone());
        }
    }
}

stored! {
    struct Template { id, project, name, plans, is_gone }
    struct TaskPlan {
        title, description, priority, owner, helpers, start, due, tags, fields, steps, repeat,
        whole,
    } if (|it| it.start.is_none_or(|after| after < MOST_DAYS))
    struct PlannedDue { after, time } if (|it| it.after < MOST_DAYS && it.time.is_none_or(|(hour, minute)| hour < 24 && minute < 60))
}

stored! {
    enum TemplateTrait { Name(it), IsGone(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mock, mock::TODAY};

    const PROJECT: ProjectId = ProjectId(1);
    /// Made eight days ago and due today, with four steps and three parts.
    const TASK: TaskId = TaskId(214);

    fn save(workspace: &mut Workspace) -> TemplateId {
        let id = workspace.save_task_as_template(TASK, "Fitur gudang");
        id.expect("a free name").expect("it exists")
    }

    #[test]
    fn a_task_from_a_template_has_the_whole_plan() {
        let mut workspace = mock::workspace();
        let id = save(&mut workspace);
        let template = workspace.template(id).expect("it exists");
        assert_eq!(
            (template.tasks(), template.parts(), template.steps()),
            (1, 3, 4)
        );
        assert!(template.is_single());

        let mut draft = workspace.draft_from(id).expect("it exists");
        // It takes as many days as the first time.
        assert_eq!(draft.due.map(Due::day), Some(TODAY + 8));
        draft.title = "Lain".into();
        let made = workspace.create_task(&draft).expect("a title");
        let [old, new] = [TASK, made].map(|id| workspace.task(id).expect("it exists"));
        assert_eq!(&*new.title, "Lain");
        assert_eq!(new.description, old.description);
        assert_eq!(new.steps.len(), old.steps.len());
        assert!(new.steps.iter().all(|step| !step.is_done));
        assert_ne!(new.steps[0].id, old.steps[0].id);
        assert_eq!(new.steps[2].due.map(Due::day), Some(TODAY + 9));
        assert!(new.helpers().eq(old.helpers()));
        assert_eq!(new.status, TaskStatus::NotStarted);
        assert_eq!(
            new.history[0].what,
            ChangeKind::FromTemplate("Fitur gudang".into())
        );
        assert_eq!(workspace.subtasks(made).count(), 3);
    }

    #[test]
    fn a_template_does_not_follow_its_task() {
        let mut workspace = mock::workspace();
        let id = save(&mut workspace);
        workspace.rename_task(TASK, "Berubah");
        assert!(workspace.delete_task(TASK).is_some());
        let draft = workspace.draft_from(id).expect("it is still there");
        assert_ne!(draft.title, "Berubah");
        assert!(workspace.create_task(&draft).is_some());
    }

    #[test]
    fn a_project_makes_all_its_open_tasks_again() {
        let mut workspace = mock::workspace();
        let id = workspace.save_project_as_template(PROJECT, "Peluncuran");
        let id = id.expect("a free name").expect("open tasks");
        let template = workspace.template(id).expect("it exists");
        let (wholes, parts) = (template.tasks(), template.parts());
        assert_eq!(wholes, workspace.open_tasks(PROJECT).len());
        assert!(!template.is_single());

        let before = workspace.tasks().count();
        let made = workspace.use_template(id);
        assert_eq!(made.len(), wholes + parts);
        assert_eq!(workspace.tasks().count(), before + made.len());
        let first = workspace.tasks().next().expect("a task");
        assert_eq!(first.id, made[0]);
        for (new, old) in made.iter().zip(workspace.open_tasks(PROJECT)) {
            assert!(workspace.task(*new).is_some() && workspace.task(old).is_some());
        }
        // Everything can go again.
        for task in made {
            assert!(workspace.delete_task(task).is_some());
        }
        assert_eq!(workspace.tasks().count(), before);
    }

    #[test]
    fn templates_have_names_and_come_back() {
        let mut workspace = mock::workspace();
        let id = save(&mut workspace);
        let again = workspace.save_task_as_template(TASK, "fitur GUDANG");
        assert_eq!(again, Err(NameProblem::Taken));
        assert_eq!(
            workspace.save_task_as_template(TaskId(99_999), "Lain"),
            Ok(None)
        );
        let renamed = workspace.rename_template(id, "Fitur").expect("free");
        let deleted = workspace.delete_template(id).expect("it exists");
        assert!(workspace.template(id).is_none());
        assert_eq!(workspace.use_template(id), []);
        assert!(workspace.undo_setup(renamed.expect("changed")));
        assert!(workspace.undo_setup(deleted));
        let name = &workspace.template(id).expect("it is back").name;
        assert_eq!(&**name, "Fitur gudang");
    }
}
