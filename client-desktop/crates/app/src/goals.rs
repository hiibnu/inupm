//! What the company wants to reach in a quarter, and how it goes.

mod check_in;
mod form;
mod page;
pub mod panel;

use gpui_kit::{
    App, Context, Entity, EntityInputHandler, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::input::{InputBaseState, InputModeKind},
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputEvent, Undo},
    },
    div, rems,
};
use inupm_domain::{GoalId, Quarter, Workspace};
use inupm_ui::{TypeScale, quarter_label, text, text_with};

pub use check_in::CheckInForm;
pub use form::GoalForm;
pub use page::{GoalsEvent, GoalsView};

/// Lets the words of a field end at a limit. What came in last gives way.
pub(crate) fn end_at<M: InputModeKind, V: 'static>(
    field: &Entity<InputBaseState<M>>,
    most: usize,
    window: &Window,
    cx: &mut Context<V>,
) -> Subscription {
    let mut last = field.read(cx).value();
    // What was left of words that were too long, and those words.
    let mut cuts: Vec<(SharedString, SharedString)> = Vec::new();
    cx.subscribe_in(field, window, move |_, field, event, window, cx| {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        cx.notify();
        field.update(cx, |field, cx| {
            let words = field.value();
            let before = std::mem::replace(&mut last, words.clone());
            let excess = words.chars().count().saturating_sub(most);
            // Letters that are still being composed can become fewer.
            if field.marked_text_range(window, cx).is_some() {
                return;
            }
            let cut = (before, words);
            if excess > 0 && cuts.contains(&cut) {
                // Only the cut was undone, so what was cut has to go too.
                window.dispatch_action(Box::new(Undo), cx);
                return;
            }
            if excess > 0 {
                let caret = field.selected_text_range(true, window, cx);
                let caret = caret.map_or(0, |it| it.range.end);
                let range = excess_range(&cut.1, caret, excess);
                field.replace_text_in_range(Some(range), "", window, cx);
                cuts.push((field.value(), cut.1));
            }
            // In a full field the next letters and their cut are one step, which
            // changes nothing and so is none.
            field.end_undo_group();
            if field.value().chars().count() == most {
                field.begin_undo_group();
            }
        });
    })
}

/// The letters before the caret that are too many, or the last ones if it
/// stands at the start. Places are counted in UTF-16, as the caret is.
fn excess_range(words: &str, caret: usize, excess: usize) -> std::ops::Range<usize> {
    let mut end = 0;
    let mut starts = Vec::new();
    for letter in words.chars() {
        if caret > 0 && end >= caret {
            break;
        }
        starts.push(end);
        end += letter.len_utf16();
    }
    let first = starts.len().saturating_sub(excess);
    starts.get(first).copied().unwrap_or(end)..end
}

/// Says that a field takes no more, once it is full.
pub(crate) fn full_note(words: &str, most: usize, cx: &App) -> Option<impl IntoElement + use<>> {
    (words.chars().count() >= most).then(|| {
        div()
            .id("goal-full")
            .test_support()
            .role(Role::Status)
            .type_meta()
            .text_color(cx.theme().muted_foreground)
            .child(text_with("goal.at_most", "count", &most.to_string()))
    })
}

fn complaint(words: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .id("goal-problem")
        .test_support()
        .role(Role::Alert)
        .type_meta()
        .text_color(cx.theme().danger)
        .child(text(words))
}

/// Why nothing about a goal can be saved any more, while its form is open. What
/// was typed stays there to copy.
fn closed(goal: Option<GoalId>, data: &Workspace) -> Option<&'static str> {
    if !data.can_set_goals() {
        Some("goal.no_access")
    } else if goal.is_some_and(|id| data.goal(id).is_none()) {
        Some("goal.gone")
    } else {
        None
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_just_typed_gives_way() {
        assert_eq!(excess_range("abcde", 3, 2), 1..3);
        assert_eq!(excess_range("abcde", 5, 2), 3..5);
        assert_eq!(excess_range("a😀b", 3, 1), 1..3);
        // More than there is before the caret, and nothing before it.
        assert_eq!(excess_range("abcde", 1, 2), 0..1);
        assert_eq!(excess_range("abcde", 0, 2), 3..5);
    }
}
