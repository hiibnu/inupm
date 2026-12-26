//! Says that messages are not here yet, and why.

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, component::ActiveTheme, div,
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
