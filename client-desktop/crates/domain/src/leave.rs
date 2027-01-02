//! Leave: what somebody may ask for, and who is away. The rules themselves are
//! in `protocol`, because a server applies the same ones.

use std::sync::Arc;

use inupm_protocol::{
    Capability, Command, Day, Leave, LeaveProblem, LeaveRules, LeaveType, annual_left, limits,
};

use crate::{
    Approval, ApprovalKind, ApprovalState, MemberId, NameProblem, Permission, Project, TaskStatus,
    Workspace, codec::stored, setup::check_free_name, sync::convert::wire_day,
};

/// How many days ahead people see who is away.
pub const AWAY_DAYS: u32 = 30;

/// A deadline this soon after a leave is as pressing as one during it.
const DAYS_AFTER: u32 = 3;

/// Someone whose leave was approved, with the first and the last day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Away {
    pub member: MemberId,
    pub from: u32,
    pub to: u32,
}

/// Nothing if it is no leave, or beyond the calendar of a server.
fn leave_in(kind: ApprovalKind) -> Option<Leave> {
    let ApprovalKind::Leave { from, to, leave } = kind else {
        return None;
    };
    Some(Leave {
        from: wire_day(from)?,
        to: wire_day(to)?,
        leave,
    })
}

/// A day on which nobody in the workspace works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holiday {
    pub day: u32,
    pub name: Arc<str>,
}

impl Workspace {
    /// Those that the managers of a company on a server set, the earliest first.
    pub fn holidays(&self) -> &[Holiday] {
        &self.holidays
    }

    pub fn is_holiday(&self, day: u32) -> bool {
        self.holidays.iter().any(|it| it.day == day)
    }

    fn holiday_days(&self) -> Vec<Day> {
        let days = self.holidays.iter();
        days.filter_map(|it| wire_day(it.day)).collect()
    }

    /// Of a leave, without weekends and holidays.
    pub fn work_days(&self, kind: ApprovalKind) -> u32 {
        leave_in(kind).map_or(0, |it| it.work_days(&self.holiday_days()))
    }

    /// Whether the current member sets the holidays, and how much annual leave
    /// each person has.
    pub fn can_set_leave_rules(&self) -> bool {
        self.is_on_server()
            && self.offers(Capability::LeaveRules)
            && self.may(Permission::ManageMembers)
    }

    /// The name that a holiday would get. Two can have the same one.
    pub fn check_holiday_name(&self, typed: &str) -> Result<String, NameProblem> {
        if !self.can_set_leave_rules() {
            return Err(NameProblem::NotAllowed);
        }
        // No database can hold the character zero.
        let typed = typed.replace('\0', "");
        check_free_name(&typed, limits::HOLIDAY_NAME, std::iter::empty())
    }

    /// Also gives a holiday another name. False if there is no room for more.
    pub fn set_holiday(&mut self, day: u32, name: &str) -> Result<bool, NameProblem> {
        let name = self.check_holiday_name(name)?;
        let Some(wire) = wire_day(day) else {
            return Ok(false);
        };
        let place = self.holidays.binary_search_by_key(&day, |it| it.day);
        if place.is_err() && self.holidays.len() >= limits::HOLIDAYS
            || !self.wish(Command::SetHoliday {
                day: wire,
                name: Some(name.clone()),
            })
        {
            return Ok(false);
        }
        let name = name.into();
        match place {
            Ok(ix) => self.holidays[ix].name = name,
            Err(ix) => self.holidays.insert(ix, Holiday { day, name }),
        }
        Ok(true)
    }

    /// Makes it a work day again.
    pub fn remove_holiday(&mut self, day: u32) -> bool {
        let Some(wire) = wire_day(day).filter(|_| self.is_holiday(day)) else {
            return false;
        };
        let is_asked = self.can_set_leave_rules()
            && self.wish(Command::SetHoliday {
                day: wire,
                name: None,
            });
        if is_asked {
            self.holidays.retain(|it| it.day != day);
        }
        is_asked
    }

    /// Work days of annual leave that someone has in a year. Of others only a
    /// manager learns it.
    pub fn leave_quota(&self, of: MemberId) -> u32 {
        let quota = self.member(of).and_then(|it| it.leave_quota);
        quota.unwrap_or(limits::ANNUAL_LEAVE)
    }

    /// False if nothing changed.
    pub fn set_leave_quota(&mut self, of: MemberId, days: u32) -> bool {
        // Whoever has as many as everybody else has no number of their own.
        let days = Some(days).filter(|it| *it != limits::ANNUAL_LEAVE);
        let known = self.member(of).filter(|_| self.is_active(of));
        let is_new = known.is_some_and(|it| it.leave_quota != days);
        let Some(member) = of.on_wire().filter(|_| is_new) else {
            return false;
        };
        let is_asked = days.is_none_or(|it| it <= limits::LEAVE_QUOTA)
            && self.can_set_leave_rules()
            && self.wish(Command::SetLeaveQuota { member, days });
        if is_asked && let Some(member) = self.member_mut(of) {
            member.leave_quota = days;
        }
        is_asked
    }

    /// The leaves that count for the next one of someone.
    fn leaves_of(&self, member: MemberId) -> Vec<Leave> {
        let counts = |it: &&Approval| {
            let state = it.state();
            it.is_from(member) && matches!(state, ApprovalState::Waiting | ApprovalState::Approved)
        };
        let leaves = self.living_approvals().filter(counts);
        leaves.filter_map(|it| leave_in(it.kind)).collect()
    }

    pub(crate) fn check_leave(&self, by: MemberId, kind: ApprovalKind) -> Result<(), LeaveProblem> {
        let leave = leave_in(kind).ok_or(LeaveProblem::WrongDays)?;
        let holidays = self.holiday_days();
        let rules = LeaveRules {
            holidays: &holidays,
            quota: self.leave_quota(by),
        };
        let problem = leave.problem(&self.leaves_of(by), rules);
        problem.map_or(Ok(()), Err)
    }

    /// What the current member still has of the year in which an annual leave
    /// starts, before it. Nothing for any other request.
    pub fn annual_leave_left(&self, kind: ApprovalKind) -> Option<u32> {
        let leave = leave_in(kind).filter(|it| it.leave == Some(LeaveType::Annual))?;
        let holidays = self.holiday_days();
        let rules = LeaveRules {
            holidays: &holidays,
            quota: self.leave_quota(self.me),
        };
        Some(annual_left(leave.year(), &self.leaves_of(self.me), rules))
    }

    /// Who is away today or in the next [`AWAY_DAYS`], the earliest first. A
    /// server tells it without the requests, which are not for everyone.
    pub fn away(&self) -> Vec<Away> {
        let mut away: Vec<_> = if self.is_on_server() {
            let members = self.members.iter();
            let all = members.flat_map(|member| member.away.iter().map(move |it| (member.id, *it)));
            all.map(|(member, (from, to))| Away { member, from, to })
                .collect()
        } else {
            let approved = self.living_approvals();
            let approved = approved.filter(|it| it.state() == ApprovalState::Approved);
            let all = approved.filter_map(|it| match it.kind {
                ApprovalKind::Leave { from, to, .. } => Some(Away {
                    member: it.by,
                    from,
                    to,
                }),
                _ => None,
            });
            all.filter(|it| self.is_active(it.member)).collect()
        };
        let today = self.now().day();
        away.retain(|it| it.to >= today && it.from <= today + AWAY_DAYS);
        away.sort_by_key(|it| (it.from, it.to, it.member.0));
        away
    }

    /// The projects that are due during a leave or right after it, and in which
    /// whoever asks for it still has something to do.
    pub fn deadlines_near(&self, approval: &Approval) -> Vec<&Project> {
        let ApprovalKind::Leave { from, to, .. } = approval.kind else {
            return Vec::new();
        };
        let days = from..=to.saturating_add(DAYS_AFTER);
        let is_due = |it: &&Project| {
            let deadline = it.facts.deadline.filter(|_| !it.is_archived);
            deadline.is_some_and(|day| days.contains(&day))
        };
        let has_work = |it: &&Project| {
            let mut open = self.tasks().filter(|task| task.status != TaskStatus::Done);
            open.any(|task| task.project == it.id && task.is_worked_on_by(approval.by))
        };
        let near = self.projects.iter().filter(is_due);
        let near = near.filter(|it| self.project(it.id).is_some());
        let mut near: Vec<_> = near.filter(has_work).collect();
        near.sort_by_key(|it| it.facts.deadline);
        near
    }
}

stored! {
    enum LeaveType { Annual, Sick, Permit, Unpaid, Unknown }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ApprovalDraft, ApprovalId, ApprovalProblem, ProjectFacts, ProjectId, mock};

    const RANI: MemberId = MemberId(2);
    /// After the leave that this person has in the sample data.
    const MONDAY: u32 = mock::TODAY + 24;

    fn leave(from: u32, to: u32, leave: LeaveType) -> ApprovalKind {
        ApprovalKind::Leave {
            from: MONDAY + from,
            to: MONDAY + to,
            leave: Some(leave),
        }
    }

    fn ask(data: &mut Workspace, kind: ApprovalKind) -> Result<ApprovalId, ApprovalProblem> {
        let draft = ApprovalDraft {
            kind,
            title: "Cuti".into(),
            note: String::new(),
            files: Vec::new(),
            approvers: vec![RANI],
            is_in_order: false,
            task: None,
            chat: None,
        };
        data.ask_approval(draft).map(|(id, _)| id)
    }

    #[test]
    fn annual_leave_ends_with_the_days_of_the_year() {
        let mut data = mock::workspace();
        let whole = leave(0, 4, LeaveType::Annual);
        // Two days are approved in the sample data.
        assert_eq!(data.annual_leave_left(whole), Some(10));
        let first = ask(&mut data, whole).expect("five days");
        assert_eq!(data.annual_leave_left(whole), Some(5), "it waits");
        let long = leave(7, 14, LeaveType::Annual);
        assert_eq!(data.work_days(long), 6);
        let refused = ask(&mut data, long);
        assert_eq!(refused, Err(ApprovalProblem::Leave(LeaveProblem::NoneLeft)));
        assert!(ask(&mut data, leave(7, 14, LeaveType::Unpaid)).is_ok());

        let same = leave(4, 4, LeaveType::Sick);
        let refused = ask(&mut data, same);
        assert_eq!(refused, Err(ApprovalProblem::Leave(LeaveProblem::Clash)));
        data.answer_approval_by(first, RANI, false, "Terlalu ramai")
            .expect("her turn");
        assert_eq!(data.annual_leave_left(whole), Some(10));
        assert!(ask(&mut data, same).is_ok());
    }

    #[test]
    fn others_see_who_is_away_soon() {
        let mut data = mock::workspace();
        let me = data.me();
        let before = data.away();
        assert!(before.iter().all(|it| it.member == me), "{before:?}");
        let id = ask(&mut data, leave(0, 1, LeaveType::Sick)).expect("complete");
        assert_eq!(data.away(), before, "nobody agreed yet");
        data.answer_approval_by(id, RANI, true, "")
            .expect("her turn");
        let last = data.away().last().copied();
        let expected = Away {
            member: me,
            from: MONDAY,
            to: MONDAY + 1,
        };
        assert_eq!(last, Some(expected));

        let late = ask(&mut data, leave(7, 8, LeaveType::Sick)).expect("complete");
        data.answer_approval_by(late, RANI, true, "")
            .expect("her turn");
        assert_eq!(data.away().last().copied(), last, "too far ahead");
    }

    #[test]
    fn an_approver_sees_what_is_due_meanwhile() {
        let mut data = mock::workspace();
        let me = data.me();
        let id = ask(&mut data, leave(0, 1, LeaveType::Annual)).expect("complete");
        let mine = data.tasks().find(|it| {
            let project = data.project(it.project).filter(|it| !it.is_archived);
            it.status != TaskStatus::Done && it.owner == me && project.is_some()
        });
        let project = mine.expect("a task").project;
        let mut near = |deadline: Option<u32>| -> Vec<ProjectId> {
            for it in &mut data.projects {
                it.facts = ProjectFacts {
                    deadline: deadline.filter(|_| it.id == project),
                    ..ProjectFacts::default()
                };
            }
            let approval = data.approval(id).expect("it exists");
            let near = data.deadlines_near(approval).into_iter();
            near.map(|it| it.id).collect()
        };
        assert_eq!(near(Some(MONDAY)), [project]);
        assert_eq!(near(Some(MONDAY + 4)), [project]);
        for other in [None, Some(MONDAY - 1), Some(MONDAY + 5)] {
            assert_eq!(near(other).len(), 0, "{other:?}");
        }
    }
}
