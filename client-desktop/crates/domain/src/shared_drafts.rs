//! Drafts that a server keeps as well, so that every device of the member has
//! them. When they go there, and what happens to words that were written in two
//! places at once, is in `backend/docs/ARCHITECTURE.md`, section 61.

use std::{sync::Arc, time::Duration};

use inupm_protocol::{Capability, Command, Seq, Timestamp, limits};

use crate::{DraftPlace, Workspace, clock::real_time, codec::stored};

/// Something that was written here, or emptied, and that did not go into the
/// queue yet. As long as there is one, nothing from the server touches the
/// words in this place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DraftMark {
    pub place: DraftPlace,
    /// When the first and the last of it was written, in milliseconds.
    pub since: i64,
    pub written: i64,
    /// Nobody goes on with it now, so it waits for nothing.
    pub is_due: bool,
    /// The server did not take it. It stays here until somebody goes on.
    pub is_refused: bool,
    /// The version of the words that it was written over.
    pub over: Option<u64>,
}

/// Words that were written in the same place at the same time, and that are not
/// the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherWords {
    pub(crate) place: DraftPlace,
    pub version: u64,
    pub text: Arc<str>,
}

impl Workspace {
    /// Whether the drafts of this workspace are on all devices of the member.
    pub fn shares_drafts(&self) -> bool {
        self.link.is_some_and(|it| it.has_own) && self.offers(Capability::SharedDrafts)
    }

    pub(crate) fn draft_mark(&self, place: DraftPlace) -> Option<&DraftMark> {
        self.draft_marks.iter().find(|mark| mark.place == place)
    }

    /// Notes that the words in a place are others now.
    pub(crate) fn note_draft(&mut self, place: DraftPlace, is_due: bool) {
        if !self.is_on_server() {
            return;
        }
        let now = real_time().unix_millis();
        let mut marks = self.draft_marks.iter_mut();
        if let Some(mark) = marks.find(|mark| mark.place == place) {
            (mark.written, mark.is_refused) = (now, false);
            mark.is_due |= is_due;
        } else {
            self.draft_marks.push(DraftMark {
                place,
                since: now,
                written: now,
                is_due,
                is_refused: false,
                over: None,
            });
        }
    }

    /// Somebody turns away from a place, so what they wrote there can go. Tells
    /// whether anything waited for that.
    pub fn leave_draft(&mut self, place: DraftPlace) -> bool {
        if !self.shares_drafts() {
            return false;
        }
        let mut marks = self.draft_marks.iter_mut();
        let mark = marks.find(|mark| mark.place == place && !mark.is_due);
        mark.map(|mark| mark.is_due = true).is_some()
    }

    /// The same for all of them, before the window closes.
    pub fn leave_drafts(&mut self) {
        if !self.shares_drafts() {
            return;
        }
        for mark in &mut self.draft_marks {
            mark.is_due = true;
        }
    }

    /// Lets everything go that nobody touched for a moment, or that waits for
    /// long. Tells when to look again.
    pub fn rest_drafts(&mut self, now: Timestamp) -> Option<Duration> {
        if !self.shares_drafts() {
            return None;
        }
        let now = now.unix_millis();
        let later =
            |at: i64, seconds: u64| at.saturating_add_unsigned(seconds.saturating_mul(1000));
        let mut next = None;
        let waiting = self.draft_marks.iter_mut();
        for mark in waiting.filter(|mark| !mark.is_due && !mark.is_refused) {
            let at = later(mark.written, limits::DRAFT_REST);
            let at = at.min(later(mark.since, limits::DRAFT_EVERY));
            // A clock that was set back must not hold it up for good.
            let left = u64::try_from(at.saturating_sub(now)).unwrap_or(0);
            if left == 0 || now < mark.since {
                mark.is_due = true;
            } else {
                next = Some(next.map_or(left, |next: u64| next.min(left)));
            }
        }
        next.map(Duration::from_millis)
    }

    /// Whether the server did not take what stands in this place.
    pub fn is_draft_refused(&self, place: DraftPlace) -> bool {
        self.draft_mark(place).is_some_and(|mark| mark.is_refused)
    }

    /// What was written elsewhere at the same time, the oldest first.
    pub fn other_words(&self, place: DraftPlace) -> impl Iterator<Item = &OtherWords> {
        self.other_words.iter().filter(move |it| it.place == place)
    }

    /// Every place with such words that can be opened.
    pub fn places_with_other_words(&self) -> Vec<DraftPlace> {
        let mut places = Vec::new();
        for words in &self.other_words {
            if self.is_in_reach(words.place) && !places.contains(&words.place) {
                places.push(words.place);
            }
        }
        places
    }

    /// Lets go of words that lost, on all devices. Returns them.
    pub fn drop_other_words(&mut self, place: DraftPlace, version: u64) -> Option<Arc<str>> {
        let mut all = self.other_words.iter();
        let ix = all.position(|it| it.place == place && it.version == version)?;
        let command = Command::DropWords {
            place: place.on_wire()?,
            version: Seq(version),
        };
        self.wish(command).then(|| self.other_words.remove(ix).text)
    }

    /// Puts words that lost behind the draft.
    pub fn insert_other_words(&mut self, place: DraftPlace, version: u64) -> bool {
        let Some(text) = self.drop_other_words(place, version) else {
            return false;
        };
        let known = self.draft(place).map(|it| it.text.to_string());
        let known = known.filter(|it| !it.trim().is_empty());
        self.set_draft(
            place,
            &known.map_or_else(|| text.to_string(), |known| format!("{known}\n{text}")),
        );
        self.leave_draft(place);
        true
    }
}

stored! {
    struct DraftMark { place, since, written, is_due, is_refused, over }
    struct OtherWords { place, version, text }
}
