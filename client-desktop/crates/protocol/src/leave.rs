//! Leave, and the rules about it that both sides apply in the same way. They
//! are in `backend/docs/ARCHITECTURE.md`, section 113.

use serde::{Deserialize, Serialize};

use crate::{Day, limits};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaveType {
    /// The only one of which there is a number of days in a year.
    Annual,
    Sick,
    Permit,
    Unpaid,
    #[serde(other)]
    Unknown,
}

/// The days on which someone is away. This is all that others learn of a leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Away {
    pub from: Day,
    pub to: Day,
}

/// What the rules look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leave {
    pub from: Day,
    pub to: Day,
    /// Nothing if an application asked that knows no types.
    pub leave: Option<LeaveType>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaveProblem {
    /// It ends before it starts.
    WrongDays,
    TooLong,
    /// Only a weekend.
    NoWorkDay,
    /// The same person is away on one of the days, or asks to be.
    Clash,
    /// More days than are left of the year.
    NoneLeft,
}

impl Leave {
    /// Monday to Friday. No holidays: nobody here knows them.
    pub fn work_days(self) -> u32 {
        let (from, days) = (self.from.get(), self.to.get() - self.from.get() + 1);
        // Day 0 was a Thursday.
        let is_work_day = |day: &i32| (day + 3) % 7 < 5;
        let rest = (from..from + days.max(0) % 7).filter(is_work_day).count();
        let whole = days.max(0) / 7 * 5;
        u32::try_from(whole).unwrap_or(0) + u32::try_from(rest).unwrap_or(0)
    }

    /// The year in which it starts, which all of its days count for.
    pub fn year(self) -> i32 {
        let (mut day, mut year) = (self.from.get(), 1970);
        loop {
            let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let days = if is_leap { 366 } else { 365 };
            if day < days {
                return year;
            }
            (day, year) = (day - days, year + 1);
        }
    }

    /// What is wrong with it beside the others of the same person, which are
    /// those that wait for an answer or are approved.
    pub fn problem(self, others: &[Self]) -> Option<LeaveProblem> {
        let days = self.work_days();
        let meets = |it: &Self| it.from <= self.to && self.from <= it.to;
        let is_annual = self.leave == Some(LeaveType::Annual);
        if self.to < self.from {
            Some(LeaveProblem::WrongDays)
        } else if self.to.get() - self.from.get() >= limits::LEAVE_DAYS {
            Some(LeaveProblem::TooLong)
        } else if days == 0 {
            Some(LeaveProblem::NoWorkDay)
        } else if others.iter().any(meets) {
            Some(LeaveProblem::Clash)
        } else if is_annual && days > annual_left(self.year(), others) {
            Some(LeaveProblem::NoneLeft)
        } else {
            None
        }
    }
}

/// The days of annual leave that someone with these leaves still has in a year.
pub fn annual_left(year: i32, leaves: &[Leave]) -> u32 {
    let annual = leaves
        .iter()
        .filter(|it| it.leave == Some(LeaveType::Annual));
    let taken: u32 = annual
        .filter(|it| it.year() == year)
        .map(|it| it.work_days())
        .sum();
    limits::ANNUAL_LEAVE.saturating_sub(taken)
}
