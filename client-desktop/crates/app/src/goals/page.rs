//! The goals of one quarter, each with its results.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{Goal, GoalId, KeyResult, Member, Quarter, Workspace};
use inupm_ui::{
    Chosen, Elevation, Marks, PersonToken, ProgressLine, Returns, Sight, StartRing, TokenSize,
    TypeScale, app_tokens, goal_status_label, goal_status_mark, quarter_label, result_label, text,
    text_with, when_label,
};

use super::quarter_stepper;
use crate::pages::{
    self, CheckIn, DeleteEntry, EditEntry, GOALS_CONTEXT, NewEntry, NextQuarter, OpenEntry,
    PeekEntry, PreviousQuarter, SelectNext, SelectPrevious,
};
use crate::reveal::keep_in_sight;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalsEvent {
    /// Show the goal. `focus` moves the keyboard there too.
    Open {
        goal: GoalId,
        focus: bool,
    },
    /// Show the goal, or hide it when it is already shown.
    Peek(GoalId),
    /// The selection moved. An open panel should follow.
    Selected(GoalId),
    /// Another quarter is on the page.
    Turned,
    New(Quarter),
    Edit(GoalId),
    CheckIn(GoalId),
    Delete(GoalId),
}

pub struct GoalsView {
    workspace: Entity<Workspace>,
    quarter: Quarter,
    goals: Vec<GoalId>,
    selected: Option<GoalId>,
    scroll: ScrollHandle,
    marks: Marks,
    /// The selection moved by key and may be out of sight.
    wants_sight: Rc<Cell<bool>>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<GoalsEvent> for GoalsView {}

impl Focusable for GoalsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Returns for GoalsView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        self.marks
            .sight(&self.scroll, self.goals.iter().map(|id| id.0))
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        self.marks
            .return_to(sights, self.goals.iter().map(|id| id.0));
        cx.notify();
    }

    /// The current quarter is not a choice, because it goes on with the time.
    fn chosen(&self, cx: &App) -> Chosen {
        let mut chosen = Chosen::default();
        let Quarter { year, number } = self.quarter;
        if self.quarter != Quarter::of(self.workspace.read(cx).now()) {
            chosen.add("quarter", format!("{year}-{number}"));
        }
        chosen
    }

    fn choose_again(&mut self, chosen: &Chosen, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(quarter) = chosen.get("quarter").and_then(read_quarter) {
            self.quarter = quarter;
            self.arrange(cx);
        }
    }
}

fn read_quarter(code: &str) -> Option<Quarter> {
    let (year, number) = code.split_once('-')?;
    let quarter = Quarter {
        year: year.parse().ok()?,
        number: number.parse().ok()?,
    };
    let is_fine = quarter.year < 10_000 && (1..=4).contains(&quarter.number);
    is_fine.then_some(quarter)
}

impl GoalsView {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| this.arrange(cx));
        let quarter = Quarter::of(workspace.read(cx).now());
        let mut this = Self {
            workspace,
            quarter,
            goals: Vec::new(),
            selected: None,
            scroll: ScrollHandle::new(),
            marks: Marks::default(),
            wants_sight: Rc::default(),
            focus: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
        };
        this.arrange(cx);
        this
    }

    pub fn quarter(&self) -> Quarter {
        self.quarter
    }

    pub fn shown(&self) -> &[GoalId] {
        &self.goals
    }

    pub fn selected(&self) -> Option<GoalId> {
        self.selected
    }

    /// Selects a goal, in whichever quarter it is.
    pub fn show(&mut self, id: GoalId, cx: &mut Context<Self>) {
        if let Some(goal) = self.workspace.read(cx).goal(id) {
            self.quarter = goal.plan.quarter;
            self.selected = Some(id);
            self.marks.forget();
            self.arrange(cx);
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let now: Vec<_> = data.goals(self.quarter).map(|goal| goal.id).collect();
        self.selected = self.selected.and_then(|id| {
            if now.contains(&id) {
                Some(id)
            } else {
                pages::heir(&self.goals, &now, id)
            }
        });
        self.goals = now;
        cx.notify();
    }

    fn turn_to(&mut self, quarter: Quarter, cx: &mut Context<Self>) {
        self.quarter = quarter;
        self.selected = None;
        self.goals.clear();
        self.arrange(cx);
        cx.emit(GoalsEvent::Turned);
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.wants_sight.set(true);
        if let Some(id) = pages::neighbour(&self.goals, self.selected, forward) {
            self.selected = Some(id);
            cx.emit(GoalsEvent::Selected(id));
            cx.notify();
        }
    }

    /// Selects the first one, which has the outline while nothing is selected. A
    /// key that cannot be missed asks for a selection instead.
    fn take_start(&mut self, window: &Window) {
        if self.focus.is_focused(window) {
            self.selected = self.selected.or_else(|| self.goals.first().copied());
        }
    }

    /// Sends what a key asks for to the selected goal. A focused button keeps
    /// its keys.
    fn tell(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        event: impl FnOnce(GoalId) -> GoalsEvent,
    ) {
        match self.selected.filter(|_| self.focus.is_focused(window)) {
            Some(id) => cx.emit(event(id)),
            None => cx.propagate(),
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = cx.weak_entity();
        let turn = move |quarter, _: &mut Window, cx: &mut App| {
            // An error means the page closed.
            _ = page.update(cx, |page, cx| page.turn_to(quarter, cx));
        };
        let below = match self.goals.len() {
            0 => text("goal.none"),
            1 => text("goal.one"),
            count => text_with("goal.count", "count", &count.to_string()),
        };
        let tint = app_tokens(cx).pastel(3);
        let quarter = self.quarter;
        let may_make = self.workspace.read(cx).can_set_goals();
        pages::header(AppIcon::Target, tint, text("goal.title"), below, cx)
            .child(quarter_stepper(quarter, turn))
            .children(may_make.then(|| {
                Button::new("new-goal")
                    .primary()
                    .large()
                    .icon(IconName::Plus)
                    .label(text("goal.new"))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(GoalsEvent::New(quarter))))
            }))
    }

    fn render_goal(&self, goal: &Goal, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = goal.id;
        let is_selected = self.selected == Some(id);
        let is_start = self.selected.is_none() && self.goals.first() == Some(&id);
        let theme = cx.theme();
        let hover = theme.list_hover;
        let owner = data.member(goal.plan.owner);
        let percent = format!("{}%", data.goal_progress(goal));
        let news = goal.check_ins().next();
        let said = news.map(|news| when_label(news.at, data.now()));
        let name = owner.map(|owner| SharedString::from(&owner.name));
        let below = [name, said].into_iter().flatten();
        let below = below.collect::<Vec<_>>().join(" · ");
        let status = goal.status();
        let label = format!(
            "{}, {below}, {}, {percent}",
            goal.plan.title,
            goal_status_label(status)
        );
        let results = goal.plan.results.iter();
        let results = results.map(|result| render_result(goal, result, data, cx));
        v_flex()
            .id(("goal", id.0))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(is_selected)
            .relative()
            .w_full()
            .rounded(rems(1.))
            .bg(theme.popover)
            .raised(cx)
            .cursor_pointer()
            .when(
                is_selected,
                StatefulInteractiveElement::aria_active_descendant,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = Some(id);
                this.focus.focus(window, cx);
                cx.emit(GoalsEvent::Open {
                    goal: id,
                    focus: false,
                });
                cx.notify();
            }))
            .child(
                // Its colour is translucent, so it lies on the card.
                v_flex()
                    .p_5()
                    .gap_4()
                    .rounded(rems(1.))
                    .map(|face| {
                        if is_selected {
                            face.bg(theme.list_active)
                        } else {
                            face.hover(|style| style.bg(hover))
                        }
                    })
                    .child(render_summary(goal, owner, below, percent, cx))
                    .child(v_flex().gap_2().children(results)),
            )
            .children(is_start.then(|| StartRing::new(&self.focus, rems(1.))))
            .children(is_selected.then(|| keep_in_sight(&self.scroll, &self.wants_sight)))
            .child(self.marks.note(id.0, &self.scroll))
            .into_any_element()
    }
}

/// Whose goal it is, its name, how it stands, and how far it is.
fn render_summary(
    goal: &Goal,
    owner: Option<&Member>,
    below: String,
    percent: String,
    cx: &App,
) -> impl IntoElement + use<> {
    h_flex()
        .items_start()
        .gap_3()
        .children(owner.map(|it| PersonToken::new(it).size(TokenSize::Small)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .type_message()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(SharedString::from(&goal.plan.title)),
                )
                .child(
                    div()
                        .pt_0p5()
                        .type_meta()
                        .tabular()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(below),
                ),
        )
        .child(goal_status_mark(goal.status(), cx))
        .child(
            div()
                .flex_none()
                .min_w(rems(3.))
                .text_right()
                .type_row()
                .tabular()
                .font_weight(FontWeight::SEMIBOLD)
                .child(percent),
        )
}

fn render_result(goal: &Goal, result: &KeyResult, data: &Workspace, cx: &App) -> AnyElement {
    h_flex()
        .gap_4()
        .type_meta()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(SharedString::from(&result.title)),
        )
        .child(
            div()
                .flex_none()
                .max_w(relative(0.5))
                .truncate()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(result_label(goal, result, data)),
        )
        .child(
            div()
                .flex_none()
                .w(rems(7.))
                .child(ProgressLine::new(data.result_progress(goal, result))),
        )
        .into_any_element()
}

impl Render for GoalsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.workspace.read(cx);
        let goals = self.goals.iter().filter_map(|id| data.goal(*id));
        let goals: Vec<_> = goals.map(|goal| self.render_goal(goal, cx)).collect();
        let body = if goals.is_empty() {
            let title = text_with("goal.empty", "quarter", &quarter_label(self.quarter));
            let tint = app_tokens(cx).pastel(3);
            pages::empty(AppIcon::Target, tint, title, text("goal.empty_hint"), cx)
                .into_any_element()
        } else {
            div()
                .id("goal-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(v_flex().px_6().pt_2().pb_8().gap_4().children(goals))
                .into_any_element()
        };
        v_flex().size_full().child(self.render_header(cx)).child(
            div()
                .id("goal-list")
                .key_context(GOALS_CONTEXT)
                .track_focus(&self.focus)
                .role(Role::ListBox)
                .aria_label(text("goal.title"))
                .relative()
                .flex_1()
                .min_h_0()
                .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
                .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
                .on_action(cx.listener(|this, _: &NextQuarter, _, cx| {
                    this.turn_to(this.quarter.next(), cx);
                }))
                .on_action(cx.listener(|this, _: &PreviousQuarter, _, cx| {
                    this.turn_to(this.quarter.previous(), cx);
                }))
                .on_action(cx.listener(|this, _: &OpenEntry, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, |goal| GoalsEvent::Open { goal, focus: true });
                }))
                .on_action(cx.listener(|this, _: &PeekEntry, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, GoalsEvent::Peek);
                }))
                .on_action(cx.listener(|this, _: &EditEntry, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, GoalsEvent::Edit);
                }))
                .on_action(cx.listener(|this, _: &CheckIn, window, cx| {
                    this.take_start(window);
                    this.tell(window, cx, GoalsEvent::CheckIn);
                }))
                .on_action(cx.listener(|this, _: &DeleteEntry, window, cx| {
                    this.tell(window, cx, GoalsEvent::Delete);
                }))
                .on_action(cx.listener(|this, _: &NewEntry, _, cx| {
                    cx.emit(GoalsEvent::New(this.quarter));
                }))
                .child(body)
                .vertical_scrollbar(&self.scroll),
        )
    }
}
