//! Which days the timeline shows, and where each of them is.

use std::ops::{Range, RangeInclusive};

use gpui_kit::{Pixels, px};
use inupm_domain::Month;

use crate::menus::midday;

/// How closely the timeline looks at the days.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zoom {
    Day,
    #[default]
    Week,
    Month,
}

impl Zoom {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    /// The width of a day, in rem.
    pub fn day(self) -> f32 {
        match self {
            Self::Day => 4.,
            Self::Week => 1.125,
            Self::Month => 0.3125,
        }
    }

    /// How many days come before today at first.
    fn lead(self) -> u32 {
        match self {
            Self::Day => 4,
            Self::Week => 12,
            Self::Month => 45,
        }
    }

    /// How many days one arrow key goes, and one page.
    pub fn steps(self) -> (u32, u32) {
        match self {
            Self::Day => (1, 7),
            Self::Week => (7, 28),
            Self::Month => (28, 91),
        }
    }

    /// The next closer or wider look, if there is one.
    pub fn next(self, closer: bool) -> Option<Self> {
        match (self, closer) {
            (Self::Day, false) | (Self::Month, true) => Some(Self::Week),
            (Self::Week, true) => Some(Self::Day),
            (Self::Week, false) => Some(Self::Month),
            _ => None,
        }
    }
}

/// What stands at the left edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub day: u32,
    /// The part of the day that lies beyond the edge.
    pub past: f32,
}

/// The days across the width of the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    /// The day at the left edge.
    first: u32,
    /// How much of it lies beyond the edge.
    offset: Pixels,
    pub day: Pixels,
    pub width: Pixels,
}

impl Axis {
    pub fn around(today: u32, zoom: Zoom) -> Self {
        Self {
            first: today.saturating_sub(zoom.lead()),
            offset: px(0.),
            day: px(16.),
            width: px(0.),
        }
    }

    /// Before the page is drawn, which gives it a width.
    pub fn starting(start: Start, day: Pixels) -> Self {
        Self {
            first: start.day,
            offset: day * start.past,
            day,
            width: px(0.),
        }
    }

    pub fn start(&self) -> Start {
        Start {
            day: self.first,
            past: self.offset / self.day,
        }
    }

    pub fn is_drawn(&self) -> bool {
        self.width > px(0.)
    }

    /// Whether nobody moved it since [`Self::around`].
    pub fn is_around(&self, today: u32, zoom: Zoom) -> bool {
        self.first == today.saturating_sub(zoom.lead()) && self.offset == px(0.)
    }

    /// The same days on a page of another size.
    #[must_use]
    pub fn sized(self, day: Pixels, width: Pixels) -> Self {
        Self {
            offset: self.offset.min(day),
            day,
            width,
            ..self
        }
    }

    /// The left edge of a day.
    pub fn x(&self, day: u32) -> Pixels {
        let days = day.cast_signed() - self.first.cast_signed();
        // No page is wider than this many days, whichever way it is.
        let days = days.clamp(i16::MIN.into(), i16::MAX.into());
        self.day * f32::from(i16::try_from(days).unwrap_or(0)) - self.offset
    }

    pub fn day_at(&self, x: Pixels) -> u32 {
        let mut day = self.first;
        while self.x(day + 1) <= x {
            day += 1;
        }
        day
    }

    /// The days that are at least partly on screen.
    pub fn days(&self) -> Range<u32> {
        self.first..self.day_at(self.width) + 1
    }

    /// Puts a day at a place. Nothing comes before the first day.
    #[must_use]
    pub fn with_day_at(self, day: u32, x: Pixels) -> Self {
        let (mut first, mut offset) = (day, -x);
        while offset < px(0.) && first > 0 {
            first -= 1;
            offset += self.day;
        }
        while offset >= self.day {
            first += 1;
            offset -= self.day;
        }
        Self {
            first,
            offset: offset.max(px(0.)),
            ..self
        }
    }

    /// Moves everything to the left.
    #[must_use]
    pub fn panned(self, by: Pixels) -> Self {
        self.with_day_at(self.first, -self.offset - by)
    }

    #[must_use]
    pub fn turned(self, days: u32, forward: bool) -> Self {
        let first = if forward {
            self.first + days
        } else {
            self.first.saturating_sub(days)
        };
        Self { first, ..self }
    }

    /// Brings the end of a task into view. What fits shows from its start.
    #[must_use]
    pub fn showing(self, days: &RangeInclusive<u32>, margin: Pixels) -> Self {
        let (start, end) = (*days.start(), *days.end());
        let (left, right) = (self.x(start), self.x(end + 1));
        let is_seen = self.x(end) >= px(0.) && right <= self.width;
        if is_seen {
            self
        } else if right - left > self.width - margin * 2. {
            self.with_day_at(end + 1, self.width - margin)
        } else if left < margin {
            self.with_day_at(start, margin)
        } else {
            self.with_day_at(end + 1, self.width - margin)
        }
    }

    /// The months on screen, and where the name of each starts. The name of the
    /// first one stays at the edge.
    pub fn months(&self) -> Vec<(Month, Pixels)> {
        let days = self.days();
        let mut month = midday(days.start).date().0;
        let mut months = Vec::new();
        loop {
            let first = month.first_day();
            if first >= days.end {
                return months;
            }
            months.push((month, self.x(first).max(px(0.))));
            month = month.next();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Pixels = px(20.);

    fn axis() -> Axis {
        Axis::around(99, Zoom::Week).sized(DAY, px(400.))
    }

    #[test]
    fn a_place_and_its_day_agree() {
        let axis = axis().panned(px(7.));
        for day in axis.days() {
            assert_eq!(axis.day_at(axis.x(day) + DAY / 2.), day);
        }
        assert_eq!(axis.days().start, 87);
        assert_eq!(axis.x(87), px(-7.));
    }

    #[test]
    fn panning_stops_at_the_first_day() {
        let axis = axis().panned(px(-5_000.));
        assert_eq!((axis.days().start, axis.x(0)), (0, px(0.)));
        assert_eq!(axis.turned(30, false), axis);
        assert_eq!(axis.panned(px(50.)).x(0), px(-50.));
    }

    #[test]
    fn a_day_keeps_its_place_when_the_look_changes() {
        let axis = axis();
        let x = axis.x(99);
        let closer = axis.sized(px(52.), px(400.)).with_day_at(99, x);
        assert_eq!(closer.x(99), x);
    }

    #[test]
    fn a_task_out_of_sight_comes_into_view() {
        let (axis, margin) = (axis(), px(30.));
        assert_eq!(axis.showing(&(99..=100), margin), axis);
        for days in [10..=12, 200..=204, 80..=86, 60..=190] {
            let shown = axis.showing(&days, margin);
            let end = shown.x(*days.end());
            assert!(end >= px(0.) && end + DAY <= px(400.), "{days:?} at {end}");
        }
        assert_eq!(axis.showing(&(200..=204), margin).x(205), px(370.));
        assert_eq!(axis.showing(&(60..=62), margin).x(60), margin);
    }

    #[test]
    fn every_month_on_screen_has_a_name() {
        let months = axis().sized(px(5.), px(400.)).months();
        let numbers: Vec<_> = months.iter().map(|(month, _)| month.number).collect();
        assert_eq!(numbers, [12, 1, 2, 3]);
        assert_eq!(months[0].1, px(0.));
    }
}
