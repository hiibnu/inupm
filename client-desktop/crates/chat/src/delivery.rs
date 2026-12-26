//! Whether a message reached the others, and what can be done if it did not.

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div,
};
use inupm_domain::{Connection, Delivery, Message, MessagePath, Workspace};
use inupm_ui::{TypeScale, text, text_count};

use crate::host::MessageHost;

/// Below a message of the current member that is not with the others yet.
pub fn delivery_line<V: MessageHost>(
    message: &Message,
    path: MessagePath,
    data: &Workspace,
    view: &WeakEntity<V>,
    cx: &App,
) -> Option<AnyElement> {
    let line = h_flex()
        .id(("delivery", path.id.0))
        .test_support()
        .gap_2()
        .type_meta();
    if message.delivery == Delivery::Sending {
        let words = text(match data.connection() {
            Connection::Offline => "chat.waits_for_connection",
            Connection::Ended => "chat.not_sent",
            Connection::Online | Connection::Failing => "chat.sending",
        });
        return Some(
            line.aria_label(words.clone())
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(AppIcon::Clock).small())
                .child(words)
                .into_any_element(),
        );
    }
    if message.delivery != Delivery::Failed || !data.can_write(path.chat) {
        return None;
    }
    let (again, deleting) = (view.clone(), view.clone());
    Some(
        line.flex_wrap()
            .text_color(cx.theme().danger)
            .child(text("chat.failed"))
            .child(
                Button::new(("resend", path.id.0))
                    .outline()
                    .small()
                    .border_color(cx.theme().border)
                    .label(text("chat.resend"))
                    .on_click(move |_, window, cx| {
                        // An error means the view closed.
                        _ = again.update(cx, |host, cx| {
                            host.keep(cx, |data| data.resend(path.chat, path.id));
                            // The button goes away with the failure.
                            host.focus_composer(window, cx);
                        });
                    }),
            )
            .child(
                Button::new(("drop-failed", path.id.0))
                    .ghost()
                    .small()
                    .label(text("chat.drop"))
                    .on_click(move |_, window, cx| {
                        // An error means the view closed.
                        _ = deleting.update(cx, |host, cx| host.delete(path, window, cx));
                    }),
            )
            .into_any_element(),
    )
}

/// The line above a field while there is no working connection.
pub fn connection_line<V: MessageHost>(
    data: &Workspace,
    cx: &Context<V>,
) -> Option<impl IntoElement + use<V>> {
    let words = match data.connection() {
        Connection::Online => return None,
        Connection::Failing => text("chat.bad_connection"),
        Connection::Ended => text("chat.ended"),
        Connection::Offline => match data.waiting() {
            0 => text("chat.offline"),
            count => text_count("chat.offline_one", "chat.offline_many", count as u64),
        },
    };
    Some(
        h_flex()
            .id("connection-line")
            .test_support()
            .aria_label(words.clone())
            .px_3()
            .pb_2()
            .gap_2()
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(AppIcon::WifiOff).small())
            .child(div().min_w_0().child(words)),
    )
}
