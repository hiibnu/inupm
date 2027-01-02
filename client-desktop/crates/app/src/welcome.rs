//! Signing in, and beginning a workspace. Both take the whole window. Without
//! a server nothing they ask for leaves the computer.

mod choose;
mod create;
mod door;
mod link;
mod profile;
mod sign_in;

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    component::{ActiveTheme, h_flex, v_flex},
    div, rems,
};
use inupm_ui::{Elevation, TypeScale, text_with_all};

use crate::remote::Loss;

pub use create::{NewWorkspace, NewWorkspaceEvent};
pub use door::{create_words, enter_words};
pub use link::{PasteLink, PasteLinkEvent};
pub use sign_in::{Arrival, SignIn, SignInEvent};

/// The one card on an empty window.
fn card(cx: &App) -> Div {
    v_flex()
        .w(rems(29.))
        .max_w_full()
        .p_8()
        .gap_6()
        .rounded(rems(1.5))
        .bg(cx.theme().background)
        .sheet(cx)
}

/// The first letter of a name on a filled tile.
pub fn initial(name: &str, size: f32, cx: &App) -> Div {
    let letter = name.chars().take(1).flat_map(char::to_uppercase);
    letter_tile(letter.collect(), size, cx)
}

fn letter_tile(letter: String, size: f32, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(rems(size))
        .rounded(rems(size * 0.31))
        .bg(theme.primary)
        .text_color(theme.primary_foreground)
        .font_weight(FontWeight::SEMIBOLD)
        .child(letter)
}

fn heading(title: SharedString, hint: SharedString, cx: &App) -> Div {
    v_flex()
        .gap_2()
        .child(div().type_title().child(title))
        .child(
            div()
                .type_message()
                .text_color(cx.theme().muted_foreground)
                .child(hint),
        )
}

fn complaint(words: SharedString, cx: &App) -> AnyElement {
    div()
        .id("welcome-problem")
        .test_support()
        .role(Role::Alert)
        .aria_label(words.clone())
        .type_meta()
        .text_color(cx.theme().danger)
        .child(words)
        .into_any_element()
}

fn news(words: SharedString, cx: &App) -> AnyElement {
    div()
        .id("welcome-news")
        .test_support()
        .role(Role::Status)
        .aria_label(words.clone())
        .type_meta()
        .text_color(cx.theme().muted_foreground)
        .child(words)
        .into_any_element()
}

/// What would be gone, and where.
pub fn loss_words(one: &str, many: &str, losses: &[Loss]) -> SharedString {
    let count: usize = losses.iter().map(|it| it.count).sum();
    let names: Vec<_> = losses.iter().map(|it| &*it.workspace).collect();
    let (count, names) = (count.to_string(), names.join(", "));
    let key = if count == "1" { one } else { many };
    text_with_all(key, &[("count", &count), ("names", &names)])
}

/// Buttons at the bottom of the card: what goes back, and what goes on.
fn ways(back: Option<AnyElement>, next: Option<AnyElement>) -> Div {
    h_flex()
        .justify_between()
        .gap_3()
        // Its words line up with those above.
        .child(div().ml(rems(-0.75)).children(back))
        .children(next)
}
