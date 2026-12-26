//! Which parts of a history a copy holds, see `backend/docs/ARCHITECTURE.md`,
//! section 20. Only the numbers are here: the messages are in the base.

use inupm_protocol::Stretch;

/// A timeline that nobody looks at gives back what goes beyond this.
pub(super) const MOST_LINES: usize = 500;
/// So many of them stay then.
pub(super) const KEPT_LINES: usize = 200;
/// How many threads that nobody looks at keep their replies.
pub(super) const KEPT_THREADS: usize = 20;
/// How many messages stay only because they are pinned or saved, once nobody
/// looks at the list.
pub(super) const KEPT_MARKED: usize = 200;

/// The parts of one lane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Held {
    /// Everything from here on is held, whatever comes there later. Missing for
    /// a thread that was never loaded.
    pub tail: Option<u64>,
    /// A part before that, for whoever went to an old message. It ends before
    /// the tail begins, with something missing in between.
    pub island: Option<(u64, u64)>,
    /// The higher one was used later.
    pub used: u64,
}

impl Held {
    pub fn from(floor: u64) -> Self {
        Self {
            tail: Some(floor),
            ..Self::default()
        }
    }

    pub fn holds(&self, position: u64) -> bool {
        self.tail.is_some_and(|floor| position >= floor)
            || self
                .island
                .is_some_and(|(from, to)| (from..=to).contains(&position))
    }

    /// The part in view, from the first to the last position. Without anything
    /// it is empty.
    pub fn in_view(&self) -> (u64, u64) {
        self.island
            .unwrap_or((self.tail.unwrap_or(u64::MAX), u64::MAX))
    }

    pub fn shows(&self, position: u64) -> bool {
        let (from, to) = self.in_view();
        (from..=to).contains(&position)
    }

    /// Takes in what a page proves. `is_around` tells that somebody went to a
    /// message, because only then a part may stand alone. False if it touches
    /// nothing that is still here.
    pub fn take(&mut self, stretch: &Stretch, is_around: bool) -> bool {
        let from = stretch.from.0;
        let to = stretch.to.map(|to| to.0);
        let is_taken = match (self.tail, to) {
            (None, None) => {
                self.tail = Some(from);
                true
            }
            (Some(floor), to) if to.is_none_or(|to| to + 1 >= floor) => {
                self.tail = Some(floor.min(from));
                true
            }
            (_, Some(to)) => self.take_in_island(from, to, is_around),
            (Some(_), None) => false,
        };
        if let (Some(floor), Some((from, to))) = (self.tail, self.island)
            && to + 1 >= floor
        {
            self.tail = Some(floor.min(from));
            self.island = None;
        }
        is_taken
    }

    fn take_in_island(&mut self, from: u64, to: u64, is_around: bool) -> bool {
        match &mut self.island {
            Some((first, last)) if from <= *last + 1 && to + 1 >= *first => {
                *first = from.min(*first);
                *last = to.max(*last);
            }
            island if is_around => *island = Some((from, to)),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inupm_protocol::{ConversationId, Lane, Position};

    fn stretch(from: u64, to: Option<u64>) -> Stretch {
        let lane = Lane {
            conversation: ConversationId::new(1).expect("small"),
            thread: None,
        };
        Stretch {
            lane,
            from: Position(from),
            to: to.map(Position),
        }
    }

    fn parts(held: Held) -> (Option<u64>, Option<(u64, u64)>) {
        (held.tail, held.island)
    }

    #[test]
    fn parts_that_touch_become_one_and_others_never_do() {
        let mut held = Held::from(40);
        // Trimmed meanwhile, so something is missing in between.
        assert!(!held.take(&stretch(10, Some(20)), false));
        assert!(held.take(&stretch(10, Some(20)), true));
        assert_eq!(parts(held), (Some(40), Some((10, 20))));
        assert!(held.take(&stretch(5, Some(9)), false));
        assert_eq!(parts(held), (Some(40), Some((5, 20))));
        assert!(held.take(&stretch(21, Some(38)), false));
        assert_eq!(parts(held), (Some(40), Some((5, 38))));
        assert!(held.take(&stretch(39, None), false));
        assert_eq!(parts(held), (Some(5), None));
    }

    #[test]
    fn a_page_can_close_the_gap_from_both_sides() {
        let mut held = Held::from(40);
        held.take(&stretch(10, Some(20)), true);
        assert!(held.take(&stretch(21, Some(39)), false));
        assert_eq!(parts(held), (Some(10), None));
        // A thread that was never here begins with its end.
        let mut thread = Held::default();
        assert!(!thread.take(&stretch(3, Some(4)), false));
        assert!(thread.take(&stretch(7, None), false));
        assert_eq!(parts(thread), (Some(7), None));
        assert!(thread.holds(7) && !thread.holds(6));
    }
}
