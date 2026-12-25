//! The form that writes a goal down, or changes it.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputState},
        menu::DropdownMenu,
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Amount, GoalPlan, GoalProblem, KeyResult, MOST_RESULTS, Measure, MemberId, ProjectId, Quarter,
    ResultId, TaskId, Workspace,
};
use inupm_ui::{TypeScale, choose, decimal_mark, people, text};

use super::quarter_stepper;

/// One result while it is written.
struct Line {
    id: ResultId,
    title: Entity<InputState>,
    from: Entity<InputState>,
    to: Entity<InputState>,
    unit: Entity<InputState>,
    counts_tasks: bool,
}

impl Line {
    fn new(result: Option<&KeyResult>, window: &mut Window, cx: &mut App) -> Self {
        let mut field = |hint: &str, value: String| {
            let hint = text(hint);
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let title = result.map_or_default(|result| result.title.to_string());
        let (from, to, unit) = match result.map(|result| &result.measure) {
            Some(Measure::Number { from, to, unit }) => (
                from.label(decimal_mark()),
                to.label(decimal_mark()),
                unit.to_string(),
            ),
            _ => ("0".to_owned(), String::new(), String::new()),
        };
        Self {
            id: result.map_or(ResultId::NEW, |result| result.id),
            title: field("goal.result_hint", title),
            from: field("goal.from", from),
            to: field("goal.to_hint", to),
            unit: field("goal.unit_hint", unit),
            counts_tasks: matches!(result.map(|it| &it.measure), Some(Measure::Tasks)),
        }
    }

    fn is_blank(&self, cx: &App) -> bool {
        let fields = [&self.title, &self.to];
        let mut fields = fields.into_iter().map(|field| field.read(cx).value());
        fields.all(|typed| typed.trim().is_empty())
    }

    /// Numbers that cannot be read go nowhere, which the rules refuse.
    fn result(&self, cx: &App) -> KeyResult {
        let number =
            |field: &Entity<InputState>| Amount::parse(&field.read(cx).value(), decimal_mark());
        let measure = if self.counts_tasks {
            Measure::Tasks
        } else {
            let zero = Amount::whole(0);
            let (from, to) = number(&self.from)
                .zip(number(&self.to))
                .unwrap_or((zero, zero));
            let unit = self.unit.read(cx).value().trim().into();
            Measure::Number { from, to, unit }
        };
        KeyResult {
            id: self.id,
            title: self.title.read(cx).value().into(),
            measure,
        }
    }
}

pub struct GoalForm {
    workspace: Entity<Workspace>,
    title: Entity<InputState>,
    owner: MemberId,
    quarter: Quarter,
    lines: Vec<Line>,
    projects: Vec<ProjectId>,
    /// Linked in the panel, and kept as they are.
    tasks: Vec<TaskId>,
    problem: Option<GoalProblem>,
}

impl GoalForm {
    pub fn new(
        workspace: Entity<Workspace>,
        quarter: Quarter,
        plan: Option<GoalPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let plan = plan.unwrap_or_else(|| GoalPlan {
            title: "".into(),
            owner: workspace.read(cx).me(),
            quarter,
            results: Vec::new(),
            projects: Vec::new(),
            tasks: Vec::new(),
        });
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("goal.what"))
                .default_value(plan.title.to_string())
        });
        let results = plan.results.iter();
        let mut lines: Vec<_> = results.map(|it| Line::new(Some(it), window, cx)).collect();
        if lines.is_empty() {
            lines.push(Line::new(None, window, cx));
        }
        Self {
            workspace,
            title,
            owner: plan.owner,
            quarter: plan.quarter,
            lines,
            projects: plan.projects,
            tasks: plan.tasks,
            problem: None,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |title, cx| title.focus(window, cx));
    }

    pub fn plan(&mut self, cx: &mut Context<Self>) -> GoalPlan {
        // An empty line that was never used is no mistake.
        if self.lines.len() > 1 {
            self.lines.retain(|line| !line.is_blank(cx));
        }
        let lines = self.lines.iter().filter(|line| !line.is_blank(cx));
        GoalPlan {
            title: self.title.read(cx).value().into(),
            owner: self.owner,
            quarter: self.quarter,
            results: lines.map(|line| line.result(cx)).collect(),
            projects: self.projects.clone(),
            tasks: self.tasks.clone(),
        }
    }

    /// Says what is missing and goes there.
    pub fn refuse(&mut self, problem: GoalProblem, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        if self.lines.is_empty() {
            self.lines.push(Line::new(None, window, cx));
        }
        match problem {
            GoalProblem::NoTitle | GoalProblem::LongTitle => self.focus(window, cx),
            GoalProblem::NoResult => self.focus_line(0, window, cx),
            GoalProblem::UnclearResult(ix) => self.focus_line(ix, window, cx),
        }
        cx.notify();
    }

    /// Goes to the first field of a result that is empty, or to its name.
    fn focus_line(&self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.lines.get(ix) else {
            return;
        };
        let has_name = !line.title.read(cx).value().trim().is_empty();
        let field = if has_name && !line.counts_tasks {
            &line.to
        } else {
            &line.title
        };
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    fn add_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lines.push(Line::new(None, window, cx));
        self.focus_line(self.lines.len() - 1, window, cx);
        cx.notify();
    }

    fn render_owner(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let choices = people(data);
        let value = data.member(self.owner);
        let value = value.map_or_default(|owner| SharedString::from(&owner.name));
        let (current, form) = (self.owner, cx.weak_entity());
        let muted = cx.theme().muted_foreground;
        let label = text("goal.owner");
        let button = Button::new("goal-owner")
            .ghost()
            .accessibility_label(format!("{label}: {value}"))
            .child(
                h_flex()
                    .gap_2()
                    .child(value)
                    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted)),
            )
            .dropdown_menu(move |menu, _, _| {
                let form = form.clone();
                choose(menu, &choices, current, move |owner, _, cx| {
                    // An error means the dialog closed.
                    _ = form.update(cx, |form, cx| {
                        form.owner = owner;
                        cx.notify();
                    });
                })
            });
        line(AppIcon::UserRound, label, button, cx)
    }

    fn render_line(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let result = &self.lines[ix];
        let muted = cx.theme().muted_foreground;
        let is_wrong = self.problem == Some(GoalProblem::UnclearResult(ix))
            || (ix == 0 && self.problem == Some(GoalProblem::NoResult));
        let number = |field: &Entity<InputState>, label: &str| {
            Input::new(field).aria_label(text(label)).w(rems(5.5))
        };
        let numbers = (!result.counts_tasks).then(|| {
            h_flex()
                .gap_2()
                .type_row()
                .child(number(&result.from, "goal.from"))
                .child(div().text_color(muted).child(text("goal.until")))
                .child(number(&result.to, "goal.to"))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&result.unit).aria_label(text("goal.unit"))),
                )
        });
        let count = Switch::new(("result-counts-tasks", ix))
            .checked(result.counts_tasks)
            .accessibility_label(text("goal.by_tasks"))
            .on_change(cx.listener(move |this, is_on: &bool, _, cx| {
                this.lines[ix].counts_tasks = *is_on;
                cx.notify();
            }));
        let remove = Button::new(("remove-result", ix))
            .ghost()
            .size(rems(2.))
            .icon(IconName::Close)
            .accessibility_label(text("goal.remove_result"))
            .tooltip(text("goal.remove_result"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.lines.remove(ix);
                this.problem = None;
                this.focus_line(ix.min(this.lines.len() - 1), window, cx);
                cx.notify();
            }));
        v_flex()
            .id(("goal-result", ix))
            .gap_2p5()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&result.title).aria_label(text("goal.result"))),
                    )
                    .when(self.lines.len() > 1, |row| row.child(remove)),
            )
            .children(numbers)
            .child(
                h_flex()
                    .gap_3()
                    .type_meta()
                    .text_color(muted)
                    .child(count)
                    .child(text("goal.by_tasks")),
            )
            .when(is_wrong, |row| {
                row.child(complaint("goal.result_unclear", cx))
            })
            .into_any_element()
    }

    fn render_projects(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let projects = data.projects().into_iter();
        // Nobody else could see what a private project adds.
        let projects: Vec<_> = projects
            .filter(|project| !project.is_private())
            .map(|project| (project.id, SharedString::from(&project.name)))
            .collect();
        let boxes = projects.into_iter().map(|(id, name)| {
            Checkbox::new(("goal-project", id.0))
                .label(name)
                .checked(self.projects.contains(&id))
                .on_change(cx.listener(move |this, is_on: &bool, _, cx| {
                    this.projects.retain(|other| *other != id);
                    if *is_on {
                        this.projects.push(id);
                    }
                    cx.notify();
                }))
        });
        v_flex()
            .gap_3()
            .child(caption("goal.projects", cx))
            .child(h_flex().flex_wrap().gap_x_5().gap_y_2().children(boxes))
    }
}

fn caption(words: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .type_meta()
        .text_color(cx.theme().muted_foreground)
        .child(text(words))
}

fn complaint(words: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .id("goal-problem")
        .test_support()
        .role(Role::Alert)
        .type_meta()
        .text_color(cx.theme().danger)
        .child(text(words))
}

fn line<V: IntoElement>(
    icon: AppIcon,
    label: SharedString,
    value: V,
    cx: &App,
) -> impl IntoElement + use<V> {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_h(rems(2.75))
        .gap_3()
        .type_row()
        .child(Icon::new(icon).small().text_color(muted))
        .child(div().flex_none().w(rems(6.)).text_color(muted).child(label))
        .child(value)
}

impl Render for GoalForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = match self.problem {
            Some(GoalProblem::NoTitle) => Some("goal.what_missing"),
            Some(GoalProblem::LongTitle) => Some("goal.what_long"),
            _ => None,
        };
        let form = cx.weak_entity();
        let quarter = quarter_stepper(self.quarter, move |quarter, _, cx| {
            // An error means the dialog closed.
            _ = form.update(cx, |form, cx| {
                form.quarter = quarter;
                cx.notify();
            });
        });
        let lines: Vec<_> = (0..self.lines.len())
            .map(|ix| self.render_line(ix, cx))
            .collect();
        let can_add = lines.len() < MOST_RESULTS;
        let add = Button::new("add-result")
            .ghost()
            .ml(rems(-0.625))
            .px(rems(0.625))
            .text_color(cx.theme().muted_foreground)
            .icon(IconName::Plus)
            .label(text("goal.add_result"))
            .on_click(cx.listener(|this, _, window, cx| this.add_line(window, cx)));
        v_flex()
            .id("goal-form")
            .pt_2()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Input::new(&self.title)
                            .large()
                            .aria_label(text("goal.what")),
                    )
                    .children(problem.map(|words| complaint(words, cx))),
            )
            .child(v_flex().child(self.render_owner(cx)).child(line(
                AppIcon::Calendar,
                text("goal.quarter"),
                quarter,
                cx,
            )))
            .child(
                v_flex()
                    .gap_4()
                    .child(caption("goal.results", cx))
                    .children(lines)
                    .when(can_add, |results| results.child(h_flex().child(add))),
            )
            .child(self.render_projects(cx))
    }
}
