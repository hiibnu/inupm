//! One planned meeting in the right panel.

use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity,
    Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Capability, Meeting, MeetingId, Workspace};
use inupm_ui::{TypeScale, conversation_tile, length_label, text, text_count, text_with};

use super::{meeting_time, room_name};
use crate::{Shell, pages::fact, person_row::person_row};

pub fn render(
    id: MeetingId,
    workspace: &Entity<Workspace>,
    shell: &WeakEntity<Shell>,
    scroll: &ScrollHandle,
    cx: &App,
) -> AnyElement {
    let data = workspace.read(cx);
    let Some(meeting) = data.meeting(id) else {
        return div().into_any_element();
    };
    let people = meeting.people.iter().filter_map(|id| data.member(*id));
    let people: Vec<_> = people
        .map(|member| person_row("meeting-person", member, data, shell, cx))
        .collect();
    let count = people.len() as u64;
    div()
        .id("meeting-panel")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(
            v_flex()
                .px_6()
                .pb_6()
                .gap_6()
                .child(div().type_title().child(SharedString::from(&meeting.title)))
                .child(facts(meeting, data, shell, cx))
                .when(!meeting.note.is_empty(), |panel| {
                    panel.child(
                        div()
                            .type_message()
                            .child(SharedString::from(&meeting.note)),
                    )
                })
                .children(join(meeting, data, shell, cx))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .type_row()
                                .tabular()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(text_count("call.one_person", "call.people", count)),
                        )
                        .children(people),
                )
                .children(ways(meeting, data, shell, cx)),
        )
        .into_any_element()
}

/// Lets the shell do something once this panel is no longer in use.
fn tell(
    shell: &WeakEntity<Shell>,
    then: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let shell = shell.clone();
    move |_, window, cx| {
        // An error means the window closed.
        _ = shell.update(cx, |shell, cx| then(shell, window, cx));
    }
}

fn facts(
    meeting: &Meeting,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let id = meeting.chat;
    let place = data.conversation(id).map(|chat| {
        Button::new("meeting-chat")
            .ghost()
            .h_auto()
            .ml(rems(-0.5))
            .px(rems(0.5))
            .child(
                h_flex()
                    .gap_2()
                    .child(conversation_tile(chat, 1.5, cx))
                    .child(
                        div()
                            .max_w(rems(13.))
                            .truncate()
                            .child(SharedString::from(&chat.name)),
                    ),
            )
            .on_click(tell(shell, move |shell, window, cx| {
                shell.open_conversation(id, window, cx);
            }))
    });
    let by = data.member(meeting.by).map(|member| {
        if member.id == data.me() {
            text("line.you")
        } else {
            (&member.name).into()
        }
    });
    let time = div().tabular().child(meeting_time(meeting, data.now()));
    let label = |key: &str| text(key);
    v_flex()
        .gap_3()
        .child(fact(label("meeting.when"), time, cx))
        .child(fact(
            label("meeting.length"),
            length_label(meeting.minutes),
            cx,
        ))
        .children((!data.bookable_rooms().is_empty()).then(|| {
            let room = room_name(meeting.room, data);
            fact(label("meeting.room"), room, cx)
        }))
        .children(place.map(|place| fact(label("meeting.place"), h_flex().child(place), cx)))
        .children(by.map(|by| fact(label("meeting.by"), by, cx)))
}

/// The way in, or why it is shut. Nothing where nobody can call.
fn join(
    meeting: &Meeting,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<AnyElement> {
    if !data.offers(Capability::Calls) {
        return None;
    }
    let id = meeting.id;
    let mine = data.my_call().filter(|call| call.meeting == Some(id));
    let key = if mine.is_some() {
        "call.open"
    } else if data.can_join_meeting(id) {
        "meeting.join"
    } else if data.is_meeting_open(id) || meeting.at > data.now() {
        let why = if data.is_meeting_open(id) {
            let is_led = data.can_post(meeting.chat) || data.meeting_call(id).is_some();
            text(if is_led {
                "call.cannot"
            } else {
                "meeting.wait"
            })
        } else {
            let count = inupm_domain::REMINDER.to_string();
            text_with("meeting.opens", "count", &count)
        };
        return Some(
            div()
                .p_4()
                .rounded(rems(1.))
                .bg(cx.theme().muted)
                .type_row()
                .text_color(cx.theme().muted_foreground)
                .child(why)
                .into_any_element(),
        );
    } else {
        return None;
    };
    Some(
        Button::new("join-meeting")
            .primary()
            .large()
            .label(text(key))
            .on_click(tell(shell, move |shell, window, cx| {
                shell.join_meeting(id, window, cx);
            }))
            .into_any_element(),
    )
}

fn ways(
    meeting: &Meeting,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let id = meeting.id;
    data.can_change_meeting(id).then(|| {
        let muted = cx.theme().muted_foreground;
        let button = |name: &'static str, icon, label: &str| {
            Button::new(name)
                .ghost()
                .px(rems(0.625))
                .text_color(muted)
                .icon(icon)
                .label(text(label))
        };
        h_flex()
            .ml(rems(-0.625))
            .gap_1()
            .child(
                button("edit-meeting", AppIcon::Pencil, "meeting.edit").on_click(tell(
                    shell,
                    move |shell, window, cx| {
                        shell.edit_meeting(id, window, cx);
                    },
                )),
            )
            .child(
                button("cancel-meeting", AppIcon::CalendarX, "meeting.cancel").on_click(tell(
                    shell,
                    move |shell, window, cx| {
                        shell.cancel_meeting(id, window, cx);
                    },
                )),
            )
    })
}
