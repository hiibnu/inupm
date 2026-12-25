//! Keeps what the keyboard reaches in sight. The kit does this for its own
//! controls only, and the rows of the sidebar are not among them.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyElement, App, Bounds, ElementId, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, RenderOnce, ScrollHandle, Styled, Window, canvas, div, point, px,
};

/// Scrolls to its child when the keyboard moves into it, or when the child
/// moves while the keyboard is there.
#[derive(IntoElement)]
pub struct Reveal {
    id: ElementId,
    scroll: ScrollHandle,
    child: AnyElement,
}

impl Reveal {
    pub fn new(id: impl Into<ElementId>, scroll: &ScrollHandle, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            scroll: scroll.clone(),
            child: child.into_any_element(),
        }
    }
}

struct Watch {
    focus: FocusHandle,
    /// Where the child was in the list while it had the keyboard.
    place: Rc<Cell<Option<Pixels>>>,
}

impl RenderOnce for Reveal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let watch = window.use_keyed_state(self.id, cx, |_, cx| Watch {
            focus: cx.focus_handle(),
            place: Rc::default(),
        });
        let Watch { focus, place } = watch.read(cx);
        let (focus, place, scroll) = (focus.clone(), place.clone(), self.scroll);
        div()
            .relative()
            .flex_none()
            .track_focus(&focus)
            // Only the child may take the keyboard.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(self.child)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let now = focus
                            .contains_focused(window, cx)
                            .then(|| bounds.top() - scroll.offset().y);
                        let before = place.replace(now);
                        let has_moved = now.is_some_and(|now| {
                            before.is_none_or(|before| (now - before).abs() > px(1.))
                        });
                        if has_moved && window.last_input_was_keyboard() {
                            show(bounds, &scroll, window, cx);
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                // Without a place it would lie below the child.
                .inset_0(),
            )
    }
}

/// Lies over the selected row of a list and scrolls to it once after `wants`
/// was set. The row needs to be `relative`.
pub fn keep_in_sight(scroll: &ScrollHandle, wants: &Rc<Cell<bool>>) -> impl IntoElement + use<> {
    let (scroll, wants) = (scroll.clone(), wants.clone());
    canvas(
        move |bounds, window, cx| {
            if wants.take() {
                show(bounds, &scroll, window, cx);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Scrolls while something is held near the edge of `area`. Returns whether it
/// did.
pub fn scroll_near_edge(
    scroll: &ScrollHandle,
    area: Bounds<Pixels>,
    pointer: Point<Pixels>,
) -> bool {
    const EDGE: Pixels = px(40.);
    const STEP: Pixels = px(12.);
    let step = if !area.contains(&pointer) {
        return false;
    } else if pointer.y < area.top() + EDGE {
        STEP
    } else if pointer.y > area.bottom() - EDGE {
        -STEP
    } else {
        return false;
    };
    let (offset, furthest) = (scroll.offset(), -scroll.max_offset().y);
    let next = (offset.y + step).clamp(furthest.min(px(0.)), px(0.));
    let is_moved = next != offset.y;
    if is_moved {
        scroll.set_offset(point(offset.x, next));
    }
    is_moved
}

fn show(bounds: Bounds<Pixels>, scroll: &ScrollHandle, window: &Window, cx: &mut App) {
    let view = scroll.bounds();
    let shift = if bounds.top() < view.top() {
        view.top() - bounds.top()
    } else if bounds.bottom() > view.bottom() {
        view.bottom() - bounds.bottom()
    } else {
        return;
    };
    let offset = scroll.offset();
    scroll.set_offset(point(offset.x, offset.y + shift));
    window.defer(cx, |window, _| window.refresh());
}
