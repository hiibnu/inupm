//! What the forms for a new and for an existing channel have in common.

use gpui_kit::{
    App, Div, Entity, IntoElement, ParentElement, Styled, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable, h_flex,
        input::{Input, InputState},
        switch::Switch,
        v_flex,
    },
    div,
};
use inupm_domain::NameProblem;
use inupm_ui::{TypeScale, text, text_with};

/// The name with what is wrong with it, or what it becomes, below.
pub fn name_field(
    field: &Entity<InputState>,
    name: &Result<String, NameProblem>,
    is_missing: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let note = match name {
        Err(NameProblem::Taken) => Some((theme.danger, text("channel.name_taken"))),
        Err(NameProblem::Missing) if is_missing => {
            Some((theme.danger, text("channel.name_missing")))
        }
        Ok(name) if **name != *field.read(cx).value() => Some((
            theme.muted_foreground,
            text_with("channel.name_becomes", "name", name),
        )),
        _ => None,
    };
    v_flex()
        .gap_1p5()
        .child(
            Input::new(field)
                .large()
                .aria_label(text("channel.name"))
                .prefix(
                    Icon::new(AppIcon::Hash)
                        .small()
                        .text_color(theme.muted_foreground),
                ),
        )
        .children(note.map(|(color, note)| div().type_meta().text_color(color).child(note)))
}

/// Something about the channel that is on or off.
pub fn switch_row(
    id: &'static str,
    icon: AppIcon,
    (label, hint): (&str, &str),
    is_on: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .gap_3()
        .child(Icon::new(icon).small().text_color(muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().type_row().child(text(label)))
                .child(div().type_meta().text_color(muted).child(text(hint))),
        )
        .child(
            Switch::new(id)
                .checked(is_on)
                .accessibility_label(text(label))
                .on_change(on_change),
        )
}
