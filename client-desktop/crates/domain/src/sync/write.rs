//! Puts a view on the screen. Whatever is right already is not touched, so a
//! second time changes nothing, and what only this device knows stays.

use std::{collections::HashMap, sync::Arc};

use inupm_protocol as wire;

use super::{
    approvals::write_approvals,
    convert::{self, Sources},
    goals::write_goals,
    rules::write_rules,
    talk::Loading,
    view::View,
    write_comments::write_comments,
    write_docs::write_docs,
    write_inbox::write_inbox,
    write_own::write_own,
    write_projects::{write_projects, write_tags},
    write_talk::write_chats,
    write_tasks::{write_order, write_tasks},
};
use crate::{
    Access, Contact, CustomEmoji, Holiday, Member, MemberId, Picture, Presence, Workspace,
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
    is_changed |= write_tags(screen, view);
    is_changed |= write_tasks(screen, view, here.files);
    is_changed |= write_comments(screen, view, here);
    is_changed |= write_order(screen, view);
    is_changed |= write_docs(screen, view);
    is_changed |= write_chats(screen, view, here);
    is_changed |= screen.show_meetings(&view.meetings);
    is_changed |= write_approvals(screen, view, here.files);
    is_changed |= write_goals(screen, view);
    is_changed |= write_rules(screen, view);
    is_changed |= write_calls(screen, view);
    is_changed |= write_own(screen, view, here);
    is_changed | write_inbox(screen, view, here)
}

/// Calls that live, and those that a line here tells of.
fn write_calls(screen: &mut Workspace, view: &View) -> bool {
    let mut told = view.calls.clone();
    let lines = view.chats.values().flat_map(|chat| &chat.lines);
    for line in lines {
        if let wire::MessageContent::Line { line } = &line.record.content
            && let wire::ChatLine::Call { call } = line
        {
            told.entry(call.id).or_insert_with(|| call.clone());
        }
    }
    screen.show_calls(told.into_values().collect())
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
    // The calendar here begins later than that of the server.
    let holidays = about.holidays.iter();
    let holidays = holidays.filter(|it| it.day >= wire::Day::FIRST_IN_APP);
    let holidays = holidays.map(|it| Holiday {
        day: convert::day(it.day),
        name: it.name.as_str().into(),
    });
    is_changed | put(&mut screen.holidays, holidays.collect())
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
            // The own one has a time, see `write_own.rs`.
            let is_quiet = profile.is_quiet && shown.id != view.me;
            is_changed |= put(&mut shown.is_quiet, is_quiet);
            let away = profile.away.iter();
            let away = away.map(|it| (convert::day(it.from), convert::day(it.to)));
            is_changed |= put(&mut shown.away, away.collect());
            is_changed |= put(&mut shown.sees_sales, profile.sees_sales);
            is_changed |= put(&mut shown.leave_quota, profile.leave_quota);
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
        is_quiet: false,
        away: Vec::new(),
        sees_sales: false,
        leave_quota: None,
        look: convert::look(None, id),
        photo: None,
        contact: Contact::default(),
    }
}
