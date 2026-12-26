//! The sides of one page, as quiet words below its name.

use gpui_kit::{
    AnyElement, App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{ActiveTheme, h_flex},
    div,
    prelude::FluentBuilder,
    px, rems,
};

use crate::TypeScale;

/// One of the words. The one on screen has a line below it.
pub fn side_tab(
    id: &'static str,
    label: SharedString,
    is_selected: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let (ink, muted, ring) = (theme.foreground, theme.muted_foreground, theme.ring);
    div()
        .id(id)
        .test_support()
        .role(Role::Tab)
        .aria_label(label.clone())
        .aria_selected(is_selected)
        .focusable()
        .tab_index(0)
        .flex_none()
        .relative()
        .h(rems(1.75))
        .px(rems(0.4375))
        .flex()
        .items_center()
        .rounded(rems(0.5))
        .border_1()
        .border_color(theme.transparent)
        .cursor_pointer()
        .type_meta()
        .focus_visible(|style| style.border_color(ring))
        .map(|tab| {
            if is_selected {
                tab.text_color(ink).font_weight(FontWeight::MEDIUM)
            } else {
                tab.text_color(muted).hover(|style| style.text_color(ink))
            }
        })
        .on_click(on_click)
        .child(label)
        .when(is_selected, |tab| {
            tab.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(rems(0.4375))
                    .right(rems(0.4375))
                    .h(px(2.))
                    .rounded_full()
                    .bg(theme.link),
            )
        })
        .into_any_element()
}

/// The words in a row. They line up with the name above them. A single side is
/// no choice, so it has no word.
pub fn side_tabs(
    tabs: Vec<AnyElement>,
    after: Option<SharedString>,
    cx: &App,
) -> impl IntoElement + use<> {
    let is_choice = tabs.len() > 1;
    // What stands after the words goes to a second line, out of sight, where it
    // has no room.
    h_flex()
        .min_w_0()
        // The room inside the first and the last tab lies outside.
        .mx(rems(-0.5))
        .h(rems(1.75))
        .flex_wrap()
        .overflow_hidden()
        .when(!is_choice && after.is_none(), Styled::hidden)
        .children(is_choice.then(|| {
            h_flex()
                .id("side-tabs")
                .role(Role::TabList)
                // A tab without room goes out of sight whole.
                .max_w_full()
                .h(rems(1.75))
                .flex_wrap()
                .overflow_hidden()
                .gap_x_1()
                .children(tabs)
        }))
        .children(after.map(|words| {
            div()
                .flex_none()
                .h(rems(1.75))
                .flex()
                .items_center()
                .pl_2()
                .type_meta()
                .tabular()
                .whitespace_nowrap()
                .text_color(cx.theme().muted_foreground)
                .child(words)
        }))
}
