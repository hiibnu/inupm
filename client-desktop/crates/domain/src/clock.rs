use crate::codec::{Damage, Read, Reader, Stored, Writer};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use inupm_protocol::{Day, Timestamp};

const MINUTES_PER_DAY: u32 = 24 * 60;

/// Day 0 is Thursday, 1 October 2026.
const FIRST_WEEKDAY: u32 = 3;

/// One month of one year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    pub year: u32,
    /// From 1 to 12.
    pub number: u32,
}

impl Month {
    /// Nothing in the mock calendar is earlier.
    const FIRST: Self = Self {
        year: 2026,
        number: 10,
    };

    pub const fn days(self) -> u32 {
        match self.number {
            2 if self.year.is_multiple_of(4)
                && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400)) =>
            {
                29
            }
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        let Self { year, number } = self;
        if number == 12 {
            let (year, number) = (year + 1, 1);
            Self { year, number }
        } else {
            let number = number + 1;
            Self { year, number }
        }
    }

    pub fn previous(self) -> Option<Self> {
        let Self { year, number } = self;
        (self != Self::FIRST).then(|| match number {
            1 => Self {
                year: year - 1,
                number: 12,
            },
            _ => Self {
                year,
                number: number - 1,
            },
        })
    }

    /// The day this month starts, as in [`Moment::day`].
    pub fn first_day(self) -> u32 {
        let mut day = 0;
        let mut month = Self::FIRST;
        while month != self {
            day += month.days();
            month = month.next();
        }
        day
    }
}

/// A point in the mock calendar, in whole minutes since its first day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(u32);

impl Moment {
    pub const fn new(day: u32, hour: u32, minute: u32) -> Self {
        Self(day * MINUTES_PER_DAY + hour * 60 + minute)
    }

    pub const fn day(self) -> u32 {
        self.0 / MINUTES_PER_DAY
    }

    pub const fn hour(self) -> u32 {
        self.0 % MINUTES_PER_DAY / 60
    }

    pub const fn minute(self) -> u32 {
        self.0 % 60
    }

    /// Day of the week, where 0 is Monday.
    pub const fn weekday(self) -> u32 {
        (self.day() + FIRST_WEEKDAY) % 7
    }

    /// The month, and the day in it from 1.
    pub fn date(self) -> (Month, u32) {
        let mut day = self.day();
        let mut month = Month::FIRST;
        while day >= month.days() {
            day -= month.days();
            month = month.next();
        }
        (month, day + 1)
    }

    #[must_use]
    pub const fn plus_minutes(self, minutes: u32) -> Self {
        Self(self.0 + minutes)
    }

    #[must_use]
    pub const fn minus_minutes(self, minutes: u32) -> Self {
        Self(self.0.saturating_sub(minutes))
    }

    pub const fn minutes_since(self, earlier: Self) -> u32 {
        self.0.saturating_sub(earlier.0)
    }

    /// The real time at which the wall shows this.
    pub(crate) fn real(self, utc_offset: i64) -> Timestamp {
        let first = i64::from(Day::FIRST_IN_APP.get()) * i64::from(MINUTES_PER_DAY);
        Timestamp::from_unix_millis((i64::from(self.0) + first - utc_offset) * 60_000)
    }

    /// What the wall shows at a real time, given how much it shows more than
    /// UTC. Nothing is earlier than the first day.
    pub(crate) fn of(at: Timestamp, utc_offset: i64) -> Self {
        const FIRST: i64 = Day::FIRST_IN_APP.get() as i64 * MINUTES_PER_DAY as i64;
        const MOST: i64 = MOST_DAYS as i64 * MINUTES_PER_DAY as i64;
        let minutes = at.unix_millis().div_euclid(60_000);
        let minutes = minutes.saturating_add(utc_offset).saturating_sub(FIRST);
        Self(u32::try_from(minutes.clamp(0, MOST)).unwrap_or_default())
    }
}

/// The real time by the clock of the computer.
pub fn real_time() -> Timestamp {
    #[cfg(test)]
    if let Some(time) = still::TIME.get() {
        return time;
    }
    let passed = SystemTime::now().duration_since(UNIX_EPOCH);
    // An error means that the clock of the computer is before 1970.
    let millis = passed.map_or(0, |it| i64::try_from(it.as_millis()).unwrap_or(i64::MAX));
    Timestamp::from_unix_millis(millis)
}

/// Lets tests choose the real time.
#[cfg(test)]
pub(crate) mod still {
    use std::cell::Cell;

    use inupm_protocol::Timestamp;

    thread_local! {
        pub static TIME: Cell<Option<Timestamp>> = const { Cell::new(None) };
    }
}

/// Runs forward in real time from a fixed mock moment, so screenshots and
/// tests do not depend on the day they were made. In a workspace on a server
/// it shows the real time instead, and the mock time goes on behind it for the
/// other workspaces.
#[derive(Clone, Copy, Debug)]
pub struct WorkClock {
    origin: Moment,
    started: Instant,
    /// The same time by the clock of the computer. `started` stands still
    /// while the computer sleeps.
    started_at: SystemTime,
    /// How many minutes the wall shows more than UTC, if this is the real time.
    utc_offset: Option<i64>,
}

impl WorkClock {
    pub fn starting_at(origin: Moment) -> Self {
        Self {
            origin,
            started: Instant::now(),
            started_at: SystemTime::now(),
            utc_offset: None,
        }
    }

    /// The same clock, which shows the real time or the mock time.
    pub(crate) const fn showing(self, utc_offset: Option<i64>) -> Self {
        Self { utc_offset, ..self }
    }

    /// The same clock, but some time ago.
    pub(crate) fn begun(self, before: Duration) -> Self {
        let started = self.started.checked_sub(before);
        let started_at = self.started_at.checked_sub(before);
        let (Some(started), Some(started_at)) = (started, started_at) else {
            return self;
        };
        Self {
            started,
            started_at,
            ..self
        }
    }

    /// How long the computer slept since the clock began. A clock that was set
    /// back says nothing about that.
    pub(crate) fn slept(&self, now: SystemTime) -> Duration {
        // An error means that it was set back.
        let passed = now.duration_since(self.started_at).unwrap_or_default();
        passed.saturating_sub(self.started.elapsed())
    }

    pub fn now(&self) -> Moment {
        if let Some(utc_offset) = self.utc_offset {
            return Moment::of(real_time(), utc_offset);
        }
        let minutes = self.started.elapsed().as_secs() / 60;
        self.origin
            .plus_minutes(u32::try_from(minutes).unwrap_or(u32::MAX / 2))
    }

    /// Seconds since the first day of the mock calendar, also where the real
    /// time is shown.
    pub(crate) fn seconds(&self) -> u64 {
        u64::from(self.origin.0) * 60 + self.started.elapsed().as_secs()
    }
}

/// About three hundred years. A file that says more is damaged.
pub(crate) const MOST_DAYS: u32 = 300 * 366;
/// Twice as long, so that whatever follows from a day still fits.
const LAST: u32 = 2 * MOST_DAYS * MINUTES_PER_DAY;

impl Stored for Moment {
    fn write(&self, out: &mut Writer) {
        self.0.write(out);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        let minutes = u32::read(from)?;
        (minutes < LAST).then_some(Self(minutes)).ok_or(Damage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn month(year: u32, number: u32) -> Month {
        Month { year, number }
    }

    #[test]
    fn calendar_matches_known_dates() {
        let friday = Moment::new(99, 10, 24);

        assert_eq!(friday.date(), (month(2027, 1), 8));
        assert_eq!(friday.weekday(), 4);
        assert_eq!((friday.hour(), friday.minute()), (10, 24));
        assert_eq!(Moment::new(364, 0, 0).date(), (month(2027, 9), 30));
    }

    #[test]
    fn a_leap_year_has_one_more_day() {
        let leap_day = Moment::new(516, 0, 0);
        assert_eq!(leap_day.date(), (month(2028, 2), 29));
        assert_eq!(leap_day.weekday(), 1);
        assert_eq!(Moment::new(517, 0, 0).date(), (month(2028, 3), 1));
        assert_eq!(month(2100, 2).days(), 28);
    }

    #[test]
    fn months_follow_each_other_without_gaps() {
        let mut month = Month::FIRST;
        assert_eq!(month.previous(), None);
        for _ in 0..60 {
            let next = month.next();
            assert_eq!(next.previous(), Some(month));
            assert_eq!(next.first_day(), month.first_day() + month.days());
            let first = Moment::new(next.first_day(), 0, 0);
            assert_eq!(first.date(), (next, 1));
            month = next;
        }
    }
}
