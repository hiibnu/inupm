//! Lists whose rows have one height, returning to the exact pixel. How high a
//! row is shows only once the list is laid out, so the list does that twice
//! before it is painted, and nobody sees a jump.

use std::panic;

use gpui_kit::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    ScrollHandle, ScrollStrategy, UniformList, UniformListScrollHandle, UniformListScrollState,
    Window, point, px,
};

/// Puts a row at the top of a list, or a part of it above the top.
///
/// The part waits as an offset above zero, which a list never has otherwise.
/// Finding a row replaces it, so a list that knows nothing of this starts
/// exactly at the row.
pub fn start_list_at(scroll: &UniformListScrollHandle, row: usize, past: Pixels) {
    scroll.scroll_to_item_strict(row, ScrollStrategy::Top);
    let base = base_of(scroll);
    base.set_offset(point(base.offset().x, past));
}

fn base_of(scroll: &UniformListScrollHandle) -> ScrollHandle {
    scroll.0.borrow().base_handle.clone()
}

/// The row that the next frame puts at the top, and how much of it above.
pub(crate) fn waits_for(state: &UniformListScrollState) -> Option<(usize, Pixels)> {
    let waiting = state.deferred_scroll_to_item?;
    let is_start = waiting.scroll_strict && waiting.strategy == ScrollStrategy::Top;
    is_start.then(|| (waiting.item_index, state.base_handle.offset().y.max(px(0.))))
}

/// Call when the rows of a list change. Until it is drawn again, it goes on to
/// tell the right row at its top.
pub fn recount_list(scroll: &UniformListScrollHandle, before: usize, now: usize) {
    let counts = u16::try_from(before).ok().zip(u16::try_from(now).ok());
    if let Some((before, now)) = counts.filter(|(before, now)| *before > 0 && before != now)
        && let Some(size) = &mut scroll.0.borrow_mut().last_item_size
    {
        size.contents.height = size.contents.height / f32::from(before) * f32::from(now);
    }
}

/// Draws a list that `scroll` follows, and that [`return_list`] can lead back
/// to where it was.
///
/// [`return_list`]: crate::return_list
pub fn exact_list(list: UniformList, scroll: &UniformListScrollHandle) -> ExactList {
    ExactList {
        list: list.track_scroll(scroll),
        scroll: scroll.clone(),
    }
}

/// See [`exact_list`].
pub struct ExactList {
    list: UniformList,
    scroll: UniformListScrollHandle,
}

impl Element for ExactList {
    type RequestLayoutState = <UniformList as Element>::RequestLayoutState;
    type PrepaintState = <UniformList as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.list.id()
    }

    fn source_location(&self) -> Option<&'static panic::Location<'static>> {
        self.list.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.list.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let waiting = waits_for(&self.scroll.0.borrow());
        if let Some((_, past)) = waiting.filter(|(_, past)| *past > px(0.)) {
            // Finds the start of the row, and is forgotten.
            _ = window.transact(|window| {
                let (_, mut trial) = self.list.request_layout(id, inspector, window, cx);
                self.list
                    .prepaint(id, inspector, bounds, &mut trial, window, cx);
                Err::<(), ()>(())
            });
            let base = base_of(&self.scroll);
            // The list itself keeps this within its rows.
            base.set_offset(base.offset() - point(px(0.), past));
        }
        self.list.prepaint(id, inspector, bounds, state, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.list
            .paint(id, inspector, bounds, state, hitbox, window, cx);
    }
}
