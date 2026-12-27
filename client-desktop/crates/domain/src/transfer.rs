//! Moving tasks from one project to another.

use crate::codec::stored;
use crate::{
    ChangeKind, KeyIn, ProjectId, StageId, Task, TaskId, Workspace,
    task::{FormerKey, MOST_NUMBER},
};

/// What gives a task its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    project: ProjectId,
    number: u32,
}

/// A change of where tasks belong. [`Workspace::undo_place`] takes it back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceChange {
    pub(crate) parents: Vec<usize>,
    pub(crate) spots: Vec<usize>,
    /// See `Workspace::undo_stand_alone`.
    pub(crate) stood: Option<usize>,
}

impl Task {
    pub(crate) fn spot(&self) -> Spot {
        Spot {
            project: self.project,
            number: self.number,
        }
    }
}

impl Workspace {
    /// Moves a task and its parts to another project, where they get keys of
    /// that project. A private one only takes what is one's own. A part that moves alone becomes a task of its own.
    pub fn move_to_project(&mut self, id: TaskId, to: ProjectId) -> Option<PlaceChange> {
        let task = self.task(id)?;
        if task.project == to {
            return None;
        }
        if !self.is_project_open(to) || !self.can_change_task(id) {
            return None;
        }
        if self.is_private(to) && !self.can_be_private(id) {
            return None;
        }
        let mut change = PlaceChange::default();
        let parts: Vec<_> = self.subtasks(id).map(|part| part.id).collect();
        if let parent @ Some(_) = task.parent {
            change.parents.push(self.parent_log.note(id, parent, None));
            self.put_under(id, None);
        }
        for id in [id].into_iter().chain(parts) {
            let Some(task) = self.task(id) else { continue };
            // A task that comes back gets the key it had there.
            let own = task.former.iter().rev().find(|key| key.project == to);
            let number = own.map_or_else(|| self.next_number(to), |key| key.number);
            let (from, to) = (
                task.spot(),
                Spot {
                    project: to,
                    number,
                },
            );
            change.spots.push(self.spot_log.note(id, from, to));
            self.put_at(id, to);
        }
        Some(change)
    }

    /// Takes a change back. A newer one of the same task stays, and a deleted
    /// task follows when it returns. This works once, and not for a task that
    /// left a private project and that others know by now, or while one of the
    /// projects is archived.
    pub fn undo_place(&mut self, change: &PlaceChange) -> bool {
        let mut origins = change.spots.iter();
        let is_too_late = origins.any(|ticket| {
            let origin = self.spot_log.origin(*ticket);
            origin.is_some_and(|(id, spot)| {
                !self.is_project_open(spot.project)
                    || self.is_private(spot.project)
                        && self.task(id).is_some()
                        && !self.can_be_private(id)
            })
        });
        let tasks = change.spots.iter().map(|it| self.spot_log.origin(*it));
        let tasks = tasks.map(|origin| origin.map(|(id, _)| id));
        let parents = change.parents.iter().map(|it| self.parent_log.origin(*it));
        let parents = parents.map(|origin| origin.map(|(id, _)| id));
        let is_closed = |id| self.tasks.contains_key(&id) && !self.can_change_task(id);
        if is_too_late || tasks.chain(parents).flatten().any(is_closed) {
            return false;
        }
        let spots = change.spots.iter();
        let mut ids: Vec<_> = spots.filter_map(|it| self.spot_log.undo(*it)).collect();
        let parents = change.parents.iter();
        ids.extend(parents.filter_map(|it| self.parent_log.undo(*it)));
        for id in &ids {
            self.settle_spot(*id);
            self.settle_whole(*id);
        }
        if let Some(ticket) = change.stood {
            self.undo_stand_alone(ticket);
        }
        // A whole may have waited for this part to leave.
        let wholes = change.parents.iter();
        let wholes: Vec<_> = wholes
            .filter_map(|it| self.parent_log.target(*it))
            .collect();
        for whole in wholes.into_iter().flatten() {
            self.rejoin_whole(whole);
        }
        !ids.is_empty()
    }

    /// Whether tasks came from a project that is archived by now, so that they
    /// cannot go back.
    pub fn left_archived(&self, change: &PlaceChange) -> bool {
        let origins = change.spots.iter().map(|it| self.spot_log.origin(*it));
        let mut origins = origins.flatten();
        origins.any(|(_, spot)| self.is_put_away(spot.project))
    }

    /// Puts a task that returns where it belongs after what was taken back.
    pub(crate) fn settle_place(&mut self, id: TaskId) {
        self.settle_spot(id);
        self.rejoin_whole(id);
    }

    fn settle_spot(&mut self, id: TaskId) {
        // A server corrects numbers, which is no move.
        let is_there = |spot: &Spot| {
            self.is_on_server() && self.task(id).is_some_and(|it| it.project == spot.project)
        };
        let spot = self.spot_log.outcome(id).filter(|it| !is_there(it));
        if let Some(spot) = spot {
            self.put_at(id, spot);
        }
    }

    pub(crate) fn settle_whole(&mut self, id: TaskId) {
        let Some(task) = self.task(id) else {
            return;
        };
        if let Some(parent) = self.parent_log.outcome(id)
            && task.parent != parent
        {
            self.put_under(id, parent);
        }
    }

    pub(crate) fn next_number(&self, project: ProjectId) -> u32 {
        let own = self.tasks.values().filter(|task| task.project == project);
        let numbers = own.map(|task| task.number);
        let spent = self.spent_numbers.get(&project).copied();
        1 + numbers.chain(spent).max().unwrap_or(0)
    }

    pub(crate) fn spend_number(&mut self, project: ProjectId, number: u32) {
        let spent = self.spent_numbers.entry(project).or_default();
        *spent = number.max(*spent);
    }

    /// The status that a task gets in another project: the one it had there if
    /// that says the same or if it only changed for lack of one like it, or else
    /// one of the same kind. One that was deleted since still counts, because
    /// another one stands in for it.
    fn stage_in(&self, id: TaskId, project: ProjectId) -> Option<StageId> {
        let task = self.tasks.get(&id)?;
        let former = task.former.iter().rev().find(|key| key.project == project);
        let landed = former.and_then(|key| key.landed);
        let is_untouched = landed.is_some_and(|it| self.living_stage(it) == task.stage);
        let former = former.and_then(|key| self.stage(key.stage?));
        former
            .filter(|it| is_untouched || it.kind == task.status)
            .map(|it| it.id)
            .or_else(|| Some(self.stage_for(project, task.status)))
    }

    /// Gives a task its key. The old one stays its own for good.
    fn put_at(&mut self, id: TaskId, to: Spot) {
        let Some(project) = self.project(to.project) else {
            return;
        };
        let key = format!("{}-{}", project.prefix, to.number);
        let Some(from) = self.task(id).map(Task::spot).filter(|from| *from != to) else {
            return;
        };
        self.spend_number(from.project, from.number);
        let Some(own) = self.stage_in(id, to.project) else {
            return;
        };
        let to_stage = self.stand_in(id, own);
        let Some(stage) = self.stage(to_stage).map(|stage| (stage.id, stage.kind)) else {
            return;
        };
        self.settle_change(id, |task| {
            let old = std::mem::replace(&mut task.key, key.into());
            task.former.retain(|former| former.key != task.key);
            task.former.push(FormerKey {
                project: from.project,
                number: from.number,
                key: old.clone(),
                stage: Some(task.stage),
                landed: Some(stage.0),
            });
            (task.stage, task.status) = stage;
            task.project = to.project;
            task.number = to.number;
            let [from, to] = [(from.project, old), (to.project, task.key.clone())]
                .map(|(project, key)| KeyIn { project, key });
            Some(ChangeKind::Project { from, to })
        });
        self.break_circles(id);
        self.settle_task(id);
    }
}

stored! {
    struct Spot { project, number } if (|it| it.number < MOST_NUMBER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConversationId, Query, TaskDraft, mock};

    const PORTAL: ProjectId = ProjectId(1);
    const SITE: ProjectId = ProjectId(2);
    const AUDIT: ProjectId = ProjectId(3);
    /// Has three parts.
    const WHOLE: TaskId = TaskId(214);
    const PART: TaskId = TaskId(199);

    fn key(workspace: &Workspace, id: TaskId) -> String {
        workspace.task(id).expect("it exists").key.to_string()
    }

    fn parts(workspace: &Workspace, id: TaskId) -> Vec<TaskId> {
        workspace.subtasks(id).map(|part| part.id).collect()
    }

    fn order(workspace: &Workspace) -> Vec<TaskId> {
        workspace.tasks().map(|task| task.id).collect()
    }

    fn add(workspace: &mut Workspace, project: ProjectId) -> TaskId {
        let some = workspace.tasks().next().expect("a task");
        let draft = TaskDraft {
            title: "Baru".into(),
            status: some.status,
            priority: some.priority,
            ..TaskDraft::blank(project, some.owner)
        };
        workspace.create_task(&draft).expect("a title")
    }

    #[test]
    fn a_task_moves_with_its_parts_and_back() {
        let mut workspace = mock::workspace();
        let next = workspace.next_number(SITE);
        let (family, places) = (parts(&workspace, WHOLE), order(&workspace));
        let history = workspace.task(WHOLE).expect("there").history.clone();
        assert_eq!(workspace.move_to_project(WHOLE, PORTAL), None);
        assert_eq!(workspace.move_to_project(WHOLE, ProjectId(99)), None);

        let moved = workspace
            .move_to_project(WHOLE, SITE)
            .expect("another project");
        assert_eq!(key(&workspace, WHOLE), format!("SP-{next}"));
        assert_eq!(parts(&workspace, WHOLE), family);
        for (ix, part) in (1..).zip(&family) {
            assert_eq!(key(&workspace, *part), format!("SP-{}", next + ix));
        }
        let last = &workspace.task(WHOLE).expect("there").history;
        assert!(matches!(
            last.last().map(|it| &it.what),
            Some(ChangeKind::Project { .. })
        ));

        assert!(workspace.undo_place(&moved));
        assert!(!workspace.undo_place(&moved));
        assert_eq!(key(&workspace, WHOLE), "PG-214");
        assert_eq!(parts(&workspace, WHOLE), family);
        assert_eq!(order(&workspace), places);
        assert_eq!(workspace.task(WHOLE).expect("there").history, history);
    }

    #[test]
    fn a_part_that_moves_alone_stands_alone_until_undo() {
        let mut workspace = mock::workspace();
        let family = parts(&workspace, WHOLE);
        let moved = workspace
            .move_to_project(PART, AUDIT)
            .expect("another project");
        assert!(workspace.parent_of(PART).is_none());
        assert!(!parts(&workspace, WHOLE).contains(&PART));
        // The whole follows, and still they stay apart.
        let whole = workspace
            .move_to_project(WHOLE, AUDIT)
            .expect("another project");
        assert!(workspace.parent_of(PART).is_none());
        workspace.undo_place(&moved);
        assert_eq!(key(&workspace, PART), "PG-199");
        workspace.undo_place(&whole);
        assert_eq!(parts(&workspace, WHOLE), family);
    }

    #[test]
    fn a_key_left_behind_finds_its_task_and_no_other() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, PORTAL);
        let old = key(&workspace, id);
        workspace.move_to_project(id, SITE);
        let new = key(&workspace, id);
        for word in [&*old, &*new, &old.replace('-', "")] {
            let found = workspace.find_tasks(&Query::new(word), None);
            assert_eq!(found, [id], "{word}");
        }
        let other = add(&mut workspace, PORTAL);
        assert_ne!(key(&workspace, other), old);
        // It returns to its own key, and the one in between stays spent.
        workspace.move_to_project(id, PORTAL);
        assert_eq!(key(&workspace, id), old);
        let last = add(&mut workspace, SITE);
        assert_ne!(key(&workspace, last), new);
        assert_eq!(workspace.find_tasks(&Query::new(&new), None), [id]);
    }

    #[test]
    fn moves_are_taken_back_in_any_order() {
        for newest_first in [true, false] {
            let mut workspace = mock::workspace();
            let mut moves = [SITE, AUDIT].map(|to| {
                let change = workspace.move_to_project(WHOLE, to);
                change.expect("another project")
            });
            if newest_first {
                moves.reverse();
            }
            workspace.undo_place(&moves[0]);
            assert!(!key(&workspace, WHOLE).starts_with("PG"));
            workspace.undo_place(&moves[1]);
            assert_eq!(key(&workspace, WHOLE), "PG-214");
        }
    }

    #[test]
    fn a_deleted_task_follows_what_was_taken_back() {
        let mut workspace = mock::workspace();
        let family = parts(&workspace, WHOLE);
        let moved = workspace
            .move_to_project(WHOLE, SITE)
            .expect("another project");
        let gone = [WHOLE, PART].map(|id| workspace.delete_task(id).expect("it exists"));
        workspace.undo_place(&moved);
        for task in &gone {
            assert!(workspace.restore_task(task));
        }
        assert_eq!(key(&workspace, WHOLE), "PG-214");
        assert_eq!(key(&workspace, PART), "PG-199");
        assert_eq!(parts(&workspace, WHOLE), family);
    }

    #[test]
    fn a_part_that_was_deleted_during_the_move_waits_for_its_whole() {
        let mut workspace = mock::workspace();
        let family = parts(&workspace, WHOLE);
        let deleted = workspace.delete_task(PART).expect("it exists");
        let moved = workspace
            .move_to_project(WHOLE, SITE)
            .expect("another project");
        workspace.restore_task(&deleted);
        assert!(workspace.parent_of(PART).is_none());
        workspace.undo_place(&moved);
        assert_eq!(parts(&workspace, WHOLE), family);
    }

    #[test]
    fn a_part_that_left_after_the_move_returns_to_the_project_too() {
        let mut workspace = mock::workspace();
        let family = parts(&workspace, WHOLE);
        let moved = workspace
            .move_to_project(WHOLE, SITE)
            .expect("another project");
        let left = workspace.set_parent(PART, None).expect("a part");
        workspace.undo_place(&moved);
        assert_eq!(key(&workspace, PART), "PG-199");
        assert!(workspace.parent_of(PART).is_none());
        workspace.undo_place(&left);
        assert_eq!(parts(&workspace, WHOLE), family);
    }

    #[test]
    fn messages_and_the_inbox_keep_pointing_to_a_moved_task() {
        let mut workspace = mock::workspace();
        let chat = ConversationId(1);
        let id = workspace
            .conversation(chat)
            .and_then(|chat| chat.messages.iter().find_map(|message| message.task))
            .expect("a task in the conversation");
        let count = workspace.messages_about(id).len();
        let to = [PORTAL, SITE]
            .into_iter()
            .find(|to| workspace.task(id).expect("there").project != *to);
        workspace.move_to_project(id, to.expect("another project"));
        assert_eq!(workspace.messages_about(id).len(), count);
        let new = key(&workspace, id);
        let messages = workspace.messages_about(id).into_iter();
        let mut shared = messages.filter_map(|(_, message)| message.shared.as_ref());
        assert!(shared.all(|shared| *shared.key == *new));
    }
}
