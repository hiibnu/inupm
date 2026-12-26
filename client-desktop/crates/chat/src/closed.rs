//! What stands in for the composer where the current member cannot write.

use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div, rems,
};
use inupm_domain::Capability;
use inupm_ui::{TypeScale, text, text_with};

use crate::host::MessageHost;

/// Says why nobody can write here and offers the way to change that.
pub fn closed_bar<V: MessageHost>(host: &V, cx: &Context<V>) -> Option<impl IntoElement + use<V>> {
    let data = host.workspace().read(cx);
    let id = host.place();
    let chat = data.conversation(id)?;
    let (reason, action): (SharedString, _) = if chat.is_archived {
        let action = (data.can_manage(chat) && data.offers(Capability::Channels))
            .then_some("channel.reopen");
        (text("channel.is_archived"), action)
    } else if data.can_write(id) {
        (text("channel.managers_only"), None)
    } else {
        let reason = text_with("channel.not_joined", "name", &chat.title());
        (reason, (!chat.is_private).then_some("channel.join"))
    };
    let focus = host.closed_focus();
    let theme = cx.theme();
    let button = action.map(|label| {
        Button::new("open-to-write")
            .primary()
            .label(text(label))
            .on_click(cx.listener(move |host, _, window, cx| {
                host.keep(cx, |data| {
                    data.set_archived(id, false).is_some() || data.join_channel(id).is_some()
                });
                host.focus_composer(window, cx);
            }))
    });
    Some(
        h_flex()
            .id("closed-bar")
            .test_support()
            // Holds the keyboard instead of the button. Someone who starts to
            // type must not press it with the first space.
            .role(Role::Group)
            .aria_label(reason.clone())
            .track_focus(&focus.clone().tab_stop(true))
            .border_1()
            .border_color(theme.transparent)
            .focus(|bar| bar.border_color(theme.ring))
            .min_h(rems(3.75))
            .px_4()
            .py_3()
            .gap_4()
            .flex_wrap()
            .justify_between()
            .rounded(rems(1.))
            .bg(theme.muted)
            .child(
                div()
                    .flex_1()
                    .min_w(rems(10.))
                    .type_row()
                    .text_color(theme.muted_foreground)
                    .child(reason),
            )
            .children(button),
    )
}
