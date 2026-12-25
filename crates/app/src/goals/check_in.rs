//! The form that says how a goal goes.

use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::{
        ActiveTheme, h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{Amount, Goal, GoalStatus, Measure, ResultId};
use inupm_ui::{
    TypeScale, decimal_mark, goal_status_icon, goal_status_label, switch_option, text, text_with,
};

struct Value {
    id: ResultId,
    title: SharedString,
    /// What it should become, such as "dari 12 gudang".
    aim: SharedString,
    field: Entity<InputState>,
}

/// What someone says about a goal.
pub struct News {
    pub status: GoalStatus,
    pub note: SharedString,
    pub values: Vec<(ResultId, Amount)>,
}

pub struct CheckInForm {
    status: GoalStatus,
    values: Vec<Value>,
    note: Entity<TextareaState>,
    /// The first value that cannot be read.
    unclear: Option<ResultId>,
}

impl CheckInForm {
    pub fn new(goal: &Goal, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let results = goal.plan.results.iter();
        let values = results.filter_map(|result| {
            let Measure::Number { from, to, unit } = &result.measure else {
                return None;
            };
            let now = goal.value(result)?.label(decimal_mark());
            let field = cx.new(|cx| InputState::new(window, cx).default_value(now));
            let aim = text_with(
                if to < from {
                    "goal.falls_to"
                } else {
                    "goal.out_of"
                },
                "to",
                &to.label(decimal_mark()),
            );
            Some(Value {
                id: result.id,
                title: (&result.title).into(),
                aim: format!("{aim} {unit}").trim_end().to_owned().into(),
                field,
            })
        });
        let values = values.collect();
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(text("goal.note_hint"))
        });
        Self {
            status: goal.status().unwrap_or(GoalStatus::OnTrack),
            values,
            note,
            unclear: None,
        }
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
        v_flex()
            .id("check-in-form")
            .pt_2()
            .gap_5()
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
            .child(Textarea::new(&self.note).aria_label(text("goal.note")))
    }
}
