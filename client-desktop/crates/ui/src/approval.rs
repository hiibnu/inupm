//! What a request for approval is called and how it stands, in words and
//! colours.

use gpui_kit::{App, SharedString, assets::IconName as AppIcon, component::ActiveTheme};
use inupm_domain::{Amount, Approval, ApprovalKind, ApprovalState, LeaveType, Moment, Workspace};

use crate::{Tint, date_label, days_label, decimal_mark, text, text_count, text_with};

pub fn approval_kind_label(kind: ApprovalKind) -> SharedString {
    text(match kind {
        ApprovalKind::Leave { leave, .. } => match leave {
            Some(LeaveType::Annual) => "approval.annual",
            Some(LeaveType::Sick) => "approval.sick",
            Some(LeaveType::Permit) => "approval.permit",
            Some(LeaveType::Unpaid) => "approval.unpaid",
            Some(LeaveType::Unknown) | None => "approval.leave",
        },
        ApprovalKind::Purchase { .. } => "approval.purchase",
        ApprovalKind::Document => "approval.document",
        ApprovalKind::Other => "approval.other",
    })
}

pub fn approval_icon(kind: ApprovalKind) -> AppIcon {
    match kind {
        ApprovalKind::Leave { .. } => AppIcon::TreePalm,
        ApprovalKind::Purchase { .. } => AppIcon::ShoppingCart,
        ApprovalKind::Document => AppIcon::FileText,
        ApprovalKind::Other => AppIcon::Shapes,
    }
}

/// Such as "Rp 7.400.000".
pub fn rupiah_label(amount: Amount) -> SharedString {
    format!("Rp {}", amount.label(decimal_mark())).into()
}

/// From the first to the last day, or the only one.
pub fn leave_days_label(from: u32, to: u32, now: Moment) -> SharedString {
    let day = |day| Moment::new(day, 12, 0);
    if from == to {
        date_label(day(from), now)
    } else {
        days_label(day(from), day(to), true)
    }
}

/// Such as "3 hari kerja".
pub fn work_days_label(leave: ApprovalKind, data: &Workspace) -> SharedString {
    let count = u64::from(data.work_days(leave));
    text_count("approval.one_day", "approval.days", count)
}

/// What the approvers need to know at a glance: how much, or which days.
pub fn approval_detail(kind: ApprovalKind, data: &Workspace) -> Option<SharedString> {
    match kind {
        ApprovalKind::Purchase { amount } => Some(rupiah_label(amount)),
        ApprovalKind::Leave { from, to, .. } => {
            let days = leave_days_label(from, to, data.now());
            Some(format!("{days} · {}", work_days_label(kind, data)).into())
        }
        ApprovalKind::Document | ApprovalKind::Other => None,
    }
}

/// Where a request stands, with the name of whoever it waits for or who
/// declined it.
pub fn approval_state_label(approval: &Approval, data: &Workspace) -> SharedString {
    let name = |id| {
        if id == data.me() {
            return text("approval.you");
        }
        let member = data.member(id);
        member.map_or_default(|member| member.first_name().to_owned().into())
    };
    match approval.state() {
        ApprovalState::Waiting => {
            let mut waits: Vec<_> = approval.waits_for().collect();
            // The current member looks for themselves first.
            waits.sort_by_key(|id| *id != data.me());
            let first = waits.first().map_or_default(|id| name(*id));
            match waits.len() {
                0 | 1 => text_with("approval.waits", "name", &first),
                count => {
                    let words = text_with("approval.waits_more", "name", &first);
                    let more = (count - 1).to_string();
                    words.replace("%{count}", &more).into()
                }
            }
        }
        ApprovalState::Approved => text("approval.approved"),
        ApprovalState::Declined => {
            let no = |answer: &inupm_domain::Answer| !answer.is_yes;
            let mut approvers = approval.approvers.iter();
            let who = approvers.find(|it| it.answer.as_ref().is_some_and(no));
            let who = who.map_or_default(|it| name(it.member));
            text_with("approval.declined_by", "name", &who)
        }
        ApprovalState::Withdrawn => text("approval.withdrawn"),
    }
}

pub fn approval_tint(state: ApprovalState, cx: &App) -> Tint {
    let theme = cx.theme();
    let ink = match state {
        ApprovalState::Waiting => theme.warning,
        ApprovalState::Approved => theme.success,
        ApprovalState::Declined => theme.danger,
        ApprovalState::Withdrawn => theme.muted_foreground,
    };
    Tint {
        fill: ink.opacity(0.12),
        ink,
    }
}
