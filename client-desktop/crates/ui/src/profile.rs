//! A person wherever they appear: the way to their profile, and whether they
//! may be disturbed.

use gpui_kit::{
    Action, App, ElementId, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, component::ActiveTheme, div,
    prelude::FluentBuilder, rems,
};
use inupm_domain::{Capability, Member, MemberId, Moment, TalkPlace, Workspace, Zone};

use crate::{TypeScale, moment_label, plan_label, presence_label, text, text_with, text_with_all};

/// Shows the profile of someone. Whoever holds the panels listens to it, so a
/// name anywhere can lead there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Action)]
#[action(namespace = person, no_json)]
pub struct ShowPerson {
    pub member: MemberId,
}

/// How a face or a name is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// By the pointer only, next to a name that the keyboard reaches.
    Pointer,
    Keyboard,
}

/// Makes a face or a name the way to a profile.
pub fn person_link<I: Into<ElementId>, C: IntoElement>(
    id: I,
    member: &Member,
    reach: Reach,
    child: C,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<I, C> {
    actor_link(id, (member.id, &member.name), reach, child, cx)
}

pub(crate) fn actor_link<I: Into<ElementId>, C: IntoElement>(
    id: I,
    actor: (MemberId, &str),
    reach: Reach,
    child: C,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<I, C> {
    let theme = cx.theme();
    let (ring, clear) = (theme.ring, theme.transparent);
    let (actor, name) = actor;
    let label = text_with("person.show", "name", name);
    div()
        .id(id)
        .test_support()
        .flex_none()
        .cursor_pointer()
        .rounded(rems(0.5))
        .when(reach == Reach::Keyboard, |link| {
            link.role(Role::Link)
                .aria_label(label)
                .focusable()
                .tab_index(0)
                .border_1()
                .border_color(clear)
                .focus_visible(move |link| link.border_color(ring))
        })
        // The row around it keeps its own meaning, and the keyboard its place.
        .on_any_mouse_down(|_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            show_person(actor, window, cx);
        })
        .child(child)
}

pub fn show_person(member: MemberId, window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(ShowPerson { member }), cx);
}

/// Until when: the time today, otherwise the day too.
pub fn end_label(until: Moment, now: Moment) -> SharedString {
    if until.day() == now.day() {
        moment_label(until)
    } else {
        plan_label(until, now)
    }
}

/// Whether someone can be talked to: that they should be left alone, or their
/// availability.
pub fn availability_label(member: &Member, data: &Workspace) -> SharedString {
    let known = data.presence_of(member.id);
    let Some(presence) = known.filter(|_| data.offers(Capability::Presence)) else {
        // Nobody knows, so it says what they do here instead.
        return (&member.role).into();
    };
    match data.quiet_until(member.id) {
        Some(until) => text_with("quiet.until", "at", &end_label(until, data.now())),
        // A server tells of others only that they rest.
        None if data.is_quiet(member.id) => text("quiet.title"),
        None => presence_label(presence),
    }
}

pub fn zone_label(zone: Zone) -> SharedString {
    text(match zone {
        Zone::Western => "zone.western",
        Zone::Central => "zone.central",
        Zone::Eastern => "zone.eastern",
    })
}

/// Says who writes an answer there. It stands still, because an idle window
/// paints nothing.
pub fn typing_line(
    data: &Workspace,
    place: TalkPlace,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let who = data.member(data.typing_in(place)?)?;
    Some(quiet_line(
        "typing",
        text_with("person.typing", "name", who.first_name()),
        cx,
    ))
}

/// Says that someone wants to be left alone, before a message is written.
pub fn resting_line(
    data: &Workspace,
    person: &Member,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let name = person.first_name();
    let words = match data.quiet_until(person.id) {
        Some(until) => {
            let until = end_label(until, data.now());
            text_with_all("person.is_quiet", &[("name", name), ("at", &until)])
        }
        None if data.is_quiet(person.id) => text_with("person.is_quiet_now", "name", name),
        None => return None,
    };
    Some(quiet_line("partner-quiet", words, cx))
}

/// A line above the field where someone writes.
fn quiet_line(id: &'static str, words: SharedString, cx: &App) -> impl IntoElement + use<> {
    div()
        .id(id)
        .test_support()
        .role(Role::Status)
        .aria_label(words.clone())
        .px_3()
        .pb_2()
        .type_meta()
        .text_color(cx.theme().muted_foreground)
        .child(words)
}
