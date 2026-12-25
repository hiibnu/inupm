//! What the company wants to reach in a quarter, and how it goes.

mod check_in;
mod form;
mod page;
pub mod panel;

use gpui_kit::{
    App, IntoElement, ParentElement, Styled, Window,
    component::{
        IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
    },
    div, rems,
};
use inupm_domain::Quarter;
use inupm_ui::{TypeScale, quarter_label, text};

pub use check_in::CheckInForm;
pub use form::GoalForm;
pub use page::{GoalsEvent, GoalsView};

/// A quarter between two buttons that go to its neighbours.
fn quarter_stepper<F>(quarter: Quarter, on_change: F) -> impl IntoElement + use<F>
where
    F: Fn(Quarter, &mut Window, &mut App) + Clone + 'static,
{
    let step = |id: &'static str, icon, label: &str, to: Quarter| {
        let on_change = on_change.clone();
        Button::new(id)
            .ghost()
            .small()
            .size(rems(2.))
            .icon(icon)
            .accessibility_label(text(label))
            .tooltip(text(label))
            .on_click(move |_, window, cx| on_change(to, window, cx))
    };
    h_flex()
        .flex_none()
        .gap_1()
        .child(step(
            "previous-quarter",
            IconName::ChevronLeft,
            "goal.previous_quarter",
            quarter.previous(),
        ))
        .child(
            div()
                .min_w(rems(7.))
                .text_center()
                .type_row()
                .tabular()
                .child(quarter_label(quarter)),
        )
        .child(step(
            "next-quarter",
            IconName::ChevronRight,
            "goal.next_quarter",
            quarter.next(),
        ))
}
