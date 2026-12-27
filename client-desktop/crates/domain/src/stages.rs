//! The statuses of a project. Each one is of a built-in kind, so everything
//! that asks how far a task is keeps working whatever people call it.

use crate::codec::stored;
use std::sync::Arc;

use crate::{
    ChangeKind, NameProblem, ProjectId, SetupChange, StageId, Task, TaskId, TaskStatus, Workspace,
    setup::{Entry, check_free_name, numbered_name},
};

/// In characters. It has to fit above a column of the board.
const LONGEST_NAME: usize = 24;

/// One status of a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    pub id: StageId,
    pub project: ProjectId,
    /// How far work with this status is.
    pub kind: TaskStatus,
    /// Without one it is called what its kind is called in every language.
    pub name: Option<Arc<str>>,
    /// Which of the pastels it has, instead of the tint of its kind.
    pub color: Option<u64>,
    fate: Fate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    Live,
    /// Its tasks moved to another one.
    MovedTo(StageId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StageTrait {
    Name(Option<Arc<str>>),
    Color(Option<u64>),
    Fate(Fate),
}

/// The tasks that moved when a status was deleted.
#[derive(Clone, Debug)]
pub(crate) struct StageEnd {
    ticket: usize,
    stage: StageId,
    tasks: Vec<TaskId>,
    is_undone: bool,
    /// What stood in for it when it came back, one after the other.
    passed: Vec<StageId>,
}

impl Entry for Stage {
    type Id = StageId;
    type Trait = StageTrait;

    fn id(&self) -> StageId {
        self.id
    }

    fn aspect(of: &StageTrait) -> u64 {
        match of {
            StageTrait::Name(_) => 0,
            StageTrait::Color(_) => 1,
            StageTrait::Fate(_) => 2,
        }
    }

    fn swap(&mut self, to: StageTrait) -> Option<StageTrait> {
        Some(match to {
            StageTrait::Name(to) => StageTrait::Name(std::mem::replace(&mut self.name, to)),
            StageTrait::Color(to) => StageTrait::Color(std::mem::replace(&mut self.color, to)),
            StageTrait::Fate(to) => StageTrait::Fate(std::mem::replace(&mut self.fate, to)),
        })
    }
}

impl Stage {
    /// One that a server knows.
    pub(crate) fn shared(
        project: ProjectId,
        id: StageId,
        kind: TaskStatus,
        name: Option<Arc<str>>,
        color: Option<u64>,
    ) -> Self {
        Self {
            id,
            project,
            kind,
            name,
            color,
            fate: Fate::Live,
        }
    }

    pub(crate) fn is_live(&self) -> bool {
        self.fate == Fate::Live
    }

    /// Whether every project starts with it.
    pub fn is_standard(&self) -> bool {
        self.id == standard_stage(self.project, self.kind)
    }
}

/// The status of a kind that a project starts with.
pub(crate) const fn standard_stage(project: ProjectId, kind: TaskStatus) -> StageId {
    StageId(project.0 * 10 + kind as u64)
}

pub(crate) fn standard_stages(project: ProjectId) -> impl Iterator<Item = Stage> {
    TaskStatus::ALL.into_iter().map(move |kind| Stage {
        id: standard_stage(project, kind),
        project,
        kind,
        name: None,
        color: None,
        fate: Fate::Live,
    })
}

impl Task {
    /// Its status in the project. [`Workspace::stage`] tells more about it.
    pub fn stage(&self) -> StageId {
        self.stage
    }
}

impl Workspace {
    /// The statuses of a project, in the order people gave them.
    pub fn stages(&self, project: ProjectId) -> impl Iterator<Item = &Stage> {
        let stages = self.setup.stages.items.iter();
        stages.filter(move |stage| stage.project == project && stage.is_live())
    }

    /// Also finds a status that was deleted, because a history may mention it.
    pub fn stage(&self, id: StageId) -> Option<&Stage> {
        self.setup.stages.get(id)
    }

    pub fn is_stage_live(&self, id: StageId) -> bool {
        self.stage(id).is_some_and(Stage::is_live)
    }

    /// The status that stands in for one that may be deleted.
    pub(crate) fn living_stage(&self, id: StageId) -> StageId {
        let mut id = id;
        // Tasks only move to living ones. Undo can close a circle, which ends
        // after every status was visited once.
        for _ in 0..self.setup.stages.items.len() {
            match self.stage(id).map(|stage| stage.fate) {
                Some(Fate::MovedTo(other)) => id = other,
                _ => break,
            }
        }
        id
    }

    /// The first status of a kind in a project, or the nearest one it has.
    pub fn stage_for(&self, project: ProjectId, kind: TaskStatus) -> StageId {
        let first = |fits: &dyn Fn(TaskStatus) -> bool| {
            let mut stages = self.stages(project);
            stages.find(|stage| fits(stage.kind)).map(|stage| stage.id)
        };
        let is_under_way = |kind| !matches!(kind, TaskStatus::NotStarted | TaskStatus::Done);
        first(&|other| other == kind)
            .or_else(|| first(&|other| is_under_way(kind) && is_under_way(other)))
            .or_else(|| first(&|other| other == TaskStatus::NotStarted))
            .unwrap_or(standard_stage(project, kind))
    }

    /// How many tasks have a status.
    pub fn stage_uses(&self, id: StageId) -> usize {
        self.tasks().filter(|task| task.stage == id).count()
    }

    /// Gives a task the first status of a kind, unless it has one already.
    pub fn set_task_status(&mut self, id: TaskId, to: TaskStatus) -> bool {
        let Some(task) = self.task(id).filter(|task| task.status != to) else {
            return false;
        };
        let stage = self.stage_for(task.project, to);
        self.set_task_stage(id, stage)
    }

    /// Gives a task a status of its project. Finishing a task that repeats
    /// makes the next one, and reopening it takes that back.
    pub fn set_task_stage(&mut self, id: TaskId, to: StageId) -> bool {
        let Some(task) = self.task(id).filter(|_| self.can_change_task(id)) else {
            return false;
        };
        let (before, from) = (task.status, task.stage);
        let is_possible = self
            .stage(to)
            .is_some_and(|stage| stage.is_live() && stage.project == task.project);
        if !is_possible || !self.restage(id, to) {
            return false;
        }
        self.follow_status(id, before, from);
        self.hear_task(id, &ChangeKind::Status { from, to });
        true
    }

    /// Gives a task the status that stands in for its own. Work that repeats
    /// goes on just as if someone had finished or reopened it.
    fn carry_over(&mut self, id: TaskId, to: StageId) -> bool {
        let Some((before, from)) = self.tasks.get(&id).map(|task| (task.status, task.stage)) else {
            return false;
        };
        let is_changed = self.restage(id, to);
        self.follow_status(id, before, from);
        is_changed
    }

    fn restage(&mut self, id: TaskId, to: StageId) -> bool {
        let Some(kind) = self.stage(to).map(|stage| stage.kind) else {
            return false;
        };
        self.settle_change(id, |task| {
            task.status = kind;
            let from = std::mem::replace(&mut task.stage, to);
            (from != to).then_some(ChangeKind::Status { from, to })
        })
    }

    /// The name that a status would get. `standard` tells what a kind is called
    /// where nobody named it.
    pub fn check_stage_name(
        &self,
        project: ProjectId,
        typed: &str,
        except: Option<StageId>,
        standard: impl Fn(TaskStatus) -> String,
    ) -> Result<String, NameProblem> {
        self.check_set_up_in(project)?;
        let names: Vec<String> = self
            .stages(project)
            .filter(|stage| Some(stage.id) != except)
            .map(|stage| match &stage.name {
                Some(name) => name.to_string(),
                None => standard(stage.kind),
            })
            .collect();
        check_free_name(typed, LONGEST_NAME, names.iter().map(String::as_str))
    }

    /// Adds a status after the last one of its kind.
    pub fn add_stage(
        &mut self,
        project: ProjectId,
        typed: &str,
        kind: TaskStatus,
    ) -> Result<StageId, NameProblem> {
        let name = self.check_stage_name(project, typed, None, |_| String::new())?;
        let id = self.mint_id();
        let id = StageId(id.unwrap_or_else(|| self.setup.stages.next_id()));
        let stage = Stage {
            id,
            project,
            kind,
            name: Some(name.into()),
            color: None,
            fate: Fate::Live,
        };
        let stages = &mut self.setup.stages.items;
        let last = |fits: &dyn Fn(&Stage) -> bool| {
            stages
                .iter()
                .rposition(|it| it.project == project && fits(it))
        };
        let place = last(&|it| it.kind == kind)
            .or_else(|| last(&|it| (it.kind as u8) < kind as u8))
            .map_or(0, |ix| ix + 1);
        stages.insert(place, stage);
        Ok(id)
    }

    pub fn rename_stage(
        &mut self,
        id: StageId,
        typed: &str,
    ) -> Result<Option<SetupChange>, NameProblem> {
        let Some(project) = self.stage(id).map(|stage| stage.project) else {
            return Ok(None);
        };
        let name = self.check_stage_name(project, typed, Some(id), |_| String::new())?;
        let to = StageTrait::Name(Some(name.into()));
        let ticket = self.setup.stages.change(id, to);
        Ok(ticket.map(SetupChange::Stage))
    }

    /// Without a colour it has the tint of its kind.
    pub fn recolor_stage(&mut self, id: StageId, color: Option<u64>) -> Option<SetupChange> {
        self.check_set_up_in(self.stage(id)?.project).ok()?;
        let ticket = self.setup.stages.change(id, StageTrait::Color(color))?;
        Some(SetupChange::Stage(ticket))
    }

    /// Moves a status one place towards the start or the end.
    pub fn move_stage(&mut self, id: StageId, is_later: bool) -> bool {
        let project = self.stage(id).map(|stage| stage.project);
        let Some(project) = project.filter(|it| self.check_set_up_in(*it).is_ok()) else {
            return false;
        };
        let stages = &mut self.setup.stages.items;
        let places: Vec<usize> = (0..stages.len())
            .filter(|ix| stages[*ix].project == project && stages[*ix].is_live())
            .collect();
        let Some(at) = places.iter().position(|ix| stages[*ix].id == id) else {
            return false;
        };
        let other = if is_later {
            Some(at + 1)
        } else {
            at.checked_sub(1)
        };
        let Some(other) = other.and_then(|other| places.get(other)) else {
            return false;
        };
        stages.swap(places[at], *other);
        true
    }

    /// Whether a project can do without a status. New work and finished work
    /// always need one.
    pub fn can_delete_stage(&self, id: StageId) -> bool {
        let Some(stage) = self.stage(id).filter(|stage| stage.is_live()) else {
            return false;
        };
        !matches!(stage.kind, TaskStatus::NotStarted | TaskStatus::Done)
            || self
                .stages(stage.project)
                .any(|other| other.id != id && other.kind == stage.kind)
    }

    /// Deletes a status and gives its tasks another one of the project.
    pub fn delete_stage(&mut self, id: StageId, into: StageId) -> Option<SetupChange> {
        let project = self.stage(id)?.project;
        self.check_set_up_in(project).ok()?;
        let is_target = |stage: &Stage| stage.project == project && stage.is_live();
        if id == into || !self.can_delete_stage(id) || !self.stage(into).is_some_and(is_target) {
            return None;
        }
        let fate = StageTrait::Fate(Fate::MovedTo(into));
        let ticket = self.setup.stages.change(id, fate)?;
        let tasks = self.tasks.values().filter(|task| task.stage == id);
        let mut tasks: Vec<_> = tasks.map(|task| task.id).collect();
        tasks.sort_unstable();
        for task in &tasks {
            self.carry_over(*task, into);
        }
        self.setup.stage_ends.push(StageEnd {
            ticket,
            stage: id,
            tasks,
            is_undone: false,
            passed: Vec::new(),
        });
        Some(SetupChange::Stage(ticket))
    }

    /// A status that returns takes the tasks along that did not move on since.
    pub(crate) fn undo_stage(
        &mut self,
        ticket: usize,
        standard: &dyn Fn(TaskStatus) -> String,
    ) -> bool {
        let mut ends = self.setup.stage_ends.iter();
        let end = ends.position(|end| end.ticket == ticket);
        let passed = end.map(|ix| self.path_of(self.setup.stage_ends[ix].stage));
        let Some(id) = self.setup.stages.undo(ticket) else {
            return false;
        };
        self.part_stage(id, standard);
        let (Some(ix), Some(passed)) = (end, passed) else {
            return true;
        };
        let end = &mut self.setup.stage_ends[ix];
        end.is_undone = true;
        end.passed.clone_from(&passed);
        let (stage, tasks) = (end.stage, std::mem::take(&mut end.tasks));
        let stood_in = passed.last().copied();
        let mut away = Vec::new();
        for id in tasks {
            let Some(now) = self.tasks.get(&id).map(|task| task.stage) else {
                away.push(id);
                continue;
            };
            if Some(now) == stood_in {
                self.carry_over(id, stage);
            } else {
                self.remember_stage(id, stage, &passed);
            }
        }
        self.setup.stage_ends[ix].tasks = away;
        true
    }

    /// Gives a status that returned a name of its own.
    fn part_stage(
        &mut self,
        id: StageId,
        standard: &dyn Fn(TaskStatus) -> String,
    ) -> Option<usize> {
        let said = |stage: &Stage| match &stage.name {
            Some(name) => name.to_string(),
            None => standard(stage.kind),
        };
        let stage = self.stage(id).filter(|stage| stage.is_live())?;
        let others = self.stages(stage.project).filter(|other| other.id != id);
        let others: Vec<_> = others.map(said).filter(|it| !it.is_empty()).collect();
        let name = numbered_name(&said(stage), LONGEST_NAME, &others)?;
        let to = StageTrait::Name(Some(name));
        self.setup.stages.change(id, to)
    }

    /// Takes over the statuses that a server says a project has. A deleted one
    /// stays, because a history may mention it and its end can be taken back.
    pub(crate) fn follow_stages(&mut self, project: ProjectId, wanted: &[Stage]) -> bool {
        let shown = self.stages(project);
        if shown.eq(wanted) {
            return false;
        }
        let gone: Vec<_> = self
            .stages(project)
            .filter(|it| wanted.iter().all(|other| other.id != it.id))
            .map(|it| (it.id, it.kind))
            .collect();
        for stage in wanted {
            let stages = &mut self.setup.stages;
            if stages.get(stage.id).is_none() {
                stages.items.push(stage.clone());
                continue;
            }
            stages.follow(stage.id, StageTrait::Name(stage.name.clone()));
            stages.follow(stage.id, StageTrait::Color(stage.color));
            stages.follow(stage.id, StageTrait::Fate(Fate::Live));
        }
        for (id, kind) in gone {
            let near = wanted.iter().find(|it| it.kind == kind);
            // Where its tasks went, they say themselves.
            if let Some(into) = near.or(wanted.first()) {
                let fate = StageTrait::Fate(Fate::MovedTo(into.id));
                self.setup.stages.follow(id, fate);
            }
        }
        let place = |id| wanted.iter().position(|it| it.id == id);
        let items = &mut self.setup.stages.items;
        items.sort_by_key(|it| (it.project != project, place(it.id).unwrap_or(usize::MAX)));
        true
    }

    /// The statuses that stood in for a deleted one, one after the other.
    fn path_of(&self, id: StageId) -> Vec<StageId> {
        let mut path = Vec::new();
        let mut id = id;
        while let Some(Fate::MovedTo(next)) = self.stage(id).map(|stage| stage.fate) {
            // Undo can close a circle.
            if path.contains(&next) {
                break;
            }
            path.push(next);
            id = next;
        }
        path
    }

    /// A task that is in another project for now finds its own status when it
    /// comes back, instead of one that only stood in for it.
    fn remember_stage(&mut self, id: TaskId, stage: StageId, passed: &[StageId]) {
        let Some(project) = self.stage(stage).map(|stage| stage.project) else {
            return;
        };
        let Some(task) = self.tasks.get_mut(id).filter(|it| it.project != project) else {
            return;
        };
        let mut former = task.former.iter_mut().rev();
        if let Some(key) = former.find(|key| key.project == project)
            && key.stage.is_some_and(|it| passed.contains(&it))
        {
            key.stage = Some(stage);
        }
    }

    /// The status that stands in for one of a task. If that was deleted, the
    /// task goes along when it returns.
    pub(crate) fn stand_in(&mut self, id: TaskId, stage: StageId) -> StageId {
        let path = self.path_of(stage);
        for left in [stage].into_iter().chain(path) {
            let mut ends = self.setup.stage_ends.iter_mut().rev();
            if let Some(end) = ends.find(|end| end.stage == left && !end.is_undone)
                && !end.tasks.contains(&id)
            {
                end.tasks.push(id);
            }
        }
        self.living_stage(stage)
    }

    /// Gives a task that returns the status it would have by now.
    pub(crate) fn settle_stage(&mut self, id: TaskId) {
        let Some(from) = self.tasks.get(&id).map(|task| task.stage) else {
            return;
        };
        let mut stage = from;
        let mut returned = Vec::new();
        for end in &mut self.setup.stage_ends {
            if end.is_undone && end.tasks.contains(&id) {
                end.tasks.retain(|task| *task != id);
                returned.push((end.stage, end.passed.clone()));
            }
        }
        // One may lead to the next, whatever came back first.
        for _ in 0..returned.len() {
            for (own, passed) in &returned {
                if passed.is_empty() || passed.contains(&stage) {
                    stage = *own;
                }
                self.remember_stage(id, *own, passed);
            }
        }
        let stage = self.stand_in(id, stage);
        if stage != from {
            self.carry_over(id, stage);
        }
    }
}

stored! {
    struct Stage { id, project, kind, name, color, fate }
    struct StageEnd { ticket, stage, tasks, is_undone, passed }
}

stored! {
    enum Fate { Live, MovedTo(it) }
    enum StageTrait { Name(it), Color(it), Fate(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const PROJECT: ProjectId = ProjectId(1);
    const SITE: ProjectId = ProjectId(2);
    /// In progress.
    const TASK: TaskId = TaskId(214);

    fn stage(workspace: &Workspace, kind: TaskStatus) -> StageId {
        workspace.stage_for(PROJECT, kind)
    }

    fn on(workspace: &Workspace) -> (StageId, TaskStatus) {
        let task = workspace.task(TASK).expect("it exists");
        (task.stage, task.status)
    }

    fn add(workspace: &mut Workspace, name: &str, kind: TaskStatus) -> StageId {
        workspace
            .add_stage(PROJECT, name, kind)
            .expect("a free name")
    }

    #[test]
    fn a_new_status_follows_the_others_of_its_kind() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, " Uji  lapangan ", TaskStatus::InReview);
        let kinds: Vec<_> = workspace.stages(PROJECT).map(|it| it.kind).collect();
        assert_eq!(kinds.len(), TaskStatus::ALL.len() + 1);
        assert!(kinds.is_sorted_by_key(|kind| *kind as u8));
        assert_eq!(
            workspace.stage(id).and_then(|it| it.name.as_deref()),
            Some("Uji lapangan")
        );
        assert_eq!(workspace.stage_uses(id), 0);

        assert!(workspace.set_task_stage(TASK, id));
        assert!(!workspace.set_task_stage(TASK, id));
        assert_eq!(on(&workspace), (id, TaskStatus::InReview));
        // It is in review already, so asking for that changes nothing.
        assert!(!workspace.set_task_status(TASK, TaskStatus::InReview));
        assert_eq!(on(&workspace).0, id);
    }

    #[test]
    fn names_are_free_once_per_project() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, "Uji", TaskStatus::InReview);
        let again = workspace.add_stage(PROJECT, "UJI", TaskStatus::Blocked);
        assert_eq!(again, Err(NameProblem::Taken));
        assert!(
            workspace
                .add_stage(SITE, "Uji", TaskStatus::Blocked)
                .is_ok()
        );
        let said = |kind| {
            if kind == TaskStatus::Done {
                "Selesai"
            } else {
                ""
            }
            .to_owned()
        };
        let check = |except, name| workspace.check_stage_name(PROJECT, name, except, said);
        assert_eq!(check(None, "selesai"), Err(NameProblem::Taken));
        assert_eq!(check(Some(id), "uji"), Ok("uji".to_owned()));
        assert_eq!(check(None, " "), Err(NameProblem::Missing));
        assert_eq!(check(None, &"a".repeat(25)), Err(NameProblem::TooLong));
    }

    #[test]
    fn looks_of_a_status_are_taken_back_in_any_order() {
        let mut workspace = mock::workspace();
        let id = stage(&workspace, TaskStatus::Blocked);
        let first = workspace.rename_stage(id, "Tertahan").expect("free");
        let second = workspace.rename_stage(id, "Menunggu").expect("free");
        let color = workspace.recolor_stage(id, Some(3)).expect("a new one");
        assert_eq!(workspace.recolor_stage(id, Some(3)), None);
        assert!(workspace.undo_setup(first.expect("changed")));
        let name = |workspace: &Workspace| {
            let stage = workspace.stage(id).expect("it exists");
            stage.name.as_deref().map(str::to_owned)
        };
        assert_eq!(name(&workspace).as_deref(), Some("Menunggu"));
        assert!(workspace.undo_setup(second.expect("changed")));
        assert_eq!(name(&workspace), None);
        assert!(workspace.undo_setup(color));
        assert!(!workspace.undo_setup(color));
        assert_eq!(workspace.stage(id).and_then(|it| it.color), None);
    }

    #[test]
    fn a_status_moves_past_its_neighbours() {
        let mut workspace = mock::workspace();
        let order = |workspace: &Workspace| -> Vec<_> {
            workspace.stages(PROJECT).map(|stage| stage.id).collect()
        };
        let before = order(&workspace);
        assert!(!workspace.move_stage(before[0], false));
        assert!(workspace.move_stage(before[0], true));
        assert_eq!(order(&workspace)[..2], [before[1], before[0]]);
        assert!(!workspace.move_stage(before[4], true));
        assert!(workspace.move_stage(before[0], false));
        assert_eq!(order(&workspace), before);
    }

    #[test]
    fn tasks_move_when_their_status_goes_and_return_with_it() {
        let mut workspace = mock::workspace();
        let from = on(&workspace).0;
        let review = stage(&workspace, TaskStatus::InReview);
        let uses = [from, review].map(|id| workspace.stage_uses(id));
        let history = workspace.task(TASK).expect("there").history.clone();
        assert_eq!(workspace.delete_stage(from, from), None);
        let change = workspace.delete_stage(from, review).expect("two statuses");
        assert_eq!(on(&workspace), (review, TaskStatus::InReview));
        assert_eq!(workspace.stage_uses(review), uses[0] + uses[1]);
        assert_eq!(workspace.stages(PROJECT).count(), 4);
        // Asking for work in progress leads to the nearest status.
        assert!(workspace.set_task_status(TaskId(216), TaskStatus::InProgress));
        assert_eq!(workspace.task(TaskId(216)).expect("there").stage, review);
        // One task moves on, so it stays where it is.
        assert!(workspace.set_task_status(TaskId(205), TaskStatus::Done));

        assert!(workspace.undo_setup(change));
        assert!(!workspace.undo_setup(change));
        assert_eq!(on(&workspace), (from, TaskStatus::InProgress));
        assert_eq!(workspace.task(TASK).expect("there").history, history);
        assert_eq!(
            workspace.task(TaskId(205)).expect("there").status,
            TaskStatus::Done
        );
    }

    #[test]
    fn statuses_deleted_one_after_another_return_in_any_order() {
        for newest_first in [true, false] {
            let mut workspace = mock::workspace();
            let from = on(&workspace).0;
            let review = stage(&workspace, TaskStatus::InReview);
            let blocked = stage(&workspace, TaskStatus::Blocked);
            let mut changes = [(from, review), (review, blocked)]
                .map(|(id, into)| workspace.delete_stage(id, into).expect("two"));
            assert_eq!(on(&workspace).0, blocked);
            if newest_first {
                changes.reverse();
            }
            for change in changes {
                assert!(workspace.undo_setup(change));
            }
            assert_eq!(on(&workspace), (from, TaskStatus::InProgress));
            let reviewed = workspace.task(TaskId(201)).expect("there");
            assert_eq!(reviewed.stage, review);
        }
    }

    #[test]
    fn a_deleted_task_agrees_with_the_statuses_when_it_returns() {
        let mut workspace = mock::workspace();
        let from = on(&workspace).0;
        let review = stage(&workspace, TaskStatus::InReview);
        // The task goes first.
        let deleted = workspace.delete_task(TASK).expect("it exists");
        let change = workspace.delete_stage(from, review).expect("two");
        assert!(workspace.restore_task(&deleted));
        assert_eq!(on(&workspace), (review, TaskStatus::InReview));
        // The status returns while the task is away.
        let deleted = workspace.delete_task(TASK).expect("it exists");
        assert!(workspace.undo_setup(change));
        assert!(workspace.restore_task(&deleted));
        assert_eq!(on(&workspace), (from, TaskStatus::InProgress));
    }

    #[test]
    fn new_and_finished_work_always_have_a_status() {
        let mut workspace = mock::workspace();
        let [new, done, blocked] = [
            TaskStatus::NotStarted,
            TaskStatus::Done,
            TaskStatus::Blocked,
        ]
        .map(|kind| stage(&workspace, kind));
        assert!(!workspace.can_delete_stage(new));
        assert_eq!(workspace.delete_stage(done, new), None);
        assert!(workspace.can_delete_stage(blocked));
        let sent = add(&mut workspace, "Terkirim", TaskStatus::Done);
        assert!(workspace.can_delete_stage(done));
        assert!(workspace.delete_stage(done, sent).is_some());
        assert_eq!(stage(&workspace, TaskStatus::Done), sent);
    }

    #[test]
    fn a_task_keeps_its_kind_of_status_in_another_project() {
        let mut workspace = mock::workspace();
        let id = add(&mut workspace, "Uji", TaskStatus::InReview);
        workspace.set_task_stage(TASK, id);
        let moved = workspace.move_to_project(TASK, SITE).expect("another");
        let there = workspace.stage(on(&workspace).0).expect("it exists");
        assert_eq!((there.project, there.kind), (SITE, TaskStatus::InReview));
        assert!(!workspace.set_task_stage(TASK, id));
        assert!(workspace.undo_place(&moved));
        assert_eq!(on(&workspace), (id, TaskStatus::InReview));
    }
}
