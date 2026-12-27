//! Says that messages are not here yet, and why.

use gpui_kit::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    component::{ActiveTheme, Disableable, button::Button},
    div,
};
use inupm_domain::{Connection, Workspace};

use crate::{TypeScale, text};

pub fn to_come(data: &Workspace) -> SharedString {
    text(match data.connection() {
        Connection::Offline => "chat.more_later",
        Connection::Ended => "chat.no_more",
        Connection::Online | Connection::Failing => "chat.loading_more",
    })
}

/// A line of it, below a list that lacks some.
pub fn to_come_line(data: &Workspace, cx: &App) -> impl IntoElement + use<> {
    let words = to_come(data);
    div()
        .id("to-come")
        .test_support()
        .role(Role::Status)
        .aria_label(words.clone())
        .type_meta()
        .text_color(cx.theme().muted_foreground)
        .child(words)
}

/// The same for anything else that a server still has to send.
pub fn rest_to_come_line(data: &Workspace, cx: &App) -> impl IntoElement + use<> {
    let words = text(match data.connection() {
        Connection::Offline => "to_come.later",
        Connection::Ended => "to_come.never",
        Connection::Online | Connection::Failing => "to_come.loading",
    });
    div()
        .id("rest-to-come")
        .test_support()
        .role(Role::Status)
        .aria_label(words.clone())
        .type_row()
        .text_color(cx.theme().muted_foreground)
        .child(words)
}

/// Asks a server for the next part. Without a connection it says when that is
/// possible again.
pub fn more_button(
    id: impl Into<ElementId>,
    label: SharedString,
    is_loading: bool,
    data: &Workspace,
) -> Button {
    let can_load = data.can_load();
    Button::new(id)
        .outline()
        .loading(is_loading && can_load)
        .disabled(!can_load)
        .label(if can_load {
            label
        } else {
            text("to_come.more_later")
        })
}
