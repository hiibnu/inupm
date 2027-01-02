//! One month of somebody's own attendance, with its sum, on screen and as a table.

use std::fmt::Write as _;

use gpui_kit::SharedString;
use inupm_domain::{Month, Workspace};
use inupm_protocol::{
    Attendance, Day, Timestamp, WorkDay, WorkMark, WorkState,
    attendance::{minutes, state_after},
};
use inupm_ui::{full_date_label, moment_label, month_label, text, text_count, text_with};

use super::{beginning, lengths};

/// How many months lie between two, the earlier one first.
pub fn months_to(from: Month, to: Month) -> u32 {
    (to.year * 12 + to.number).saturating_sub(from.year * 12 + from.number)
}

/// When somebody came, and when they left unless that is missing.
pub fn hours_of(day: &WorkDay, data: &Workspace) -> (SharedString, Option<SharedString>) {
    let time = |mark: &WorkMark| moment_label(data.moment_of(mark.at));
    let last = day.marks.last().filter(|it| it.state == WorkState::Off);
    (day.marks.first().map_or_default(time), last.map(time))
}

pub struct MonthReport<'a> {
    month: Month,
    today: Day,
    now: Timestamp,
    /// The newest first.
    pub days: Vec<&'a WorkDay>,
}

impl<'a> MonthReport<'a> {
    pub fn new(month: Month, told: &'a Attendance) -> Self {
        let days = told.days.iter();
        let days = days.filter(|it| beginning(it.day).date().0 == month);
        Self {
            month,
            today: told.today,
            now: told.now,
            days: days.collect(),
        }
    }

    /// Only today goes on.
    pub fn until(&self, day: &WorkDay) -> Option<Timestamp> {
        (day.day == self.today).then_some(self.now)
    }

    fn minutes(&self) -> (u32, u32) {
        let days = self.days.iter();
        let days = days.map(|it| minutes(&it.marks, self.until(it)));
        days.fold((0, 0), |sum, it| (sum.0 + it.0, sum.1 + it.1))
    }

    /// Days whose hours are not complete, because nobody checked out.
    fn open_days(&self) -> usize {
        let days = self.days.iter().filter(|it| it.day != self.today);
        days.filter(|it| state_after(&it.marks) != WorkState::Off)
            .count()
    }

    /// "18 hari masuk · Bekerja 140 jam · Istirahat 17 jam · 1 hari tanpa absen pulang".
    pub fn sum(&self) -> SharedString {
        let count = |one, many, count: usize| text_count(one, many, count as u64);
        let days = count("attendance.one_day", "attendance.days", self.days.len());
        let (work, rest) = self.minutes();
        let mut sum = format!("{days} · {}", lengths(work, rest));
        let open = self.open_days();
        if open > 0 {
            let open = count("attendance.one_open", "attendance.open", open);
            _ = write!(sum, " · {open}");
        }
        sum.into()
    }

    /// Goes into a spreadsheet as it is, the oldest day first.
    pub fn table(&self, data: &Workspace) -> String {
        let length = |minutes: u32| format!("{}:{:02}", minutes / 60, minutes % 60);
        let title = text_with("attendance.table", "month", &month_label(self.month));
        let name = data.member(data.me()).map_or("", |it| &it.name);
        let heads = ["date", "came", "left", "work", "rest"];
        let heads = heads.map(|it| text(&format!("attendance.column_{it}")));
        let mut table = format!("{title}\n{name}\n{}\n", heads.join("\t"));
        for day in self.days.iter().rev() {
            let title = full_date_label(beginning(day.day));
            let (from, to) = hours_of(day, data);
            let to = to.unwrap_or_else(|| "-".into());
            let (work, rest) = minutes(&day.marks, self.until(day));
            let (work, rest) = (length(work), length(rest));
            _ = writeln!(table, "{title}\t{from}\t{to}\t{work}\t{rest}");
        }
        let (work, rest) = self.minutes();
        let total = text("attendance.total");
        _ = write!(table, "{total}\t\t\t{}\t{}", length(work), length(rest));
        table
    }
}
