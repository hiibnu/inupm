use gpui_kit::{
    App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, Sizable, h_flex, tooltip::Tooltip},
    prelude::FluentBuilder,
    rems,
};

use crate::{Elevation, TypeScale};

/// One side of a switch between two ways of looking at the same thing. Without
/// `shows_label` the icon stands alone and the label moves to a tooltip.
pub fn switch_option<F>(
    id: &'static str,
    label: SharedString,
    icon: AppIcon,
    is_selected: bool,
    shows_label: bool,
    cx: &App,
    on_click: F,
) -> impl IntoElement + use<F>
where
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let theme = cx.theme();
    h_flex()
        .id(id)
        .test_support()
        .role(Role::Tab)
        .aria_label(label.clone())
        .aria_selected(is_selected)
        .focusable()
        .tab_index(0)
        .h(rems(2.125))
        .px_3()
        .gap_2()
        .rounded(rems(0.625))
        .border_1()
        .border_color(theme.transparent)
        .focus_visible(|style| style.border_color(theme.ring))
        .type_row()
        .font_weight(FontWeight::MEDIUM)
        .map(|option| {
            if is_selected {
                option.bg(theme.sidebar_accent).raised(cx)
            } else {
                option.text_color(theme.muted_foreground)
            }
        })
        .on_click(on_click)
        .child(Icon::new(icon).small())
        .map(|option| {
            if shows_label {
                option.child(label)
            } else {
                option.tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            }
        })
}
