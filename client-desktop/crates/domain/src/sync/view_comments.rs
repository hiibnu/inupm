//! What commands about comments, files of tasks, and templates do in a view.

use std::{collections::HashMap, sync::Arc};

use inupm_protocol as wire;
use wire::{Command, Timestamp, limits};

use super::{
    base::Base,
    bin::{Bin, Gone},
    comments::HeldComments,
    talk::{WAITING, react},
    view::View,
};
use crate::{TaskId, numbered_name};

/// What is here of the comments on a task.
#[derive(Clone, Debug, Default)]
pub(super) struct Talk {
    /// Every living comment from here on is in `lines`. Nothing before the
    /// first page came.
    pub from: Option<u64>,
    /// In their order. Those without a position stand at the end.
    pub lines: Vec<Arc<wire::Comment>>,
    /// Earlier ones that somebody answered to.
    pub pieces: Vec<Arc<wire::Comment>>,
}

impl Talk {
    /// Also of tasks that only something in the inbox is about.
    pub fn all(base: &Base) -> HashMap<TaskId, Self> {
        let tasks = base.comments.tasks.iter();
        let tasks = tasks.map(|(id, held)| ((*id).into(), Self::of(held)));
        let mut all: HashMap<TaskId, Self> = tasks.collect();
        for comment in base.inbox.said.values() {
            let talk = all.entry(comment.task.into()).or_default();
            let mut here = talk.lines.iter().chain(&talk.pieces);
            if here.all(|it| it.id != comment.id) {
                talk.pieces.push(Arc::clone(comment));
            }
        }
        all
    }

    pub fn of(held: &HeldComments) -> Self {
        Self {
            from: held.from.map(|it| it.0),
            lines: held.all.values().cloned().collect(),
            pieces: held.pieces.values().cloned().collect(),
        }
    }
}

impl View {
    pub fn comment(&self, id: wire::CommentId) -> Option<&Arc<wire::Comment>> {
        let mut lines = self.comments.values().flat_map(|it| &it.lines);
        lines.find(|it| it.id == id)
    }

    fn comment_mut(&mut self, id: wire::CommentId) -> Option<&mut wire::Comment> {
        let talks = self.comments.values_mut();
        let mut lines = talks.flat_map(|it| it.lines.iter_mut().chain(&mut it.pieces));
        lines.find(|it| it.id == id).map(Arc::make_mut)
    }

    /// What is known of a file: it goes to the server with the queue, or it is
    /// on a task already.
    pub fn file(&self, id: wire::FileId, bin: &Bin) -> Option<wire::File> {
        let on_tasks = || {
            let files = self.tasks.values().flat_map(|it| &it.details.files);
            files.map(|it| &it.file).find(|it| it.id == id)
        };
        bin.file(id).or_else(on_tasks).cloned()
    }

    /// Tells whether the command is one of these at all.
    pub(super) fn apply_comments(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        match command {
            Command::AddComment(new) => self.add_comment(new, made, bin),
            Command::EditComment { comment, body } => {
                if let Some(it) = self.comment_mut(*comment).filter(|it| it.body != *body) {
                    it.body.clone_from(body);
                    it.is_edited = true;
                }
            }
            Command::DeleteComment { comment } => {
                let held = self.comments.values_mut().find_map(|said| {
                    let ix = said.lines.iter().position(|it| it.id == *comment)?;
                    Some(said.lines.remove(ix))
                });
                // After a start nobody loaded it yet, and it still counts.
                let gone = held.or_else(|| Some(Arc::new(bin.comment(*comment)?.clone())));
                if let Some(gone) = gone {
                    self.count_comment(gone.task, -1);
                    self.gone_comments.insert(*comment, gone);
                }
            }
            Command::RestoreComment { comment } => self.restore_comment(*comment, bin),
            Command::ReactToComment {
                comment,
                emoji,
                is_on,
            } => {
                let me = self.me.on_wire();
                if let Some((comment, me)) = self.comment_mut(*comment).zip(me) {
                    react(&mut comment.reactions, me, emoji, *is_on);
                }
            }
            Command::AddTaskFiles { task, files } => {
                let files = files.iter().filter_map(|id| self.file(*id, bin));
                let files: Vec<_> = files.collect();
                let by = self.me.on_wire();
                if let Some((task, by)) = self.task_mut((*task).into()).zip(by) {
                    put_files(&mut task.details.files, files, by, made);
                }
            }
            Command::RemoveTaskFile { task, file } => self.remove_file(*task, *file),
            Command::RestoreTaskFile { task, file } => {
                if let Some(Gone::TaskFile { file, comment, .. }) = bin.task_file(*task, *file) {
                    self.restore_file(*task, file, *comment);
                }
            }
            command => return self.apply_templates(command, bin),
        }
        true
    }

    fn add_comment(&mut self, new: &wire::NewComment, made: Timestamp, bin: &Bin) {
        // The delivery can come before the answer.
        let is_known = self.comment(new.id).is_some() || self.gone_comments.contains_key(&new.id);
        let id = TaskId::from(new.task);
        let project = self.tasks.get(&id).map(|it| it.project);
        let (Some(author), Some(project), false) = (self.me.on_wire(), project, is_known) else {
            return;
        };
        let files = new.files.iter().filter_map(|id| self.file(*id, bin));
        let files = files.collect();
        self.sent += 1;
        let comment = wire::Comment {
            id: new.id,
            task: new.task,
            project,
            position: wire::Position(WAITING + self.sent),
            author,
            at: made,
            body: new.body.clone(),
            is_edited: false,
            answers: new.answers,
            files,
            reactions: Vec::new(),
        };
        let said = self.comments.entry(id).or_default();
        said.lines.push(Arc::new(comment));
        self.count_comment(new.task, 1);
    }

    fn count_comment(&mut self, task: wire::TaskId, by: i32) {
        if let Some(task) = self.task_mut(task.into()) {
            let count = &mut task.details.comments;
            *count = count.saturating_add_signed(by);
        }
    }

    fn restore_comment(&mut self, id: wire::CommentId, bin: &Bin) {
        if self.comment(id).is_some() {
            return;
        }
        let gone = self.gone_comments.remove(&id);
        let gone = gone.or_else(|| Some(Arc::new(bin.comment(id)?.clone())));
        let Some(comment) = gone.filter(|it| self.tasks.contains_key(&it.task.into())) else {
            return;
        };
        let task = comment.task;
        let said = self.comments.entry(task.into()).or_default();
        let place = said
            .lines
            .partition_point(|it| it.position < comment.position);
        said.lines.insert(place, comment);
        self.count_comment(task, 1);
    }

    fn remove_file(&mut self, task: wire::TaskId, file: wire::FileId) {
        if let Some(task) = self.task_mut(task.into()) {
            task.details.files.retain(|it| it.file.id != file);
        }
        if let Some(said) = self.comments.get_mut(&task.into()) {
            for line in &mut said.lines {
                if line.files.iter().any(|it| it.id == file) {
                    Arc::make_mut(line).files.retain(|it| it.id != file);
                }
            }
        }
    }

    fn restore_file(
        &mut self,
        task: wire::TaskId,
        file: &wire::TaskFile,
        comment: Option<wire::CommentId>,
    ) {
        // In the order they came, which is that of the IDs of a device.
        if let Some(comment) = comment {
            if let Some(comment) = self.comment_mut(comment)
                && comment.files.iter().all(|it| it.id != file.file.id)
            {
                let place = comment.files.partition_point(|it| it.id < file.file.id);
                comment.files.insert(place, file.file.clone());
            }
        } else if let Some(task) = self.task_mut(task.into())
            && task
                .details
                .files
                .iter()
                .all(|it| it.file.id != file.file.id)
        {
            let files = &mut task.details.files;
            let place = files.partition_point(|it| it.file.id < file.file.id);
            files.insert(place, file.clone());
        }
    }

    /// What a command is about to take off a task or out of a comment on it.
    pub(super) fn file_that_goes(&self, task: wire::TaskId, id: wire::FileId) -> Option<Gone> {
        let known = self.tasks.get(&task.into())?;
        let mut files = known.details.files.iter();
        if let Some(file) = files.find(|it| it.file.id == id) {
            return Some(Gone::TaskFile {
                project: known.project,
                task,
                file: file.clone(),
                comment: None,
            });
        }
        self.comments
            .get(&task.into())?
            .lines
            .iter()
            .find_map(|line| {
                let file = line.files.iter().find(|it| it.id == id)?;
                Some(Gone::TaskFile {
                    project: known.project,
                    task,
                    file: wire::TaskFile {
                        file: file.clone(),
                        by: line.author,
                        at: line.at,
                    },
                    comment: Some(line.id),
                })
            })
    }

    // Templates. A new name is in `facts.rs`.

    fn apply_templates(&mut self, command: &Command, bin: &Bin) -> bool {
        match command {
            Command::SaveTemplate(new) => {
                if self.projects.contains_key(&new.project.into()) {
                    let template = wire::Template {
                        id: new.id,
                        project: new.project,
                        name: new.name.clone(),
                        plans: new.plans.clone(),
                    };
                    let known = self.templates.entry(new.id);
                    known.or_insert_with(|| Arc::new(template));
                }
            }
            Command::DeleteTemplate { template } => {
                if let Some(gone) = self.templates.remove(template) {
                    self.gone_templates.insert(*template, gone);
                }
            }
            Command::RestoreTemplate { template } => {
                let gone = self.gone_templates.remove(template);
                let gone = gone.or_else(|| Some(Arc::new(bin.template(*template)?.clone())));
                let Some(mut it) = gone.filter(|_| !self.templates.contains_key(template)) else {
                    return true;
                };
                let others = self.templates.values();
                let others = others.filter(|other| other.project == it.project);
                let others: Vec<_> = others.map(|other| other.name.clone()).collect();
                if let Some(name) = numbered_name(&it.name, limits::TEMPLATE_NAME, &others) {
                    Arc::make_mut(&mut it).name = name.to_string();
                }
                self.templates.insert(*template, it);
            }
            _ => return false,
        }
        true
    }
}

pub(super) fn put_files(
    known: &mut Vec<wire::TaskFile>,
    new: Vec<wire::File>,
    by: wire::MemberId,
    at: Timestamp,
) {
    for file in new {
        if known.iter().all(|it| it.file.id != file.id) {
            known.push(wire::TaskFile { file, by, at });
        }
    }
}
