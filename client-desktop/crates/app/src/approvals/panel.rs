//! One request in the right panel, with the buttons that answer it.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, WeakEntity, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputEvent, Textarea, TextareaState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::TaskSlip;
use inupm_domain::{Approval, ApprovalId, ApprovalState, Approver, FilePlace, Moment, Workspace};
use inupm_protocol::limits;
use inupm_ui::{
    Actor, IconTile, PersonToken, Reach, TokenSize, TypeScale, actor_name, app_tokens,
    approval_detail, approval_icon, approval_kind_label, approval_state_label, approval_tint,
    date_label, files::FileGroup, person_link, text, text_with, when_label,
};

use crate::{
    Shell,
    pages::{APPROVAL_CONTEXT, Approve, Decline, fact},
};

/// What is wrong with the reason.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flaw {
    Missing,
    Long,
}

pub struct ApprovalPanel {
    approval: ApprovalId,
    workspace: Entity<Workspace>,
    shell: WeakEntity<Shell>,
    reason: Entity<TextareaState>,
    flaw: Option<Flaw>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl Focusable for ApprovalPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ApprovalPanel {
    pub fn new(
        approval: ApprovalId,
        workspace: Entity<Workspace>,
        shell: WeakEntity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let reason = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(text("approval.reason_hint"))
        });
        let subscriptions = [
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            cx.subscribe(&reason, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.flaw = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            approval,
            workspace,
            shell,
            reason,
            flaw: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn approval(&self) -> ApprovalId {
        self.approval
    }

    pub fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Whether closing this panel would lose something typed.
    pub fn has_unsent_text(&self, cx: &App) -> bool {
        !self.reason.read(cx).value().trim().is_empty()
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.reason.update(cx, |reason, cx| {
            reason.set_placeholder(text("approval.reason_hint"), window, cx);
        });
    }

    /// Puts the keyboard where a no begins.
    pub fn focus_reason(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.reason
            .update(cx, |reason, cx| reason.focus(window, cx));
    }

    pub fn answer(&mut self, is_yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let reason = self.reason.read(cx).value();
        let flaw = if !is_yes && reason.trim().is_empty() {
            Some(Flaw::Missing)
        } else if reason.trim().chars().count() > limits::APPROVAL_REASON {
            Some(Flaw::Long)
        } else {
            None
        };
        if flaw.is_some() {
            self.flaw = flaw;
            self.focus_reason(window, cx);
            cx.notify();
            return;
        }
        self.focus.focus(window, cx);
        self.reason
            .update(cx, |field, cx| field.set_value("", window, cx));
        let (shell, id) = (self.shell.clone(), self.approval);
        // The shell reads this panel, so this update ends first.
        window.defer(cx, move |window, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.answer_approval(id, is_yes, &reason, window, cx);
            });
        });
    }

    fn answer_by_key(&mut self, is_yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let approval = data.approval(self.approval);
        if approval.is_some_and(|it| it.is_turn_of(data.me())) {
            self.answer(is_yes, window, cx);
        }
    }

    fn render_top(approval: &Approval, data: &Workspace, cx: &App) -> impl IntoElement + use<> {
        let tint = approval_tint(approval.state(), cx);
        let theme = cx.theme();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(IconTile::new(
                        Icon::new(approval_icon(approval.kind)),
                        app_tokens(cx).pastel(5),
                        3.,
                    ))
                    .child(
                        div()
                            .id("approval-state")
                            .test_support()
                            .role(Role::Status)
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(tint.fill)
                            .type_meta()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tint.ink)
                            .child(approval_state_label(approval, data)),
                    ),
            )
            .child(
                div()
                    .type_title()
                    .child(SharedString::from(&approval.title)),
            )
            .when(!approval.note.is_empty(), |top| {
                top.child(
                    div()
                        .type_message()
                        .text_color(theme.foreground)
                        .child(SharedString::from(&approval.note)),
                )
            })
    }

    fn render_facts(approval: &Approval, data: &Workspace, cx: &App) -> impl IntoElement + use<> {
        let by = Actor::of(approval.by, data);
        let who = if approval.by == data.me() {
            text("approval.asked_by_you")
        } else {
            let name = actor_name(approval.by, data);
            text_with("approval.asked_by", "name", &name)
        };
        let at = when_label(approval.at, data.now());
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .type_row()
                    .children(by.map(|by| {
                        let face = by.token(TokenSize::Large);
                        by.link("asked-by", Reach::Keyboard, face, cx)
                    }))
                    .child(
                        div().min_w_0().child(div().truncate().child(who)).child(
                            div()
                                .type_meta()
                                .tabular()
                                .text_color(cx.theme().muted_foreground)
                                .child(at),
                        ),
                    ),
            )
            .child(fact(
                text("approval.kind"),
                approval_kind_label(approval.kind),
                cx,
            ))
            .children(approval_detail(approval.kind, data).map(|detail| {
                let label = match approval.kind {
                    inupm_domain::ApprovalKind::Leave { .. } => "approval.when",
                    _ => "approval.amount",
                };
                fact(text(label), div().tabular().child(detail), cx)
            }))
            .children(Self::render_deadlines(approval, data, cx))
    }

    /// For a leave: what is due meanwhile and needs this person.
    fn render_deadlines(approval: &Approval, data: &Workspace, cx: &App) -> Option<AnyElement> {
        let near = data.deadlines_near(approval).into_iter();
        let rows = near.filter_map(|project| {
            let day = Moment::new(project.facts.deadline?, 12, 0);
            Some(format!(
                "{} · {}",
                project.name,
                date_label(day, data.now())
            ))
        });
        let rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            return None;
        }
        let rows = rows.into_iter().map(|row| div().truncate().child(row));
        let value = v_flex()
            .id("approval-deadlines")
            .test_support()
            .tabular()
            .text_color(cx.theme().warning)
            .children(rows);
        Some(fact(text("approval.deadlines_near"), value, cx).into_any_element())
    }

    fn render_task(&self, approval: &Approval, data: &Workspace) -> Option<AnyElement> {
        let task = data.task(approval.task?)?;
        let shell = self.shell.clone();
        let slip =
            TaskSlip::new(task, data.member(task.owner), data).on_open(move |task, window, cx| {
                let shell = shell.clone();
                window.defer(cx, move |window, cx| {
                    // An error means the window closed.
                    _ = shell.update(cx, |shell, cx| shell.visit_task(task, window, cx));
                });
            });
        let section = v_flex()
            .gap_3()
            .child(title(text("approval.about_task")))
            .child(slip);
        Some(section.into_any_element())
    }

    fn render_files(&self, approval: &Approval) -> Option<impl IntoElement + use<>> {
        if approval.files.is_empty() {
            return None;
        }
        let shell = self.shell.clone();
        let files = FileGroup::new(
            &self.workspace,
            FilePlace::Approval(approval.id),
            &approval.files,
            move |place, file, window, cx| {
                let shell = shell.clone();
                window.defer(cx, move |window, cx| {
                    // An error means the window closed.
                    _ = shell.update(cx, |shell, cx| {
                        shell.show_picture(place, file, window, cx);
                    });
                });
            },
        );
        let section = v_flex()
            .id("approval-files")
            .test_support()
            .gap_3()
            .child(title(text("files.title")))
            .child(files);
        Some(section)
    }

    fn render_answers(approval: &Approval, data: &Workspace, cx: &App) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let rows: Vec<_> = approval
            .approvers
            .iter()
            .filter_map(|approver| render_answer(approver, approval, data, cx))
            .collect();
        let order = (approval.approvers.len() > 1).then(|| {
            text(if approval.is_in_order {
                "approval.in_order_mark"
            } else {
                "approval.at_once"
            })
        });
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(title(text("approval.approvers")))
                    .children(order.map(|order| div().type_meta().text_color(muted).child(order))),
            )
            .child(v_flex().gap_4().children(rows))
    }

    fn render_reply(&self, approval: &Approval, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let by = Actor::of(approval.by, data);
        let name = by.map_or_default(|by| by.short_name());
        let theme = cx.theme();
        v_flex()
            .id("approval-reply")
            .flex_none()
            .px_6()
            .pt_4()
            .pb_6()
            .gap_3()
            .border_t_1()
            .border_color(theme.border)
            .child(Textarea::new(&self.reason).aria_label(text("approval.reason")))
            .when_some(self.flaw, |reply, flaw| {
                let words = match flaw {
                    Flaw::Missing => text_with("approval.reason_missing", "name", &name),
                    Flaw::Long => text("approval.reason_long"),
                };
                reply.child(
                    div()
                        .id("approval-reason-missing")
                        .test_support()
                        .role(Role::Alert)
                        .type_meta()
                        .text_color(theme.danger)
                        .child(words),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("decline-approval")
                            .outline()
                            .large()
                            .border_color(theme.border)
                            .label(text("approval.decline"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.answer(false, window, cx);
                            })),
                    )
                    .child(
                        Button::new("approve-approval")
                            .primary()
                            .large()
                            .label(text("approval.approve"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.answer(true, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// Somebody else ended the request, or took back the yes before this person,
    /// while they wrote. Their words stay until they remove them.
    fn render_unsent(&self, cx: &App) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .id("approval-unsent")
            .flex_none()
            .px_6()
            .pt_4()
            .pb_6()
            .gap_3()
            .border_t_1()
            .border_color(theme.border)
            .child(Textarea::new(&self.reason).aria_label(text("approval.reason")))
            .child(
                div()
                    .id("approval-reason-unsent")
                    .test_support()
                    .role(Role::Status)
                    .type_meta()
                    .text_color(theme.muted_foreground)
                    .child(text("approval.reason_unsent")),
            )
            .into_any_element()
    }

    fn render_withdraw(&self, cx: &mut Context<Self>) -> AnyElement {
        let (shell, id) = (self.shell.clone(), self.approval);
        h_flex()
            .child(
                Button::new("withdraw-approval")
                    .ghost()
                    .ml(rems(-0.625))
                    .px(rems(0.625))
                    .text_color(cx.theme().muted_foreground)
                    .icon(AppIcon::Undo2)
                    .label(text("approval.withdraw"))
                    .on_click(move |_, window, cx| {
                        let shell = shell.clone();
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = shell.update(cx, |shell, cx| {
                                shell.withdraw_approval(id, window, cx);
                            });
                        });
                    }),
            )
            .into_any_element()
    }
}

fn title(words: SharedString) -> impl IntoElement {
    div()
        .type_row()
        .font_weight(FontWeight::SEMIBOLD)
        .child(words)
}

fn render_answer(
    approver: &Approver,
    approval: &Approval,
    data: &Workspace,
    cx: &App,
) -> Option<AnyElement> {
    let member = data.member(approver.member)?;
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let (words, ink) = match &approver.answer {
        Some(answer) if answer.is_yes => ("approval.answer_yes", theme.success),
        Some(_) => ("approval.answer_no", theme.danger),
        None if approval.is_turn_of(approver.member) => ("approval.answer_waits", theme.warning),
        None if approval.state() == ApprovalState::Waiting => ("approval.answer_next", muted),
        None => ("approval.answer_unneeded", muted),
    };
    let answer = approver.answer.as_ref();
    let at = answer.map(|answer| when_label(answer.at, data.now()));
    let reason = answer.filter(|answer| !answer.reason.is_empty());
    let row = h_flex()
        .id(("approver", approver.member.0))
        .test_support()
        .items_start()
        .gap_3()
        .type_row()
        .child(person_link(
            ("approver-face", member.id.0),
            member,
            Reach::Keyboard,
            PersonToken::new(member),
            cx,
        ))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(SharedString::from(&member.name)),
                        )
                        .children(at.map(|at| {
                            div()
                                .flex_none()
                                .type_meta()
                                .tabular()
                                .text_color(muted)
                                .child(at)
                        })),
                )
                .child(
                    div()
                        .type_meta()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(text(words)),
                )
                .children(
                    reason.map(|answer| div().pt_1().child(SharedString::from(&answer.reason))),
                ),
        );
    Some(row.into_any_element())
}

impl Render for ApprovalPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = v_flex()
            .id("approval-panel")
            .track_focus(&self.focus)
            .key_context(APPROVAL_CONTEXT)
            .on_action(cx.listener(|this, _: &Approve, window, cx| {
                this.answer_by_key(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Decline, window, cx| {
                this.answer_by_key(false, window, cx);
            }))
            .size_full();
        let data = self.workspace.read(cx);
        let Some(approval) = data.approval(self.approval).cloned() else {
            return root;
        };
        let me = data.me();
        let can_withdraw = data.can_withdraw(&approval);
        let body = v_flex()
            .px_6()
            .pb_6()
            .gap_6()
            .child(Self::render_top(&approval, data, cx))
            .child(Self::render_facts(&approval, data, cx))
            .children(self.render_files(&approval))
            .children(self.render_task(&approval, data))
            .child(Self::render_answers(&approval, data, cx))
            .children(can_withdraw.then(|| self.render_withdraw(cx)));
        let is_writing =
            self.has_unsent_text(cx) || self.reason.focus_handle(cx).is_focused(window);
        let reply = if approval.is_turn_of(me) {
            Some(self.render_reply(&approval, cx))
        } else {
            is_writing.then(|| self.render_unsent(cx))
        };
        root.child(
            div()
                .id("approval-details")
                .test_support()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(body),
        )
        .children(reply)
    }
}
