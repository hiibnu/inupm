//! The form that says how a goal goes.

use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    component::{
        ActiveTheme, h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{Amount, Goal, GoalId, GoalStatus, KeyResult, Measure, ResultId, Workspace};
use inupm_protocol::limits;
use inupm_ui::{
    TypeScale, decimal_mark, goal_status_icon, goal_status_label, switch_option, text, text_with,
};

use super::{closed, complaint, end_at, form::follow_field, full_note};

struct Value {
    id: ResultId,
    title: SharedString,
    /// What it should become, such as "dari 12 gudang".
    aim: SharedString,
    /// Where the result stands, as the field last followed it.
    now: String,
    field: Entity<InputState>,
    _typed: Subscription,
}

/// What the form says of a result that is a number.
fn words_of(goal: &Goal, result: &KeyResult) -> Option<(String, SharedString)> {
    let Measure::Number { from, to, unit } = &result.measure else {
        return None;
    };
    let now = goal.value(result)?.label(decimal_mark());
    let key = if to < from {
        "goal.falls_to"
    } else {
        "goal.out_of"
    };
    let aim = text_with(key, "to", &to.label(decimal_mark()));
    let aim = format!("{aim} {unit}");
    Some((now, aim.trim_end().to_owned().into()))
}

fn status_of(goal: &Goal) -> GoalStatus {
    goal.status().unwrap_or(GoalStatus::OnTrack)
}

/// What someone says about a goal.
pub struct News {
    pub status: GoalStatus,
    pub note: SharedString,
    pub values: Vec<(ResultId, Amount)>,
}

pub struct CheckInForm {
    workspace: Entity<Workspace>,
    goal: GoalId,
    status: GoalStatus,
    /// What the last check-in says, as the choice last followed it.
    known_status: GoalStatus,
    values: Vec<Value>,
    note: Entity<TextareaState>,
    /// The first value that cannot be read.
    unclear: Option<ResultId>,
    _subscriptions: [Subscription; 2],
}

impl CheckInForm {
    pub fn new(
        workspace: Entity<Workspace>,
        goal: &Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(text("goal.note_hint"))
        });
        let subscriptions = [
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
            end_at(&note, limits::CHECK_IN_NOTE, window, cx),
        ];
        let mut this = Self {
            workspace,
            goal: goal.id,
            status: status_of(goal),
            known_status: status_of(goal),
            values: Vec::new(),
            note,
            unclear: None,
            _subscriptions: subscriptions,
        };
        this.take_over(goal, window, cx);
        this
    }

    /// Shows what others said meanwhile, so that saving does not put it back.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(goal) = self.workspace.read(cx).goal(self.goal).cloned() {
            self.take_over(&goal, window, cx);
        }
    }

    /// What this person typed or chose stays.
    fn take_over(&mut self, goal: &Goal, window: &mut Window, cx: &mut Context<Self>) {
        let status = status_of(goal);
        if self.status == self.known_status {
            (self.status, self.known_status) = (status, status);
        }
        let mut old = std::mem::take(&mut self.values);
        for result in &goal.plan.results {
            let Some((now, aim)) = words_of(goal, result) else {
                continue;
            };
            let title = (&result.title).into();
            if let Some(ix) = old.iter().position(|it| it.id == result.id) {
                let mut value = old.swap_remove(ix);
                follow_field(&value.field, &mut value.now, &now, window, cx);
                (value.title, value.aim) = (title, aim);
                self.values.push(value);
                continue;
            }
            let field = cx.new(|cx| InputState::new(window, cx).default_value(now.clone()));
            let typed = cx.subscribe(&field, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.unclear = None;
                    cx.notify();
                }
            });
            self.values.push(Value {
                id: result.id,
                title,
                aim,
                now,
                field,
                _typed: typed,
            });
        }
    }

    /// The goal took nothing, and the form says why.
    pub fn refuse(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.note.update(cx, |note, cx| note.focus(window, cx));
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.values.first() {
            Some(value) => value.field.update(cx, |it, cx| it.focus(window, cx)),
            None => self.note.update(cx, |note, cx| note.focus(window, cx)),
        }
    }

    /// What was said. A number that cannot be read is pointed out instead.
    pub fn news(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<News> {
        let mut values = Vec::with_capacity(self.values.len());
        for value in &self.values {
            let typed = value.field.read(cx).value();
            let Some(amount) = Amount::parse(&typed, decimal_mark()) else {
                self.unclear = Some(value.id);
                value.field.update(cx, |field, cx| field.focus(window, cx));
                cx.notify();
                return None;
            };
            values.push((value.id, amount));
        }
        Some(News {
            status: self.status,
            note: self.note.read(cx).value(),
            values,
        })
    }

    fn render_value(&self, value: &Value, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .gap_3()
                    .type_row()
                    .child(div().flex_1().min_w_0().child(value.title.clone()))
                    .child(
                        Input::new(&value.field)
                            .aria_label(value.title.clone())
                            .w(rems(6.)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .min_w(rems(6.5))
                            .max_w(relative(0.4))
                            .type_meta()
                            .text_color(theme.muted_foreground)
                            .child(value.aim.clone()),
                    ),
            )
            .when(self.unclear == Some(value.id), |row| {
                row.child(
                    div()
                        .id("value-problem")
                        .test_support()
                        .role(Role::Alert)
                        .type_meta()
                        .text_color(theme.danger)
                        .child(text("goal.value_unclear")),
                )
            })
    }
}

impl Render for CheckInForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ids = ["say-on-track", "say-at-risk", "say-behind"];
        let options = ids.into_iter().zip(GoalStatus::ALL).map(|(id, status)| {
            switch_option(
                id,
                goal_status_label(Some(status)),
                goal_status_icon(Some(status)),
                self.status == status,
                true,
                cx,
                cx.listener(move |this, _, _, cx| {
                    this.status = status;
                    cx.notify();
                }),
            )
        });
        let options: Vec<_> = options.collect();
        let values = self.values.iter();
        let values: Vec<_> = values.map(|value| self.render_value(value, cx)).collect();
        let note = self.note.read(cx).value();
        let closed = closed(Some(self.goal), self.workspace.read(cx));
        v_flex()
            .id("check-in-form")
            .pt_2()
            .gap_5()
            .children(closed.map(|words| complaint(words, cx)))
            .child(
                h_flex().child(
                    h_flex()
                        .id("goal-status")
                        .role(Role::TabList)
                        .aria_label(text("goal.how_goes"))
                        .p(rems(0.1875))
                        .gap(rems(0.1875))
                        .rounded(rems(0.8125))
                        .bg(cx.theme().tab_bar_segmented)
                        .children(options),
                ),
            )
            .when(!values.is_empty(), |form| {
                form.child(v_flex().gap_3().children(values))
            })
            .child(
                v_flex()
                    .gap_1p5()
                    .child(Textarea::new(&self.note).aria_label(text("goal.note")))
                    .children(full_note(&note, limits::CHECK_IN_NOTE, cx)),
            )
    }
}
