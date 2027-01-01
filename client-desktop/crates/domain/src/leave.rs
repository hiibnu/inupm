//! Leave: what somebody may ask for, and who is away. The rules themselves are
//! in `protocol`, because a server applies the same ones.

use inupm_protocol::{Leave, LeaveProblem, LeaveType, annual_left};

use crate::{
    Approval, ApprovalKind, ApprovalState, MemberId, Project, TaskStatus, Workspace, codec::stored,
    sync::convert::wire_day,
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

/// How many days of a leave are work days.
pub fn work_days(kind: ApprovalKind) -> u32 {
    leave_in(kind).map_or(0, Leave::work_days)
}

impl Workspace {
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
        leave.problem(&self.leaves_of(by)).map_or(Ok(()), Err)
    }

    /// What the current member still has of the year in which an annual leave
    /// starts, before it. Nothing for any other request.
    pub fn annual_leave_left(&self, kind: ApprovalKind) -> Option<u32> {
        let leave = leave_in(kind).filter(|it| it.leave == Some(LeaveType::Annual))?;
        Some(annual_left(leave.year(), &self.leaves_of(self.me)))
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
        assert_eq!(work_days(long), 6);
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
