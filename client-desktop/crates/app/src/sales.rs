//! Deals that a company wants to win. Only in a workspace on a server, and only
//! for managers and whom they chose.

mod form;
mod page;
mod people;

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, component::ActiveTheme, div,
};
use inupm_domain::{Amount, MemberId, Permission, Workspace};
use inupm_protocol::{DealStage, Sales, limits};
use inupm_ui::{Choices, TypeScale, rupiah_label, text, text_with};

use crate::{members::request_words, remote::Failure};

pub use page::SalesView;

fn stage_label(stage: DealStage) -> SharedString {
    text(match stage {
        DealStage::Lead => "sales.lead",
        DealStage::Proposal => "sales.proposal",
        DealStage::Negotiation => "sales.negotiation",
        DealStage::Won => "sales.won",
        DealStage::Lost => "sales.lost",
        DealStage::Unknown => "sales.unknown",
    })
}

fn stage_tint(stage: DealStage) -> u64 {
    match stage {
        DealStage::Lead => 1,
        DealStage::Proposal => 2,
        DealStage::Negotiation => 5,
        DealStage::Won => 0,
        DealStage::Lost | DealStage::Unknown => 4,
    }
}

fn stages() -> Choices<DealStage> {
    let all = DealStage::ALL.into_iter();
    all.map(|it| (it, stage_label(it))).collect()
}

fn value_label(value: i64) -> SharedString {
    rupiah_label(Amount::whole(value))
}

/// Who can take care of a deal: whoever sees them.
fn owners(data: &Workspace, sales: &Sales) -> Choices<MemberId> {
    let members = data.members().iter().filter(|member| {
        let mut chosen = sales.people.iter().map(|it| MemberId::from(*it));
        member.access.may(Permission::ManageMembers) || chosen.any(|id| id == member.id)
    });
    members.map(|it| (it.id, (&it.name).into())).collect()
}

/// Why a change did not work.
fn change_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Changed => text("sales.changed"),
        Failure::NoRoom => text_with("sales.full", "count", &limits::DEALS.to_string()),
        // The server may have taken it, and only its answer got lost.
        Failure::Unreachable | Failure::Failing | Failure::Malformed => text("sales.unsure"),
        other => request_words(other),
    }
}

pub(crate) fn problem_line(
    id: &'static str,
    words: SharedString,
    cx: &App,
) -> impl IntoElement + use<> {
    div()
        .id(id)
        .test_support()
        .role(Role::Alert)
        .aria_label(words.clone())
        .type_meta()
        .text_color(cx.theme().danger)
        .child(words)
}
