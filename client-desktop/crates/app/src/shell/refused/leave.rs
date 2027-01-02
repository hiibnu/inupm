//! The same words for leave, which other leave can stand in the way of.

use gpui_kit::SharedString;
use inupm_protocol::{ApprovalKind, Command, LeaveType, NewApproval, RefusalReason};
use inupm_ui::text;

/// Why the server did not take a leave, or its return after it was withdrawn.
pub(super) fn why(command: &Command, reason: RefusalReason) -> Option<SharedString> {
    let is_annual = match command {
        Command::AskApproval(NewApproval {
            what: ApprovalKind::Leave { leave, .. },
            ..
        }) => *leave == Some(LeaveType::Annual),
        // Nothing else can be in the way of one that returns.
        Command::WithdrawApproval { .. } => true,
        _ => return None,
    };
    match reason {
        RefusalReason::Taken => Some(text("server.why_leave_clash")),
        RefusalReason::Full if is_annual => Some(text("server.why_leave_left")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use inupm_protocol::Day;

    use super::super::why;
    use super::*;

    #[test]
    fn a_refused_leave_says_what_is_in_the_way() {
        let approval = 9_u64.try_into().expect("an ID");
        let ask = |leave| {
            Command::AskApproval(NewApproval {
                id: approval,
                what: ApprovalKind::Leave {
                    from: Day::FIRST_IN_APP,
                    to: Day::FIRST_IN_APP,
                    leave: Some(leave),
                },
                title: "Cuti".into(),
                note: String::new(),
                files: Vec::new(),
                approvers: Vec::new(),
                is_in_order: false,
                task: None,
                card: None,
            })
        };
        let back = Command::WithdrawApproval {
            approval,
            is_withdrawn: false,
        };
        for command in [&ask(LeaveType::Annual), &back] {
            let clash = why(Some(command), RefusalReason::Taken, false);
            assert_eq!(clash, text("server.why_leave_clash"));
            let full = why(Some(command), RefusalReason::Full, false);
            assert_eq!(full, text("server.why_leave_left"));
        }
        let many = why(Some(&ask(LeaveType::Sick)), RefusalReason::Full, false);
        assert_ne!(many, text("server.why_leave_left"));
    }
}
