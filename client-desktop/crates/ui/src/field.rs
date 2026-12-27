use std::rc::Rc;

use gpui_kit::{
    App, BoxShadow, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Rems, RenderOnce, SharedString, StatefulInteractiveElement, StyleRefinement, Styled,
    TestSupportExt, Window,
    component::{
        ActiveTheme,
        button::Button,
        input::{Input, InputState},
        notification::Notification,
    },
    div, px, rems,
};

use crate::text;

/// A one-line field that rests on a card as a quiet filled shape. The focus
/// ring still appears around it.
pub fn soft_input(state: &Entity<InputState>, cx: &App) -> Input {
    let theme = cx.theme();
    Input::new(state)
        .bg(theme.muted)
        .border_color(theme.transparent)
        .rounded(rems(0.75))
}

/// Shows on the first row where the keyboard starts when the list has it and
/// nothing is selected yet. Place it inside that row, which has to be relative.
#[derive(IntoElement)]
pub struct StartRing {
    list: FocusHandle,
    corner: Rems,
}

impl StartRing {
    pub fn new(list: &FocusHandle, corner: Rems) -> Self {
        Self {
            list: list.clone(),
            corner,
        }
    }
}

impl RenderOnce for StartRing {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_shown = self.list.is_focused(window) && window.last_input_was_keyboard();
        div()
            .absolute()
            .inset_0()
            .rounded(self.corner)
            .border_1()
            .border_color(if is_shown {
                cx.theme().ring
            } else {
                cx.theme().transparent
            })
    }
}

/// Shows that an option has the keyboard. The ring stands off the option, so
/// it differs from the border of the chosen one.
pub fn focus_ring(style: StyleRefinement, cx: &App) -> StyleRefinement {
    let theme = cx.theme();
    let band = |color, width| BoxShadow::new(px(0.), px(0.), color).spread_radius(px(width));
    style.shadow(vec![band(theme.ring, 4.), band(theme.background, 2.)])
}

/// A notification that looks its words up on every render, so they follow the
/// language.
pub fn notice(words: impl Fn() -> SharedString + 'static) -> Notification {
    Notification::new().content(move |_, _, _| {
        let words = words();
        div()
            .id("notice")
            .test_support()
            .aria_label(words.clone())
            .text_sm()
            .line_height(rems(1.25))
            .child(words)
            .into_any_element()
    })
}

/// The one action of a notification: it takes back what the notification says.
pub fn undo_button(
    id: &'static str,
    undo: impl Fn(&mut Window, &mut App) + 'static,
) -> impl Fn(&mut Notification, &mut Window, &mut Context<Notification>) -> Button + 'static {
    let undo = Rc::new(undo);
    move |_, _, cx| {
        let undo = undo.clone();
        Button::new(id)
            .outline()
            .border_color(cx.theme().border)
            .label(text("task.undo"))
            .on_click(cx.listener(move |note, _, window, cx| {
                undo(window, cx);
                note.dismiss(window, cx);
            }))
    }
}
