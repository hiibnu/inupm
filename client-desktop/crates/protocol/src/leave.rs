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
    /// Only weekends and holidays.
    NoWorkDay,
    /// The same person is away on one of the days, or asks to be.
    Clash,
    /// More days than are left of the year.
    NoneLeft,
}

/// A day on which nobody in a workspace works.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holiday {
    pub day: Day,
    pub name: String,
}

/// What a company and the person who asks have of their own.
#[derive(Clone, Copy, Debug)]
pub struct LeaveRules<'a> {
    /// Each day once.
    pub holidays: &'a [Day],
    /// Work days of annual leave in a year.
    pub quota: u32,
}

impl Default for LeaveRules<'_> {
    fn default() -> Self {
        Self {
            holidays: &[],
            quota: limits::ANNUAL_LEAVE,
        }
    }
}

impl Leave {
    /// Monday to Friday without the holidays, each of which is there once.
    pub fn work_days(self, holidays: &[Day]) -> u32 {
        let (from, days) = (self.from.get(), self.to.get() - self.from.get() + 1);
        // Day 0 was a Thursday.
        let is_work_day = |day: &i32| (day + 3) % 7 < 5;
        let rest = (from..from + days.max(0) % 7).filter(is_work_day).count();
        let whole = days.max(0) / 7 * 5;
        let is_free = |it: &&Day| (self.from..=self.to).contains(*it) && is_work_day(&it.get());
        let free = holidays.iter().filter(is_free).count();
        let days = u32::try_from(whole).unwrap_or(0) + u32::try_from(rest).unwrap_or(0);
        days.saturating_sub(u32::try_from(free).unwrap_or(0))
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
    pub fn problem(self, others: &[Self], rules: LeaveRules<'_>) -> Option<LeaveProblem> {
        let days = self.work_days(rules.holidays);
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
        } else if is_annual && days > annual_left(self.year(), others, rules) {
            Some(LeaveProblem::NoneLeft)
        } else {
            None
        }
    }
}

/// The days of annual leave that someone with these leaves still has in a year.
pub fn annual_left(year: i32, leaves: &[Leave], rules: LeaveRules<'_>) -> u32 {
    let annual = leaves
        .iter()
        .filter(|it| it.leave == Some(LeaveType::Annual));
    let taken: u32 = annual
        .filter(|it| it.year() == year)
        .map(|it| it.work_days(rules.holidays))
        .sum();
    rules.quota.saturating_sub(taken)
}
