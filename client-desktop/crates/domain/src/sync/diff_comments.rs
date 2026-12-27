//! Finds what this person said about tasks, and which files and templates came
//! or went.

use inupm_protocol as wire;
use wire::{Command, files::FilePurpose, limits};

use super::{
    convert, convert_tasks, diff::Diff, diff_talk::changed_reactions, facts::Fact, uploads::Upload,
};
use crate::{Attachment, Comment, ProjectId, Task, TaskId, Workspace};

impl Diff<'_> {
    pub(super) fn comments(&mut self, screen: &Workspace) {
        let tasks = screen
            .tasks
            .iter()
            .filter(|(id, task)| !task.comments.is_empty() || self.view.comments.contains_key(id));
        // Several were said in the order of their IDs.
        let mut tasks: Vec<_> = tasks.collect();
        tasks.sort_unstable_by_key(|(id, _)| **id);
        for (id, task) in tasks {
            if self.view.tasks.contains_key(id) {
                self.comments_on(task);
            }
        }
    }

    fn comments_on(&mut self, task: &Task) {
        let Some(task_id) = task.id.on_wire() else {
            return;
        };
        let me = self.view.me;
        let lines = |diff: &Self| {
            let said = diff.view.comments.get(&task.id);
            said.map_or_default(|it| it.lines.clone())
        };
        let known = lines(self);
        let new = task
            .comments
            .iter()
            .filter(|shown| shown.author == me && known.iter().all(|it| it.id.get() != shown.id.0));
        for shown in new {
            self.new_comment(task_id, shown);
        }
        for known in lines(self) {
            let shown = task.comments.iter().find(|it| it.id.0 == known.id.get());
            let is_own = known.author.get() == me.0;
            let comment = known.id;
            let Some(shown) = shown else {
                if is_own {
                    self.push(Command::DeleteComment { comment });
                }
                continue;
            };
            if is_own {
                self.files_of_comment(task_id, shown, &known);
                let is_empty = shown.body.is_empty() && shown.files.is_empty();
                if *shown.body != *known.body && !is_empty {
                    let body = shown.body.to_string();
                    self.push(Command::EditComment { comment, body });
                }
            }
            for (emoji, is_on) in changed_reactions(&shown.reactions, &known.reactions, me) {
                self.push(Command::ReactToComment {
                    comment,
                    emoji,
                    is_on,
                });
            }
        }
    }

    fn new_comment(&mut self, task: wire::TaskId, shown: &Comment) {
        let Some(id) = shown.id.on_wire() else {
            return;
        };
        let is_known = self.view.gone_comments.contains_key(&id);
        if is_known || self.bin.comment(id).is_some() {
            self.push(Command::RestoreComment { comment: id });
            return;
        }
        let files = shown.files.iter();
        let files = files.filter_map(|it| self.bring_file(it)).collect();
        self.push(Command::AddComment(wire::NewComment {
            id,
            task,
            body: shown.body.to_string(),
            answers: shown.answers.and_then(crate::CommentId::on_wire),
            files,
        }));
    }

    /// Names a file in a command, and sends it before if only this computer
    /// has it.
    pub(super) fn bring_file(&mut self, file: &Attachment) -> Option<wire::FileId> {
        let id = file.id.on_wire()?;
        // A copy of a task has the same file as the original.
        if self.view.file(id, self.bin).is_none() {
            self.bin.put_file(convert::wire_file(file, id));
            if let Some(upload) = Upload::of(file, FilePurpose::Task) {
                self.files.insert(id, upload);
            }
        }
        Some(id)
    }

    fn files_of_comment(&mut self, task: wire::TaskId, shown: &Comment, known: &wire::Comment) {
        for file in known.files.iter().map(|it| it.id) {
            if shown.files.iter().all(|it| it.id.0 != file.get()) {
                self.push(Command::RemoveTaskFile { task, file });
            }
        }
        for file in shown.files.iter().filter_map(|it| it.id.on_wire()) {
            if known.files.iter().all(|it| it.id != file) {
                self.push(Command::RestoreTaskFile { task, file });
            }
        }
    }

    /// The files of tasks themselves.
    pub(super) fn task_files(&mut self, screen: &Workspace, unlike: &[TaskId]) {
        for id in unlike {
            let Some((known, shown)) = self.to_compare(screen, *id) else {
                continue;
            };
            let task = known.id;
            let known: Vec<_> = known.details.files.iter().map(|it| it.file.id).collect();
            if shown
                .files
                .iter()
                .map(|it| it.file.id.0)
                .eq(known.iter().map(|it| it.get()))
            {
                continue;
            }
            for file in &known {
                if shown.files.iter().all(|it| it.file.id.0 != file.get()) {
                    self.push(Command::RemoveTaskFile { task, file: *file });
                }
            }
            let mut new = Vec::new();
            for it in &shown.files {
                let Some(file) = it.file.id.on_wire().filter(|it| !known.contains(it)) else {
                    continue;
                };
                if self.bin.task_file(task, file).is_some() {
                    self.push(Command::RestoreTaskFile { task, file });
                } else if it.by == self.view.me {
                    new.extend(self.bring_file(&it.file));
                }
            }
            for files in new.chunks(limits::FILES) {
                let files = files.to_vec();
                self.push(Command::AddTaskFiles { task, files });
            }
        }
    }

    // Templates

    pub(super) fn templates(&mut self, screen: &Workspace) {
        for shown in &screen.setup.templates.items {
            let Some(id) = shown.id.on_wire() else {
                continue;
            };
            let known = self.view.templates.get(&id);
            match (known, shown.is_gone) {
                (Some(known), false) if *known.name != *shown.name => {
                    let name = shown.name.to_string();
                    self.set_fact(Fact::Template { template: id, name });
                }
                (None, false) => self.new_template(id, shown),
                // They go last.
                _ => {}
            }
        }
    }

    fn new_template(&mut self, id: wire::TemplateId, shown: &crate::Template) {
        let is_known = self.view.gone_templates.contains_key(&id);
        if is_known || self.bin.template(id).is_some() {
            self.push(Command::RestoreTemplate { template: id });
            let name = shown.name.to_string();
            self.set_fact(Fact::Template { template: id, name });
            return;
        }
        let plans = shown.plans.iter().map(convert_tasks::wire_plan);
        let plans: Option<Vec<_>> = plans.collect();
        if let (Some(project), Some(plans)) = (shown.project.on_wire(), plans) {
            self.push(Command::SaveTemplate(wire::NewTemplate {
                id,
                project,
                name: shown.name.to_string(),
                plans,
            }));
        }
    }

    pub(super) fn deleted_templates(&mut self, screen: &Workspace) {
        for shown in screen.setup.templates.items.iter().filter(|it| it.is_gone) {
            if let Some(template) = shown.id.on_wire()
                && self.view.templates.contains_key(&template)
            {
                self.push(Command::DeleteTemplate { template });
            }
        }
    }
}

/// The template of a project that a new task was made from.
pub(super) fn template_called(
    screen: &Workspace,
    project: ProjectId,
    name: &str,
) -> Option<wire::TemplateId> {
    let mut templates = screen.templates(project);
    templates.find(|it| *it.name == *name)?.id.on_wire()
}
