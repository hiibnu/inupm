//! The words in the form that are buttons.

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::DropdownMenu,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::Weekdays;
use inupm_ui::{Choices, TypeScale, choose, text};

use super::RuleForm;

/// A button that shows one of several values and lets people choose another.
pub fn pick<T: Copy + PartialEq + 'static>(
    id: (&'static str, usize),
    label: &str,
    choices: Choices<T>,
    current: T,
    form: &WeakEntity<RuleForm>,
    set: impl Fn(&mut RuleForm, T, &mut Window, &mut gpui_kit::Context<RuleForm>) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let mut known = choices.iter();
    let value = known.find(|choice| choice.0 == current);
    let value = value.map_or_else(|| text("rule.choose"), |choice| choice.1.clone());
    let form = form.clone();
    Button::new(id)
        .outline()
        .border_color(cx.theme().border)
        .max_w_full()
        .accessibility_label(format!("{}: {value}", text(label)))
        .child(
            h_flex()
                .min_w_0()
                .gap_2()
                .type_row()
                .child(div().min_w_0().truncate().child(value))
                .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
        )
        .dropdown_menu(move |menu, _, _| {
            let (form, set) = (form.clone(), set.clone());
            choose(menu, &choices, current, move |value, window, cx| {
                // An error means the dialog closed.
                _ = form.update(cx, |form, cx| {
                    set(form, value, window, cx);
                    cx.notify();
                });
            })
        })
        .into_any_element()
}

/// A part of the sentence: its first word, and what follows on lines of its
/// own.
pub fn clause(word: &str, content: Vec<AnyElement>, cx: &App) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_none()
                .w(rems(4.))
                .h(rems(2.25))
                .flex()
                .items_center()
                .type_row()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().muted_foreground)
                .child(text(word)),
        )
        .child(v_flex().flex_1().min_w_0().gap_3().children(content))
}

pub fn row(parts: Vec<AnyElement>) -> Div {
    h_flex()
        .w_full()
        .min_h(rems(2.25))
        .flex_wrap()
        .gap_2()
        .type_row()
        .children(parts)
}

pub fn word(key: &str) -> AnyElement {
    div().flex_none().child(text(key)).into_any_element()
}

pub fn remove(
    id: (&'static str, usize),
    label: &str,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .size(rems(2.))
        .icon(IconName::Close)
        .accessibility_label(text(label))
        .tooltip(text(label))
        .on_click(on_click)
        .into_any_element()
}

pub fn add(
    id: &'static str,
    label: &str,
    cx: &App,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let button = Button::new(id)
        .ghost()
        .ml(rems(-0.625))
        .px(rems(0.625))
        .text_color(cx.theme().muted_foreground)
        .icon(IconName::Plus)
        .label(text(label))
        .on_click(on_click);
    h_flex().child(button).into_any_element()
}

pub fn complaint(words: SharedString, cx: &App) -> AnyElement {
    div()
        .id("rule-problem")
        .test_support()
        .role(Role::Alert)
        .type_meta()
        .text_color(cx.theme().danger)
        .child(words)
        .into_any_element()
}

/// The seven days as small switches.
pub fn days(
    chosen: Weekdays,
    cx: &App,
    toggle: impl Fn(u32, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let (ring, hover) = (theme.ring, theme.list_hover);
    let day = |day: u32| {
        let is_on = chosen.contains(day);
        let toggle = toggle.clone();
        div()
            .id(("rule-day", u64::from(day)))
            .test_support()
            .role(Role::CheckBox)
            .aria_label(text(&format!("date.weekday_name_{day}")))
            .aria_selected(is_on)
            .focusable()
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(rems(2.25))
            .rounded_full()
            .border_1()
            .border_color(theme.transparent)
            .focus_visible(move |style| style.border_color(ring))
            .cursor_pointer()
            .type_meta()
            .map(|cell| {
                if is_on {
                    cell.bg(theme.primary)
                        .text_color(theme.primary_foreground)
                        .font_weight(FontWeight::SEMIBOLD)
                } else {
                    cell.bg(theme.muted).hover(move |cell| cell.bg(hover))
                }
            })
            .on_click(move |_, window, cx| toggle(day, window, cx))
            .child(text(&format!("date.weekday_{day}")))
    };
    h_flex()
        .gap_1()
        .children((0..7).map(day))
        .into_any_element()
}
