//! Puts a view on the screen. Whatever is right already is not touched, so a
//! second time changes nothing, and what only this device knows stays.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;

use super::{
    convert::{self, Sources},
    talk::Loading,
    view::View,
    write_talk::write_chats,
};
use crate::{
    Access, Change, ChangeKind, Contact, CustomEmoji, Member, MemberId, Moment, Picture, Presence,
    Project, ProjectId, Task, TaskId, Workspace,
};

/// Sets a value and tells whether it was another one.
pub(super) fn put<T: PartialEq>(slot: &mut T, value: T) -> bool {
    let is_new = *slot != value;
    if is_new {
        *slot = value;
    }
    is_new
}

pub(super) fn put_text(slot: &mut Arc<str>, value: &str) -> bool {
    let is_new = **slot != *value;
    if is_new {
        *slot = value.into();
    }
    is_new
}

/// What a view does not know: how far something is, and what is on this
/// computer.
pub(super) struct Here<'a> {
    pub loading: &'a Loading,
    /// Files that did not arrive yet.
    pub files: &'a Sources,
    pub pictures: &'a HashMap<wire::FileId, Picture>,
}

/// Returns whether anything changed.
pub(super) fn write(screen: &mut Workspace, view: &View, here: &Here<'_>) -> bool {
    let mut is_changed = write_about(screen, view);
    is_changed |= write_members(screen, view, here.pictures);
    is_changed |= write_emoji(screen, view, here.pictures);
    is_changed |= write_projects(screen, view);
    is_changed |= write_tasks(screen, view);
    is_changed |= write_order(screen, view);
    is_changed | write_chats(screen, view, here)
}

fn write_about(screen: &mut Workspace, view: &View) -> bool {
    let Some(about) = &view.workspace else {
        return false;
    };
    let mut is_changed = put_text(&mut screen.name, &about.name);
    if put(&mut screen.utc_offset, about.utc_offset_minutes.into()) {
        screen.set_clock(screen.clock);
        is_changed = true;
    }
    is_changed
}

// People

type Pictures = HashMap<wire::FileId, Picture>;

fn write_emoji(screen: &mut Workspace, view: &View, pictures: &Pictures) -> bool {
    let ids = view.emoji.iter().map(|it| it.id.get());
    let mut is_changed = !screen.emoji.iter().map(|it| it.id.0).eq(ids);
    if is_changed {
        let known = screen.emoji.drain(..);
        let mut known: HashMap<_, _> = known.map(|it| (it.id, it)).collect();
        for emoji in &view.emoji {
            let id = emoji.id.into();
            let new = || CustomEmoji {
                id,
                name: "".into(),
                picture: Picture::blank(),
                by: emoji.by.into(),
                is_deleted: false,
            };
            screen.emoji.push(known.remove(&id).unwrap_or_else(new));
        }
    }
    for (shown, emoji) in screen.emoji.iter_mut().zip(&view.emoji) {
        is_changed |= put_text(&mut shown.name, &emoji.name);
        is_changed |= put(&mut shown.by, emoji.by.into());
        is_changed |= put(&mut shown.is_deleted, emoji.is_deleted);
        if let Some(picture) = pictures.get(&emoji.file)
            && !is_same_picture(&shown.picture, picture)
        {
            shown.picture = picture.clone();
            is_changed = true;
        }
    }
    is_changed
}

/// Views know a picture by its place in memory, and that is quicker too.
fn is_same_picture(one: &Picture, other: &Picture) -> bool {
    Arc::ptr_eq(&one.bytes, &other.bytes)
}

fn write_members(screen: &mut Workspace, view: &View, pictures: &Pictures) -> bool {
    let is_same = |list: &[Member], is_active: bool| {
        let wanted = view.members.iter().filter(|it| it.is_active == is_active);
        list.iter()
            .map(|it| it.id.0)
            .eq(wanted.map(|it| it.id.get()))
    };
    let mut is_changed = !is_same(&screen.members, true) || !is_same(&screen.former_members, false);
    if is_changed {
        let known = screen.members.drain(..);
        let known = known.chain(screen.former_members.drain(..));
        let mut known: HashMap<_, _> = known.map(|it| (it.id, it)).collect();
        for member in &view.members {
            let id = member.id.into();
            let shown = known.remove(&id).unwrap_or_else(|| stranger(id));
            if member.is_active {
                screen.members.push(shown);
            } else {
                screen.former_members.push(shown);
            }
        }
        screen.index_members();
    }
    let utc_offset = screen.utc_offset;
    for member in &view.members {
        if let Some(shown) = screen.member_mut(member.id.into()) {
            is_changed |= put_text(&mut shown.name, &member.name);
            is_changed |= put_text(&mut shown.role, &member.job);
            is_changed |= put(&mut shown.access, convert::access(member.access));
            let profile = &member.profile;
            is_changed |= put(
                &mut shown.look,
                convert::look(profile.look.as_ref(), shown.id),
            );
            let photo = profile.photo.and_then(|id| pictures.get(&id));
            let is_right = match (&shown.photo, photo) {
                (Some(shown), Some(photo)) => is_same_picture(shown, photo),
                (None, None) => true,
                _ => false,
            };
            if !is_right {
                shown.photo = photo.cloned();
                is_changed = true;
            }
            // Whether someone is there at all is no part of it, see
            // `Workspace::presence_of`.
            let presence = convert::presence(profile.availability);
            is_changed |= put(&mut shown.presence, presence);
            let status = profile.status.as_ref();
            let status = status.map(|it| convert::status_line(it, utc_offset));
            is_changed |= put(&mut shown.status, status);
            let contact = convert::contact(profile.contact.as_ref());
            is_changed |= put(&mut shown.contact, contact);
        }
    }
    is_changed
}

fn stranger(id: MemberId) -> Member {
    Member {
        id,
        name: "".into(),
        role: "".into(),
        access: Access::Guest,
        presence: Presence::Open,
        status: None,
        quiet_until: None,
        look: convert::look(None, id),
        photo: None,
        contact: Contact::default(),
    }
}

// Projects

fn write_projects(screen: &mut Workspace, view: &View) -> bool {
    let shown = screen.projects.iter().map(|it| it.id);
    let mut is_changed = !shown.eq(view.projects.keys().copied());
    if is_changed {
        let known = screen.projects.drain(..);
        let mut known: HashMap<_, _> = known.map(|it| (it.id, it)).collect();
        for id in view.projects.keys() {
            let project = known.remove(id);
            let project = project.unwrap_or_else(|| Project::new(*id, "", ""));
            screen.projects.push(project);
        }
        let stages = &mut screen.setup.stages.items;
        stages.retain(|stage| view.projects.contains_key(&stage.project));
    }
    for (shown, project) in screen.projects.iter_mut().zip(view.projects.values()) {
        is_changed |= put_text(&mut shown.name, &project.name);
        is_changed |= put_text(&mut shown.prefix, &project.prefix);
        is_changed |= put(&mut shown.keeper, project.is_private.then_some(view.me));
        is_changed |= put(&mut shown.is_archived, project.is_archived);
    }
    for (id, project) in &view.projects {
        is_changed |= write_stages(screen, *id, project);
    }
    is_changed
}

fn write_stages(screen: &mut Workspace, id: ProjectId, project: &wire::Project) -> bool {
    let stages = &mut screen.setup.stages.items;
    let shown = stages.iter().filter(|stage| stage.project == id);
    let wanted = project.stages.iter().map(|it| convert::stage(it, id));
    let wanted: Vec<_> = wanted.collect();
    if shown.eq(&wanted) {
        return false;
    }
    stages.retain(|stage| stage.project != id);
    stages.extend(wanted);
    true
}

// Tasks

fn write_tasks(screen: &mut Workspace, view: &View) -> bool {
    let gone = screen
        .tasks
        .keys()
        .filter(|id| !view.tasks.contains_key(id));
    let gone: HashSet<_> = gone.copied().collect();
    let mut is_changed = !gone.is_empty();
    if is_changed {
        let is_gone = |id: Option<TaskId>| id.is_some_and(|id| gone.contains(&id));
        screen.tasks.retain(|id, _| !gone.contains(id));
        screen.task_order.retain(|id| !gone.contains(id));
        screen.inbox.retain(|item| !is_gone(item.source.task()));
        for chat in &mut screen.conversations {
            let messages = chat.messages.iter_mut();
            for message in messages.filter(|it| is_gone(it.task)) {
                message.task = None;
            }
        }
    }
    for (id, task) in &view.tasks {
        let Some(prefix) = view.projects.get(&task.project.into()) else {
            continue;
        };
        let shown = screen.tasks.entry(*id).or_insert_with(|| {
            is_changed = true;
            blank_task(*id, task)
        });
        let spot = shown.spot();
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
        let created = created(task, screen.utc_offset);
        if shown.history.len() != 1 || shown.history.first() != Some(&created) {
            shown.history = vec![created];
            is_changed = true;
        }
        is_changed |= strip_task(shown);
        let now = shown.spot();
        if spot != now && screen.spot_log.knows(*id) {
            screen.spot_log.note(*id, spot, now);
        }
    }
    is_changed
}

/// Takes away what no server would tell the others, so nobody believes that
/// they see it.
fn strip_task(shown: &mut Task) -> bool {
    let is_plain = shown.helpers.is_empty()
        && shown.tags.is_empty()
        && shown.steps.is_empty()
        && shown.comments.is_empty()
        && shown.files.is_empty()
        && shown.parent.is_none()
        && shown.subtasks.is_empty()
        && shown.fields.is_empty()
        && shown.repeat.is_none()
        && shown.follow_up.is_none();
    if is_plain {
        return false;
    }
    shown.helpers.clear();
    shown.tags.clear();
    shown.steps.clear();
    shown.comments.clear();
    shown.files.clear();
    shown.parent = None;
    shown.subtasks.clear();
    shown.fields.clear();
    shown.repeat = None;
    shown.follow_up = None;
    true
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
    }
}

fn write_order(screen: &mut Workspace, view: &View) -> bool {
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
