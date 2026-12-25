//! The office as a list. It offers every action of the map and is the way in
//! for people who use a screen reader or prefer not to walk.

use gpui_kit::{
    ClickEvent, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Icon,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div, rems,
};
use inupm_domain::{Member, MemberId, Presence, Room, RoomId, RoomKind};
use inupm_ui::{
    IconTile, PersonToken, TokenSize, TypeScale, app_tokens, presence_label, text, text_with,
};

use crate::{
    GoToDesk, OfficeEvent, OfficeView, WaveNearby, controls::named, view::Space, world::Entry,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    Room(RoomId),
    Person(MemberId),
}

/// A row and what holds the keyboard on it.
pub(crate) struct Stop {
    pub row: Row,
    pub focus: FocusHandle,
}

impl Stop {
    /// Its place among the children of the scrolling list, which starts with
    /// the summary and a heading and has another heading before the people.
    pub fn child(ix: usize, row: Row) -> usize {
        match row {
            Row::Room(_) => ix + 2,
            Row::Person(_) => ix + 3,
        }
    }
}

impl OfficeView {
    pub(crate) fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut rooms = Vec::new();
        let mut people = Vec::new();
        for stop in &self.stops {
            match stop.row {
                Row::Room(id) => {
                    if let Some(room) = self.world.room(id) {
                        rooms.push(self.room_row(stop, room, cx).into_any_element());
                    }
                }
                Row::Person(id) => {
                    if let Some(person) = self.workspace.read(cx).member(id).cloned() {
                        people.push(self.person_row(stop, &person, cx).into_any_element());
                    }
                }
            }
        }
        let heading = |label: &str| {
            div()
                .flex_none()
                .px_3()
                .pt_5()
                .pb_2()
                .type_row()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text(label))
        };
        div()
            .id("office-list")
            .role(Role::List)
            .aria_label(text("office.list_label"))
            .key_context("Office")
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px_3()
            .pb_6()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_key_down(cx.listener(Self::step_row))
            .child(self.render_summary(cx))
            .child(heading("office.rooms"))
            .children(rooms)
            .child(heading("office.people"))
            .children(people)
    }

    fn step_row(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let current = self
            .stops
            .iter()
            .position(|stop| stop.focus.contains_focused(window, cx));
        let next = match (&*event.keystroke.key, current) {
            ("down", None) => Some(0),
            ("down", Some(ix)) => Some(ix + 1),
            ("up", Some(ix)) => ix.checked_sub(1),
            _ => return,
        };
        cx.stop_propagation();
        if let Some(stop) = next.and_then(|ix| self.stops.get(ix)) {
            stop.focus.focus(window, cx);
        }
    }

    /// Where the current member is, and what just happened.
    fn render_summary(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let workspace = self.workspace.read(cx);
        let me = workspace.member(workspace.me());
        let place = text_with("office.you_are", "place", &self.place(workspace.me(), cx));
        let status = self.status(cx);
        let has_words = self.space == Space::Full;
        h_flex()
            .flex_none()
            .p_4()
            .gap_4()
            .rounded(rems(1.))
            .bg(theme.muted)
            .children(me.map(|me| PersonToken::new(me).presence(workspace, theme.muted)))
            .child(
                div()
                    .id("office-status")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(format!("{place}. {status}"))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .type_row()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(place),
                    )
                    .child(
                        div()
                            .type_meta()
                            .text_color(theme.muted_foreground)
                            .child(status),
                    ),
            )
            .child(
                named(Button::new("wave-nearby"), text("office.wave"), has_words)
                    .ghost()
                    .flex_none()
                    .icon(AppIcon::Hand)
                    .disabled(self.world.hearing().next().is_none())
                    .tooltip_with_action(text("office.wave_nearby"), &WaveNearby, Some("Office"))
                    .on_click(cx.listener(|this, _, window, cx| this.wave_nearby(window, cx))),
            )
            .child(
                named(Button::new("my-desk"), text("office.my_desk"), has_words)
                    .ghost()
                    .flex_none()
                    .icon(AppIcon::House)
                    .tooltip_with_action(text("office.my_desk"), &GoToDesk, Some("Office"))
                    .on_click(cx.listener(|this, _, window, cx| this.go_to_desk(window, cx))),
            )
    }

    fn room_row(
        &self,
        stop: &Stop,
        room: &Room,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = room.id;
        let tint = match room.kind {
            RoomKind::Meeting => 1,
            RoomKind::Quiet => 0,
            RoomKind::Pantry => 5,
        };
        let detail = self.room_detail(room, cx);
        let entry = self.world.entry(room);
        let data = self.workspace.read(cx);
        let channel = room.channel.filter(|id| data.is_visible(*id));
        let channel = channel.map(|channel| {
            let label = text_with("office.open_channel", "room", &room.name);
            Button::new(("room-channel", id.0))
                .ghost()
                .icon(AppIcon::MessageCircle)
                .accessibility_label(label.clone())
                .tooltip(label)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(OfficeEvent::OpenChannel(channel));
                }))
        });
        let action = entry_action(entry).map(|(label, icon)| {
            Button::new(("room-entry", id.0))
                .outline()
                .min_w(rems(6.25))
                .icon(icon)
                .label(text(label))
                .accessibility_label(format!("{} {}", text(label), room.name))
                .disabled(entry == Entry::Knocking)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.knock_or_enter(id, window, cx);
                }))
        });
        let tile = IconTile::new(
            Icon::new(door_icon(entry)),
            app_tokens(cx).pastel(tint),
            2.5,
        );
        row(("office-room", id.0), stop, &room.name, &detail, cx)
            .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                cx.emit(OfficeEvent::OpenRoom {
                    room: id,
                    focus: event.is_keyboard(),
                });
            }))
            .child(tile)
            .child(words(&room.name, detail, cx))
            .children(channel)
            .children(action)
    }

    fn person_row(
        &self,
        stop: &Stop,
        person: &Member,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = person.id;
        let is_here = self.is_here(id);
        let doing = if self.world.waving(id).is_some() {
            text("office.waves_back")
        } else if self.speaker(cx) == Some(id) {
            text("office.speaking_now")
        } else {
            presence_label(person.presence)
        };
        let detail: SharedString = if person.presence == Presence::Offline && !is_here {
            doing
        } else {
            format!("{doing} · {}", self.place(id, cx)).into()
        };
        let first_name = person.first_name();
        let actions = is_here.then(|| {
            let wave = text_with("office.wave_at", "name", first_name);
            let visit = text_with("office.visit_person", "name", first_name);
            h_flex()
                .flex_none()
                .gap_1()
                .child(
                    Button::new(("wave", id.0))
                        .ghost()
                        .icon(AppIcon::Hand)
                        .label(text("office.wave"))
                        .accessibility_label(wave)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.wave_at(id, window, cx);
                        })),
                )
                .child(
                    Button::new(("visit", id.0))
                        .ghost()
                        .icon(AppIcon::Footprints)
                        .label(text("office.visit"))
                        .accessibility_label(visit)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.visit(id, window, cx);
                        })),
                )
        });
        let token = PersonToken::new(person)
            .size(TokenSize::Large)
            .presence(self.workspace.read(cx), cx.theme().background);
        row(("office-person", id.0), stop, &person.name, &detail, cx)
            .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                cx.emit(OfficeEvent::OpenPerson {
                    member: id,
                    focus: event.is_keyboard(),
                });
            }))
            .child(token)
            .child(words(&person.name, detail, cx))
            .children(actions)
    }
}

/// A closed door only while it keeps the current member out.
pub fn door_icon(entry: Entry) -> AppIcon {
    match entry {
        Entry::Inside | Entry::Open => AppIcon::DoorOpen,
        Entry::Shut | Entry::Knocking => AppIcon::DoorClosed,
    }
}

/// What can be done at the door of a room, if anything.
pub fn entry_action(entry: Entry) -> Option<(&'static str, AppIcon)> {
    match entry {
        Entry::Inside => None,
        Entry::Open => Some(("office.enter", AppIcon::DoorOpen)),
        Entry::Shut => Some(("office.knock", AppIcon::DoorClosed)),
        Entry::Knocking => Some(("office.knocking", AppIcon::DoorClosed)),
    }
}

fn row(
    id: (&'static str, u64),
    stop: &Stop,
    name: &str,
    detail: &str,
    cx: &Context<OfficeView>,
) -> impl StatefulInteractiveElement + ParentElement + IntoElement + use<> {
    let theme = cx.theme();
    let (hover, ring) = (theme.list_hover, theme.ring);
    h_flex()
        .id(id)
        .test_support()
        .role(Role::ListItem)
        .aria_label(format!("{name}, {detail}"))
        .track_focus(&stop.focus)
        .flex_none()
        .min_h(rems(3.75))
        .px_3()
        .py_2()
        .gap_3()
        .rounded(rems(0.875))
        .border_1()
        .border_color(theme.transparent)
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_color(ring))
}

fn words(name: &str, detail: SharedString, cx: &Context<OfficeView>) -> impl IntoElement + use<> {
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .type_row()
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child(SharedString::from(name.to_owned())),
        )
        .child(
            div()
                .type_meta()
                .text_color(cx.theme().muted_foreground)
                .truncate()
                .child(detail),
        )
}
