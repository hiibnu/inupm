//! Buttons and menus that choose one of several values.

use gpui_kit::{
    App, ParentElement, Rems, SharedString, Styled, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{PopupMenu, PopupMenuItem},
    },
    div, px, rems,
};
use inupm_domain::{MemberId, ProjectId, Workspace};

use crate::{TypeScale, text};

/// The width that a chosen filter may take where there is room.
pub const FILTER_VALUE: Rems = rems(14.);

pub type Choices<T> = Vec<(T, SharedString)>;

pub fn people(workspace: &Workspace) -> Choices<MemberId> {
    workspace
        .members()
        .iter()
        .map(|member| (member.id, (&member.name).into()))
        .collect()
}

/// Everybody who can have work in a project, because they see it.
pub fn people_in(workspace: &Workspace, project: ProjectId) -> Choices<MemberId> {
    let mut everyone = people(workspace);
    everyone.retain(|(id, _)| workspace.sees_project(*id, project));
    everyone
}

/// Adds one checkable item per choice.
pub fn choose<T: Copy + PartialEq + 'static>(
    menu: PopupMenu,
    choices: &[(T, SharedString)],
    current: T,
    pick: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    choices
        .iter()
        .fold(menu.max_h(px(320.)).scrollable(true), |menu, choice| {
            let (value, pick) = (choice.0, pick.clone());
            menu.item(
                PopupMenuItem::new(choice.1.clone())
                    .checked(value == current)
                    .on_click(move |_, window, cx| pick(value, window, cx)),
            )
        })
}

/// A quiet button that shows the current choice of a filter, as wide as `room`,
/// or only its icon.
pub fn filter_button(
    id: &'static str,
    icon: AppIcon,
    name: &str,
    value: SharedString,
    room: Option<Rems>,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    let label = format!("{}: {value}", text(name));
    Button::new(id)
        .ghost()
        .large()
        .accessibility_label(label.clone())
        .tooltip(label)
        .child(
            h_flex()
                .gap_2()
                .type_row()
                .child(Icon::new(icon).small().text_color(muted))
                .children(room.map(|room| div().max_w(room).truncate().child(value)))
                .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
        )
}
