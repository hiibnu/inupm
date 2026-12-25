//! How far something is scrolled down that has no rows to go by.

use gpui_kit::{Pixels, ScrollHandle, point, px};

use crate::Sight;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Depth {
    Past(Pixels),
    /// At its end, however long it is by now.
    End,
}

impl Depth {
    pub fn of(scroll: &ScrollHandle) -> Self {
        Self::Past((-scroll.offset().y).max(px(0.)))
    }

    /// Like [`Self::of`], for something that grows at its end.
    pub fn of_growing(scroll: &ScrollHandle) -> Self {
        let end = scroll.max_offset().y;
        let is_at_end = end > px(0.) && -scroll.offset().y > end - px(1.);
        if is_at_end {
            Self::End
        } else {
            Self::of(scroll)
        }
    }

    /// Scrolls there with the next frame, or as far as there is something.
    pub fn go(self, scroll: &ScrollHandle) {
        match self {
            Self::Past(past) => scroll.set_offset(point(scroll.offset().x, -past.max(px(0.)))),
            Self::End => scroll.scroll_to_bottom(),
        }
    }

    pub fn is_start(self) -> bool {
        self == Self::Past(px(0.))
    }
}

/// A part of a page that has no rows to go by either.
impl Sight {
    pub fn of_part(part: u16, scroll: &ScrollHandle) -> Self {
        let down = (-scroll.offset().y).max(px(0.));
        Self {
            part,
            ..Self::new(0, 0, down)
        }
    }

    pub fn return_part(&self, scroll: &ScrollHandle) {
        Depth::Past(px(self.past)).go(scroll);
    }
}
