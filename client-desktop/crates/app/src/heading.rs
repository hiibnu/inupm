//! The headings of the sidebar, and what is dragged there.

use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, ElementId, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{ContextMenuExt, DropdownMenu},
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_ui::{Elevation, TypeScale, text_with};

use crate::{
    nav::{ClickHandler, RowMenu},
    shell::DraggedSection,
};

/// What stands under the pointer while something is dragged. It hangs below, so
/// that it does not cover where that lands.
pub fn drag_label(words: SharedString, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    div().pt(rems(2.25)).child(
        div()
            .max_w(rems(18.))
            .px_3()
            .py_2()
            .rounded(rems(0.75))
            .border_1()
            .border_color(theme.ring)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .type_row()
            .truncate()
            .floating(cx)
            .child(words),
    )
}

/// The heading of a part of the sidebar. A click folds the part.
#[derive(IntoElement)]
pub struct Heading {
    id: ElementId,
    label: SharedString,
    /// How many rows it hides, or nothing while it is open.
    hidden: Option<usize>,
    on_fold: Option<ClickHandler>,
    drag: Option<DraggedSection>,
    menu: Option<RowMenu>,
    action: Option<AnyElement>,
}

impl Heading {
    pub fn new(id: impl Into<ElementId>, label: SharedString) -> Self {
        Self {
            id: id.into(),
            label,
            hidden: None,
            on_fold: None,
            drag: None,
            menu: None,
            action: None,
        }
    }

    pub fn hidden(mut self, hidden: Option<usize>) -> Self {
        self.hidden = hidden;
        self
    }

    pub fn on_fold(
        mut self,
        on_fold: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_fold = Some(Box::new(on_fold));
        self
    }

    pub fn drag(mut self, drag: Option<DraggedSection>) -> Self {
        self.drag = drag;
        self
    }

    pub fn menu(mut self, menu: Option<RowMenu>) -> Self {
        self.menu = menu;
        self
    }

    /// A way to add to the part.
    pub fn action(mut self, action: Option<AnyElement>) -> Self {
        self.action = action;
        self
    }
}

impl Heading {
    /// The label with what the part hides, for people who do not see it.
    fn name(&self) -> SharedString {
        match self.hidden {
            Some(count) if count > 0 => {
                let count = text_with("sidebar.hidden", "count", &count.to_string());
                format!("{}, {count}", self.label).into()
            }
            _ => self.label.clone(),
        }
    }

    /// Shows under the pointer. The keyboard opens the same menu from the
    /// heading.
    fn more_button(&self, group: &SharedString, menu: RowMenu) -> impl IntoElement + use<> {
        let title = text_with("sidebar.menu_of", "name", &self.label);
        div()
            .my(rems(-0.25))
            .opacity(0.)
            .in_focus(|style| style.opacity(1.))
            .group_hover(group.clone(), |style| style.opacity(1.))
            .child(
                Button::new(SharedString::from(format!("{}-menu", self.id)))
                    .ghost()
                    .size(rems(1.5))
                    .icon(IconName::Ellipsis)
                    .tab_stop(false)
                    .accessibility_label(title.clone())
                    .tooltip(title)
                    .dropdown_menu(move |items, window, cx| menu(items, window, cx)),
            )
    }
}

impl RenderOnce for Heading {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let is_folded = self.hidden.is_some();
        let hidden = self.hidden.filter(|count| *count > 0);
        let name = self.name();
        let group = SharedString::from(format!("heading-{}", self.id));
        let chevron = Icon::new(if is_folded {
            IconName::ChevronRight
        } else {
            IconName::ChevronDown
        })
        .xsmall();
        let more = self.menu.clone().map(|menu| self.more_button(&group, menu));
        let words = h_flex()
            .id(self.id)
            .test_support()
            .flex_1()
            .min_w_0()
            .mx_neg_1()
            .px_1()
            .gap_1()
            .rounded(rems(0.5))
            .border_1()
            .border_color(theme.transparent)
            .child(div().min_w_0().truncate().child(self.label))
            .when_some(self.on_fold, |words, on_fold| {
                words
                    .role(Role::Button)
                    .aria_label(name)
                    .aria_expanded(!is_folded)
                    .focusable()
                    .tab_index(0)
                    .focus_visible(|style| style.border_color(theme.ring))
                    .hover(|style| style.text_color(theme.foreground))
                    .on_click(on_fold)
                    .child(
                        div()
                            .flex_none()
                            .when(!is_folded, |mark| {
                                mark.opacity(0.)
                                    .group_hover(group.clone(), |style| style.opacity(1.))
                            })
                            .child(chevron),
                    )
            })
            .children(hidden.map(|count| {
                div()
                    .flex_1()
                    .text_right()
                    .tabular()
                    .child(count.to_string())
            }))
            .when_some(self.drag, |words, drag| {
                words.on_drag(drag, |drag, _, _, cx| {
                    let drag = drag.clone();
                    cx.new(|_| drag)
                })
            });
        let words = match self.menu {
            Some(menu) => words
                // Like a row, it leaves the keyboard where it is.
                .on_mouse_down(MouseButton::Right, |_, window, _| window.prevent_default())
                .context_menu(move |items, window, cx| menu(items, window, cx))
                .into_any_element(),
            None => words.into_any_element(),
        };
        h_flex()
            .group(group)
            .flex_none()
            .px_2()
            .pt_6()
            .pb_2()
            .gap_1()
            .type_meta()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.muted_foreground)
            .child(words)
            // The buttons are taller than the words but must not move them.
            .children(more)
            .children(
                self.action
                    .map(|action| div().my(rems(-0.25)).child(action)),
            )
    }
}
