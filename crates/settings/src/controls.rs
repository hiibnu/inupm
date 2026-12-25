//! Building blocks shared by the sections.

use gpui_kit::{
    App, Axis, ClickEvent, Div, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
    base::{Radio, RadioGroup},
    component::{ActiveTheme, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_ui::{Elevation, Preferences, Setting, TypeScale, focus_ring, text};

/// A titled part of a section.
pub fn block(title: &str, hint: Option<&str>, cx: &App) -> Div {
    v_flex().gap_4().child(
        v_flex()
            .gap_1()
            .child(
                div()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text(title)),
            )
            .children(hint.map(|hint| note(text(hint), cx))),
    )
}

pub fn note(words: SharedString, cx: &App) -> Div {
    div()
        .type_meta()
        .text_color(cx.theme().muted_foreground)
        .child(words)
}

/// A setting with its control on the right, which moves below when the page is
/// too narrow for both.
pub fn row(
    title: SharedString,
    hint: Option<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    h_flex()
        .flex_wrap()
        .justify_between()
        .gap_x_6()
        .gap_y_3()
        .py_4()
        .child(
            v_flex()
                .flex_1()
                .min_w(rems(10.))
                .gap_1()
                .child(div().type_row().child(title))
                .children(hint.map(|hint| note(hint, cx))),
        )
        .child(div().min_w_0().max_w_full().child(control))
}

/// Rows with a line between them.
pub fn rows(rows: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    let border = cx.theme().border;
    v_flex().children(
        rows.into_iter()
            .enumerate()
            .map(|(ix, row)| row.when(ix > 0, |row| row.border_t_1().border_color(border))),
    )
}

/// Something to pick from a set, without a look of its own. It belongs inside a
/// [`set`], which makes the arrow keys work.
pub fn option(
    id: impl Into<ElementId>,
    label: SharedString,
    is_chosen: bool,
    on_pick: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Radio {
    Radio::new(id)
        .accessibility_label(label)
        .checked(is_chosen)
        .on_change(move |_, event, window, cx| on_pick(event, window, cx))
}

/// An option with an outline of its own when chosen, for cards and swatches.
pub fn framed(option: Radio, is_chosen: bool, cx: &App) -> Radio {
    let theme = cx.theme();
    option
        .border_2()
        .border_color(if is_chosen {
            theme.link
        } else {
            theme.transparent
        })
        .focus_visible(|style| focus_ring(style, cx))
        .when(!is_chosen, |option| {
            option.hover(|style| style.bg(theme.muted))
        })
}

/// Options of which one is chosen. One stop for Tab; the arrow keys choose.
pub fn set(id: impl Into<ElementId>, label: SharedString) -> RadioGroup {
    RadioGroup::new(id).aria_label(label)
}

/// A few short answers next to each other.
pub fn segments(
    id: &'static str,
    label: SharedString,
    options: impl IntoIterator<Item = (Radio, SharedString, bool)>,
    cx: &App,
) -> RadioGroup {
    let theme = cx.theme();
    set(id, label)
        .axis(Axis::Horizontal)
        .flex()
        .flex_wrap()
        .max_w_full()
        .items_center()
        .p(rems(0.1875))
        .gap(rems(0.125))
        .rounded(rems(0.75))
        .bg(theme.tab_bar_segmented)
        .children(options.into_iter().map(|(option, label, is_chosen)| {
            option
                .h(rems(2.))
                .px_3()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .rounded(rems(0.5625))
                .border_1()
                .border_color(theme.transparent)
                .focus_visible(|style| style.border_color(theme.ring))
                .type_row()
                .map(|option| {
                    if is_chosen {
                        option
                            .bg(theme.sidebar_accent)
                            .font_weight(FontWeight::MEDIUM)
                            .raised(cx)
                    } else {
                        option
                            .text_color(theme.muted_foreground)
                            .hover(|style| style.text_color(theme.foreground))
                    }
                })
                .child(label)
        }))
}

/// The answers of a preference. `field` finds it in the record.
pub fn choices<T: Setting>(
    current: T,
    field: fn(&mut Preferences) -> &mut T,
    cx: &App,
) -> RadioGroup {
    let options = T::ALL.iter().map(|&answer| {
        let id = format!("{}-{}", T::NAME, answer.code());
        let is_chosen = answer == current;
        let option = option(
            SharedString::from(id),
            answer.label(),
            is_chosen,
            move |_, _, cx| {
                Preferences::change(cx, |preferences| *field(preferences) = answer);
            },
        );
        (option, answer.label(), is_chosen)
    });
    segments(T::NAME, text(&format!("settings.{}", T::NAME)), options, cx)
}
