//! Duplicates of tasks.

use crate::{ChangeKind, NewFile, Step, Task, TaskDraft, TaskFile, TaskId, Workspace};

impl Workspace {
    /// Copies a task as a plan: what to do, by whom, and until when. What
    /// already happened stays with the original. The copy comes right after it
    /// and is part of the same whole. Returns the copy, then those of its parts
    /// if they were asked for.
    pub fn duplicate_task(&mut self, id: TaskId, title: &str, with_parts: bool) -> Vec<TaskId> {
        let parts: Vec<_> = self
            .subtasks(id)
            .filter(|_| with_parts)
            .map(|part| (part.id, part.title.clone()))
            .collect();
        let whole = self.parent_of(id).map(|whole| whole.id);
        let Some(copy) = self.copy(id, title) else {
            return Vec::new();
        };
        self.put_after(copy, id);
        if let Some(whole) = whole {
            self.make_sibling(copy, id, whole);
        }
        let mut copies = vec![copy];
        for (part, title) in parts {
            let Some(part) = self.copy(part, &title) else {
                continue;
            };
            if let Some(last) = copies.last() {
                self.put_after(part, *last);
            }
            self.adopt(copy, part);
            copies.push(part);
        }
        copies
    }

    fn copy(&mut self, id: TaskId, title: &str) -> Option<TaskId> {
        let task = self.task(id)?.clone();
        let copy = self.create_task(&TaskDraft {
            title: title.into(),
            description: task.description.to_string(),
            priority: task.priority,
            start: task.start,
            due: task.due,
            tags: self.tags_on(&task),
            fields: task.fields.clone(),
            ..TaskDraft::blank(task.project, task.owner)
        })?;
        let files = task.files.iter().map(|it| NewFile {
            name: it.file.name.clone(),
            size: it.file.size,
            source: it.file.source.clone(),
        });
        // A server has them already, and knows them by their IDs.
        if self.is_on_server() {
            let (by, at) = (self.me, self.now());
            let files = task.files.iter().map(|it| TaskFile {
                file: it.file.clone(),
                by,
                at,
            });
            if let Some(copy) = self.tasks.get_mut(copy) {
                copy.files = files.collect();
            }
        } else {
            self.attach_to_task(copy, files.collect());
        }
        let steps: Vec<_> = task
            .steps
            .iter()
            .map(|step| Step {
                id: self.next_step_id(),
                is_done: false,
                owner: step.owner.filter(|owner| self.can_work_on(copy, *owner)),
                ..step.clone()
            })
            .collect();
        let helpers = task
            .helpers()
            .filter(|helper| self.can_work_on(copy, *helper));
        let helpers = helpers.collect();
        let new = self.tasks.get_mut(copy)?;
        new.steps = steps;
        new.helpers = helpers;
        for change in &mut new.history {
            change.what = ChangeKind::Copied(task.key.clone());
        }
        Some(copy)
    }

    pub(crate) fn put_after(&mut self, id: TaskId, other: TaskId) {
        self.task_order.retain(|it| *it != id);
        let place = self.task_order.iter().position(|it| *it == other);
        let ix = place.map_or(0, |ix| ix + 1);
        self.task_order.insert(ix, id);
    }

    fn make_sibling(&mut self, copy: TaskId, original: TaskId, whole: TaskId) {
        self.adopt(whole, copy);
        let key = self.task(copy).map(|copy| copy.key.clone());
        self.settle_change(whole, |whole| {
            whole.subtasks.retain(|part| *part != copy);
            let place = whole.subtasks.iter().position(|part| *part == original);
            let ix = place.map_or(whole.subtasks.len(), |ix| ix + 1);
            whole.subtasks.insert(ix, copy);
            key.map(ChangeKind::SubtaskAdded)
        });
    }

    pub(crate) fn adopt(&mut self, whole: TaskId, part: TaskId) {
        if let Some(part) = self.tasks.get_mut(part) {
            part.parent = Some(whole);
        }
        if let Some(Task { subtasks, .. }) = self.tasks.get_mut(whole) {
            subtasks.push(part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TaskStatus, mock};

    /// Has steps, tags, comments, and three parts.
    const TASK: TaskId = TaskId(214);

    fn parts(workspace: &Workspace, id: TaskId) -> Vec<TaskId> {
        workspace.subtasks(id).map(|part| part.id).collect()
    }

    fn after(workspace: &Workspace, id: TaskId) -> Vec<TaskId> {
        let tasks = workspace.tasks().skip_while(|task| task.id != id);
        tasks.skip(1).map(|task| task.id).collect()
    }

    #[test]
    fn a_copy_has_the_plan_but_not_the_past() {
        let mut workspace = mock::workspace();
        let copies = workspace.duplicate_task(TASK, "Lagi", false);
        let [copy] = copies[..] else {
            panic!("one copy");
        };
        let [old, new] = [TASK, copy].map(|id| workspace.task(id).expect("it exists"));
        assert_eq!(&*new.title, "Lagi");
        assert_ne!(new.key, old.key);
        assert_eq!(new.description, old.description);
        assert_eq!((&new.tags, new.owner), (&old.tags, old.owner));
        assert_eq!((new.priority, new.due), (old.priority, old.due));
        assert!(new.helpers().eq(old.helpers()));
        assert_eq!(new.steps.len(), old.steps.len());
        assert!(new.steps.iter().all(|step| !step.is_done));
        assert!(
            new.steps
                .iter()
                .all(|step| old.steps.iter().all(|it| it.id != step.id))
        );
        assert_eq!(new.status, TaskStatus::NotStarted);
        assert_eq!(new.comments.len(), 0);
        let [first] = &new.history[..] else {
            panic!("one entry");
        };
        assert_eq!(first.what, ChangeKind::Copied(old.key.clone()));
        assert_eq!(workspace.messages_about(copy).len(), 0);
        assert_eq!(parts(&workspace, copy), []);
        assert_eq!(after(&workspace, TASK)[0], copy);
    }

    #[test]
    fn parts_come_along_when_asked() {
        let mut workspace = mock::workspace();
        let old = parts(&workspace, TASK);
        let copies = workspace.duplicate_task(TASK, "Lagi", true);
        assert_eq!(parts(&workspace, copies[0]), copies[1..]);
        assert_eq!(copies.len(), old.len() + 1);
        assert_eq!(after(&workspace, TASK)[..copies.len()], copies);
        assert_eq!(parts(&workspace, TASK), old);
        let title = |id| workspace.task(id).expect("it exists").title.clone();
        assert_eq!(title(copies[1]), title(old[0]));
    }

    #[test]
    fn the_copy_of_a_part_is_its_sibling() {
        let mut workspace = mock::workspace();
        let old = parts(&workspace, TASK);
        let copy = workspace.duplicate_task(old[0], "Lagi", true)[0];
        assert_eq!(parts(&workspace, TASK)[..2], [old[0], copy]);
        assert_eq!(workspace.duplicate_task(TASK, " ", true), []);
        assert_eq!(workspace.duplicate_task(TaskId(9999), "Lagi", true), []);
    }
}
