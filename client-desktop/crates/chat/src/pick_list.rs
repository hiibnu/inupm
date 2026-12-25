//! A list under a search field. The keyboard stays in the field: arrows move
//! through the rows and Enter picks.

use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Role,
    ScrollStrategy, SharedString, Stateful, StatefulInteractiveElement, Styled,
    UniformListScrollHandle,
    component::{ActiveTheme, h_flex, live_region::LiveRegion, scroll::ScrollableElement},
    div,
    prelude::FluentBuilder,
    rems,
};

const ROW: f32 = 2.75;
/// Rows on screen before the list scrolls.
const SHOWN: usize = 5;

/// What was found, the best first, and the row the keyboard is on.
pub struct PickList<T> {
    found: Vec<T>,
    active: usize,
    scroll: UniformListScrollHandle,
}

impl<T: Copy> PickList<T> {
    pub fn new() -> Self {
        Self {
            found: Vec::new(),
            active: 0,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn fill(&mut self, found: Vec<T>) {
        self.active = self.active.min(found.len().saturating_sub(1));
        self.found = found;
    }

    /// Goes back to the best row, for something else that was typed.
    pub fn restart(&mut self) {
        self.active = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub fn step(&mut self, forward: bool) {
        let last = self.found.len().saturating_sub(1);
        self.active = if forward {
            (self.active + 1).min(last)
        } else {
            self.active.saturating_sub(1)
        };
        self.scroll
            .scroll_to_item(self.active, ScrollStrategy::Nearest);
    }

    pub fn activate(&mut self, ix: usize) {
        self.active = ix;
    }

    pub fn active(&self) -> Option<T> {
        self.get(self.active)
    }

    pub fn is_active(&self, ix: usize) -> bool {
        self.active == ix
    }

    pub fn get(&self, ix: usize) -> Option<T> {
        self.found.get(ix).copied()
    }

    pub fn len(&self) -> usize {
        self.found.len()
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    pub fn scroll(&self) -> &UniformListScrollHandle {
        &self.scroll
    }

    /// The box around the rows, as tall as they need.
    pub fn frame(
        &self,
        id: &'static str,
        label: SharedString,
        rows: AnyElement,
    ) -> impl IntoElement + use<T> {
        let count = u16::try_from(self.found.len().min(SHOWN)).unwrap_or(0);
        div()
            .id(id)
            .role(Role::ListBox)
            .aria_label(label)
            .relative()
            .h(rems(ROW * f32::from(count)))
            .child(rows)
            .vertical_scrollbar(&self.scroll)
    }
}

pub fn pick_row(
    id: impl Into<ElementId>,
    label: SharedString,
    is_active: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let hover = theme.list_hover;
    h_flex()
        .id(id)
        .role(Role::ListBoxOption)
        .aria_label(label)
        .w_full()
        .h(rems(ROW))
        .px_2()
        .rounded(rems(0.75))
        .cursor_pointer()
        .map(|row| {
            if is_active {
                row.bg(theme.list_active)
            } else {
                row.hover(move |style| style.bg(hover))
            }
        })
}

/// The keyboard stays in the field, so a reader has to be told which row it is
/// on.
pub fn say_choice(id: &'static str, label: SharedString) -> impl IntoElement {
    LiveRegion::new(id, label)
        .absolute()
        .size_0()
        .overflow_hidden()
}
