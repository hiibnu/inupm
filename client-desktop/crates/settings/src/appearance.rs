use gpui_kit::{
    AnyElement, App, Div, Entity, FontWeight, Hsla, IntoElement, ParentElement, Rems, SharedString,
    Styled,
    base::RadioGroup,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        color_picker::{ColorPickerState, ColorSelect},
        h_flex,
        switch::Switch,
        v_flex,
    },
    div, linear_color_stop, linear_gradient,
    prelude::FluentBuilder,
    rems,
};
use inupm_ui::{Appearance, Preferences, Scheme, Seeds, Setting, Swatch, TypeScale, text};

use crate::controls::{block, choices, framed, option, row, rows, set};

/// Of a miniature window. The kit clips children to a square, so the drawing
/// inside needs the same corners.
const CORNER: Rems = rems(0.75);

/// The colours people pick themselves.
pub struct Pickers {
    pub accent: Entity<ColorPickerState>,
    pub frame: Entity<ColorPickerState>,
}

pub fn render(pickers: &Pickers, columns: u16, cx: &App) -> impl IntoElement + use<> {
    let preferences = Preferences::get(cx);
    let is_dark = cx.theme().is_dark();
    let modes = Appearance::ALL.iter().map(|&appearance| {
        let look = |is_dark| window_drawing(preferences.swatch(preferences.scheme, is_dark));
        let drawing = match appearance {
            Appearance::Light => look(false).rounded(CORNER).into_any_element(),
            Appearance::Dark => look(true).rounded(CORNER).into_any_element(),
            Appearance::System => h_flex()
                .size_full()
                .child(half(look(false).rounded_l(CORNER)))
                .child(half(look(true).rounded_r(CORNER)))
                .into_any_element(),
        };
        card(
            format!("appearance-{}", appearance.code()),
            appearance.label(),
            appearance == preferences.appearance,
            drawing,
            move |preferences| preferences.appearance = appearance,
            cx,
        )
    });
    let schemes = Scheme::ALL.iter().map(|&scheme| {
        card(
            format!("scheme-{}", scheme.code()),
            scheme.label(),
            scheme == preferences.scheme,
            window_drawing(preferences.swatch(scheme, is_dark))
                .rounded(CORNER)
                .into_any_element(),
            move |preferences| {
                // A first scheme of one's own starts from the one on screen.
                if scheme == Scheme::Custom && preferences.custom == Seeds::default() {
                    preferences.custom = preferences.seeds();
                }
                preferences.scheme = scheme;
            },
            cx,
        )
    });
    let custom = (preferences.scheme == Scheme::Custom).then(|| {
        rows(
            [
                picker("custom_accent", &pickers.accent, cx),
                picker("custom_frame", &pickers.frame, cx),
            ],
            cx,
        )
    });
    let buttons = Switch::new("tints-buttons")
        .checked(preferences.tints_buttons)
        .accessibility_label(text("settings.tints_buttons"))
        .on_change(|is_on, _, cx| {
            Preferences::change(cx, |preferences| preferences.tints_buttons = *is_on);
        });
    let hint = |name: &str| Some(text(&format!("settings.{name}_hint")));
    v_flex()
        .gap_10()
        .child(block("settings.appearance", None, cx).child(grid(
            "settings.appearance",
            columns,
            modes,
        )))
        .child(
            block("settings.scheme", Some("settings.scheme_hint"), cx)
                .child(grid("settings.scheme", columns, schemes))
                .children(custom),
        )
        .child(rows(
            [
                row(
                    text("settings.tints_buttons"),
                    hint("tints_buttons"),
                    buttons,
                    cx,
                ),
                row(
                    text("settings.text_size"),
                    hint("text_size"),
                    choices(
                        preferences.text_size,
                        |preferences| &mut preferences.text_size,
                        cx,
                    ),
                    cx,
                ),
            ],
            cx,
        ))
}

fn picker(name: &str, state: &Entity<ColorPickerState>, cx: &App) -> Div {
    let label = text(&format!("settings.{name}"));
    row(
        label.clone(),
        Some(text(&format!("settings.{name}_hint"))),
        ColorSelect::new(state)
            .accessibility_label(label)
            .w(rems(11.)),
        cx,
    )
}

/// Cards in equal columns. `title` is a locale key.
fn grid(title: &'static str, columns: u16, cards: impl Iterator<Item = AnyElement>) -> RadioGroup {
    set(title, text(title))
        .grid()
        .grid_cols(columns)
        .gap_4()
        .children(cards)
}

fn card(
    id: String,
    label: SharedString,
    is_chosen: bool,
    drawing: AnyElement,
    choose: impl Fn(&mut Preferences) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let option = option(
        SharedString::from(id),
        label.clone(),
        is_chosen,
        move |_, _, cx| Preferences::change(cx, &choose),
    );
    framed(option, is_chosen, cx)
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded(rems(1.125))
        .child(
            div()
                .w_full()
                .h(rems(5.25))
                .rounded(CORNER)
                .border_1()
                .border_color(theme.border)
                .overflow_hidden()
                .child(drawing),
        )
        .child(
            h_flex()
                .px_1()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .type_row()
                        .when(is_chosen, |label| label.font_weight(FontWeight::MEDIUM))
                        .child(label),
                )
                .children(
                    is_chosen.then(|| Icon::new(IconName::Check).small().text_color(theme.link)),
                ),
        )
        .into_any_element()
}

fn half(drawing: Div) -> Div {
    div().flex_1().min_w_0().h_full().child(drawing)
}

/// The window in miniature: the frame, a sidebar with one row in use, and the
/// card with some words and a button.
fn window_drawing(swatch: Swatch) -> Div {
    let line = |width: f32, color: Hsla| {
        div()
            .flex_none()
            .w(rems(width))
            .max_w_full()
            .h(rems(0.3125))
            .rounded_full()
            .bg(color)
    };
    h_flex()
        .size_full()
        .items_stretch()
        .p_2()
        .gap_2()
        .bg(linear_gradient(
            135.,
            linear_color_stop(swatch.frame[0], 0.),
            linear_color_stop(swatch.frame[1], 1.),
        ))
        .child(
            v_flex()
                .flex_none()
                .w(rems(1.5))
                .pt_1()
                .gap(rems(0.375))
                .child(line(1.25, swatch.accent))
                .child(line(1.5, swatch.line))
                .child(line(1., swatch.line)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .p_2()
                .gap(rems(0.4375))
                .rounded(rems(0.5))
                .bg(swatch.card)
                .overflow_hidden()
                .child(line(3.5, swatch.line))
                .child(line(2.5, swatch.line))
                .child(div().flex_1())
                .child(line(2., swatch.accent).h(rems(0.625))),
        )
}
