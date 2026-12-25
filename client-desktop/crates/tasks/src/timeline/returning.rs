//! The days that were on screen, to open them again.

use inupm_ui::{Chosen, code_of, value_of};

use super::{
    TimelineState,
    axis::{Axis, Start, Zoom},
};
use crate::menus::read_day;

const ZOOMS: [(&str, Zoom); 3] = [
    ("day", Zoom::Day),
    ("week", Zoom::Week),
    ("month", Zoom::Month),
];

/// The days of the last time, until the page is drawn with its width.
#[derive(Clone, Copy, Debug)]
pub(super) struct Left {
    pub start: Start,
    /// The day it was then, if it was on screen.
    today: Option<u32>,
}

impl TimelineState {
    /// Says nothing about the days around today, where every timeline opens.
    pub fn tell(&self, today: u32, chosen: &mut Chosen) {
        let zoom = code_of(&ZOOMS, &self.zoom);
        if let Some(zoom) = zoom.filter(|_| self.zoom != Zoom::default()) {
            chosen.add("zoom", zoom);
        }
        let (start, today) = if let Some(left) = self.left {
            (left.start, left.today)
        } else if self.axis.is_drawn() && !self.axis.is_around(today, self.zoom) {
            let is_seen = self.axis.days().contains(&today);
            (self.axis.start(), is_seen.then_some(today))
        } else {
            return;
        };
        chosen.add("days", format!("{}-{:.3}", start.day, start.past));
        if let Some(today) = today {
            chosen.add("timeline-today", today.to_string());
        }
    }

    /// Turns to the days that were on screen. On a later day, today is on
    /// screen again if it was before.
    pub fn choose_again(&mut self, chosen: &Chosen, today: u32) {
        let zoom = chosen.get("zoom").and_then(|zoom| value_of(&ZOOMS, zoom));
        self.zoom = zoom.unwrap_or_default();
        self.axis = Axis::around(today, self.zoom);
        let before = chosen.get("timeline-today").and_then(read_day);
        let start = chosen.get("days").and_then(read_start);
        let is_past = before.is_some_and(|before| before < today);
        self.left = start.filter(|_| !is_past).map(|start| Left {
            start,
            today: before,
        });
    }
}

fn read_start(words: &str) -> Option<Start> {
    let (day, past) = words.split_once('-')?;
    let past = past.parse().ok()?;
    // Also nothing that is no number.
    (0. ..=1.).contains(&past).then_some(Start {
        day: read_day(day)?,
        past,
    })
}
