//! Tasks that are part of another task. There is one level of them.

use crate::{ChangeKind, PlaceChange, Query, Task, TaskDraft, TaskId, TaskStatus, Workspace};

impl Workspace {
    /// The task that this one is part of. While that one is deleted, in another
    /// project, or a part itself, its parts stand on their own.
    pub fn parent_of(&self, id: TaskId) -> Option<&Task> {
        let whole = self.claimed_whole(id)?;
        self.claimed_whole(whole.id).is_none().then_some(whole)
    }

    /// The task that it was put under, if that one is in reach.
    fn claimed_whole(&self, id: TaskId) -> Option<&Task> {
        let task = self.task(id)?;
        let whole = self.task(task.parent?)?;
        (whole.project == task.project).then_some(whole)
    }

    /// The parts of a task, the oldest first.
    pub fn subtasks(&self, id: TaskId) -> impl Iterator<Item = &Task> {
        let ids = self.task(id).map_or(&[][..], |task| &task.subtasks);
        ids.iter()
            .filter_map(|part| self.task(*part))
            .filter(move |part| self.parent_of(part.id).is_some_and(|whole| whole.id == id))
    }

    /// Finished parts out of all parts, if there are any.
    pub fn subtask_progress(&self, id: TaskId) -> Option<(usize, usize)> {
        let (done, all) = self.subtasks(id).fold((0, 0), |(done, all), part| {
            (done + usize::from(part.status == TaskStatus::Done), all + 1)
        });
        (all > 0).then_some((done, all))
    }

    /// Adds a part below its siblings, for whoever has the whole. A blank title
    /// creates nothing, and a part has no parts of its own.
    pub fn create_subtask(&mut self, id: TaskId, title: &str) -> Option<TaskId> {
        self.add_part(id, title).map(|(part, _)| part)
    }

    /// Also returns the ticket of a whole out of reach that the task let go for
    /// this.
    pub(crate) fn add_part(&mut self, id: TaskId, title: &str) -> Option<(TaskId, Option<usize>)> {
        if self.parent_of(id).is_some() {
            return None;
        }
        let whole = self.task(id)?;
        let draft = TaskDraft {
            title: title.into(),
            ..TaskDraft::blank(whole.project, whole.owner)
        };
        let part = self.create_task(&draft)?;
        let key = self.task(part)?.key.clone();
        let stood = self.stand_alone(id);
        self.tasks.get_mut(&part)?.parent = Some(id);
        self.place_after_siblings(id, part);
        self.change_task(id, |whole| {
            whole.subtasks.push(part);
            Some(ChangeKind::SubtaskAdded(key))
        });
        Some((part, stood))
    }

    /// Whether a task can become part of another one. It cannot while it has
    /// parts of its own.
    pub fn can_be_part(&self, id: TaskId) -> bool {
        self.task(id).is_some() && self.subtasks(id).next().is_none()
    }

    /// Tasks that this one could become part of, the likeliest first.
    pub fn possible_wholes(&self, id: TaskId, query: &Query) -> Vec<TaskId> {
        let Some(task) = self.task(id).filter(|_| self.can_be_part(id)) else {
            return Vec::new();
        };
        let mut found = self.find_tasks(query, Some(task.project));
        found.retain(|other| self.accepts_part(*other, task));
        found
    }

    fn accepts_part(&self, whole: TaskId, part: &Task) -> bool {
        let is_whole = |task: &Task| task.id != part.id && task.project == part.project;
        self.task(whole).is_some_and(is_whole)
            && self.parent_of(whole).is_none()
            && self.parent_of(part.id).is_none_or(|old| old.id != whole)
    }

    /// Makes a task part of another one in its project, or a task of its own.
    pub fn set_parent(&mut self, id: TaskId, to: Option<TaskId>) -> Option<PlaceChange> {
        let task = self.task(id).filter(|_| self.can_change_task(id))?;
        let is_possible = match to {
            Some(whole) => self.can_be_part(id) && self.accepts_part(whole, task),
            None => self.parent_of(id).is_some(),
        };
        if !is_possible {
            return None;
        }
        let stood = to.and_then(|whole| self.stand_alone(whole));
        let ticket = self.parent_log.note(id, self.task(id)?.parent, to);
        self.put_under(id, to);
        Some(PlaceChange {
            parents: vec![ticket],
            stood,
            ..PlaceChange::default()
        })
    }

    /// Forgets a whole that is out of reach. Otherwise a task with parts would
    /// become a part when that whole returns. The ticket takes that back.
    fn stand_alone(&mut self, id: TaskId) -> Option<usize> {
        let parent @ Some(_) = self.task(id)?.parent else {
            return None;
        };
        let ticket = self.parent_log.note(id, parent, None);
        self.put_under(id, None);
        Some(ticket)
    }

    /// Takes [`Self::stand_alone`] back. The task waits while it has other
    /// parts, see [`Self::rejoin_whole`].
    pub(crate) fn undo_stand_alone(&mut self, ticket: usize) {
        if let Some(id) = self.parent_log.undo(ticket) {
            self.rejoin_whole(id);
        }
    }

    /// Deletes tasks to take back that they were made. Says whether any was
    /// still there.
    pub fn unmake_tasks(&mut self, made: &[TaskId]) -> bool {
        let mut is_changed = false;
        for id in made {
            let whole = self.task(*id).and_then(|task| task.parent);
            is_changed |= self.delete_task(*id).is_some();
            if let Some(whole) = whole {
                self.rejoin_whole(whole);
            }
        }
        is_changed
    }

    /// Puts a task without parts under the whole that it belongs to after what
    /// was taken back.
    pub(crate) fn rejoin_whole(&mut self, id: TaskId) {
        if self.can_be_part(id) {
            self.settle_whole(id);
        }
    }

    /// Changes what a task is part of and tells both sides.
    pub(crate) fn put_under(&mut self, id: TaskId, to: Option<TaskId>) {
        let before = self
            .parent_of(id)
            .map(|whole| (whole.id, whole.key.clone()));
        let Some(task) = self.tasks.get_mut(&id) else {
            return;
        };
        task.parent = to;
        let key = task.key.clone();
        if let Some(whole) = to.and_then(|to| self.tasks.get_mut(&to))
            && !whole.subtasks.contains(&id)
        {
            whole.subtasks.push(id);
        }
        let after = self
            .parent_of(id)
            .map(|whole| (whole.id, whole.key.clone()));
        if before == after {
            return;
        }
        if let Some((whole, _)) = &before {
            self.settle_change(*whole, |_| Some(ChangeKind::SubtaskRemoved(key.clone())));
        }
        if let Some((whole, _)) = &after {
            self.settle_change(*whole, |_| Some(ChangeKind::SubtaskAdded(key)));
        }
        let [from, to] = [before, after].map(|whole| whole.map(|(_, key)| key));
        self.settle_change(id, |_| Some(ChangeKind::Whole { from, to }));
    }

    fn place_after_siblings(&mut self, whole: TaskId, part: TaskId) {
        self.task_order.retain(|id| *id != part);
        let last = self.task_order.iter().rposition(|id| {
            let parent = self.task(*id).and_then(|task| task.parent);
            *id == whole || parent == Some(whole)
        });
        let ix = last.map_or(0, |last| last + 1);
        self.task_order.insert(ix, part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProjectId, mock};

    const WHOLE: TaskId = TaskId(207);

    fn parts(workspace: &Workspace, id: TaskId) -> Vec<TaskId> {
        workspace.subtasks(id).map(|part| part.id).collect()
    }

    #[test]
    fn a_subtask_is_a_task_of_the_same_project_and_owner() {
        let mut workspace = mock::workspace();
        assert_eq!(workspace.create_subtask(WHOLE, "  "), None);
        let [a, b] = ["Satu", "Dua"].map(|title| {
            let part = workspace.create_subtask(WHOLE, title);
            part.expect("a title")
        });
        let known = parts(&workspace, WHOLE);
        assert!(known.ends_with(&[a, b]));
        let (whole, part) = (workspace.task(WHOLE), workspace.task(b));
        let (whole, part) = (whole.expect("it exists"), part.expect("it exists"));
        assert_eq!((part.project, part.owner), (whole.project, whole.owner));
        assert_eq!(workspace.parent_of(b).map(|task| task.id), Some(WHOLE));

        let order: Vec<_> = workspace.tasks().map(|task| task.id).collect();
        let place = |id| order.iter().position(|other| *other == id);
        assert!(place(WHOLE) < place(a));
        assert_eq!(place(a).map(|ix| ix + 1), place(b));
    }

    #[test]
    fn a_subtask_has_no_subtasks() {
        let mut workspace = mock::workspace();
        let part = workspace.create_subtask(WHOLE, "Satu").expect("a title");
        assert_eq!(workspace.create_subtask(part, "Dua"), None);
    }

    #[test]
    fn progress_follows_the_status_of_the_parts() {
        let mut workspace = mock::workspace();
        let whole = TaskId(220);
        assert_eq!(workspace.subtask_progress(whole), None);
        let part = workspace.create_subtask(whole, "Satu").expect("a title");
        assert_eq!(workspace.subtask_progress(whole), Some((0, 1)));
        workspace.set_task_status(part, TaskStatus::Done);
        assert_eq!(workspace.subtask_progress(whole), Some((1, 1)));
        workspace.delete_task(part);
        assert_eq!(workspace.subtask_progress(whole), None);
    }

    #[test]
    fn parts_outlive_the_whole_and_join_it_again() {
        let mut workspace = mock::workspace();
        let part = workspace.create_subtask(WHOLE, "Satu").expect("a title");
        let before = parts(&workspace, WHOLE);
        let whole = workspace.delete_task(WHOLE).expect("it exists");
        assert!(workspace.task(part).is_some());
        assert!(workspace.parent_of(part).is_none());

        let gone = workspace.delete_task(part).expect("it exists");
        assert!(workspace.restore_task(&whole));
        assert!(!parts(&workspace, WHOLE).contains(&part));
        assert!(workspace.restore_task(&gone));
        assert_eq!(parts(&workspace, WHOLE), before);
    }

    #[test]
    fn a_part_that_got_parts_of_its_own_stays_apart() {
        let mut workspace = mock::workspace();
        let part = workspace.create_subtask(WHOLE, "Satu").expect("a title");
        let whole = workspace.delete_task(WHOLE).expect("it exists");
        let below = workspace.create_subtask(part, "Dua");
        assert!(below.is_some());
        assert!(workspace.restore_task(&whole));
        assert!(workspace.parent_of(part).is_none());
        assert!(!parts(&workspace, WHOLE).contains(&part));
        assert_eq!(
            parts(&workspace, part),
            below.into_iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_part_returns_once_everything_that_joined_it_left() {
        let (first, second) = (TaskId(220), TaskId(216));
        let mut workspace = mock::workspace();
        let before = parts(&workspace, WHOLE);
        let part = before[0];
        let whole = workspace.delete_task(WHOLE).expect("it exists");
        let joined = [first, second].map(|id| {
            let change = workspace.set_parent(id, Some(part));
            change.expect("the part stands alone")
        });
        assert!(workspace.restore_task(&whole));
        // The other one still needs it as a whole.
        assert!(workspace.undo_place(&joined[0]));
        assert_eq!(parts(&workspace, part), [second]);
        assert!(!parts(&workspace, WHOLE).contains(&part));
        assert!(workspace.undo_place(&joined[1]));
        assert_eq!(parts(&workspace, WHOLE), before);
        assert_eq!(parts(&workspace, part), []);
    }

    #[test]
    fn a_part_that_got_parts_waits_for_them_when_it_was_deleted_too() {
        let (first, second) = (TaskId(220), TaskId(216));
        let mut workspace = mock::workspace();
        let before = parts(&workspace, WHOLE);
        let part = before[0];
        let whole = workspace.delete_task(WHOLE).expect("it exists");
        let joined = [first, second].map(|id| {
            let change = workspace.set_parent(id, Some(part));
            change.expect("the part stands alone")
        });
        assert!(workspace.restore_task(&whole));
        assert!(workspace.undo_place(&joined[0]));
        let gone = workspace.delete_task(part).expect("it exists");
        assert!(workspace.restore_task(&gone));
        assert_eq!(parts(&workspace, part), [second]);
        let gone = workspace.delete_task(second).expect("it exists");
        assert!(workspace.undo_place(&joined[1]));
        assert_eq!(parts(&workspace, WHOLE), before);
        assert!(workspace.restore_task(&gone));
        assert!(workspace.parent_of(second).is_none());
        assert_eq!(parts(&workspace, WHOLE), before);
    }

    #[test]
    fn a_part_that_got_a_series_returns_once_the_next_task_is_gone() {
        let series = TaskId(220);
        let mut workspace = mock::workspace();
        let before = parts(&workspace, WHOLE);
        let part = before[0];
        let whole = workspace.delete_task(WHOLE).expect("it exists");
        let joined = workspace.set_parent(series, Some(part)).expect("it can");
        workspace.set_task_repeat(series, Some(crate::Repeat::Weekly));
        assert!(workspace.set_task_status(series, TaskStatus::Done));
        let made = *workspace.repeats().last().expect("the next one");
        assert_eq!(parts(&workspace, part).len(), 2);
        assert!(workspace.restore_task(&whole));
        assert!(workspace.undo_place(&joined));
        assert_eq!(parts(&workspace, part), [made.next]);
        assert!(workspace.undo_repeat(made));
        assert_eq!(parts(&workspace, WHOLE), before);
    }

    #[test]
    fn a_task_joins_another_one_and_leaves_it() {
        let mut workspace = mock::workspace();
        let task = TaskId(220);
        let old = parts(&workspace, WHOLE);
        let before = [WHOLE, task].map(|id| workspace.task(id).expect("there").history.clone());
        let joined = workspace.set_parent(task, Some(WHOLE)).expect("it can");
        assert_eq!(workspace.parent_of(task).map(|it| it.id), Some(WHOLE));
        assert_eq!(parts(&workspace, WHOLE), [&old[..], &[task]].concat());
        assert_eq!(workspace.set_parent(task, Some(WHOLE)), None);

        assert!(workspace.undo_place(&joined));
        assert!(!workspace.undo_place(&joined));
        assert_eq!(parts(&workspace, WHOLE), old);
        for (id, before) in [WHOLE, task].into_iter().zip(before) {
            assert_eq!(workspace.task(id).expect("there").history, before);
        }

        let part = old[0];
        let left = workspace.set_parent(part, None).expect("it is a part");
        assert_eq!(workspace.set_parent(part, None), None);
        assert_eq!(parts(&workspace, WHOLE), old[1..]);
        assert!(workspace.undo_place(&left));
        assert_eq!(parts(&workspace, WHOLE), old);
    }

    #[test]
    fn there_is_one_level_in_one_project() {
        let mut workspace = mock::workspace();
        let part = parts(&workspace, WHOLE)[0];
        let (alone, elsewhere) = (TaskId(220), TaskId(1041));
        // It has parts, the other is a part, itself, or in another project.
        assert!(!workspace.can_be_part(TaskId(214)));
        for (id, to) in [
            (TaskId(214), WHOLE),
            (alone, part),
            (alone, alone),
            (alone, elsewhere),
        ] {
            assert_eq!(workspace.set_parent(id, Some(to)), None);
        }
        let found = workspace.possible_wholes(alone, &Query::new(""));
        assert!(found.contains(&WHOLE) && !found.contains(&part) && !found.contains(&alone));
        let is_here = |id: &TaskId| workspace.task(*id).expect("there").project == ProjectId(1);
        assert!(found.iter().all(is_here));
        let of_part = workspace.possible_wholes(part, &Query::new("PG-207"));
        assert_eq!(of_part, []);
        assert_eq!(workspace.possible_wholes(TaskId(214), &Query::new("")), []);
    }

    #[test]
    fn joining_is_taken_back_in_any_order_and_around_a_deletion() {
        let (task, other) = (TaskId(220), TaskId(216));
        for newest_first in [true, false] {
            let mut workspace = mock::workspace();
            let mut changes = [WHOLE, other].map(|to| {
                let change = workspace.set_parent(task, Some(to));
                change.expect("it can")
            });
            if newest_first {
                changes.reverse();
            }
            let deleted = workspace.delete_task(task).expect("it exists");
            for change in changes {
                workspace.undo_place(&change);
            }
            assert!(workspace.restore_task(&deleted));
            assert!(workspace.parent_of(task).is_none());
        }
    }

    #[test]
    fn a_returning_part_never_makes_a_second_level() {
        let mut workspace = mock::workspace();
        let deleted: Vec<_> = parts(&workspace, WHOLE)
            .into_iter()
            .filter_map(|part| workspace.delete_task(part))
            .collect();
        let whole = TaskId(216);
        assert!(workspace.set_parent(WHOLE, Some(whole)).is_some());
        for part in &deleted {
            assert!(workspace.restore_task(part));
            assert!(workspace.parent_of(part.id()).is_none());
        }
        assert_eq!(workspace.parent_of(WHOLE).map(|it| it.id), Some(whole));
    }
}
