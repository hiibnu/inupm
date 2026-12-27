//! The pinned messages in the details of a conversation.

use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::pinned_by;
use inupm_domain::{ConversationId, Message, Pin, Workspace, markup::one_line};
use inupm_ui::{
    Actor, TokenSize, TypeScale, date_label, message_words, text, text_with, to_come_line,
};

use crate::{Shell, conversation_panel::follow, shell::DetailsAction};

/// More than these wait behind a button, because their number has no limit.
const SHOWN: usize = 3;

/// The pinned messages of a conversation, the latest pin first.
#[derive(IntoElement)]
pub struct Pins {
    chat: ConversationId,
    workspace: Entity<Workspace>,
    shell: WeakEntity<Shell>,
}

/// Nothing at all while nothing is pinned.
pub fn render(
    chat: ConversationId,
    workspace: &Entity<Workspace>,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<Pins> {
    let data = workspace.read(cx);
    let is_empty = data.pins(chat).next().is_none() && data.missing_pins(chat) == 0;
    (!is_empty).then(|| Pins {
        chat,
        workspace: workspace.clone(),
        shell: shell.clone(),
    })
}

impl RenderOnce for Pins {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_open = window.use_keyed_state(("all-pins", self.chat.0), cx, |_, _| false);
        let data = self.workspace.read(cx);
        let can_change = data.can_write(self.chat);
        let count = data.pins(self.chat).count();
        let shown = if *is_open.read(cx) { count } else { SHOWN };
        let rows: Vec<_> = data
            .pins(self.chat)
            .take(shown)
            .filter_map(|(pin, message)| row(pin, message, can_change, data, &self.shell, cx))
            .collect();
        let missing = (data.missing_pins(self.chat) > 0).then(|| to_come_line(data, cx));
        v_flex()
            .gap_3()
            .child(
                div()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text("keep.pinned")),
            )
            .children(rows)
            .children(missing)
            .when(count > shown, |pins| {
                let label = text_with("keep.show_all", "count", &count.to_string());
                pins.child(
                    h_flex().child(
                        Button::new("all-pins")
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
    pin: Pin,
    message: &Message,
    can_change: bool,
    data: &Workspace,
    shell: &WeakEntity<Shell>,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let author = Actor::of(message.author, data)?;
    let theme = cx.theme();
    let (hover, ring) = (theme.list_hover, theme.ring);
    let path = pin.path;
    let words = SharedString::from(one_line(&message_words(message)));
    let day = date_label(message.at, data.now());
    let (visit, unpin) = (shell.clone(), shell.clone());
    let remove = can_change.then(|| {
        Button::new(("unpin", path.id.0))
            .ghost()
            .icon(AppIcon::PinOff)
            .accessibility_label(text("keep.unpin"))
            .tooltip(text("keep.unpin"))
            .on_click(move |_, window, cx| {
                follow(&unpin, path.chat, DetailsAction::Unpin(path), window, cx);
            })
    });
    Some(
        h_flex()
            .items_start()
            .gap_1()
            .child(
                v_flex()
                    .id(("pinned", path.id.0))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(format!("{}, {day}, {words}", author.name()))
                    .focusable()
                    .tab_index(0)
                    .flex_1()
                    .min_w_0()
                    .p_4()
                    .gap_2()
                    .rounded(rems(1.))
                    .border_1()
                    .border_color(theme.border)
                    .cursor_pointer()
                    .hover(|style| style.bg(hover))
                    .focus_visible(|style| style.border_color(ring))
                    .on_click(move |_, window, cx| {
                        follow(&visit, path.chat, DetailsAction::Visit(path), window, cx);
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .type_meta()
                            .child(author.token(TokenSize::Small))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(author.name()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(theme.muted_foreground)
                                    .child(day),
                            ),
                    )
                    .child(div().type_row().line_clamp(3).text_ellipsis().child(words))
                    .child(
                        div()
                            .type_meta()
                            .text_color(theme.muted_foreground)
                            .child(pinned_by(pin, data)),
                    ),
            )
            .children(remove),
    )
}
