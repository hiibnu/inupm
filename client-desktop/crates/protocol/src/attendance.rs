//! When people began, paused, and ended their work. Requests and no commands:
//! the time is always that of the server, and no delivery ever tells of it.
//! `backend/docs/ARCHITECTURE.md`, section 114.

use serde::{Deserialize, Serialize};

use crate::{Day, MemberId, Timestamp, WorkspaceId};

/// `GET`, and `POST` with [`Attend`]. Both are answered with [`Attendance`] of
/// whoever asks, and of nobody else.
pub fn attendance(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/attendance")
}

/// `GET`, answered with the [`Attendance`] of whoever asks from one day to
/// another, both included. At most
/// [`limits::ATTENDANCE_DAYS`](crate::limits::ATTENDANCE_DAYS).
pub fn attendance_between(workspace: WorkspaceId, first: Day, last: Day) -> String {
    let (first, last) = (first.get(), last.get());
    format!("/v1/workspaces/{workspace}/attendance/{first}/{last}")
}

/// `GET`, answered with [`AttendanceToday`]. Only for managers.
pub fn attendance_today(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/attendance/today")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkState {
    Working,
    Break,
    /// Working somewhere else than in the office.
    Outside,
    /// Not there yet, or gone for the day.
    Off,
    #[serde(other)]
    Unknown,
}

impl WorkState {
    /// Whether somebody can go from here to there. Breaks and work outside come
    /// after checking in.
    pub fn allows(self, to: Self) -> bool {
        match to {
            Self::Working => true,
            Self::Off | Self::Break | Self::Outside => self != Self::Off,
            Self::Unknown => false,
        }
    }

    pub fn is_work(self) -> bool {
        matches!(self, Self::Working | Self::Outside)
    }
}

/// What somebody is from this moment on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkMark {
    pub at: Timestamp,
    pub state: WorkState,
}

/// What somebody is after these marks of one day, the oldest first.
pub fn state_after(marks: &[WorkMark]) -> WorkState {
    marks.last().map_or(WorkState::Off, |it| it.state)
}

/// The minutes of work and those of breaks. What goes on lasts until `now`. On
/// a day that is over nobody knows how long it lasted, so it counts for nothing.
pub fn minutes(marks: &[WorkMark], now: Option<Timestamp>) -> (u32, u32) {
    let ends = marks.iter().skip(1).map(|it| it.at).chain(now);
    let (mut work, mut rest) = (0, 0);
    for (mark, end) in marks.iter().zip(ends) {
        let millis = end.unix_millis().saturating_sub(mark.at.unix_millis());
        if mark.state.is_work() {
            work += millis.max(0);
        } else if mark.state == WorkState::Break {
            rest += millis.max(0);
        }
    }
    let whole = |millis: i64| u32::try_from(millis / 60_000).unwrap_or(u32::MAX);
    (whole(work), whole(rest))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkDay {
    pub day: Day,
    /// At least one, the oldest first.
    pub marks: Vec<WorkMark>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attendance {
    pub now: Timestamp,
    pub today: Day,
    /// Those with a mark, the newest first. Without other days in the question
    /// those of the last [`limits::ATTENDANCE_DAYS`](crate::limits::ATTENDANCE_DAYS).
    pub days: Vec<WorkDay>,
}

impl Attendance {
    pub fn marks_today(&self) -> &[WorkMark] {
        let today = self.days.first().filter(|it| it.day == self.today);
        today.map_or_default(|it| &it.marks[..])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attend {
    pub to: WorkState,
}

/// Whoever is missing did not check in today.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttendanceToday {
    pub now: Timestamp,
    pub people: Vec<Attending>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attending {
    pub member: MemberId,
    /// At least one, the oldest first.
    pub marks: Vec<WorkMark>,
}
