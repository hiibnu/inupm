//! Puts tasks, everything that hangs on them, and their order on the screen.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;

use super::{
    convert::{self, Sources},
    convert_tasks,
    view::View,
    write::{put, put_text},
};
use crate::{
    Change, ChangeKind, FieldId, Handoff, Moment, ProjectId, Task, TaskId, Workspace,
    relations::Bond, repeat::FollowUp, task::FormerKey,
};

pub(super) fn write_tasks(screen: &mut Workspace, view: &View, files: &Sources) -> bool {
    let mut is_changed = false;
    let mut count = 0;
    let mut parts: HashMap<TaskId, Vec<TaskId>> = HashMap::new();
    for id in &view.order {
        let whole = view.tasks.get(id).and_then(|it| it.details.whole);
        if let Some(whole) = whole {
            parts.entry(whole.into()).or_default().push(*id);
        }
    }
    let is_same_around = screen.tasks.stay_among(&view.projects, screen.utc_offset);
    let utc_offset = screen.utc_offset;
    let mut steps = Vec::new();
    for (id, task) in &view.tasks {
        let has_step_log = screen.step_log.contains_key(id);
        let parts = parts.get(id).map_or(&[][..], |it| it);
        if is_same_around && !has_step_log && screen.tasks.is_known_with(*id, task, parts) {
            count += 1;
            continue;
        }
        let Some(prefix) = view.projects.get(&task.project.into()) else {
            continue;
        };
        count += 1;
        let created = created(task, screen.utc_offset);
        if !screen.tasks.contains_key(id) {
            is_changed = true;
            screen.tasks.insert(*id, blank_task(*id, task));
        }
        let Some(shown) = screen.tasks.get_mut(*id) else {
            continue;
        };
        let (spot, project) = (shown.spot(), shown.project);
        is_changed |= put_text(&mut shown.title, &task.title);
        is_changed |= put_text(&mut shown.description, &task.description);
        is_changed |= put(&mut shown.project, task.project.into());
        is_changed |= put(&mut shown.number, task.number);
        if !has_key(&shown.key, &prefix.prefix, task.number) {
            shown.key = format!("{}-{}", prefix.prefix, task.number).into();
            is_changed = true;
        }
        is_changed |= put(&mut shown.stage, task.stage.into());
        is_changed |= put(&mut shown.status, view.status(task));
        is_changed |= put(&mut shown.priority, convert::priority(task.priority));
        is_changed |= put(&mut shown.owner, task.owner.into());
        let dates = convert::dates(task.dates);
        is_changed |= put(&mut shown.start, dates.start);
        is_changed |= put(&mut shown.due, dates.due);
        // Nobody else would see what this device alone wrote down.
        if !is_only(&shown.history, &created) {
            shown.history = vec![created];
            is_changed = true;
        }
        if !convert_tasks::is_same_files(&shown.files, &task.details.files, files) {
            shown.files = convert_tasks::task_files(&task.details.files, files, utc_offset);
            is_changed = true;
        }
        is_changed |= write_told(shown, &task.details, view.me, utc_offset);
        is_changed |= write_details(shown, &task.details, view);
        if shown.subtasks != parts {
            shown.subtasks = parts.to_vec();
            is_changed = true;
        }
        if !is_same_steps(shown, task) {
            shown.steps = task.details.steps.iter().map(convert_tasks::step).collect();
            is_changed = true;
        }
        if has_step_log {
            steps.push((*id, shown.steps.iter().map(|it| it.id).collect::<Vec<_>>()));
        }
        let parent = task.details.whole.map(Into::into);
        let whole = std::mem::replace(&mut shown.parent, parent);
        if whole != parent {
            is_changed = true;
            if screen.parent_log.knows(*id) {
                screen.parent_log.note(*id, whole, parent);
            }
        }
        // The server gives another number than this device guessed, which is no
        // move.
        let now = shown.spot();
        if project != shown.project && screen.spot_log.knows(*id) {
            screen.spot_log.note(*id, spot, now);
        }
        if is_same_task(shown, task) {
            screen
                .tasks
                .is_the_same(*id, Arc::clone(task), !parts.is_empty());
        }
    }
    for (task, steps) in steps {
        screen.follow_steps(task, &steps);
    }
    if screen.tasks.len() > count {
        is_changed |= drop_gone(screen, view);
    }
    write_bonds(screen, view) || is_changed
}

fn drop_gone(screen: &mut Workspace, view: &View) -> bool {
    let shown = screen.tasks.keys();
    let gone = shown.filter(|id| !view.tasks.contains_key(id));
    let gone: HashSet<_> = gone.copied().collect();
    if gone.is_empty() {
        return false;
    }
    let is_gone = |id: Option<TaskId>| id.is_some_and(|id| gone.contains(&id));
    screen.tasks.keep_only(|id| !gone.contains(&id));
    screen.task_order.retain(|id| !gone.contains(id));
    screen.inbox.retain(|item| !is_gone(item.source.task()));
    true
}

/// Whether nothing that the two say by themselves differs, neither for the
/// screen nor for the server.
fn is_same_task(shown: &Task, task: &wire::Task) -> bool {
    let details = &task.details;
    let helpers = details.helpers.iter().map(|it| it.get());
    let tags = details.tags.iter().map(|it| it.get());
    let files = details.files.iter().map(|it| it.file.id.get());
    *shown.title == *task.title
        && *shown.description == *task.description
        && shown.project.0 == task.project.get()
        && shown.number == task.number
        && shown.stage.0 == task.stage.get()
        && shown.priority == convert::priority(task.priority)
        && shown.owner.0 == task.owner.get()
        && shown.dates() == convert::dates(task.dates)
        && shown.parent.map(|it| it.0) == details.whole.map(wire::TaskId::get)
        && shown.helpers.iter().map(|it| it.0).eq(helpers)
        && shown.tags.iter().map(|it| it.0).eq(tags)
        && convert_tasks::is_same_values(&shown.fields, &details.values)
        && shown.repeat == details.repeat.and_then(convert_tasks::repeat)
        && shown.files.iter().map(|it| it.file.id.0).eq(files)
        && is_same_steps(shown, task)
}

fn is_only(history: &[Change], created: &Change) -> bool {
    matches!(history, [it] if it == created)
}

fn is_same_steps(shown: &Task, task: &wire::Task) -> bool {
    let (shown, known) = (&shown.steps, &task.details.steps);
    let mut pairs = shown.iter().zip(known);
    shown.len() == known.len()
        && pairs.all(|(shown, known)| convert_tasks::is_same_step(shown, known))
}

/// Everything that a screen shows as the record has it. What only the diff
/// understands, such as a tag that was merged, stays as it is there too.
fn write_details(shown: &mut Task, details: &wire::TaskDetails, view: &View) -> bool {
    let mut is_changed = false;
    let helpers = details.helpers.iter().map(|it| it.get());
    if !shown.helpers.iter().map(|it| it.0).eq(helpers) {
        shown.helpers = details.helpers.iter().map(|it| (*it).into()).collect();
        is_changed = true;
    }
    let tags = details.tags.iter().map(|it| it.get());
    if !shown.tags.iter().map(|it| it.0).eq(tags) {
        shown.tags = details.tags.iter().map(|it| (*it).into()).collect();
        is_changed = true;
    }
    is_changed | write_values(shown, details, view) | write_former(shown, details, view)
}

/// What the task says in fields that are deleted, or in another project, is in
/// no record. It stays here in case they return.
fn write_values(shown: &mut Task, details: &wire::TaskDetails, view: &View) -> bool {
    if convert_tasks::is_same_values(&shown.fields, &details.values) {
        return false;
    }
    let mut is_changed = false;
    for known in &details.values {
        let id = FieldId::from(known.field);
        let ix = shown.fields.iter().position(|(field, _)| *field == id);
        if ix.is_some_and(|ix| convert_tasks::is_same_value(&shown.fields[ix].1, &known.value)) {
            continue;
        }
        let Some(value) = convert_tasks::value(&known.value) else {
            continue;
        };
        is_changed = true;
        match ix {
            Some(ix) => shown.fields[ix].1 = value,
            None => shown.fields.push((id, value)),
        }
    }
    let project = view.projects.get(&shown.project);
    let count = shown.fields.len();
    shown.fields.retain(|(field, _)| {
        let is_it = |id: wire::FieldId| id.get() == field.0;
        let is_living = project.is_some_and(|it| it.fields.iter().any(|it| is_it(it.id)));
        !is_living || details.values.iter().any(|it| is_it(it.field))
    });
    is_changed || shown.fields.len() != count
}

fn former_keys<'a>(
    details: &'a wire::TaskDetails,
    view: &'a View,
) -> impl Iterator<Item = (ProjectId, u32, &'a str)> {
    details.former.iter().filter_map(|key| {
        let prefix = view.projects.get(&key.project.into())?.prefix.as_str();
        Some((ProjectId::from(key.project), key.number, prefix))
    })
}

fn is_same_former(shown: &Task, details: &wire::TaskDetails, view: &View) -> bool {
    let mut known = former_keys(details, view);
    let is_same = |key: &FormerKey| {
        known.next().is_some_and(|(project, number, prefix)| {
            (key.project, key.number) == (project, number) && has_key(&key.key, prefix, number)
        })
    };
    shown.former.iter().all(is_same) && known.next().is_none()
}

fn write_former(shown: &mut Task, details: &wire::TaskDetails, view: &View) -> bool {
    if is_same_former(shown, details, view) {
        return false;
    }
    let before = std::mem::take(&mut shown.former);
    let keys = former_keys(details, view).map(|(project, number, prefix)| {
        let known = before.iter().rev().find(|it| it.project == project);
        FormerKey {
            project,
            number,
            key: format!("{prefix}-{number}").into(),
            stage: known.and_then(|it| it.stage),
            landed: known.and_then(|it| it.landed),
        }
    });
    shown.former = keys.collect();
    true
}

/// A relation between a private task and one that is not stays aside, because
/// the server let go of it and the task may come back.
fn write_bonds(screen: &mut Workspace, view: &View) -> bool {
    let mut wanted = Vec::with_capacity(screen.bonds.len());
    for task in view.tasks.values() {
        for it in &task.details.relations {
            if let Some(relation) = convert_tasks::relation(it.kind) {
                let bond = Bond::between(task.id.into(), it.other.into(), relation);
                let (one, other, relation) = bond.parts();
                wanted.push(((one, other), relation));
            }
        }
    }
    wanted.sort_unstable_by_key(|(pair, _)| *pair);
    wanted.dedup_by_key(|(pair, _)| *pair);
    let mut is_used = vec![false; wanted.len()];
    let is_private = |id: TaskId| Some(view.is_private(view.tasks.get(&id)?.project));
    let mut bonds = Vec::with_capacity(wanted.len());
    // In the order they have here, so that nothing jumps about.
    for bond in &screen.bonds {
        let (one, other, _) = bond.parts();
        let found = wanted.binary_search_by_key(&(one, other), |(pair, _)| *pair);
        if let Ok(ix) = found {
            if !std::mem::replace(&mut is_used[ix], true) {
                bonds.push(Bond::between(one, other, wanted[ix].1));
            }
        } else if let (Some(first), Some(second)) = (is_private(one), is_private(other))
            && first != second
        {
            bonds.push(*bond);
        }
    }
    for (((one, other), relation), is_used) in wanted.into_iter().zip(is_used) {
        if !is_used {
            bonds.push(Bond::between(one, other, relation));
        }
    }
    screen.follow_bonds(bonds)
}

/// What only the server knows of comments and of the history, and which task
/// came after this one.
fn write_told(
    shown: &mut Task,
    details: &wire::TaskDetails,
    me: crate::MemberId,
    utc_offset: i64,
) -> bool {
    let repeat = details.repeat.and_then(convert_tasks::repeat);
    let mut is_changed = put(&mut shown.repeat, repeat);
    let next = details.next.map(TaskId::from);
    if shown.follow_up.as_ref().and_then(FollowUp::next) != next {
        shown.follow_up = next.map(FollowUp::by_server);
        is_changed = true;
    }
    let told = shown.told.get_or_insert_default();
    let count = usize::try_from(details.comments).unwrap_or(usize::MAX);
    is_changed |= put(&mut told.comments, count);
    let finished_at = details.finished_at.map(|at| Moment::of(at, utc_offset));
    is_changed |= put(&mut told.finished_at, finished_at);
    let handoff = details.handoff.map(|it| Handoff {
        from: it.from.into(),
        to: it.to.into(),
        at: Moment::of(it.at, utc_offset),
    });
    is_changed |= put(
        &mut told.is_only_mine,
        details.only.is_some_and(|it| it.get() == me.0),
    );
    put(&mut told.handoff, handoff) || is_changed
}

fn has_key(key: &str, prefix: &str, number: u32) -> bool {
    let rest = key.strip_prefix(prefix).and_then(|it| it.strip_prefix('-'));
    rest.is_some_and(|rest| !rest.starts_with('0') && rest.parse() == Ok(number))
}

fn created(task: &wire::Task, utc_offset: i64) -> Change {
    Change {
        by: task.created_by.into(),
        at: Moment::of(task.created_at, utc_offset),
        what: ChangeKind::Created,
    }
}

fn blank_task(id: TaskId, task: &wire::Task) -> Task {
    Task {
        id,
        number: task.number,
        key: "".into(),
        former: Vec::new(),
        title: "".into(),
        description: "".into(),
        project: task.project.into(),
        status: crate::TaskStatus::NotStarted,
        stage: task.stage.into(),
        priority: crate::Priority::Normal,
        owner: task.owner.into(),
        helpers: Vec::new(),
        start: None,
        due: None,
        tags: Vec::new(),
        history: Vec::new(),
        steps: Vec::new(),
        comments: Vec::new(),
        files: Vec::new(),
        parent: None,
        subtasks: Vec::new(),
        fields: Vec::new(),
        repeat: None,
        follow_up: None,
        told: None,
    }
}

pub(super) fn write_order(screen: &mut Workspace, view: &View) -> bool {
    if screen.task_order == view.order {
        return false;
    }
    let tasks = &screen.tasks;
    let shown = screen.task_order.iter().filter(|id| tasks.contains_key(id));
    if shown.eq(&view.order) {
        return false;
    }
    let known: HashSet<_> = view.order.iter().copied().collect();
    let deleted = screen.task_order.iter().copied();
    let deleted: Vec<_> = deleted.filter(|id| !known.contains(id)).collect();
    screen.task_order.clone_from(&view.order);
    // They only need some place, because the server knows the right one.
    screen.task_order.extend(deleted);
    true
}
