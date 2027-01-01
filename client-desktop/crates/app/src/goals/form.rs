//! The form that writes a goal down, or changes it.

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::DropdownMenu,
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_domain::{
    Amount, GoalId, GoalPlan, GoalProblem, KeyResult, MOST_RESULTS, Measure, MemberId, ProjectId,
    Quarter, ResultId, Workspace,
};
use inupm_protocol::limits;
use inupm_ui::{Choices, TypeScale, choose, decimal_mark, text};

use super::{closed, complaint, end_at, full_note, quarter_stepper};

/// What the fields of a result say.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Words {
    title: String,
    from: String,
    to: String,
    unit: String,
    counts_tasks: bool,
}

impl Words {
    fn of(result: Option<&KeyResult>) -> Self {
        let (from, to, unit) = match result.map(|result| &result.measure) {
            Some(Measure::Number { from, to, unit }) => (
                from.label(decimal_mark()),
                to.label(decimal_mark()),
                unit.to_string(),
            ),
            _ => ("0".to_owned(), String::new(), String::new()),
        };
        Self {
            title: result.map_or_default(|result| result.title.to_string()),
            from,
            to,
            unit,
            counts_tasks: matches!(result.map(|it| &it.measure), Some(Measure::Tasks)),
        }
    }
}

/// Puts what somebody else wrote into a field that this person left as it was.
/// `known` is what the field last followed. It stays once they wrote something,
/// also if others say the same for a while.
pub(super) fn follow_field(
    field: &Entity<InputState>,
    known: &mut String,
    now: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if *known != now && field.read(cx).value() == *known {
        now.clone_into(known);
        let now = now.to_owned();
        field.update(cx, |field, cx| field.set_value(now, window, cx));
    }
}

/// The same for what is chosen.
fn follow_choice<T: PartialEq + Copy>(chosen: &mut T, known: &mut T, now: T) {
    if chosen == known {
        (*chosen, *known) = (now, now);
    }
}

/// What was wrong may be right once somebody types.
fn heed(field: &Entity<InputState>, cx: &mut Context<GoalForm>) -> Subscription {
    cx.subscribe(field, |this, _, event, cx| {
        if matches!(event, InputEvent::Change) {
            this.problem = None;
            cx.notify();
        }
    })
}

/// One result while it is written.
struct Line {
    id: ResultId,
    /// Tells the lines apart on the screen, wherever they stand.
    key: usize,
    /// What the fields last followed.
    known: Words,
    title: Entity<InputState>,
    from: Entity<InputState>,
    to: Entity<InputState>,
    unit: Entity<InputState>,
    counts_tasks: bool,
    _subscriptions: [Subscription; 6],
}

impl Line {
    fn new(
        key: usize,
        result: Option<&KeyResult>,
        window: &mut Window,
        cx: &mut Context<GoalForm>,
    ) -> Self {
        let known = Words::of(result);
        let words = known.clone();
        let mut field = |hint: &str, value: String| {
            let hint = text(hint);
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let title = field("goal.result_hint", words.title);
        let from = field("goal.from", words.from);
        let to = field("goal.to_hint", words.to);
        let unit = field("goal.unit_hint", words.unit);
        let subscriptions = [
            end_at(&title, limits::GOAL_TITLE, window, cx),
            end_at(&unit, limits::GOAL_UNIT, window, cx),
            heed(&title, cx),
            heed(&from, cx),
            heed(&to, cx),
            heed(&unit, cx),
        ];
        Self {
            key,
            known,
            id: result.map_or(ResultId::NEW, |result| result.id),
            title,
            from,
            to,
            unit,
            counts_tasks: words.counts_tasks,
            _subscriptions: subscriptions,
        }
    }

    fn words(&self, cx: &App) -> Words {
        let value = |field: &Entity<InputState>| field.read(cx).value().to_string();
        Words {
            title: value(&self.title),
            from: value(&self.from),
            to: value(&self.to),
            unit: value(&self.unit),
            counts_tasks: self.counts_tasks,
        }
    }

    fn follow(&mut self, now: &KeyResult, window: &mut Window, cx: &mut App) {
        let (known, now) = (&mut self.known, Words::of(Some(now)));
        follow_field(&self.title, &mut known.title, &now.title, window, cx);
        follow_field(&self.from, &mut known.from, &now.from, window, cx);
        follow_field(&self.to, &mut known.to, &now.to, window, cx);
        follow_field(&self.unit, &mut known.unit, &now.unit, window, cx);
        follow_choice(
            &mut self.counts_tasks,
            &mut known.counts_tasks,
            now.counts_tasks,
        );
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
    /// The goal to change, as the fields last followed it, each by itself.
    known: Option<(GoalId, GoalPlan)>,
    title: Entity<InputState>,
    owner: MemberId,
    quarter: Quarter,
    lines: Vec<Line>,
    /// How many lines there ever were.
    line_count: usize,
    projects: Vec<ProjectId>,
    problem: Option<GoalProblem>,
    _subscriptions: [Subscription; 3],
}

impl GoalForm {
    pub fn new(
        workspace: Entity<Workspace>,
        quarter: Quarter,
        known: Option<(GoalId, GoalPlan)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let plan = known.as_ref().map(|(_, plan)| plan);
        let words = plan.map_or_default(|plan| plan.title.to_string());
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("goal.what"))
                .default_value(words)
        });
        let results = plan.into_iter().flat_map(|plan| &plan.results);
        let lines = results.enumerate();
        let mut lines: Vec<_> = lines
            .map(|(key, it)| Line::new(key, Some(it), window, cx))
            .collect();
        if lines.is_empty() {
            lines.push(Line::new(0, None, window, cx));
        }
        let subscriptions = [
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
            end_at(&title, limits::GOAL_TITLE, window, cx),
            heed(&title, cx),
        ];
        Self {
            owner: plan.map_or_else(|| workspace.read(cx).me(), |plan| plan.owner),
            quarter: plan.map_or(quarter, |plan| plan.quarter),
            projects: plan.map_or_default(|plan| plan.projects.clone()),
            workspace,
            known,
            title,
            line_count: lines.len(),
            lines,
            problem: None,
            _subscriptions: subscriptions,
        }
    }

    /// Takes over what somebody else changed meanwhile. What this person
    /// changed stays, each field by itself, so that saving undoes nothing.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some((id, before)) = &self.known else {
            return;
        };
        let (id, goal) = (*id, self.workspace.read(cx).goal(*id));
        let Some(now) = goal.map(|goal| &goal.plan).filter(|now| *now != before) else {
            return;
        };
        let (mut known, now) = (before.clone(), now.clone());
        let mut title = known.title.to_string();
        follow_field(&self.title, &mut title, &now.title, window, cx);
        known.title = title.into();
        follow_choice(&mut self.owner, &mut known.owner, now.owner);
        follow_choice(&mut self.quarter, &mut known.quarter, now.quarter);
        let projects = [&known.projects[..], &now.projects].concat();
        for id in projects {
            let is_in = now.projects.contains(&id);
            let was_in = known.projects.contains(&id);
            if is_in != was_in && self.projects.contains(&id) == was_in {
                set_project(&mut self.projects, id, is_in);
                set_project(&mut known.projects, id, is_in);
            }
        }
        self.follow_results(&known.results, &now.results, window, cx);
        known.results = now.results;
        self.known = Some((id, known));
    }

    fn new_line(
        &mut self,
        result: Option<&KeyResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Line {
        self.line_count += 1;
        Line::new(self.line_count - 1, result, window, cx)
    }

    fn follow_results(
        &mut self,
        before: &[KeyResult],
        now: &[KeyResult],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if before == now {
            return;
        }
        let has = |all: &[KeyResult], id| all.iter().any(|it| it.id == id);
        self.lines.retain(|line| {
            let is_gone = has(before, line.id) && !has(now, line.id);
            !is_gone || line.words(cx) != line.known
        });
        let mut next = 0;
        for result in now {
            let was_there = has(before, result.id);
            let there = self.lines.iter().position(|line| line.id == result.id);
            match (there, was_there) {
                (Some(ix), true) => self.lines[ix].follow(result, window, cx),
                (None, false) => {
                    let line = self.new_line(Some(result), window, cx);
                    self.lines.insert(next, line);
                    next += 1;
                    continue;
                }
                // It was taken out here, or came back as this person wrote it.
                _ => {}
            }
            next = there.map_or(next, |ix| ix + 1);
        }
        if self.lines.is_empty() {
            let line = self.new_line(None, window, cx);
            self.lines.push(line);
        }
        // It names a result by its place.
        self.problem = None;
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
            // They are linked in the panel, and saving leaves them alone.
            tasks: Vec::new(),
        }
    }

    /// Says what is missing and goes there.
    pub fn refuse(&mut self, problem: GoalProblem, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        if self.lines.is_empty() {
            let line = self.new_line(None, window, cx);
            self.lines.push(line);
        }
        match problem {
            GoalProblem::NoTitle | GoalProblem::LongTitle | GoalProblem::NotAllowed => {
                self.focus(window, cx);
            }
            GoalProblem::NoResult => self.focus_line(0, window, cx),
            GoalProblem::UnclearResult(ix) => self.focus_line(ix, window, cx),
            GoalProblem::ManyResults
            | GoalProblem::ManyProjects
            | GoalProblem::WrongQuarter
            | GoalProblem::WrongOwner => {}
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
        let line = self.new_line(None, window, cx);
        self.lines.push(line);
        self.focus_line(self.lines.len() - 1, window, cx);
        cx.notify();
    }

    fn complaint(&self, about: &[GoalProblem], cx: &App) -> Option<impl IntoElement + use<>> {
        let problem = self.problem.filter(|problem| about.contains(problem))?;
        let words = match problem {
            GoalProblem::NoTitle => "goal.what_missing",
            GoalProblem::LongTitle => "goal.what_long",
            GoalProblem::NoResult | GoalProblem::UnclearResult(_) => "goal.result_unclear",
            GoalProblem::ManyResults => "goal.many_results",
            GoalProblem::ManyProjects => "goal.many_projects",
            GoalProblem::WrongQuarter => "goal.quarter_far",
            GoalProblem::WrongOwner => "goal.owner_gone",
            // The top of the form says so as long as it is true.
            GoalProblem::NotAllowed => return None,
        };
        Some(complaint(words, cx))
    }

    fn render_owner(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let choices: Choices<MemberId> = data
            .goal_owners()
            .map(|it| (it.id, (&it.name).into()))
            .collect();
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
                        form.problem = None;
                        cx.notify();
                    });
                })
            });
        line(AppIcon::UserRound, label, button, cx)
    }

    fn render_line(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let result = &self.lines[ix];
        let key = result.key;
        let muted = cx.theme().muted_foreground;
        let unclear = GoalProblem::UnclearResult(ix);
        // Without any, the first line is the one to fill in.
        let none = if ix == 0 {
            GoalProblem::NoResult
        } else {
            unclear
        };
        let problem = self.complaint(&[unclear, none], cx);
        let typed = result.title.read(cx).value();
        let full_title = full_note(&typed, limits::GOAL_TITLE, cx);
        let typed = result.unit.read(cx).value();
        let full_unit = full_note(&typed, limits::GOAL_UNIT, cx).filter(|_| !result.counts_tasks);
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
        let count = Switch::new(("result-counts-tasks", key))
            .checked(result.counts_tasks)
            .accessibility_label(text("goal.by_tasks"))
            .on_change(cx.listener(move |this, is_on: &bool, _, cx| {
                if let Some(line) = this.lines.iter_mut().find(|it| it.key == key) {
                    line.counts_tasks = *is_on;
                }
                this.problem = None;
                cx.notify();
            }));
        let remove = Button::new(("remove-result", key))
            .ghost()
            .size(rems(2.))
            .icon(IconName::Close)
            .accessibility_label(text("goal.remove_result"))
            .tooltip(text("goal.remove_result"))
            .on_click(cx.listener(move |this, _, window, cx| {
                let ix = this.lines.iter().position(|it| it.key == key);
                let Some(ix) = ix.filter(|_| this.lines.len() > 1) else {
                    return;
                };
                this.lines.remove(ix);
                this.problem = None;
                this.focus_line(ix.min(this.lines.len() - 1), window, cx);
                cx.notify();
            }));
        v_flex()
            .id(("goal-result", key))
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
            .children(full_title)
            .children(numbers)
            .children(full_unit)
            .child(
                h_flex()
                    .gap_3()
                    .type_meta()
                    .text_color(muted)
                    .child(count)
                    .child(text("goal.by_tasks")),
            )
            .children(problem)
            .into_any_element()
    }

    fn render_projects(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let projects = data.projects().into_iter();
        // One that was archived since can still be taken out. Nobody else could
        // see what a private project adds.
        let linked = self.known.iter().flat_map(|(_, plan)| &plan.projects);
        let archived = linked.filter_map(|id| data.project(*id));
        let projects: Vec<_> = projects
            .chain(archived.filter(|project| project.is_archived))
            .filter(|project| !project.is_private())
            .map(|project| (project.id, SharedString::from(&project.name)))
            .collect();
        let boxes = projects.into_iter().map(|(id, name)| {
            Checkbox::new(("goal-project", id.0))
                .label(name)
                .checked(self.projects.contains(&id))
                .on_change(cx.listener(move |this, is_on: &bool, _, cx| {
                    set_project(&mut this.projects, id, *is_on);
                    this.problem = None;
                    cx.notify();
                }))
        });
        v_flex()
            .gap_3()
            .child(caption("goal.projects", cx))
            .child(h_flex().flex_wrap().gap_x_5().gap_y_2().children(boxes))
            .children(self.complaint(&[GoalProblem::ManyProjects], cx))
    }
}

fn set_project(projects: &mut Vec<ProjectId>, id: ProjectId, is_in: bool) {
    projects.retain(|other| *other != id);
    if is_in {
        projects.push(id);
    }
}

fn caption(words: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .type_meta()
        .text_color(cx.theme().muted_foreground)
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
        let known = self.known.as_ref().map(|(id, _)| *id);
        let closed = closed(known, self.workspace.read(cx));
        let problem = self.complaint(&[GoalProblem::NoTitle, GoalProblem::LongTitle], cx);
        let title = self.title.read(cx).value();
        let full_title = full_note(&title, limits::GOAL_TITLE, cx);
        let form = cx.weak_entity();
        let quarter = quarter_stepper(self.quarter, move |quarter, _, cx| {
            // An error means the dialog closed.
            _ = form.update(cx, |form, cx| {
                form.quarter = quarter;
                form.problem = None;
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
            .children(closed.map(|words| complaint(words, cx)))
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Input::new(&self.title)
                            .large()
                            .aria_label(text("goal.what")),
                    )
                    .children(problem)
                    .children(full_title),
            )
            .child(
                v_flex()
                    .child(self.render_owner(cx))
                    .children(self.complaint(&[GoalProblem::WrongOwner], cx))
                    .child(line(AppIcon::Calendar, text("goal.quarter"), quarter, cx))
                    .children(self.complaint(&[GoalProblem::WrongQuarter], cx)),
            )
            .child(
                v_flex()
                    .gap_4()
                    .child(caption("goal.results", cx))
                    .children(lines)
                    .when(can_add, |results| results.child(h_flex().child(add)))
                    .children(self.complaint(&[GoalProblem::ManyResults], cx)),
            )
            .child(self.render_projects(cx))
    }
}
