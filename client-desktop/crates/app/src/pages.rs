//! What the pages of goals, approvals, and threads share: their keys, their header,
//! and how a list with a panel next to it moves.

use gpui_kit::{
    App, Div, IntoElement, KeyBinding, ParentElement, SharedString, Styled, actions,
    assets::IconName as AppIcon,
    component::{ActiveTheme, Icon, h_flex, v_flex},
    div, rems,
};
use inupm_ui::{IconTile, Tint, TypeScale, cmd};

actions!(
    pages,
    [
        SelectNext,
        SelectPrevious,
        NextQuarter,
        PreviousQuarter,
        OpenEntry,
        PeekEntry,
        NewEntry,
        EditEntry,
        FindEntry,
        CheckIn,
        Approve,
        Decline,
        DeleteEntry,
        ReplyEntry,
        MarkRead,
        CloseEntry,
        UndoEntry,
        /// Takes a code from the clipboard.
        PasteCode,
        /// Tab backwards out of the code.
        LeaveCode,
    ]
);

pub const GOALS_CONTEXT: &str = "GoalList";
pub const APPROVALS_CONTEXT: &str = "ApprovalList";
/// One request in the panel beside the list.
pub const APPROVAL_CONTEXT: &str = "ApprovalPanel";
pub const RULES_CONTEXT: &str = "RuleList";
/// The keyboard stays in the field of this page while the selection moves.
pub const PROJECTS_CONTEXT: &str = "ProjectList";
pub const THREADS_CONTEXT: &str = "ThreadList";
/// What an address leads to, on the way in.
pub const CHOICES_CONTEXT: &str = "SignInChoices";
/// The buttons of one of them, which have a use for Enter.
pub const CHOICE_CONTEXT: &str = "SignInChoice";
pub const CODE_CONTEXT: &str = "SignInCode";

/// Registers the shortcuts. Call once at startup.
pub fn init(cx: &mut App) {
    let goals = Some(GOALS_CONTEXT);
    let approvals = Some(APPROVALS_CONTEXT);
    let approval = format!("{APPROVAL_CONTEXT} && !Input");
    let approval = Some(approval.as_str());
    let threads = Some(THREADS_CONTEXT);
    let rules = Some(RULES_CONTEXT);
    let projects = format!("{PROJECTS_CONTEXT} > Input");
    let projects = Some(projects.as_str());
    let choices = format!("{CHOICES_CONTEXT} && !{CHOICE_CONTEXT}");
    let choices = Some(choices.as_str());
    // What is open in the field closes first.
    let written = format!("{THREADS_CONTEXT} > (Input && !Mentioning && !Asking && !EmojiPanel)");
    let emoji = format!("{} > Input", crate::custom_emoji::EMOJI_CONTEXT);
    let mut keys = vec![
        KeyBinding::new("escape", CloseEntry, Some(emoji.as_str())),
        KeyBinding::new("right", NextQuarter, goals),
        KeyBinding::new("left", PreviousQuarter, goals),
        KeyBinding::new("e", EditEntry, goals),
        KeyBinding::new("e", EditEntry, rules),
        KeyBinding::new("escape", CloseEntry, Some("SignIn")),
        KeyBinding::new("escape", CloseEntry, Some("SignIn > Input")),
        KeyBinding::new("enter", OpenEntry, Some(CODE_CONTEXT)),
        KeyBinding::new(cmd!("v"), PasteCode, Some(CODE_CONTEXT)),
        KeyBinding::new("shift-tab", LeaveCode, Some(CODE_CONTEXT)),
        KeyBinding::new("u", CheckIn, goals),
        KeyBinding::new("a", Approve, approvals),
        KeyBinding::new("d", Decline, approvals),
        KeyBinding::new("a", Approve, approval),
        KeyBinding::new("d", Decline, approval),
        KeyBinding::new("r", ReplyEntry, threads),
        KeyBinding::new("u", MarkRead, threads),
        KeyBinding::new(cmd!("z"), UndoEntry, threads),
        KeyBinding::new("escape", CloseEntry, threads),
        KeyBinding::new("escape", CloseEntry, Some(written.as_str())),
        KeyBinding::new("down", SelectNext, projects),
        KeyBinding::new("up", SelectPrevious, projects),
        KeyBinding::new("enter", OpenEntry, projects),
        KeyBinding::new(cmd!("enter"), EditEntry, projects),
        KeyBinding::new("escape", CloseEntry, projects),
        KeyBinding::new(cmd!("f"), FindEntry, projects),
        KeyBinding::new(cmd!("f"), FindEntry, Some(PROJECTS_CONTEXT)),
    ];
    for list in [goals, approvals, threads, rules, choices] {
        keys.extend([
            KeyBinding::new("down", SelectNext, list),
            KeyBinding::new("up", SelectPrevious, list),
            KeyBinding::new("enter", OpenEntry, list),
            KeyBinding::new("backspace", DeleteEntry, list),
            KeyBinding::new("delete", DeleteEntry, list),
        ]);
    }
    for list in [goals, approvals, rules] {
        keys.extend([
            KeyBinding::new("space", PeekEntry, list),
            KeyBinding::new("c", NewEntry, list),
        ]);
    }
    cx.bind_keys(keys);
}

/// Where the selection goes from an entry, or from nowhere.
pub fn neighbour<T: Copy + PartialEq>(
    entries: &[T],
    current: Option<T>,
    forward: bool,
) -> Option<T> {
    let current = current.and_then(|current| entries.iter().position(|it| *it == current));
    let next = match (current, forward) {
        (None, _) => 0,
        (Some(ix), true) => ix + 1,
        (Some(ix), false) => ix.checked_sub(1)?,
    };
    entries.get(next).copied()
}

/// Who stays selected when an entry left the list: the one that took its place.
pub fn heir<T: Copy + PartialEq>(before: &[T], now: &[T], gone: T) -> Option<T> {
    let ix = before.iter().position(|it| *it == gone)?;
    let (earlier, later) = before.split_at(ix);
    let mut near = later.iter().chain(earlier.iter().rev());
    near.find(|it| now.contains(it)).copied()
}

/// The top of a page: its picture, its name, and one line below it.
pub fn header(
    icon: AppIcon,
    tint: Tint,
    title: SharedString,
    below: SharedString,
    cx: &App,
) -> Div {
    h_flex()
        .flex_none()
        .h(rems(4.75))
        .px_6()
        .gap_3()
        .child(IconTile::new(Icon::new(icon), tint, 2.75))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().type_heading().truncate().child(title))
                .child(
                    div()
                        .type_meta()
                        .tabular()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(below),
                ),
        )
}

/// What a page says while it has nothing to list.
pub fn empty(icon: AppIcon, tint: Tint, title: SharedString, hint: SharedString, cx: &App) -> Div {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_4()
        .px_6()
        .child(IconTile::new(Icon::new(icon), tint, 4.5))
        .child(
            v_flex()
                .items_center()
                .gap_1()
                .child(div().type_heading().child(title))
                .child(
                    div()
                        .type_message()
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(hint),
                ),
        )
}

/// A name with what it stands for next to it, in a panel.
pub fn fact(label: SharedString, value: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .items_start()
        .gap_3()
        .type_row()
        .child(
            div()
                .flex_none()
                .w(rems(6.5))
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_stops_at_both_ends() {
        let entries = [1, 2, 3];
        assert_eq!(neighbour(&entries, None, true), Some(1));
        assert_eq!(neighbour(&entries, Some(1), true), Some(2));
        assert_eq!(neighbour(&entries, Some(3), true), None);
        assert_eq!(neighbour(&entries, Some(1), false), None);
        assert_eq!(neighbour::<u8>(&[], None, true), None);
    }

    #[test]
    fn the_next_entry_takes_over_from_a_deleted_one() {
        assert_eq!(heir(&[1, 2, 3], &[1, 3], 2), Some(3));
        assert_eq!(heir(&[1, 2, 3], &[1, 2], 3), Some(2));
        assert_eq!(heir(&[1], &[], 1), None);
    }
}
