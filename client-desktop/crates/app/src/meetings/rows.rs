//! What is planned in a conversation, in its details.

use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div, rems,
};
use inupm_domain::{Conversation, Meeting, Workspace};
use inupm_ui::{TypeScale, text};

use super::meeting_time;
use crate::Shell;

/// How many meetings the details name.
const SHOWN: usize = 4;

pub fn ahead(
    chat: &Conversation,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let meetings = data.meetings_ahead(chat.id);
    let can_plan = data.can_plan(chat.id);
    if meetings.is_empty() && !can_plan {
        return None;
    }
    let muted = cx.theme().muted_foreground;
    let none = meetings.is_empty().then(|| {
        div()
            .type_row()
            .text_color(muted)
            .child(text("meeting.none"))
    });
    let rows = meetings.into_iter().take(SHOWN);
    let rows: Vec<_> = rows.map(|it| row(it, data, shell, cx)).collect();
    let (id, shell) = (chat.id, shell.clone());
    let plan = can_plan.then(|| {
        Button::new("plan-meeting")
            .ghost()
            .small()
            .icon(IconName::Plus)
            .accessibility_label(text("meeting.plan"))
            .tooltip(text("meeting.plan"))
            .on_click(move |_, window, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.plan_meeting(id, window, cx));
            })
    });
    Some(
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .type_row()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text("meeting.ahead")),
                    )
                    .children(plan),
            )
            .children(rows)
            .children(none),
    )
}

fn row(
    meeting: &Meeting,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (hover, ring) = (theme.list_hover, theme.ring);
    let time = meeting_time(meeting, data.now());
    let (id, shell) = (meeting.id, shell.clone());
    h_flex()
        .id(("meeting", id.0))
        .test_support()
        .role(Role::Button)
        .aria_label(format!("{}, {time}", meeting.title))
        .focusable()
        .tab_index(0)
        .mx(rems(-0.75))
        .px_3()
        .py_2()
        .gap_3()
        .rounded(rems(0.875))
        .border_1()
        .border_color(theme.transparent)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_color(ring))
        .on_click(move |_, window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.open_meeting(id, window.last_input_was_keyboard(), window, cx);
            });
        })
        .child(
            Icon::new(AppIcon::CalendarDays)
                .small()
                .text_color(theme.muted_foreground),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .type_row()
                        .truncate()
                        .child(SharedString::from(&meeting.title)),
                )
                .child(
                    div()
                        .type_meta()
                        .tabular()
                        .text_color(theme.muted_foreground)
                        .child(time),
                ),
        )
}
