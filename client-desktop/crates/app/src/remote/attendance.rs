//! When the signed-in person worked, and for managers who is at work today.
//! Nobody else may read it, so it stays here and never goes into the workspace,
//! which is written to the disk.

use std::time::{Duration, SystemTime};

use gpui_kit::{Context, Task};
use inupm_domain::{Capability, Month, Permission, WorkspaceId};
use inupm_protocol::{
    self as wire, Attend, Attendance, AttendanceToday, Day, Timestamp, WorkState,
    attendance::{attendance, attendance_between, attendance_today},
};

use super::{Failure, Remote};

/// The last answer, and how many questions there were. An answer that was
/// overtaken by a later one says nothing any more, nor does one of yesterday.
struct Latest<T> {
    told: Option<Told<T>>,
    heard: u64,
    next: u64,
}

struct Told<T> {
    whose: WorkspaceId,
    what: T,
    /// When its day is over. Goes on while the computer sleeps.
    ends: SystemTime,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            told: None,
            heard: 0,
            next: 0,
        }
    }
}

impl<T> Latest<T> {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// `left` is how much of its day was left.
    fn hear(&mut self, whose: WorkspaceId, number: u64, what: T, left: Duration) {
        if number > self.heard {
            self.heard = number;
            let ends = SystemTime::now() + left;
            self.told = Some(Told { whose, what, ends });
        }
    }

    fn of(&self, of: WorkspaceId) -> Option<&T> {
        let told = self.told.as_ref().filter(|it| it.whose == of);
        let told = told.filter(|it| SystemTime::now() < it.ends);
        told.map(|it| &it.what)
    }
}

#[derive(Default)]
pub struct Attended {
    own: Latest<Attendance>,
    today: Latest<AttendanceToday>,
    /// The earlier month that was looked at last.
    month: Latest<(Month, Attendance)>,
}

/// The first and the last day of a month, as the server counts them.
fn days_of(month: Month) -> Option<(Day, Day)> {
    let first = i32::try_from(month.first_day()).ok()? + Day::FIRST_IN_APP.get();
    let last = first + i32::try_from(month.days()).ok()? - 1;
    Day::new(first).zip(Day::new(last))
}

impl Remote {
    /// `None` until the server told it.
    pub fn attendance(&self, of: WorkspaceId) -> Option<&Attendance> {
        self.attended.own.of(of)
    }

    /// The same for everybody who checked in today.
    pub fn attendance_today(&self, of: WorkspaceId) -> Option<&AttendanceToday> {
        self.attended.today.of(of)
    }

    /// What the signed-in person did in an earlier month.
    pub fn attendance_in(&self, of: WorkspaceId, month: Month) -> Option<&Attendance> {
        let known = self.attended.month.of(of).filter(|it| it.0 == month);
        known.map(|it| &it.1)
    }

    /// Call after every change of the workspace.
    pub(super) fn drop_attendance_out_of_reach(&mut self, cx: &Context<Self>) {
        let whose = self.attended.own.told.as_ref().map(|it| it.whose);
        if whose.is_some_and(|of| !self.may_hold(of, Permission::SeeOpenPlaces, cx)) {
            self.attended.own.told = None;
        }
        let whose = self.attended.month.told.as_ref().map(|it| it.whose);
        if whose.is_some_and(|of| !self.may_hold(of, Permission::SeeOpenPlaces, cx)) {
            self.attended.month.told = None;
        }
        let whose = self.attended.today.told.as_ref().map(|it| it.whose);
        if whose.is_some_and(|of| !self.may_hold(of, Permission::ManageMembers, cx)) {
            self.attended.today.told = None;
        }
    }

    /// How much of the day was left when the server said this.
    fn left_of_day(&self, at: Timestamp, cx: &Context<Self>) -> Duration {
        let at = self.workspace.read(cx).moment_of(at);
        let minutes = at.hour() * 60 + at.minute();
        Duration::from_mins(u64::from((24 * 60_u32).saturating_sub(minutes)))
    }

    fn hear_attendance(
        &mut self,
        of: wire::WorkspaceId,
        number: u64,
        told: Attendance,
        cx: &mut Context<Self>,
    ) {
        if self.may_hold(of.into(), Permission::SeeOpenPlaces, cx) {
            let left = self.left_of_day(told.now, cx);
            self.attended.own.hear(of.into(), number, told, left);
            cx.notify();
        }
    }

    pub fn ask_attendance(&mut self, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        let Some(open) = self.open_on_server() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let number = self.attended.own.number();
        let asked = self.get::<Attendance>(&attendance(open), cx);
        cx.spawn(async move |this, cx| {
            let told = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| this.hear_attendance(open, number, told, cx));
            Ok(())
        })
    }

    pub fn ask_attendance_in(
        &mut self,
        month: Month,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let open = self.open_on_server();
        let can_ask = self.workspace.read(cx).offers(Capability::AttendanceMonths);
        let (Some(open), Some((first, last)), true) = (open, days_of(month), can_ask) else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let number = self.attended.month.number();
        let asked = self.get::<Attendance>(&attendance_between(open, first, last), cx);
        cx.spawn(async move |this, cx| {
            let told = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                if this.may_hold(open.into(), Permission::SeeOpenPlaces, cx) {
                    let left = this.left_of_day(told.now, cx);
                    let told = (month, told);
                    this.attended.month.hear(open.into(), number, told, left);
                    cx.notify();
                }
            });
            Ok(())
        })
    }

    pub fn ask_attendance_today(&mut self, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        let Some(open) = self.open_on_server() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let number = self.attended.today.number();
        let asked = self.get::<AttendanceToday>(&attendance_today(open), cx);
        cx.spawn(async move |this, cx| {
            let told = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                if this.may_hold(open.into(), Permission::ManageMembers, cx) {
                    let left = this.left_of_day(told.now, cx);
                    this.attended.today.hear(open.into(), number, told, left);
                    cx.notify();
                }
            });
            Ok(())
        })
    }

    /// Checks in or out, or begins or ends a break. The server says when.
    pub fn attend(&mut self, to: WorkState, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        let Some(open) = self.open_on_server() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let asked = self.post::<Attendance>(&attendance(open), &Attend { to }, cx);
        cx.spawn(async move |this, cx| {
            let told = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                // Counts more than a question that was asked meanwhile, which
                // may have been answered before the change.
                let number = this.attended.own.number();
                this.hear_attendance(open, number, told, cx);
            });
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_ends_with_its_day_and_with_a_later_one() {
        const HERE: WorkspaceId = WorkspaceId(1);
        let hour = Duration::from_hours(1);
        let mut latest = Latest::default();
        let (first, second) = (latest.number(), latest.number());
        latest.hear(HERE, second, "new", hour);
        latest.hear(HERE, first, "late", hour);
        assert_eq!(latest.of(HERE), Some(&"new"));
        assert_eq!(latest.of(WorkspaceId(2)), None);
        let third = latest.number();
        latest.hear(HERE, third, "yesterday", Duration::ZERO);
        assert_eq!(latest.of(HERE), None);
    }
}
