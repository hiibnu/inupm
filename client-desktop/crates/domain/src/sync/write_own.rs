//! Puts teams, messages that wait, and what a member set up for themselves on
//! the screen.

use std::collections::{HashMap, HashSet};

use inupm_protocol as wire;
use wire::Capability;

use super::{
    convert, convert_own,
    view::View,
    write::{Here, put, put_text},
};
use crate::{
    ConversationId, MeetingRoom, Moment, RoomId, RowOrder, SavedView, Scheduled, Section,
    SectionId, Shelf, Team, TeamId, ViewId, ViewSetup, Workspace, rooms::Booking, setup::Entry,
    views::ViewTrait,
};

/// What the server does not offer stays as this device has it.
pub(super) fn write_own(screen: &mut Workspace, view: &View, here: &Here<'_>) -> bool {
    let mut is_changed = false;
    if screen.offers(Capability::Teams) {
        is_changed |= write_teams(screen, view);
    }
    if screen.offers(Capability::MeetingRooms) {
        is_changed |= write_rooms(screen, view);
    }
    if screen.offers(Capability::ScheduledMessages) {
        is_changed |= write_scheduled(screen, view, here);
    }
    if screen.link.is_some_and(|it| it.has_own) {
        if screen.offers(Capability::OwnSidebar) {
            is_changed |= write_sections(screen, view);
            is_changed |= write_choices(screen, view);
            is_changed |= write_rows(screen, view);
        }
        if screen.offers(Capability::SavedViews) {
            is_changed |= write_views(screen, view);
        }
        if screen.offers(Capability::Quiet) {
            is_changed |= write_levels(screen, view);
            is_changed |= write_quiet(screen, view);
        }
    }
    is_changed
}

/// Nothing if it is over. The server keeps some of them, and the clock of this
/// device decides.
pub(super) fn ahead(at: Option<wire::Timestamp>, screen: &Workspace) -> Option<Moment> {
    let at = at.map(|at| Moment::of(at, screen.utc_offset));
    at.filter(|at| *at > screen.now())
}

fn write_levels(screen: &mut Workspace, view: &View) -> bool {
    let wanted = screen.conversations.iter().map(|chat| {
        let id = chat.id.on_wire();
        let choice = id.and_then(|id| view.personal.choices.get(&id));
        let level = choice.map_or_default(|it| convert_own::attention(it.attention));
        (level, ahead(choice.and_then(|it| it.muted_until), screen))
    });
    let wanted: Vec<_> = wanted.collect();
    let mut is_changed = false;
    for (chat, (level, until)) in screen.conversations.iter_mut().zip(wanted) {
        is_changed |= put(&mut chat.attention, level);
        is_changed |= put(&mut chat.muted_until, until);
    }
    is_changed
}

/// What was held back meanwhile stays on this device.
fn write_quiet(screen: &mut Workspace, view: &View) -> bool {
    let blank = wire::Settings::default();
    let settings = view.personal.settings.as_ref().unwrap_or(&blank);
    let mut is_changed = false;
    let words = settings.keywords.iter().map(String::as_str);
    if !screen.quiet.keywords.iter().map(|it| &**it).eq(words) {
        let words = settings.keywords.iter().map(|it| it.as_str().into());
        screen.quiet.keywords = words.collect();
        is_changed = true;
    }
    let hours = settings.quiet_hours.and_then(convert_own::quiet_hours);
    is_changed |= put(&mut screen.quiet.hours, hours);
    let skipped = ahead(settings.skipped_until, screen);
    is_changed |= put(&mut screen.quiet.skipped, skipped);
    let until = ahead(settings.quiet_until, screen);
    if let Some(me) = screen.member_mut(view.me) {
        is_changed |= put(&mut me.quiet_until, until);
    }
    // It may have ended on another device.
    screen.release_held();
    is_changed
}

/// One that is no record any more stays for its undo, without being shown.
fn write_teams(screen: &mut Workspace, view: &View) -> bool {
    let mut is_changed = false;
    for team in view.personal.teams.values() {
        let id = TeamId::from(team.id);
        let members = team.members.iter().map(|it| (*it).into());
        let members: Vec<_> = members.filter(|it| screen.is_active(*it)).collect();
        if let Some(shown) = screen.teams.iter_mut().find(|it| it.id == id) {
            is_changed |= put_text(&mut shown.name, &team.name);
            is_changed |= put(&mut shown.members, members);
            is_changed |= put(&mut shown.is_deleted, false);
        } else {
            is_changed = true;
            screen.teams.push(Team {
                id,
                name: team.name.as_str().into(),
                members,
                is_deleted: false,
            });
        }
    }
    let known = &view.personal.teams;
    let is_known = |id: TeamId| id.on_wire().is_some_and(|id| known.contains_key(&id));
    for shown in screen.teams.iter_mut().filter(|it| !is_known(it.id)) {
        is_changed |= put(&mut shown.is_deleted, true);
    }
    is_changed
}

/// As with teams.
fn write_rooms(screen: &mut Workspace, view: &View) -> bool {
    let mut is_changed = false;
    let offset = screen.utc_offset;
    for room in view.personal.rooms.values() {
        let id = RoomId::from(room.id);
        let taken = room.taken.iter().map(|it| Booking {
            meeting: it.meeting.into(),
            at: Moment::of(it.at, offset),
            minutes: it.minutes.min(wire::limits::MEETING_MINUTES),
        });
        let taken: Vec<_> = taken.collect();
        if let Some(shown) = screen.rooms.iter_mut().find(|it| it.id == id) {
            is_changed |= put_text(&mut shown.name, &room.name);
            is_changed |= put(&mut shown.taken, taken);
            is_changed |= put(&mut shown.is_deleted, false);
        } else {
            is_changed = true;
            screen.rooms.push(MeetingRoom {
                id,
                name: room.name.as_str().into(),
                taken,
                is_deleted: false,
            });
        }
    }
    let known = &view.personal.rooms;
    let is_known = |id: RoomId| id.on_wire().is_some_and(|id| known.contains_key(&id));
    for shown in screen.rooms.iter_mut().filter(|it| !is_known(it.id)) {
        is_changed |= put(&mut shown.is_deleted, true);
    }
    is_changed
}

fn write_scheduled(screen: &mut Workspace, view: &View, here: &Here<'_>) -> bool {
    let mut is_changed = false;
    let known = &view.personal.scheduled;
    let count = screen.scheduled.len();
    let is_known = |it: &Scheduled| it.id.on_wire().is_some_and(|id| known.contains_key(&id));
    screen.scheduled.retain(is_known);
    is_changed |= screen.scheduled.len() != count;
    for waiting in known.values() {
        let id = crate::ScheduledId(waiting.message.get());
        let at = Moment::of(waiting.at, screen.utc_offset);
        let problem = waiting.problem.map(convert_own::send_problem);
        let place = convert_own::send_place(waiting);
        if let Some(shown) = screen.scheduled.iter_mut().find(|it| it.id == id) {
            is_changed |= put(&mut shown.place, place);
            is_changed |= put_text(&mut shown.text, &waiting.body);
            is_changed |= put(&mut shown.at, at);
            if !convert_own::are_same_files(&shown.files, &waiting.files) {
                shown.files = convert::files(&waiting.files, here.files);
                is_changed = true;
            }
            shown.echo = waiting.echo.map(Into::into);
            shown.is_told &= problem.is_some();
            is_changed |= put(&mut shown.problem, problem);
        } else {
            is_changed = true;
            let ix = screen.scheduled.partition_point(|it| it.id < id);
            let new = Scheduled {
                id,
                place,
                text: waiting.body.as_str().into(),
                files: convert::files(&waiting.files, here.files),
                at,
                echo: waiting.echo.map(Into::into),
                problem,
                is_told: false,
            };
            screen.scheduled.insert(ix, new);
        }
    }
    is_changed
}

// The sidebar

fn write_sections(screen: &mut Workspace, view: &View) -> bool {
    let known = view.personal.sections.iter().zip(0..);
    let known = known.map(|(it, rank)| Section {
        id: it.id.into(),
        name: it.name.as_str().into(),
        // Those of the server can be the same for some that wait.
        rank,
    });
    let known: Vec<_> = known.collect();
    let is_same = screen.sections.len() == known.len()
        && screen
            .sections
            .iter()
            .zip(&known)
            .all(|(shown, known)| (shown.id, &shown.name) == (known.id, &known.name));
    let mut is_changed = !is_same;
    screen.sections = known;
    // What is folded belongs to this device.
    for (from, to) in &view.section_aliases {
        let (from, to) = (SectionId::from(*from), SectionId::from(*to));
        let folded = &mut screen.arrangement.folded;
        let Some(ix) = folded.iter().position(|it| *it == Shelf::Section(from)) else {
            continue;
        };
        folded.remove(ix);
        if !folded.contains(&Shelf::Section(to)) {
            folded.push(Shelf::Section(to));
        }
        is_changed = true;
    }
    is_changed
}

fn write_choices(screen: &mut Workspace, view: &View) -> bool {
    let mut is_changed = false;
    for chat in &mut screen.conversations {
        let id = chat.id.on_wire();
        let choice = id.and_then(|id| view.personal.choices.get(&id));
        let section = choice.and_then(|it| it.section);
        let section = section.filter(|it| view.section(*it).is_some());
        is_changed |= put(
            &mut chat.mine.is_starred,
            choice.is_some_and(|it| it.is_starred),
        );
        is_changed |= put(&mut chat.mine.section, section.map(Into::into));
    }
    is_changed
}

/// Every conversation of the screen once. Channels that the member did not
/// arrange come below the others, and chats above them, the newest on the
/// outside.
pub(super) fn rows_of(view: &View, screen: &Workspace) -> Vec<ConversationId> {
    let settings = view.personal.settings.as_ref();
    let arranged = settings.iter().flat_map(|it| &it.rows);
    let mut left: HashMap<_, _> = screen.conversations.iter().map(|it| (it.id, it)).collect();
    let arranged = arranged.map(|it| ConversationId::from(view.chat_id(*it)));
    let arranged: Vec<_> = arranged.filter(|it| left.remove(it).is_some()).collect();
    let (mut below, mut rows): (Vec<_>, Vec<_>) =
        left.into_values().partition(|chat| chat.is_channel());
    below.sort_unstable_by_key(|chat| chat.id);
    rows.sort_unstable_by_key(|chat| std::cmp::Reverse(chat.id));
    let mut rows: Vec<_> = rows.into_iter().map(|chat| chat.id).collect();
    rows.extend(arranged);
    rows.extend(below.into_iter().map(|chat| chat.id));
    rows
}

fn write_rows(screen: &mut Workspace, view: &View) -> bool {
    let rows = rows_of(view, screen);
    let orders = view.shelf_orders().filter_map(|(shelf, order)| {
        let order = convert_own::row_order(order);
        let shelf = convert_own::shelf(shelf).filter(|_| order != RowOrder::Manual);
        Some((shelf?, order))
    });
    let orders: Vec<_> = orders.collect();
    // The page may hold parts at their own order as such.
    let shown = screen.arrangement.orders.iter();
    let shown: Vec<_> = shown
        .filter(|it| it.1 != RowOrder::Manual)
        .copied()
        .collect();
    let is_same = shown.len() == orders.len() && shown.iter().all(|it| orders.contains(it));
    if !is_same {
        screen.arrangement.orders = orders;
    }
    let is_moved = put(&mut screen.arrangement.rows, rows);
    is_moved || !is_same
}

// Views

fn write_views(screen: &mut Workspace, view: &View) -> bool {
    let mut is_changed = false;
    let register = &mut screen.setup.views;
    let mut known = HashSet::new();
    for saved in view.personal.views.values() {
        let Some(scope) = convert_own::view_scope(saved.place) else {
            continue;
        };
        let id = ViewId::from(saved.id);
        known.insert(id);
        let setup = ViewSetup::from_line(&saved.setup);
        let setup = setup.unwrap_or_else(|| ViewSetup::first(scope));
        let name = saved.name.as_str().into();
        if register.get(id).is_none() {
            is_changed = true;
            register.items.push(SavedView {
                id,
                scope,
                name,
                setup,
                is_gone: false,
            });
            // The oldest first, wherever they were made.
            register.items.sort_by_key(Entry::id);
            continue;
        }
        if let Some(shown) = register.items.iter_mut().find(|it| it.id == id) {
            is_changed |= put(&mut shown.scope, scope);
        }
        is_changed |= register.follow(id, ViewTrait::Name(name));
        is_changed |= register.follow(id, ViewTrait::Setup(Box::new(setup)));
        is_changed |= register.follow(id, ViewTrait::IsGone(false));
    }
    let gone = register.items.iter().map(|it| it.id);
    let gone: Vec<_> = gone.filter(|id| !known.contains(id)).collect();
    for id in gone {
        is_changed |= register.follow(id, ViewTrait::IsGone(true));
    }
    is_changed
}
