//! Puts a view on the screen. Whatever is right already is not touched, so a
//! second time changes nothing, and what only this device knows stays.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{MessageContent, Timestamp};

use super::{
    convert,
    view::{Chat, Line, View},
};
use crate::{
    Access, Change, ChangeKind, ChatLine, Contact, Conversation, ConversationKind, Delivery, Hair,
    Look, Member, MemberId, Message, MessageId, Moment, Presence, Project, ProjectId, TalkPlace,
    Task, TaskId, Workspace,
    chat_changes::{ChatLog, Fact, Value},
};

/// Sets a value and tells whether it was another one.
fn put<T: PartialEq>(slot: &mut T, value: T) -> bool {
    let is_new = *slot != value;
    if is_new {
        *slot = value;
    }
    is_new
}

fn put_text(slot: &mut Arc<str>, value: &str) -> bool {
    let is_new = **slot != *value;
    if is_new {
        *slot = value.into();
    }
    is_new
}

/// Returns whether anything changed.
pub(super) fn write(screen: &mut Workspace, view: &View) -> bool {
    let mut is_changed = write_about(screen, view);
    is_changed |= write_members(screen, view);
    is_changed |= write_projects(screen, view);
    is_changed |= write_tasks(screen, view);
    is_changed |= write_order(screen, view);
    is_changed | write_chats(screen, view)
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

fn write_members(screen: &mut Workspace, view: &View) -> bool {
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
    for member in &view.members {
        if let Some(shown) = screen.member_mut(member.id.into()) {
            is_changed |= put_text(&mut shown.name, &member.name);
            is_changed |= put_text(&mut shown.role, &member.job);
            is_changed |= put(&mut shown.access, convert::access(member.access));
        }
    }
    is_changed
}

/// Someone whose look the server does not know yet.
fn stranger(id: MemberId) -> Member {
    let pick = |from: u64, count: u64| u8::try_from(id.0 / from % count).unwrap_or(0);
    let hair = Hair::ALL[usize::from(pick(1, Hair::ALL.len() as u64))];
    Member {
        id,
        name: "".into(),
        role: "".into(),
        access: Access::Guest,
        presence: Presence::Open,
        status: None,
        quiet_until: None,
        look: Look {
            skin: pick(1, 4),
            hair,
            hair_color: pick(3, 4),
            outfit: pick(2, 6),
            glasses: id.0.is_multiple_of(5),
        },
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

/// As [`strip`] does for a message.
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

// Conversations

fn write_chats(screen: &mut Workspace, view: &View) -> bool {
    let gone = screen.conversations.iter().map(|chat| chat.id);
    let gone: Vec<_> = gone.filter(|id| !view.chats.contains_key(id)).collect();
    let mut is_changed = !gone.is_empty();
    for id in gone {
        screen.conversations.retain(|chat| chat.id != id);
        screen.arrangement.remove(id);
        screen.thread_marks.retain(|mark| mark.chat != id);
    }
    let mut new = None;
    for (id, chat) in &view.chats {
        if screen.conversation(*id).is_none() {
            let blank = Conversation::new(*id, ConversationKind::Channel, "", Vec::new());
            screen.start(blank);
            is_changed = true;
        }
        let mut shown = screen.conversations.iter_mut();
        let Some(shown) = shown.find(|shown| shown.id == *id) else {
            continue;
        };
        is_changed |= write_facts(shown, &chat.about, &mut screen.chat_log);
        let was_unread = shown.first_unread;
        is_changed |= write_lines(&mut shown.messages, chat, view.me, screen.utc_offset);
        is_changed |= write_unread(shown, chat, view.me);
        if was_unread.is_none() && shown.first_unread.is_some() {
            new = shown.first_unread.map(|message| (*id, message));
        }
    }
    if let Some((chat, message)) = new {
        // Whoever looks at the conversation has read it, see `see_fresh`.
        screen.company.fresh = Some((TalkPlace::Chat(chat), Some(message)));
    }
    is_changed
}

fn write_facts(shown: &mut Conversation, about: &wire::Conversation, log: &mut ChatLog) -> bool {
    let mut wanted = Vec::new();
    if *shown.name != *about.name {
        wanted.push((Fact::Name, Value::Text(about.name.as_str().into())));
    }
    if *shown.description != *about.description {
        let purpose = about.description.as_str().into();
        wanted.push((Fact::Purpose, Value::Text(purpose)));
    }
    let project = about.project.map(Into::into);
    wanted.extend([
        (Fact::IsPrivate, Value::Is(about.is_private)),
        (Fact::IsArchived, Value::Is(about.is_archived)),
        (
            Fact::Posting,
            Value::Posting(convert::posting(about.posting)),
        ),
        (Fact::Project, Value::Project(project)),
    ]);
    // One after the other, because the ledger knows people one by one.
    let mut people = |shown: &[MemberId], wanted_ids: &[wire::MemberId], fact: fn(_) -> Fact| {
        if convert::are_same(shown, wanted_ids) {
            return;
        }
        let ids = convert::people(wanted_ids);
        let gone = shown.iter().filter(|id| !ids.contains(id));
        wanted.extend(gone.map(|id| (fact(*id), Value::Is(false))));
        let new = ids.iter().filter(|id| !shown.contains(id));
        wanted.extend(new.map(|id| (fact(*id), Value::Is(true))));
    };
    people(&shown.members, &about.members, Fact::Member);
    people(&shown.managers, &about.managers, Fact::Manager);

    let mut is_changed = put_kind(shown);
    for (fact, value) in wanted {
        let before = shown.value(fact);
        if before == value {
            continue;
        }
        is_changed = true;
        let of = (shown.id, fact);
        shown.set_value(fact, value.clone(), usize::MAX);
        // So that taking back an older change does not undo this one.
        if log.knows(of) {
            log.note(of, before, value);
        }
    }
    if !convert::are_same(&shown.members, &about.members) {
        shown.members = convert::people(&about.members);
        is_changed = true;
    }
    if !convert::are_same(&shown.managers, &about.managers) {
        shown.managers = convert::people(&about.managers);
        is_changed = true;
    }
    is_changed
}

fn put_kind(shown: &mut Conversation) -> bool {
    put(&mut shown.kind, ConversationKind::Channel)
}

fn write_unread(shown: &mut Conversation, chat: &Chat, me: MemberId) -> bool {
    let wanted = chat.first_unread(me);
    if shown.mine.is_kept_unread {
        let is_there = |id| shown.messages.iter().rev().any(|it| it.id == id);
        if shown.first_unread.is_none_or(is_there) {
            return false;
        }
        // The message with the mark is gone.
        let last = shown.messages.last().map(|message| message.id);
        return put(&mut shown.first_unread, wanted.or(last));
    }
    put(&mut shown.first_unread, wanted)
}

fn write_lines(shown: &mut Vec<Message>, chat: &Chat, me: MemberId, utc_offset: i64) -> bool {
    let mut is_changed = false;
    let mut wanted = chat.lines.iter().filter(|line| line.is_shown());
    let mut ix = 0;
    let mut missing = None;
    for line in wanted.by_ref() {
        let Some(message) = shown.get_mut(ix).filter(|shown| shown.id == line.id) else {
            missing = Some(line);
            break;
        };
        is_changed |= write_line(message, line, me, utc_offset);
        ix += 1;
    }
    if missing.is_none() && ix == shown.len() {
        return is_changed;
    }
    let mut known: HashMap<MessageId, Message> = shown
        .drain(ix..)
        .map(|message| (message.id, message))
        .collect();
    for line in missing.into_iter().chain(wanted) {
        let message = known.remove(&line.id);
        let mut message =
            message.unwrap_or_else(|| Message::new(line.id, me, Moment::new(0, 0, 0), ""));
        write_line(&mut message, line, me, utc_offset);
        shown.push(message);
    }
    true
}

fn write_line(shown: &mut Message, line: &Line, me: MemberId, utc_offset: i64) -> bool {
    let record = &line.record;
    let is_waiting = line.is_waiting() && record.author.get() == me.0;
    let delivery = if is_waiting {
        Delivery::Sending
    } else {
        Delivery::Sent
    };
    let mut is_changed = put(&mut shown.author, record.author.into());
    is_changed |= put(&mut shown.at, moment(record.at, utc_offset));
    is_changed |= put(&mut shown.position, line.position());
    is_changed |= put(&mut shown.delivery, delivery);
    match &record.content {
        MessageContent::Text { body, is_edited } => {
            is_changed |= put_text(&mut shown.body, body);
            is_changed |= put(&mut shown.is_edited, *is_edited);
            is_changed |= shown.event.take().is_some();
        }
        MessageContent::Line { line } => {
            is_changed |= put_text(&mut shown.body, "");
            is_changed |= put(&mut shown.is_edited, false);
            is_changed |= write_event(shown, line);
        }
        MessageContent::Unknown => {}
    }
    is_changed | strip(shown)
}

fn moment(at: Timestamp, utc_offset: i64) -> Moment {
    Moment::of(at, utc_offset)
}

fn write_event(shown: &mut Message, line: &wire::ChatLine) -> bool {
    let wanted: Option<ChatLine> = convert::line(line);
    if shown.event.as_deref() == wanted.as_ref() {
        return false;
    }
    shown.event = wanted.map(Arc::new);
    true
}

/// Takes away what no server would tell the others, so nobody believes that
/// they see it.
fn strip(shown: &mut Message) -> bool {
    let is_plain = !shown.brings_something()
        && !shown.is_deleted
        && shown.said_in.is_none()
        && shown.replies.is_empty()
        && shown.reactions.is_empty();
    if is_plain {
        return false;
    }
    let plain = Message::new(shown.id, shown.author, shown.at, shown.body.clone());
    *shown = Message {
        position: shown.position,
        delivery: shown.delivery,
        is_edited: shown.is_edited,
        event: shown.event.take(),
        task: shown.task,
        ..plain
    };
    true
}
