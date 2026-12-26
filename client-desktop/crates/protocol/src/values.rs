//! Times, places in an order, and counters.

use serde::{Deserialize, Serialize};

/// A number that means nothing as a value of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a valid {0}")]
pub struct NotAValue(&'static str);

/// The number of an accepted batch in its workspace. The first one is 1, so 0
/// is a workspace that nobody changed yet.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Seq(pub u64);

/// The place of a message in its conversation, given by the server from 1 on
/// and never changed. This is the order on every screen, not the ID and not the
/// time.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Position(pub u64);

/// The place of a task in the order that people arranged. Unique in a
/// workspace, and the lowest comes first. Only the server gives one out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Rank(pub i64);

impl Rank {
    /// The distance between two neighbours that nothing was put between yet.
    pub const GAP: i64 = 1 << 32;

    /// The place between two neighbours, or beside the only one. `None` means
    /// that there is no room, and that all ranks must be spread out again.
    pub fn between(before: Option<Self>, after: Option<Self>) -> Option<Self> {
        let rank = match (before, after) {
            (None, None) => 0,
            (Some(before), None) => before.0.checked_add(Self::GAP)?,
            (None, Some(after)) => after.0.checked_sub(Self::GAP)?,
            (Some(before), Some(after)) => {
                let middle = before.0.midpoint(after.0);
                if middle <= before.0 || middle >= after.0 {
                    return None;
                }
                middle
            }
        };
        Some(Self(rank))
    }
}

/// Milliseconds since 1970 in UTC, by the clock of the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Timestamp(i64);

impl Timestamp {
    pub const fn from_unix_millis(millis: i64) -> Self {
        Self(millis)
    }

    pub const fn unix_millis(self) -> i64 {
        self.0
    }
}

/// Days since 1 January 1970, in the time zone of the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "i32", into = "i32")]
pub struct Day(i32);

impl Day {
    /// Day 0 of the calendar in the application: 1 October 2026.
    pub const FIRST_IN_APP: Self = Self(20_727);
    /// In the year 2243, which every calendar here can still hold.
    pub const LAST: Self = Self(100_000);

    pub const fn new(day: i32) -> Option<Self> {
        if day >= 0 && day <= Self::LAST.0 {
            Some(Self(day))
        } else {
            None
        }
    }

    pub const fn get(self) -> i32 {
        self.0
    }
}

impl TryFrom<i32> for Day {
    type Error = NotAValue;

    fn try_from(day: i32) -> Result<Self, NotAValue> {
        Self::new(day).ok_or(NotAValue("day"))
    }
}

impl From<Day> for i32 {
    fn from(day: Day) -> Self {
        day.0
    }
}

/// Minutes since the day began, below 1440.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct MinuteOfDay(u16);

impl MinuteOfDay {
    pub const fn new(minute: u16) -> Option<Self> {
        if minute < 24 * 60 {
            Some(Self(minute))
        } else {
            None
        }
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for MinuteOfDay {
    type Error = NotAValue;

    fn try_from(minute: u16) -> Result<Self, NotAValue> {
        Self::new(minute).ok_or(NotAValue("minute of a day"))
    }
}

impl From<MinuteOfDay> for u16 {
    fn from(minute: MinuteOfDay) -> Self {
        minute.0
    }
}

/// When a task is due, with a time of day only if someone chose one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    pub day: Day,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minute: Option<MinuteOfDay>,
}

/// Both dates of a task. They change together, because a start after the due
/// date is impossible, and two people who each change one end could otherwise
/// make just that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dates {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Day>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Due>,
}

impl Dates {
    pub fn is_possible(self) -> bool {
        match (self.start, self.due) {
            (Some(start), Some(due)) => start <= due.day,
            _ => true,
        }
    }
}
