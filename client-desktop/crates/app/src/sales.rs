//! Deals that a company wants to win, and whom it speaks to about them. Only in a
//! workspace on a server, and only for managers and whom they chose.

mod contact_form;
mod contacts;
mod form;
mod numbers;
mod page;
mod people;

use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{ActiveTheme, WindowExt},
    div,
};
use inupm_domain::{Amount, MemberId, Permission, ProjectId, Workspace};
use inupm_protocol::{DealStage, Sales, limits};
use inupm_ui::{Choices, TypeScale, notice, rupiah_label, text, text_with_all};

use crate::{members::request_words, remote::Failure};

pub use page::{SalesEvent, SalesView};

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

/// Where the work of a deal can be done. `current` stays a choice although this
/// person may not see it.
fn projects(data: &Workspace, current: Option<ProjectId>) -> Choices<Option<ProjectId>> {
    let mut choices: Choices<_> = vec![(None, text("sales.no_project"))];
    let all = data.projects().into_iter().filter(|it| !it.is_private());
    choices.extend(all.map(|it| (Some(it.id), (&it.name).into())));
    if current.is_some() && choices.iter().all(|it| it.0 != current) {
        choices.push((current, project_label(data, current)));
    }
    choices
}

fn project_label(data: &Workspace, project: Option<ProjectId>) -> SharedString {
    let Some(id) = project else {
        return text("sales.no_project");
    };
    let project = data.project(id);
    project.map_or_else(|| text("sales.other_project"), |it| (&it.name).into())
}

/// Whether the server may have done it all the same.
fn is_doubtful(failure: Failure) -> bool {
    matches!(failure, Failure::Unreachable | Failure::Failing)
}

/// Identifies the notification of a change that did not work.
struct Refused;

fn complain(failure: Failure, window: &mut Window, cx: &mut App) {
    let words = notice(move || change_words(failure));
    window.push_notification(words.id::<Refused>().autohide(true), cx);
}

/// Why a change did not work.
fn change_words(failure: Failure) -> SharedString {
    match failure {
        Failure::Changed => text("sales.changed"),
        Failure::NoRoom => {
            let (deals, contacts) = (limits::DEALS.to_string(), limits::CONTACTS.to_string());
            text_with_all("sales.full", &[("deals", &deals), ("contacts", &contacts)])
        }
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
