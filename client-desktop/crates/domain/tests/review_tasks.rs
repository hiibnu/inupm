//! Long random walks through what people do with tasks, and what people take
//! back after something else changed.

use std::collections::{HashMap, HashSet};

use inupm_domain::{
    ApprovalDraft, ApprovalKind, DeletedComment, DeletedStep, DeletedTask, Due, Group, MemberId,
    PlaceChange, Placement, Priority, ProjectId, Quarter, Query, Relation, RelationChange, Repeat,
    SetupChange, StepMove, StepTask, TagChange, TagId, Task, TaskDraft, TaskId, TaskStatus,
    Workspace, mock,
};

/// The same numbers for the same seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).expect("a small number")
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.roll(from.len())])
    }
}

/// What an offer to undo holds.
enum Undo {
    Made(Vec<TaskId>),
    Deleted(Box<DeletedTask>),
    Place(PlaceChange),
    Relation(RelationChange),
    Setup(SetupChange),
    Tag(TagChange),
    Step(DeletedStep),
    StepMoved(StepMove),
    StepTask(StepTask),
    Comment(DeletedComment),
}

impl Undo {
    /// Fails for a task that cannot become private for now.
    fn apply(&self, data: &mut Workspace) -> bool {
        match self {
            Self::Made(tasks) => {
                data.unmake_tasks(tasks);
            }
            Self::Deleted(task) => {
                data.restore_task(task);
            }
            Self::Place(change) => return data.undo_place(change),
            Self::Relation(change) => {
                _ = data.undo_relation(*change);
            }
            Self::Setup(change) => {
                data.undo_setup(*change);
            }
            Self::Tag(change) => {
                data.undo_tag_change(*change);
            }
            Self::Step(step) => {
                data.restore_step(step);
            }
            Self::StepMoved(change) => {
                data.undo_step_move(change);
            }
            Self::StepTask(change) => {
                data.undo_step_task(change);
            }
            Self::Comment(comment) => {
                data.restore_comment(comment);
            }
        }
        true
    }
}

fn ids(data: &Workspace) -> Vec<TaskId> {
    data.tasks().map(|task| task.id).collect()
}

fn projects(data: &Workspace) -> Vec<ProjectId> {
    data.projects().iter().map(|project| project.id).collect()
}

/// One thing that the interface offers to take back.
fn step(data: &mut Workspace, dice: &mut Dice, on: &[TaskId]) -> Option<(String, Undo)> {
    let task = dice.pick(on)?;
    let other = dice.pick(on)?;
    let project = dice.pick(&projects(data))?;
    let kind = dice.roll(17);
    let said = format!("{kind}: {task:?} {other:?} {project:?}");
    let undo = match kind {
        0 | 1 => Undo::Deleted(Box::new(data.delete_task(task)?)),
        2 | 3 => Undo::Place(data.move_to_project(task, project)?),
        4 | 5 => Undo::Place(data.set_parent(task, Some(other))?),
        6 => Undo::Place(data.set_parent(task, None)?),
        7 | 8 => {
            let relation = dice.pick(&Relation::ALL);
            Undo::Relation(data.set_relation(task, other, relation).ok()?)
        }
        9 => Undo::Made(data.duplicate_task(task, "Salinan", dice.roll(2) == 0)),
        10 => Undo::Made(vec![data.create_task(&TaskDraft {
            title: "Baru".into(),
            ..TaskDraft::blank(project, data.me())
        })?]),
        11 => {
            let stages: Vec<_> = data.stages(project).map(|stage| stage.id).collect();
            let (id, into) = (dice.pick(&stages)?, dice.pick(&stages)?);
            Undo::Setup(data.delete_stage(id, into)?)
        }
        12 => {
            let tags: Vec<_> = data.used_tags().iter().map(|tag| tag.id).collect();
            let (id, into) = (dice.pick(&tags)?, dice.pick(&tags)?);
            Undo::Tag(match dice.roll(3) {
                0 => data.delete_tag(id)?,
                1 => data.merge_tags(id, into)?,
                _ => {
                    let name = format!("nama {}", dice.roll(6));
                    data.rename_tag(id, &name).ok()??
                }
            })
        }
        13 => {
            let steps: Vec<_> = data.task(task)?.steps.iter().map(|it| it.id).collect();
            Undo::Step(data.delete_step(task, dice.pick(&steps)?)?)
        }
        14 => {
            let steps: Vec<_> = data.task(task)?.steps.iter().map(|it| it.id).collect();
            Undo::StepMoved(data.move_step(task, dice.pick(&steps)?, dice.pick(&steps))?)
        }
        15 => {
            let steps: Vec<_> = data.task(task)?.steps.iter().map(|it| it.id).collect();
            Undo::StepTask(data.make_step_a_task(task, dice.pick(&steps)?, dice.roll(2) == 0)?)
        }
        _ => {
            let comments = &data.task(task)?.comments;
            let own: Vec<_> = comments
                .iter()
                .filter(|it| it.author == data.me())
                .collect();
            let id = dice.pick(&own)?.id;
            Undo::Comment(data.delete_comment(task, id)?)
        }
    };
    Some((said, undo))
}

/// A change that nobody offers to take back.
fn change(data: &mut Workspace, dice: &mut Dice) -> Option<String> {
    let task = dice.pick(&ids(data))?;
    let other = dice.pick(&ids(data))?;
    let kind = dice.roll(12);
    let member = MemberId(1 + dice.roll(6) as u64);
    match kind {
        0 | 1 => {
            data.set_task_status(task, dice.pick(&TaskStatus::ALL)?);
        }
        2 => {
            data.set_task_owner(task, member);
        }
        3 => {
            data.set_helpers(task, &[member, data.me()]);
        }
        4 => {
            let day = 80 + u32::try_from(dice.roll(40)).ok()?;
            data.set_task_due(task, Some(Due::on(day)));
        }
        5 => {
            data.set_task_repeat(task, Some(Repeat::Weekly));
        }
        6 => {
            data.create_subtask(task, "Bagian");
        }
        7 => {
            data.add_step(task, "Langkah");
        }
        8 => {
            data.comment(task, "Catatan");
        }
        9 => {
            let name = format!("nama {}", dice.roll(6));
            let tag = data.tag_named(&name).ok()?;
            data.set_tagged(task, tag, dice.roll(3) > 0);
        }
        10 => {
            let priority = dice.pick(&Priority::ALL)?;
            data.move_task(task, Group::Priority(priority), Placement::After(other));
        }
        _ => {
            let day = data.task(task)?.due?.day();
            data.move_task_to_day(task, day + 1);
        }
    }
    Some(format!("change {kind}: {task:?} {other:?}"))
}

/// Everything that has to hold whatever people did.
fn check(data: &Workspace) -> Result<(), String> {
    let mut keys: HashMap<String, TaskId> = HashMap::new();
    let mut seen = HashSet::new();
    for task in data.tasks() {
        let id = task.id;
        if !seen.insert(id) {
            return Err(format!("{id:?} twice in the order"));
        }
        let own: HashSet<_> = task
            .searchable_keys()
            .split(' ')
            .map(String::from)
            .collect();
        for key in own {
            if let Some(other) = keys.insert(key.clone(), id) {
                return Err(format!("{key} is {other:?} and {id:?}"));
            }
        }
        check_ties(data, task)?;
        let stage = data.stage(task.stage()).ok_or("no stage")?;
        if !data.is_stage_live(stage.id)
            || stage.project != task.project
            || stage.kind != task.status
        {
            return Err(format!("{id:?} has a wrong status"));
        }
        if task.status == TaskStatus::Done && task.repeat().is_some() {
            return Err(format!("{id:?} is done and repeats"));
        }
        if !task.dates().is_possible() {
            return Err(format!("{id:?} starts after it is due"));
        }
        let tags = data.tags_on(task);
        if tags.iter().collect::<HashSet<_>>().len() != tags.len() {
            return Err(format!("{id:?} has a tag twice"));
        }
        if data.is_private_task(id) && (task.owner != data.me() || task.helpers().count() > 0) {
            return Err(format!("{id:?} is private and shared"));
        }
    }
    for item in data.inbox() {
        if let Some(id) = item.source.task()
            && data.task(id).is_none()
        {
            return Err(format!("news about {id:?}, which is gone"));
        }
    }
    let names: Vec<_> = data
        .used_tags()
        .iter()
        .map(|it| it.name.to_lowercase())
        .collect();
    if names.iter().collect::<HashSet<_>>().len() != names.len() {
        return Err(format!("a tag name twice: {names:?}"));
    }
    Ok(())
}

fn check_ties(data: &Workspace, task: &Task) -> Result<(), String> {
    let id = task.id;
    if let Some(whole) = data.parent_of(id) {
        let count = data.subtasks(whole.id).filter(|part| part.id == id).count();
        if count != 1 || data.parent_of(whole.id).is_some() || data.subtasks(id).next().is_some() {
            return Err(format!("{id:?} is a part of {:?} wrongly", whole.id));
        }
    }
    for (relation, other) in data.relations(id) {
        if data.relation(other.id, id) != Some(relation.opposite()) {
            return Err(format!("{id:?} and {:?} disagree", other.id));
        }
        if data.is_private_task(id) != data.is_private_task(other.id) {
            return Err(format!("{:?} shows {id:?} though one is private", other.id));
        }
    }
    let mut waits = vec![id];
    let mut next = 0;
    while let Some(&at) = waits.get(next) {
        next += 1;
        for (relation, other) in data.relations(at) {
            if relation == Relation::BlockedBy {
                if other.id == id {
                    return Err(format!("{id:?} waits for itself"));
                }
                if !waits.contains(&other.id) {
                    waits.push(other.id);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn nothing_breaks_whatever_people_do_and_take_back() {
    for seed in 1..=70 {
        let (mut data, mut dice) = (mock::workspace(), Dice(seed * 7919));
        let (mut said, mut undos) = (Vec::new(), Vec::new());
        for _ in 0..150 {
            match dice.roll(3) {
                0 => said.extend(change(&mut data, &mut dice)),
                1 => {
                    let all = ids(&data);
                    if let Some((words, undo)) = step(&mut data, &mut dice, &all) {
                        said.push(words);
                        undos.push(undo);
                    }
                }
                _ if undos.is_empty() => {}
                _ => {
                    let undo = undos.remove(dice.roll(undos.len()));
                    undo.apply(&mut data);
                    said.push("undo".into());
                }
            }
            if let Err(problem) = check(&data) {
                let last = said.split_off(said.len().saturating_sub(12));
                panic!("seed {seed}: {problem}\n{last:#?}");
            }
        }
    }
}

/// Everything about the tasks but their history.
fn picture(data: &Workspace) -> Vec<String> {
    let tasks = data.tasks().map(|task| {
        let relations: Vec<_> = data.relations(task.id);
        let relations: HashMap<_, _> = relations
            .iter()
            .map(|(it, other)| (other.id, *it))
            .collect();
        let mut related: Vec<_> = relations.into_iter().collect();
        related.sort();
        let tags: Vec<_> = data
            .tags_on(task)
            .iter()
            .map(|id| data.tag(*id).map(|it| it.name.clone()))
            .collect();
        format!(
            "{:?} {} {} {:?} {:?} {:?} {:?} {:?} {:?} {related:?} {tags:?}",
            task.id,
            task.key,
            task.title,
            task.stage(),
            data.parent_of(task.id).map(|whole| whole.id),
            data.subtasks(task.id)
                .map(|part| part.id)
                .collect::<Vec<_>>(),
            task.steps,
            task.comments,
            task.files,
        )
    });
    tasks.collect()
}

#[test]
fn taking_everything_back_in_any_order_restores_everything() {
    for seed in 1..=120 {
        let (mut data, mut dice) = (mock::workspace(), Dice(seed * 104_729));
        for task in ids(&data).into_iter().take(6) {
            data.comment(task, "Catatan");
        }
        let before = picture(&data);
        // Whoever brings back a deleted copy wants the copy, so only what was
        // there at first is changed here.
        let first = ids(&data);
        let (mut said, mut undos) = (Vec::new(), Vec::new());
        while undos.len() < 2 + dice.roll(8) {
            if let Some((words, undo)) = step(&mut data, &mut dice, &first) {
                said.push(words);
                undos.push(undo);
            }
        }
        let (is_shuffled, mut tries) = (seed % 2 == 0, 0);
        while !undos.is_empty() {
            let ix = if is_shuffled {
                dice.roll(undos.len())
            } else {
                undos.len() - 1
            };
            said.push(format!("undo {ix}"));
            let undo = undos.remove(ix);
            if !undo.apply(&mut data) {
                undos.insert(0, undo);
                tries += 1;
                assert!(tries < 200, "seed {seed}: stuck\n{said:#?}");
            }
        }
        let after = picture(&data);
        let lost: Vec<_> = before
            .iter()
            .zip(&after)
            .filter(|(old, new)| old != new)
            .collect();
        assert!(
            lost.is_empty() && before.len() == after.len(),
            "seed {seed}, shuffled: {is_shuffled}\n{said:#?}\n{lost:#?}"
        );
    }
}

fn tag_names(data: &Workspace, id: TaskId) -> Vec<String> {
    let tags = data.tags_on(data.task(id).expect("a task"));
    let names = tags.iter().filter_map(|tag| data.tag(*tag));
    names.map(|tag| tag.name.to_string()).collect()
}

/// Has the tags "Vendor" and "Data".
const TAGGED: TaskId = TaskId(1046);
const VENDOR: TagId = TagId(2);
const DATA: TagId = TagId(5);

#[test]
fn a_deleted_tag_returns_to_a_task_whose_tags_changed_meanwhile() {
    let mut data = mock::workspace();
    let new = data.tag_named("Baru").expect("a good name");
    let change = data.delete_tag(VENDOR).expect("it exists");
    assert!(data.set_tags(TAGGED, &[new, DATA]));
    assert_eq!(tag_names(&data, TAGGED), ["Baru", "Data"]);
    assert!(data.undo_tag_change(change));
    assert_eq!(tag_names(&data, TAGGED), ["Baru", "Data", "Vendor"]);
}

#[test]
fn taking_a_drop_on_a_tag_back_keeps_later_tags() {
    let mut data = mock::workspace();
    let new = data.tag_named("Baru").expect("a good name");
    let late = data.tag_named("Belakangan").expect("a good name");
    assert!(data.set_tags(TAGGED, &[new, DATA]));
    assert!(data.set_tagged(TAGGED, late, true));
    assert!(data.undo_tagging(TAGGED, &[VENDOR, DATA], &[new, DATA]));
    assert_eq!(tag_names(&data, TAGGED), ["Vendor", "Data", "Belakangan"]);
}

#[test]
fn a_name_that_goes_back_leaves_the_tag_of_a_deleted_task_alone() {
    let mut data = mock::workspace();
    let old = data.tag_named("Mitra").expect("a good name");
    let task = data.tasks().find(|task| data.tags_on(task).is_empty());
    let task = task.expect("one without tags").id;
    assert!(data.set_tagged(task, old, true));
    let deleted = data.delete_task(task).expect("it exists");
    let change = data.rename_tag(VENDOR, "Mitra").expect("a free name");
    assert!(data.undo_tag_change(change.expect("a new name")));
    assert!(data.restore_task(&deleted));
    assert_eq!(tag_names(&data, task), ["Mitra"]);
    assert_eq!(tag_names(&data, TAGGED), ["Vendor", "Data"]);
}

#[test]
fn every_link_of_a_goal_goes_back_on_its_own() {
    let mut data = mock::workspace();
    let goal = data.goals(Quarter::of(data.now())).next().expect("a goal");
    let (id, linked) = (goal.id, goal.plan.tasks.clone());
    let free = data.possible_goal_tasks(id, &Query::default());
    let first = data.link_goal_task(id, free[0], true).expect("new");
    data.link_goal_task(id, free[1], true).expect("new");
    assert!(data.undo_setup(first));
    let now = |data: &Workspace| data.goal(id).expect("a goal").plan.tasks.clone();
    assert_eq!(now(&data), [&linked[..], &[free[1]]].concat());

    // Another title does not forget what was linked since.
    let mut plan = data.goal(id).expect("a goal").plan.clone();
    plan.title = "Judul lain".into();
    let titled = data.save_goal(Some(id), plan).expect("complete").1;
    data.link_goal_task(id, free[2], true).expect("new");
    assert!(data.undo_setup(titled.expect("a new title")));
    assert_eq!(now(&data), [&linked[..], &free[1..3]].concat());

    // A task returns to its place.
    let removed = data.link_goal_task(id, free[1], false).expect("linked");
    assert!(data.undo_setup(removed));
    assert_eq!(now(&data), [&linked[..], &free[1..3]].concat());
}

#[test]
fn a_new_task_that_is_done_does_not_repeat() {
    let mut data = mock::workspace();
    let id = data.create_task(&TaskDraft {
        title: "Sudah".into(),
        status: TaskStatus::Done,
        due: Some(Due::on(100)),
        repeat: Some(Repeat::Weekly),
        ..TaskDraft::blank(ProjectId(1), data.me())
    });
    let task = data.task(id.expect("a task")).expect("a task");
    assert_eq!((task.status, task.repeat()), (TaskStatus::Done, None));
}

#[test]
fn work_that_repeats_goes_on_when_its_status_is_deleted() {
    let mut data = mock::workspace();
    let done = data.stage_for(ProjectId(1), TaskStatus::Done);
    let task = data.tasks().find(|task| {
        task.project == ProjectId(1) && task.status == TaskStatus::InProgress && task.due.is_some()
    });
    let (id, stage) = task.map(|task| (task.id, task.stage())).expect("a task");
    assert!(data.set_task_repeat(id, Some(Repeat::Weekly)));
    let count = data.tasks().count();
    let change = data.delete_stage(stage, done).expect("not the last one");
    assert!(data.tasks().count() > count);
    assert_eq!(data.task(id).expect("a task").repeat(), None);
    assert!(data.undo_setup(change));
    assert_eq!(data.tasks().count(), count);
    let task = data.task(id).expect("a task");
    assert_eq!((task.stage(), task.repeat()), (stage, Some(Repeat::Weekly)));
}

#[test]
fn a_task_that_people_were_asked_about_cannot_become_private() {
    let mut data = mock::workspace();
    let private = data.projects().into_iter().find(|it| it.is_private());
    let private = private.expect("a private project").id;
    let id = data.create_task(&TaskDraft {
        title: "Laptop baru".into(),
        ..TaskDraft::blank(ProjectId(1), data.me())
    });
    let id = id.expect("a task");
    assert!(data.can_be_private(id));
    let asked = ApprovalDraft {
        kind: ApprovalKind::Other,
        title: "Laptop baru".into(),
        note: String::new(),
        files: Vec::new(),
        approvers: vec![MemberId(2)],
        is_in_order: false,
        task: Some(id),
        chat: None,
    };
    data.ask_approval(asked).expect("complete");
    assert!(!data.can_be_private(id));
    assert!(data.move_to_project(id, private).is_none());
}

const PRIVATE: ProjectId = ProjectId(4);

fn new_task(data: &mut Workspace, project: ProjectId) -> TaskId {
    let draft = TaskDraft {
        title: "Tugas".into(),
        ..TaskDraft::blank(project, data.me())
    };
    data.create_task(&draft).expect("a task")
}

#[test]
fn a_task_that_leaves_the_private_ones_does_not_name_them() {
    let mut data = mock::workspace();
    let first = new_task(&mut data, PRIVATE);
    let second = new_task(&mut data, PRIVATE);
    data.set_relation(first, second, Some(Relation::Blocks))
        .expect("both are private");
    let moved = data.move_to_project(first, ProjectId(1)).expect("a move");
    assert_eq!(data.relations(first).len(), 0);
    assert_eq!(data.relation(second, first), None);
    // Both know each other again.
    assert!(data.undo_place(&moved));
    assert_eq!(data.relation(first, second), Some(Relation::Blocks));
}

#[test]
fn a_linked_task_that_becomes_private_no_longer_counts() {
    let mut data = mock::workspace();
    let task = new_task(&mut data, ProjectId(1));
    let goals: Vec<_> = data.goals(Quarter::of(data.now())).collect();
    let goal = goals
        .iter()
        .find(|goal| !goal.plan.projects.contains(&ProjectId(1)));
    let id = goal.expect("a goal of others").id;
    let count = |data: &Workspace| data.goal_tasks(data.goal(id).expect("a goal")).len();
    let before = count(&data);
    data.link_goal_task(id, task, true).expect("new");
    assert_eq!(count(&data), before + 1);
    data.move_to_project(task, PRIVATE).expect("a move");
    assert_eq!(count(&data), before);
}

#[test]
fn a_move_that_changed_the_status_gives_it_back() {
    let mut data = mock::workspace();
    let (portal, audit) = (ProjectId(1), ProjectId(3));
    let gone = data.stage_for(portal, TaskStatus::InProgress);
    let into = data.stage_for(portal, TaskStatus::InReview);
    data.delete_stage(gone, into).expect("not the last one");
    let id = new_task(&mut data, audit);
    assert!(data.set_task_status(id, TaskStatus::InProgress));
    let moved = data.move_to_project(id, portal).expect("a move");
    assert_ne!(
        data.task(id).expect("a task").status,
        TaskStatus::InProgress
    );
    assert!(data.undo_place(&moved));
    assert_eq!(
        data.task(id).expect("a task").status,
        TaskStatus::InProgress
    );
}

/// Few tasks that lie close together, so that short walks tie them often.
#[test]
fn short_walks_among_few_tasks_are_taken_back_completely() {
    let few = [214, 199, 207, 220].map(TaskId);
    for seed in 1..=600 {
        let (mut data, mut dice) = (mock::workspace(), Dice(seed * 7879));
        for task in few {
            data.add_step(task, "Langkah");
        }
        let family = |data: &Workspace| {
            let tasks = data.tasks().map(|task| {
                let parts: Vec<_> = data.subtasks(task.id).map(|part| part.id).collect();
                (task.id, data.parent_of(task.id).map(|it| it.id), parts)
            });
            tasks.collect::<Vec<_>>()
        };
        let before = family(&data);
        let (mut said, mut undos) = (Vec::new(), Vec::new());
        for _ in 0..40 {
            if undos.len() == 5 {
                break;
            }
            let kind = [0, 0, 4, 4, 6, 9, 15][dice.roll(7)];
            let (Some(task), Some(other)) = (dice.pick(&few), dice.pick(&few)) else {
                continue;
            };
            let undo = match kind {
                0 => data.delete_task(task).map(|it| Undo::Deleted(Box::new(it))),
                4 => data.set_parent(task, Some(other)).map(Undo::Place),
                6 => data.set_parent(task, None).map(Undo::Place),
                9 => Some(Undo::Made(data.duplicate_task(task, "Salinan", false))),
                _ => {
                    let step = data.task(task).and_then(|it| Some(it.steps.first()?.id));
                    step.and_then(|step| data.make_step_a_task(task, step, true))
                        .map(Undo::StepTask)
                }
            };
            if let Some(undo) = undo {
                said.push(format!("{kind}: {task:?} {other:?}"));
                undos.push(undo);
            }
        }
        while !undos.is_empty() {
            let ix = dice.roll(undos.len());
            said.push(format!("undo {ix}"));
            undos.remove(ix).apply(&mut data);
            check(&data).unwrap_or_else(|problem| panic!("seed {seed}: {problem}\n{said:#?}"));
        }
        let after = family(&data);
        let mut lost = before.iter().zip(&after).filter(|(a, b)| a != b);
        assert_eq!(lost.next(), None, "seed {seed}\n{said:#?}");
        assert_eq!(before.len(), after.len(), "seed {seed}\n{said:#?}");
    }
}
