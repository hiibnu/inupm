//! Asking for approval from anywhere, and answering.

use std::rc::Rc;

use gpui_kit::{AppContext, Context, Entity, Focusable, Window};
use inupm_domain::{ApprovalId, MessagePath, TaskId};
use inupm_tasks::{offer_setup_undo, title_from};
use inupm_ui::text;

use super::{Panel, Place, Shell, conversations::Form};
use crate::approvals::{ApprovalForm, ApprovalPanel, ApprovalsEvent, ApprovalsView, Origin};

impl Shell {
    /// The page of requests, once it was visited.
    pub fn approvals(&self) -> Option<&Entity<ApprovalsView>> {
        self.approvals.as_ref()
    }

    pub fn open_approvals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Approvals, window, cx);
    }

    pub(super) fn ensure_approvals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.approvals.is_some() {
            return;
        }
        let page = cx.new(|cx| ApprovalsView::new(self.workspace.clone(), cx));
        self.subscriptions.push(
            cx.subscribe_in(&page, window, |this, _, event, window, cx| match *event {
                ApprovalsEvent::Open { approval, focus } => {
                    this.open_approval(approval, focus, window, cx);
                    this.is_animated &= !focus;
                }
                ApprovalsEvent::Peek(id) if this.shown_approval(cx) == Some(id) => {
                    this.close_panel(false, window, cx);
                }
                ApprovalsEvent::Peek(id) => {
                    this.open_approval(id, false, window, cx);
                    this.is_animated = false;
                }
                ApprovalsEvent::Selected(id) => {
                    if this.shown_approval(cx).is_some() {
                        this.open_approval(id, false, window, cx);
                        this.is_animated = false;
                    }
                }
                ApprovalsEvent::New => this.ask_approval(Origin::default(), window, cx),
                ApprovalsEvent::Approve(id) => this.answer_approval(id, true, "", window, cx),
                ApprovalsEvent::Decline(id) => {
                    this.open_approval(id, false, window, cx);
                    this.is_animated = false;
                    if let Some(Panel::Approval(panel)) = &this.panel {
                        panel.update(cx, |panel, cx| panel.focus_reason(window, cx));
                    }
                }
                ApprovalsEvent::Withdraw(id) => this.withdraw_approval(id, window, cx),
            }),
        );
        self.approvals = Some(page);
    }

    /// The request in the open right panel.
    pub fn shown_approval(&self, cx: &gpui_kit::App) -> Option<ApprovalId> {
        match &self.panel {
            Some(Panel::Approval(panel)) if self.is_panel_open => Some(panel.read(cx).approval()),
            _ => None,
        }
    }

    /// Shows a request in the right panel, which also marks it as read.
    pub fn open_approval(
        &mut self,
        id: ApprovalId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_approval(id, window, cx);
        self.mark(cx, |workspace| workspace.read_approval(id));
        if focus && let Some(Panel::Approval(panel)) = &self.panel {
            panel.focus_handle(cx).focus(window, cx);
        }
    }

    pub(super) fn show_approval(
        &mut self,
        id: ApprovalId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).approval(id).is_none() || self.shown_approval(cx) == Some(id) {
            return;
        }
        let kept = match &self.panel {
            Some(Panel::Approval(panel)) if panel.read(cx).approval() == id => Some(panel.clone()),
            _ => self.unsent_reasons.remove(&id),
        };
        let panel = kept.unwrap_or_else(|| {
            let (workspace, shell) = (self.workspace.clone(), cx.weak_entity());
            cx.new(|cx| ApprovalPanel::new(id, workspace, shell, window, cx))
        });
        self.open_panel(Panel::Approval(panel), window, cx);
    }

    /// Opens the form for what a task needs.
    pub(super) fn ask_approval_for(
        &mut self,
        task: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self.workspace.read(cx).task(task);
        let title = found.map_or_default(|task| task.title.to_string());
        let origin = Origin {
            title,
            task: Some(task),
            chat: None,
        };
        self.ask_approval(origin, window, cx);
    }

    /// Opens the form for what a message says. The answer shows where the
    /// message is.
    pub(super) fn ask_approval_about(
        &mut self,
        path: MessagePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let Some(message) = data.message_at(path) else {
            return;
        };
        let origin = Origin {
            title: title_from(&message.text()),
            task: message
                .task
                .filter(|task| data.task(*task).is_some() && !data.is_private_task(*task)),
            chat: Some((path.chat, path.parent)),
        };
        self.ask_approval(origin, window, cx);
    }

    pub fn ask_approval(&mut self, origin: Origin, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_command();
        let workspace = self.workspace.clone();
        let form = cx.new(|cx| ApprovalForm::new(workspace.clone(), origin, window, cx));
        let (field, shell) = (form.clone(), cx.weak_entity());
        Form {
            title: text("approval.ask_title"),
            confirm: "approval.send",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let draft = form.read(cx).draft(cx);
                let sent = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    workspace.ask_approval(draft)
                });
                match sent {
                    Ok((_, change)) => {
                        let changes = change.into_iter().collect();
                        let words = text("approval.sent");
                        offer_setup_undo(&workspace, words, changes, window, cx);
                        // An error means the window closed.
                        _ = shell.update(cx, Self::finish_command);
                        true
                    }
                    Err(problem) => {
                        form.update(cx, |form, cx| form.refuse(problem, window, cx));
                        false
                    }
                }
            }),
        }
        .open(window, cx);
    }

    pub(crate) fn answer_approval(
        &mut self,
        id: ApprovalId,
        is_yes: bool,
        reason: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.answer_approval(id, is_yes, reason)
        });
        let words = text(if is_yes {
            "approval.you_approved"
        } else {
            "approval.you_declined"
        });
        let changes = change.into_iter().collect();
        offer_setup_undo(&self.workspace, words, changes, window, cx);
    }

    pub(crate) fn withdraw_approval(
        &mut self,
        id: ApprovalId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.withdraw_approval(id)
        });
        let changes = change.into_iter().collect();
        let words = text("approval.you_withdrew");
        offer_setup_undo(&self.workspace, words, changes, window, cx);
    }
}
