//! Where a page is scrolled to, told by what stands at its top. Rows come and
//! go between two launches, so a distance alone would lead somewhere else.

use std::{cell::RefCell, collections::HashMap, mem, rc::Rc};

use gpui_kit::{
    App, Bounds, Context, IntoElement, Pixels, ScrollHandle, Size, Styled, UniformListScrollHandle,
    Window, canvas, point, px,
};

use crate::{
    Chosen,
    exact_list::{start_list_at, waits_for},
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

    /// What someone chose here. Nothing on a page that looks like a new one.
    fn chosen(&self, _: &App) -> Chosen {
        Chosen::default()
    }

    /// Makes the same choices on a new page, before it returns to where it was
    /// scrolled to. What is gone by now chooses nothing.
    fn choose_again(&mut self, _: &Chosen, _: &mut Window, _: &mut Context<Self>) {}
}

/// Less than this of a row in sight does not count.
const SLIVER: f64 = 0.05;

/// The row at the top of a list whose rows have one height.
pub fn list_sight(
    scroll: &UniformListScrollHandle,
    count: usize,
    id_of: impl Fn(usize) -> Option<u64>,
) -> Option<Sight> {
    let state = scroll.0.borrow();
    let (top, past) = match (waits_for(&state), state.last_item_size) {
        // It returned to a row, and was not drawn since.
        (Some((ix, past)), _) => (ix, past),
        (None, Some(size)) if count > 0 && size.contents.height > px(0.) => {
            let rows = u32::try_from(count).ok()?;
            let all = f64::from(size.contents.height.as_f32());
            let row = all / f64::from(rows);
            // With fewer rows than before, the list ends earlier.
            let end = (all - f64::from(size.item.height.as_f32())).max(0.);
            let top = f64::from(-state.base_handle.offset().y.as_f32()).min(end);
            let is_seen = |ix: &u32| f64::from(ix + 1) * row > top + SLIVER;
            let ix = (0..rows).find(is_seen)?;
            let past = Pixels::from((top - f64::from(ix) * row).max(0.));
            (usize::try_from(ix).ok()?, past)
        }
        (None, _) => (state.deferred_scroll_to_item?.item_index, px(0.)),
    };
    if top == 0 && past <= px(0.) {
        return None;
    }
    // A heading above another one has no name, so the next row stands for it.
    let (ix, id) = (top..count).find_map(|ix| Some((ix, id_of(ix)?)))?;
    let past = if ix == top { past } else { px(0.) };
    Some(Sight::new(id, ix, past))
}

/// Scrolls such a list to where it was. Drawn as an [`exact_list`], it returns
/// to the same pixel, and otherwise to the start of the row.
///
/// [`exact_list`]: crate::exact_list
pub fn return_list(
    scroll: &UniformListScrollHandle,
    sights: &[Sight],
    ids: impl Iterator<Item = u64>,
) {
    if let Some((sight, ix)) = sights.first().and_then(|it| Some((it, it.find(ids)?))) {
        start_list_at(scroll, ix, px(sight.past.max(0.)));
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
    /// The size that the page was drawn with last, where it matters.
    size: Option<Size<Pixels>>,
    /// The rows may still get another height.
    is_held: bool,
    /// The rows were drawn since the page was asked to return.
    is_tried: bool,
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
                let is_held = marks.is_held;
                let is_wanted = |wanted: &mut Sight| wanted.id == id && !is_held;
                if let Some(wanted) = marks.wanted.take_if(is_wanted) {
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

    /// For rows whose height follows the size of the page. That is known only
    /// once it was drawn, and the rows follow it in the next frame. Put it
    /// before the rows, into what they fill.
    pub fn settle(&self) -> impl IntoElement + use<> {
        let shared = self.0.clone();
        canvas(
            move |bounds, window, _| {
                let mut marks = shared.borrow_mut();
                // All rows that are left come after this.
                marks.rows.clear();
                if marks.size.replace(bounds.size) != Some(bounds.size) {
                    marks.is_held = true;
                    let shared = shared.clone();
                    window.on_next_frame(move |window, _| {
                        let mut marks = shared.borrow_mut();
                        marks.is_held = false;
                        if marks.wanted.is_some() {
                            window.refresh();
                        }
                    });
                } else if !marks.is_held && mem::replace(&mut marks.is_tried, true) {
                    marks.wanted = None;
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
        let mut marks = self.0.borrow_mut();
        marks.wanted = sight.filter(|sight| ids.any(|id| id == sight.id));
        marks.is_tried = false;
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
