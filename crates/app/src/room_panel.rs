use gpui_kit::{
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, WeakEntity,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        v_flex,
    },
    div, rems,
};
use inupm_domain::{ConversationId, Room, RoomId, RoomKind, Workspace};
use inupm_office::{Entry, OfficeView, door_icon, entry_action};
use inupm_ui::{IconTile, TypeScale, app_tokens, text};

use crate::{Shell, person_row::person_row};

pub fn render(
    id: RoomId,
    workspace: &Entity<Workspace>,
    office: &Entity<OfficeView>,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> AnyElement {
    let view = office.read(cx);
    let data = workspace.read(cx);
    let Some(room) = view.world().room(id) else {
        return div().into_any_element();
    };
    let muted = cx.theme().muted_foreground;
    let people: Vec<_> = view
        .people_in(room)
        .filter_map(|id| data.member(id))
        .map(|member| person_row("room-person", member, data, shell, cx))
        .collect();
    let is_empty = people.is_empty();
    let channel = room.channel.filter(|id| data.is_visible(*id));

    div()
        .id("room-panel")
        .size_full()
        .overflow_y_scroll()
        .child(
            v_flex()
                .px_6()
                .pb_6()
                .gap_6()
                .child(summary(
                    room,
                    view.occupancy(room),
                    view.world().entry(room),
                    cx,
                ))
                .child(actions(
                    room,
                    channel,
                    view.world().entry(room),
                    office,
                    shell,
                    cx,
                ))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .type_row()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(text("office.inside")),
                        )
                        .children(people)
                        .children(is_empty.then(|| {
                            div()
                                .p_4()
                                .rounded(rems(1.))
                                .bg(cx.theme().muted)
                                .type_row()
                                .text_color(muted)
                                .child(text("office.nobody_inside"))
                        })),
                ),
        )
        .into_any_element()
}

fn summary(
    room: &Room,
    occupancy: SharedString,
    entry: Entry,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (tint, purpose) = match room.kind {
        RoomKind::Meeting => (1, "office.meeting_room"),
        RoomKind::Quiet => (0, "office.quiet_room"),
        RoomKind::Pantry => (5, "office.pantry"),
    };
    v_flex()
        .items_center()
        .gap_4()
        .child(IconTile::new(
            Icon::new(door_icon(entry)),
            app_tokens(cx).pastel(tint),
            5.,
        ))
        .child(
            v_flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .type_title()
                        .text_center()
                        .child(SharedString::from(&room.name)),
                )
                .child(
                    div()
                        .type_message()
                        .text_center()
                        .text_color(theme.muted_foreground)
                        .child(text(purpose)),
                ),
        )
        .child(
            div()
                .px_3()
                .py_1p5()
                .rounded_full()
                .bg(theme.muted)
                .type_meta()
                .child(occupancy),
        )
}

fn actions(
    room: &Room,
    channel: Option<ConversationId>,
    entry: Entry,
    office: &Entity<OfficeView>,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let id = room.id;
    let mine = office.read(cx).call_room(cx);
    let is_calling = entry == Entry::Inside && mine == Some(id);
    let enter = entry_action(entry).map(|(label, icon)| {
        let office = office.clone();
        Button::new("room-entry")
            .primary()
            .large()
            .icon(icon)
            .label(text(label))
            .disabled(entry == Entry::Knocking)
            .on_click(move |_, window, cx| {
                office.update(cx, |office, cx| office.knock_or_enter(id, window, cx));
            })
    });
    let inside = (entry == Entry::Inside && !is_calling).then(|| {
        div()
            .type_row()
            .text_center()
            .text_color(cx.theme().muted_foreground)
            .child(text("office.you_are_inside"))
    });
    v_flex()
        .gap_2()
        .children(enter)
        .children(is_calling.then(|| call_button(shell)))
        .children(inside)
        .children(channel.map(|channel| channel_button(channel, shell)))
}

/// Being in a meeting room is being in its call.
fn call_button(shell: &WeakEntity<Shell>) -> Button {
    let shell = shell.clone();
    Button::new("room-call")
        .primary()
        .large()
        .label(text("call.open"))
        .on_click(move |_, window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| shell.open_call(window, cx));
        })
}

fn channel_button(channel: ConversationId, shell: &WeakEntity<Shell>) -> Button {
    let shell = shell.clone();
    Button::new("room-channel")
        .outline()
        .large()
        .icon(AppIcon::MessageCircle)
        .label(text("office.open_its_channel"))
        .on_click(move |_, window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.open_conversation(channel, window, cx);
            });
        })
}
