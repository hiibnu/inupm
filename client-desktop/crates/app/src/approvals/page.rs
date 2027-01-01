//! What waits for the current member, what they asked for, and what they
//! answered already.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{AWAY_DAYS, Approval, ApprovalId, ApprovalState, Away, Workspace};
use inupm_ui::{
    Actor, IconTile, Marks, Returns, Sight, StartRing, TokenSize, TypeScale, app_tokens,
    approval_detail, approval_icon, approval_state_label, approval_tint, leave_days_label, text,
    text_count, text_with, when_label,
};

use crate::pages::{
    self, APPROVALS_CONTEXT, Approve, Decline, DeleteEntry, NewEntry, OpenEntry, PeekEntry,
    SelectNext, SelectPrevious,
};
use crate::reveal::keep_in_sight;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalsEvent {
    /// Show the request. `focus` moves the keyboard there too.
    Open {
        approval: ApprovalId,
        focus: bool,
    },
    /// Show the request, or hide it when it is already shown.
    Peek(ApprovalId),
    /// The selection moved. An open panel should follow.
    Selected(ApprovalId),
    New,
    Approve(ApprovalId),
    /// Show where the reason for a no is written.
    Decline(ApprovalId),
    Withdraw(ApprovalId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    ForMe,
    Mine,
    Answered,
}

pub struct ApprovalsView {
    workspace: Entity<Workspace>,
    parts: [(Part, Vec<ApprovalId>); 3],
    selected: Option<ApprovalId>,
    /// Approved by key a moment ago. Whoever answers one after the other goes
    /// on with the next.
    answered: Option<ApprovalId>,
    scroll: ScrollHandle,
    marks: Marks,
    /// The selection moved by key and may be out of sight.
    wants_sight: Rc<Cell<bool>>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<ApprovalsEvent> for ApprovalsView {}

impl Focusable for ApprovalsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Returns for ApprovalsView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        self.marks
            .sight(&self.scroll, self.shown().iter().map(|id| id.0))
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        self.marks
            .return_to(sights, self.shown().iter().map(|id| id.0));
        cx.notify();
    }
}

impl ApprovalsView {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| this.arrange(cx));
        let mut this = Self {
            workspace,
            parts: [Part::ForMe, Part::Mine, Part::Answered].map(|part| (part, Vec::new())),
            selected: None,
            answered: None,
            scroll: ScrollHandle::new(),
            marks: Marks::default(),
            wants_sight: Rc::default(),
            focus: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
        };
        this.arrange(cx);
        this
    }

    pub fn selected(&self) -> Option<ApprovalId> {
        self.selected
    }

    /// Every request on the page, from top to bottom.
    pub fn shown(&self) -> Vec<ApprovalId> {
        let parts = self.parts.iter();
        parts.flat_map(|(_, ids)| ids.iter().copied()).collect()
    }

    /// Selects a request that someone comes to see.
    pub fn show(&mut self, id: ApprovalId, cx: &mut Context<Self>) {
        if self.shown().contains(&id) {
            self.selected = Some(id);
            cx.notify();
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let before = self.shown();
        let waited = self.parts[0].1.clone();
        let data = self.workspace.read(cx);
        for (part, ids) in &mut self.parts {
            let approvals = match part {
                Part::ForMe => data.approvals_for_me(),
                Part::Mine => data.my_approvals(),
                Part::Answered => data.approvals_answered(),
            };
            *ids = approvals.into_iter().map(|approval| approval.id).collect();
        }
        let now = self.shown();
        self.selected = self.selected.and_then(|id| pages::heir(&before, &now, id));
        if let Some(id) = self.answered.take()
            && let Some(next) = pages::heir(&waited, &self.parts[0].1, id)
            && next != id
        {
            self.wants_sight.set(true);
            self.select(next, cx);
        }
        cx.notify();
    }

    fn select(&mut self, id: ApprovalId, cx: &mut Context<Self>) {
        self.selected = Some(id);
        cx.emit(ApprovalsEvent::Selected(id));
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.wants_sight.set(true);
        if let Some(id) = pages::neighbour(&self.shown(), self.selected, forward) {
            self.select(id, cx);
        }
    }

    /// Selects the first one, which has the outline while nothing is selected. A
    /// key that cannot be missed asks for a selection instead.
    fn take_start(&mut self, window: &Window) {
        if self.focus.is_focused(window) {
            self.selected = self.selected.or_else(|| self.shown().first().copied());
        }
    }

    /// Sends what a key asks for to the selected request. A focused button
    /// keeps its keys.
    fn tell(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        event: impl FnOnce(ApprovalId) -> ApprovalsEvent,
    ) {
        match self.selected.filter(|_| self.focus.is_focused(window)) {
            Some(id) => cx.emit(event(id)),
            None => cx.propagate(),
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let count = self.workspace.read(cx).approvals_for_me().len() as u64;
        let below = if count == 0 {
            text("approval.none_waiting")
        } else {
            text_count("approval.one_waiting", "approval.waiting", count)
        };
        let tint = app_tokens(cx).pastel(5);
        pages::header(AppIcon::Stamp, tint, text("approval.title"), below, cx).child(
            Button::new("new-approval")
                .primary()
                .large()
                .icon(IconName::Plus)
                .label(text("approval.new"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ApprovalsEvent::New))),
        )
    }

    fn render_part(&self, part: Part, ids: &[ApprovalId], cx: &Context<Self>) -> AnyElement {
        let title = match part {
            Part::ForMe => "approval.for_you",
            Part::Mine => "approval.yours",
            Part::Answered => "approval.answered",
        };
        let data = self.workspace.read(cx);
        let muted = cx.theme().muted_foreground;
        let rows = ids.iter().filter_map(|id| data.approval(*id));
        let rows: Vec<_> = rows.map(|it| self.render_row(it, part, cx)).collect();
        let is_calm = rows.is_empty() && part == Part::ForMe;
        v_flex()
            .gap_1()
            .child(part_title(text(title), rows.len(), cx))
            .children(rows)
            .when(is_calm, |part| {
                part.child(
                    div()
                        .px_3()
                        .type_row()
                        .text_color(muted)
                        .child(text("approval.none_waiting")),
                )
            })
            .into_any_element()
    }

    /// Who is not here soon. The requests behind it are not for everyone, so
    /// these rows open nothing.
    fn render_away(&self, away: &[Away], cx: &App) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let muted = cx.theme().muted_foreground;
        let rows = away.iter().filter_map(|it| {
            let person = Actor::of(it.member, data)?;
            let name = person.name();
            let days = leave_days_label(it.from, it.to, data.now());
            let id = format!("away-{}-{}", it.member.0, it.from);
            let row = h_flex()
                .id(SharedString::from(id))
                .test_support()
                .aria_label(format!("{name}, {days}"))
                .h(rems(2.75))
                .px_3()
                .gap_3()
                .type_row()
                .child(person.token(TokenSize::Small))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(
                    div()
                        .flex_none()
                        .type_meta()
                        .tabular()
                        .text_color(muted)
                        .child(days),
                );
            Some(row)
        });
        let rows: Vec<_> = rows.collect();
        let title = text_with("approval.away", "count", &AWAY_DAYS.to_string());
        v_flex()
            .id("away-soon")
            .test_support()
            .gap_1()
            .child(part_title(title, rows.len(), cx))
            .children(rows)
    }

    fn render_row(&self, approval: &Approval, part: Part, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = approval.id;
        let is_selected = self.selected == Some(id);
        let is_start = self.selected.is_none() && self.shown().first() == Some(&id);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        // Whoever asked is known on the own part of the page.
        let by = Actor::of(approval.by, data).filter(|_| part != Part::Mine);
        let name = by.as_ref().map(Actor::name);
        let at = when_label(approval.last_change(), data.now());
        let detail = approval_detail(approval.kind, data.now());
        let below = [name, detail, Some(at)].into_iter().flatten();
        let below = below.collect::<Vec<_>>().join(" · ");
        let state = approval_state_label(approval, data);
        // Under this heading it needs no words.
        let says_state = part != Part::ForMe || approval.state() != ApprovalState::Waiting;
        let ink = approval_tint(approval.state(), cx).ink;
        h_flex()
            .id(("approval", id.0))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(format!("{}, {below}, {state}", approval.title))
            .aria_selected(is_selected)
            .w_full()
            .relative()
            .h(rems(4.25))
            .px_3()
            .gap_3()
            .rounded(rems(0.75))
            .cursor_pointer()
            .map(|row| {
                if is_selected {
                    row.bg(theme.list_active).aria_active_descendant()
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = Some(id);
                this.focus.focus(window, cx);
                cx.emit(ApprovalsEvent::Open {
                    approval: id,
                    focus: false,
                });
                cx.notify();
            }))
            .child(IconTile::new(
                Icon::new(approval_icon(approval.kind)),
                app_tokens(cx).pastel(5),
                2.5,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .truncate()
                            .type_row()
                            .child(SharedString::from(&approval.title)),
                    )
                    .child(
                        div()
                            .truncate()
                            .type_meta()
                            .tabular()
                            .text_color(muted)
                            .child(below),
                    ),
            )
            .when(says_state, |row| {
                row.child(
                    div()
                        .flex_none()
                        .max_w(rems(14.))
                        .truncate()
                        .type_meta()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(state),
                )
            })
            .children(by.map(|by| by.token(TokenSize::Small)))
            .children(is_start.then(|| StartRing::new(&self.focus, rems(0.75))))
            .children(is_selected.then(|| keep_in_sight(&self.scroll, &self.wants_sight)))
            .child(self.marks.note(id.0, &self.scroll))
            .into_any_element()
    }
}

fn part_title(title: SharedString, count: usize, cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .h(rems(2.25))
        .px_3()
        .gap_2()
        .type_row()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(
            div()
                .type_meta()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(count.to_string()),
        )
}

impl Render for ApprovalsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.workspace.read(cx).away();
        let is_empty = away.is_empty() && self.parts.iter().all(|(_, ids)| ids.is_empty());
        let body = if is_empty {
            let tint = app_tokens(cx).pastel(5);
            let words = ["approval.empty", "approval.empty_hint"].map(text);
            let [title, hint] = words;
            pages::empty(AppIcon::Stamp, tint, title, hint, cx).into_any_element()
        } else {
            let parts = self.parts.iter();
            let parts = parts.filter(|(part, ids)| *part == Part::ForMe || !ids.is_empty());
            let parts: Vec<_> = parts
                .map(|(part, ids)| self.render_part(*part, ids, cx))
                .collect();
            div()
                .id("approval-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(
                    v_flex()
                        .px_3()
                        .pb_8()
                        .gap_6()
                        .children(parts)
                        .children((!away.is_empty()).then(|| self.render_away(&away, cx))),
                )
                .into_any_element()
        };
        v_flex().size_full().child(self.render_header(cx)).child(
            div()
                .id("approval-list")
                .key_context(APPROVALS_CONTEXT)
                .track_focus(&self.focus)
                .role(Role::ListBox)
                .aria_label(text("approval.title"))
                .relative()
                .flex_1()
                .min_h_0()
                .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
                .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
                .on_action(cx.listener(|this, _: &OpenEntry, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, |approval| ApprovalsEvent::Open {
                        approval,
                        focus: true,
                    });
                }))
                .on_action(cx.listener(|this, _: &PeekEntry, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, ApprovalsEvent::Peek);
                }))
                .on_action(cx.listener(|this, _: &Approve, window, cx| {
                    this.answered = this.selected;
                    this.tell(window, cx, ApprovalsEvent::Approve);
                }))
                .on_action(cx.listener(|this, _: &Decline, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, ApprovalsEvent::Decline);
                }))
                .on_action(cx.listener(|this, _: &DeleteEntry, window, cx| {
                    this.tell(window, cx, ApprovalsEvent::Withdraw);
                }))
                .on_action(cx.listener(|_, _: &NewEntry, _, cx| cx.emit(ApprovalsEvent::New)))
                .child(body)
                .vertical_scrollbar(&self.scroll),
        )
    }
}
