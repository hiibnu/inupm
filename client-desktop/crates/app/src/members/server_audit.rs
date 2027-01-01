//! The audit of a server, which is asked for while someone reads it.

use std::time::Duration;

use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window,
    component::{ActiveTheme, button::Button, h_flex, spinner::Spinner, v_flex},
    div,
    prelude::FluentBuilder,
};
use inupm_domain::{Access, MemberId, RuleId, RulePlan, Workspace};
use inupm_protocol::Invitations;
use inupm_ui::{TypeScale, more_button, text};

use super::{audit, requests::request_words};
use crate::remote::{Failure, Remote};

/// Others add to it too, and nothing tells of that.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// What someone changed has to be on the server first.
const SETTLE: Duration = Duration::from_secs(1);

/// What entries are about, as far as it is here. Another one means that there
/// is probably a new entry.
#[derive(PartialEq, Eq)]
struct Traces {
    people: Vec<(MemberId, Access)>,
    /// Running it as someone else is a change too.
    rules: Vec<(RuleId, bool, MemberId, RulePlan)>,
    invites: Option<Invitations>,
}

pub struct ServerAudit {
    workspace: Entity<Workspace>,
    remote: Entity<Remote>,
    failure: Option<Failure>,
    /// Whether the newest entries came once.
    is_known: bool,
    /// Goes on asking while someone reads.
    looking: Option<Task<()>>,
    /// Asks for older entries.
    more: Option<Task<()>>,
    traces: Traces,
    _subscriptions: [Subscription; 2],
}

fn traces(workspace: &Entity<Workspace>, remote: &Entity<Remote>, cx: &gpui_kit::App) -> Traces {
    let data = workspace.read(cx);
    Traces {
        people: data.members().iter().map(|it| (it.id, it.access)).collect(),
        rules: data
            .rules()
            .map(|it| (it.id, it.is_on, it.runs_as, it.plan.clone()))
            .collect(),
        invites: remote.read(cx).invites(data.id()).cloned(),
    }
}

impl ServerAudit {
    pub fn new(
        workspace: Entity<Workspace>,
        remote: Entity<Remote>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe(&workspace, |this, _, cx| this.follow(cx)),
            cx.observe(&remote, |this, _, cx| this.follow(cx)),
        ];
        Self {
            traces: traces(&workspace, &remote, cx),
            workspace,
            remote,
            failure: None,
            is_known: false,
            looking: None,
            more: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_shown(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        match (is_shown, self.looking.is_some()) {
            (true, false) => self.look(Duration::ZERO, cx),
            (false, true) => (self.looking, self.more) = (None, None),
            _ => {}
        }
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.looking.is_none() {
            return;
        }
        let traces = traces(&self.workspace, &self.remote, cx);
        if std::mem::replace(&mut self.traces, traces) != self.traces {
            self.look(SETTLE, cx);
        }
        cx.notify();
    }

    fn look(&mut self, after: Duration, cx: &mut Context<Self>) {
        self.looking = Some(cx.spawn(async move |this, cx| {
            let mut wait = after;
            loop {
                if !wait.is_zero() {
                    cx.background_executor().timer(wait).await;
                }
                wait = LOOK_AGAIN;
                let asked = this.update(cx, |this, cx| {
                    let may = this.workspace.read(cx).can_see_audit();
                    may.then(|| this.remote.update(cx, |it, cx| it.ask_audit(None, cx)))
                });
                // An error means that the page closed.
                let Ok(asked) = asked else {
                    return;
                };
                let Some(asked) = asked else {
                    continue;
                };
                let failure = asked.await.err();
                let told = this.update(cx, |this, cx| {
                    this.is_known |= failure.is_none();
                    this.failure = failure;
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
            }
        }));
    }

    fn look_back(&mut self, cx: &mut Context<Self>) {
        let before = self.workspace.read(cx).older_audit();
        if self.more.is_some() || before.is_none() {
            return;
        }
        let asked = self
            .remote
            .update(cx, |remote, cx| remote.ask_audit(before, cx));
        self.more = Some(cx.spawn(async move |this, cx| {
            let failure = asked.await.err();
            // An error means that the page closed.
            _ = this.update(cx, |this, cx| {
                (this.more, this.failure) = (None, failure);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn render_problem(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let words = match self.failure? {
            Failure::Unreachable => text("member.audit_offline"),
            Failure::Failing | Failure::Malformed => text("member.audit_failing"),
            other => request_words(other),
        };
        let again = Button::new("audit-again")
            .outline()
            .border_color(cx.theme().border)
            .label(text("member.audit_again"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.failure = None;
                this.look(Duration::ZERO, cx);
                cx.notify();
            }));
        Some(
            v_flex()
                .px_3()
                .gap_3()
                .child(
                    div()
                        .id("audit-problem")
                        .test_support()
                        .role(Role::Alert)
                        .aria_label(words.clone())
                        .type_row()
                        .text_color(cx.theme().danger)
                        .child(words),
                )
                .child(h_flex().child(again)),
        )
    }
}

impl Render for ServerAudit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.render_problem(cx);
        let data = self.workspace.read(cx);
        let rows = audit::rows(data, usize::MAX, cx);
        let muted = cx.theme().muted_foreground;
        let quiet = |words: SharedString| div().px_3().type_row().text_color(muted).child(words);
        let has_any = self.is_known || !rows.is_empty();
        let is_loading = !has_any && self.failure.is_none();
        let end = has_any.then(|| match data.older_audit() {
            Some(_) => {
                let label = text("member.audit_older");
                let more = more_button("older-audit", label, self.more.is_some(), data)
                    .on_click(cx.listener(|this, _, _, cx| this.look_back(cx)));
                h_flex().px_3().pt_2().child(more)
            }
            None => quiet(text("member.audit_begins")).pt_2(),
        });
        v_flex()
            .id("audit")
            .test_support()
            .gap_1()
            .child(quiet(text("member.audit_hint_server")).pb_2())
            .children(problem)
            .when(has_any && rows.is_empty(), |page| {
                page.child(quiet(text("member.audit_empty")))
            })
            .children(rows)
            .when(is_loading, |page| {
                page.child(div().px_3().child(Spinner::new().color(muted)))
            })
            .children(end)
    }
}
