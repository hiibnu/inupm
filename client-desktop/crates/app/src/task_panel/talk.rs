//! The messages about a task.

use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window,
    component::{ActiveTheme, button::Button, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::Ask;
use inupm_domain::{Message, MessagePath, TaskId, Workspace, markup::plain_text};
use inupm_ui::{Actor, TokenSize, TypeScale, more_button, text, text_with, when_label};

use super::heading;
use crate::Shell;

/// More than these wait behind a button, because their number has no limit.
const SHOWN: usize = 3;

/// Where a task is talked about, the oldest message first.
#[derive(IntoElement)]
pub struct Talk {
    task: TaskId,
    workspace: Entity<Workspace>,
    shell: WeakEntity<Shell>,
}

/// Nothing at all while no message is about the task.
pub fn render(
    task: TaskId,
    workspace: &Entity<Workspace>,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<Talk> {
    let is_empty = workspace.read(cx).messages_about(task).is_empty();
    (!is_empty).then(|| Talk {
        task,
        workspace: workspace.clone(),
        shell: shell.clone(),
    })
}

impl RenderOnce for Talk {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_open = window.use_keyed_state(("all-talk", self.task.0), cx, |_, _| false);
        let data = self.workspace.read(cx);
        let messages = data.messages_about(self.task);
        // Of those on a server only a part may be here.
        let far = data.talk_about(self.task);
        let count = far.map_or(messages.len(), |far| far.count);
        let is_all = *is_open.read(cx);
        let shown = if is_all { usize::MAX } else { SHOWN };
        let more = far.filter(|far| is_all && !far.is_whole).map(|far| {
            let (id, workspace) = (self.task, self.workspace.clone());
            more_button("more-talk", text("task.load_talk"), far.is_loading, data)
                .border_color(cx.theme().border)
                .on_click(move |_, _, cx| {
                    workspace.update(cx, |data, cx| {
                        if data.load_more_talk(id) {
                            cx.notify();
                        }
                    });
                })
        });
        let rows: Vec<_> = messages
            .into_iter()
            .take(shown)
            .filter_map(|(path, message)| row(path, message, data, &self.shell, cx))
            .collect();
        v_flex()
            .id("task-talk")
            .test_support()
            .gap_3()
            .child(heading(text("task.talk")))
            .children(more.map(|more| h_flex().child(more)))
            .children(rows)
            .when(count > shown, |talk| {
                let label = text_with("keep.show_all", "count", &count.to_string());
                talk.child(
                    h_flex().child(
                        Button::new("all-talk")
                            .outline()
                            .border_color(cx.theme().border)
                            .label(label)
                            .on_click(move |_, _, cx| {
                                is_open.update(cx, |is_open, cx| {
                                    *is_open = true;
                                    cx.notify();
                                });
                            }),
                    ),
                )
            })
    }
}

fn row(
    path: MessagePath,
    message: &Message,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let author = Actor::of(message.author, data)?;
    let place = data.conversation(path.chat)?;
    let place: SharedString = match data.other_person(place) {
        // The name stands in front of it already.
        Some(person) if person.id == message.author => text("nav.direct"),
        _ => place.title().into(),
    };
    let theme = cx.theme();
    let (hover, ring, muted) = (theme.list_hover, theme.ring, theme.muted_foreground);
    let at = when_label(message.at, data.now());
    let is_wordless = message.brings_card() && message.body.is_empty();
    let words = if is_wordless {
        text("share.here")
    } else if message.brings_card() {
        plain_text(&message.body).into()
    } else {
        plain_text(&message.text()).into()
    };
    let (id, shell) = (message.id, shell.clone());
    let visit = Ask::Visit(path);
    Some(
        v_flex()
            .id(("talk", id.0))
            .test_support()
            .role(Role::Button)
            .aria_label(format!("{}, {place}, {at}, {words}", author.name()))
            .focusable()
            .tab_index(0)
            .p_4()
            .gap_2()
            .rounded(rems(1.))
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(|style| style.bg(hover))
            .focus_visible(|style| style.border_color(ring))
            .on_click(move |_, window, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.follow_ask(visit, window, cx));
            })
            .child(
                h_flex()
                    .gap_2()
                    .type_meta()
                    .child(author.token(TokenSize::Small))
                    .child(
                        div()
                            .flex_none()
                            .max_w(rems(9.))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(author.name()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .tabular()
                            .text_color(muted)
                            .child(format!("{place} · {at}")),
                    ),
            )
            .child(
                div()
                    .type_row()
                    .line_clamp(3)
                    .text_ellipsis()
                    .when(is_wordless, |words| words.text_color(muted))
                    .child(words),
            ),
    )
}
