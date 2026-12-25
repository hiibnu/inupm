//! Where a page is scrolled to, told by what stands at its top. Rows come and
//! go between two launches, so a distance alone would lead somewhere else.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui_kit::{
    App, Bounds, Context, IntoElement, Pixels, ScrollHandle, ScrollStrategy, Styled,
    UniformListScrollHandle, canvas, point, px,
};

/// The row at the top of something that scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sight {
    /// Which one, on a page where several things scroll.
    pub part: u16,
    /// What the row is about.
    pub id: u64,
    /// Its place among the rows. Something can stand in several of them.
    pub row: u32,
    /// How much of it is out of sight. Below zero, there is something without
    /// an id above it.
    pub past: f32,
}

impl Sight {
    pub fn new(id: u64, row: usize, past: Pixels) -> Self {
        Self {
            part: 0,
            id,
            row: u32::try_from(row).unwrap_or(u32::MAX),
            past: past.as_f32(),
        }
    }

    /// Where the row is now, the nearest if there are several.
    pub fn find(&self, ids: impl Iterator<Item = u64>) -> Option<usize> {
        let same = ids.enumerate().filter(|(_, id)| *id == self.id);
        let row = usize::try_from(self.row).unwrap_or(usize::MAX);
        same.map(|(ix, _)| ix).min_by_key(|ix| ix.abs_diff(row))
    }
}

/// A page that can say where it is scrolled to, and return there. At its start
/// it says nothing.
pub trait Returns: Sized + 'static {
    fn sights(&self, cx: &App) -> Vec<Sight>;

    /// Leaves the page as it is if what it was scrolled to is gone.
    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>);
}

/// The row at the top of a list whose rows have one height.
pub fn list_sight(
    scroll: &UniformListScrollHandle,
    count: usize,
    id_of: impl Fn(usize) -> Option<u64>,
) -> Option<Sight> {
    let state = scroll.0.borrow();
    let ix = match (state.last_item_size, state.deferred_scroll_to_item) {
        (Some(size), _) if count > 0 && size.contents.height > px(0.) => {
            // Whole rows, because only drawing tells how high one is.
            let rows = u32::try_from(count).ok()?;
            let row = f64::from(size.contents.height.as_f32()) / f64::from(rows);
            let top = f64::from(-state.base_handle.offset().y.as_f32());
            (0..rows).position(|ix| (f64::from(ix) + 0.5) * row > top)?
        }
        // It returned to a row, and was not drawn since.
        (None, Some(waiting)) => waiting.item_index,
        _ => return None,
    };
    let id = id_of(ix).filter(|_| ix > 0)?;
    Some(Sight::new(id, ix, px(0.)))
}

/// Scrolls such a list to where it was.
pub fn return_list(
    scroll: &UniformListScrollHandle,
    sights: &[Sight],
    ids: impl Iterator<Item = u64>,
) {
    if let Some(ix) = sights.first().and_then(|sight| sight.find(ids)) {
        scroll.scroll_to_item_strict(ix, ScrollStrategy::Top);
    }
}

/// Knows where the rows of a page were drawn that have different heights.
#[derive(Clone, Default)]
pub struct Marks(Rc<RefCell<Drawn>>);

#[derive(Default)]
struct Drawn {
    rows: HashMap<u64, Bounds<Pixels>>,
    /// To scroll to as soon as it is drawn.
    wanted: Option<Sight>,
}

impl Marks {
    /// Notes where a row is drawn. Put it into the row, which has to be
    /// `relative`.
    pub fn note(&self, id: u64, scroll: &ScrollHandle) -> impl IntoElement + use<> {
        let (marks, scroll) = (self.0.clone(), scroll.clone());
        canvas(
            move |bounds, window, cx| {
                let mut marks = marks.borrow_mut();
                marks.rows.insert(id, bounds);
                if let Some(wanted) = marks.wanted.take_if(|wanted| wanted.id == id) {
                    let offset = scroll.offset();
                    let top = scroll.bounds().top() - px(wanted.past);
                    scroll.set_offset(point(offset.x, offset.y + top - bounds.top()));
                    window.defer(cx, |window, _| window.refresh());
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// The first row in sight, given all of them from top to bottom.
    pub fn sight(&self, scroll: &ScrollHandle, ids: impl Iterator<Item = u64>) -> Vec<Sight> {
        let marks = self.0.borrow();
        if let Some(wanted) = marks.wanted {
            return vec![wanted];
        }
        if scroll.offset().y >= px(0.) {
            return Vec::new();
        }
        let top = scroll.bounds().top();
        let mut last = None;
        for (ix, id) in ids.enumerate() {
            let Some(bounds) = marks.rows.get(&id) else {
                continue;
            };
            last = Some(Sight::new(id, ix, top - bounds.top()));
            if bounds.bottom() > top {
                break;
            }
        }
        // Below the rows, the last one still tells how far.
        last.into_iter().collect()
    }

    /// Scrolls to where the page was, once that is drawn.
    pub fn return_to(&self, sights: &[Sight], mut ids: impl Iterator<Item = u64>) {
        let sight = sights.first().copied();
        self.0.borrow_mut().wanted = sight.filter(|sight| ids.any(|id| id == sight.id));
    }

    /// Stays where the page is, because someone went on.
    pub fn forget(&self) {
        self.0.borrow_mut().wanted = None;
    }
}

/// A number for words that have no id. The same in every version.
pub fn id_of_words(words: &str) -> u64 {
    // FNV-1a.
    words.bytes().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_of_several_rows_is_found() {
        let sight = Sight::new(7, 4, px(12.));
        assert_eq!(sight.find([7, 1, 2, 7, 3].into_iter()), Some(3));
        assert_eq!(sight.find([7, 1].into_iter()), Some(0));
        assert_eq!(sight.find([1, 2].into_iter()), None);
    }

    #[test]
    fn a_page_waits_only_for_a_row_that_is_there() {
        let (marks, scroll) = (Marks::default(), ScrollHandle::new());
        let sight = Sight::new(3, 2, px(5.));
        marks.return_to(&[sight], [1, 2].into_iter());
        assert_eq!(marks.sight(&scroll, [1, 2].into_iter()), []);
        marks.return_to(&[sight], [1, 2, 3].into_iter());
        assert_eq!(marks.sight(&scroll, [1, 2, 3].into_iter()), [sight]);
    }
}
