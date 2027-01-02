//! How a project is doing, on one page. Every number leads to the tasks it
//! counts.

mod facts;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt, Window,
    assets::IconName as AppIcon,
    base::{InteractiveElementExt, ScrollBounce},
    component::{
        ActiveTheme, Icon, IconName, Sizable, h_flex, scroll::ScrollableElement, tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{
    Capability, Concern, Filter, Layout, Load, MemberId, Moment, Scope, Stage, StageId,
    StatusFilter, TaskId, ViewSetup, Week,
};
use inupm_ui::{
    Actor, IconTile, PersonToken, ProgressLine, StartRing, StatusGlyph, TokenSize, TypeScale,
    app_tokens, conversation_tile, days_label, goal_status_label, goal_status_mark, id_of_words,
    rest_to_come_line, short_month, stage_label, stage_tint, text, text_count, text_with_all,
    when_label,
};

use crate::{
    TasksEvent, TasksView, change_sentence, first_name, menus::midday, parts, past_sentence,
    view::Width,
};

/// How many tasks of a concern are named before the rest is one click away.
pub(crate) const NAMED: usize = 4;
/// The height of the tallest bar of the weeks, in rem.
const TALLEST: f32 = 4.5;

/// The parts of the page from top to bottom, to scroll back to one. The words
/// are kept in files.
const SECTIONS: [&str; 7] = [
    "attention",
    "progress",
    "loads",
    "weeks",
    "goals",
    "channels",
    LATEST,
];
/// Stands below the first part where there are two columns.
const LATEST: &str = "latest";

impl TasksView {
    pub(crate) fn sections(&self) -> impl Iterator<Item = u64> {
        let mut names = SECTIONS;
        if self.width >= Width::Medium {
            names[1..].rotate_right(1);
        }
        names.into_iter().map(id_of_words)
    }

    /// A part of the page that notes where it is drawn.
    fn marked(&self, name: &str, part: impl IntoElement) -> AnyElement {
        let (scroll, marks) = &self.overview_scroll;
        div()
            .relative()
            .child(marks.note(id_of_words(name), scroll))
            .child(part)
            .into_any_element()
    }

    /// Shows the tasks behind a number as a list, without anything that was
    /// filtered before.
    pub fn show_only(&mut self, filter: Filter, window: &mut Window, cx: &mut Context<Self>) {
        self.start_over(
            ViewSetup {
                filter,
                layout: Layout::List,
                ..ViewSetup::first(self.scope)
            },
            window,
            cx,
        );
        self.focus.focus(window, cx);
    }

    pub(crate) fn render_overview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_split = self.width >= Width::Medium;
        let has_tasks = self.overview.total > 0;
        let is_private = matches!(self.scope, Scope::Project(id)
            if self.workspace.read(cx).is_private(id));
        let attention = self.marked("attention", self.render_attention(cx));
        // Both read what happened to the tasks.
        let has_history = self.workspace.read(cx).offers(Capability::TaskHistory);
        let latest =
            (has_tasks && has_history).then(|| self.marked(LATEST, self.render_latest(cx)));
        let numbers: Vec<AnyElement> = if has_tasks {
            let mut parts = vec![self.marked("progress", self.render_progress(cx))];
            // One person carries everything here.
            if !is_private && !self.overview.loads.is_empty() {
                parts.push(self.marked("loads", self.render_loads(cx)));
            }
            if has_history {
                parts.push(self.marked("weeks", self.render_weeks(cx)));
            }
            let goals = self.render_goals(cx);
            parts.extend(goals.map(|goals| self.marked("goals", goals)));
            parts
        } else {
            Vec::new()
        };
        let channels = self.render_channels(cx);
        let channels = channels.map(|channels| self.marked("channels", channels));
        let numbers: Vec<_> = numbers.into_iter().chain(channels).collect();
        let page = div()
            .id("overview")
            .test_support()
            .w_full()
            .px_6()
            .pt_2()
            .pb_8()
            .children(self.render_facts(cx))
            .children(self.render_ways(cx));
        let page = if is_split {
            let column = || v_flex().min_w_0().gap_8();
            page.child(
                h_flex()
                    .items_start()
                    .gap_10()
                    .child(
                        column()
                            .flex_basis(relative(0.56))
                            .flex_grow(1.)
                            .child(attention)
                            .children(latest),
                    )
                    .children((!numbers.is_empty()).then(|| {
                        column()
                            .flex_basis(relative(0.44))
                            .flex_grow(1.)
                            .children(numbers)
                    })),
            )
        } else {
            let column = v_flex().gap_8().child(attention);
            page.child(column.children(numbers).children(latest))
        };
        let (scroll, marks) = &self.overview_scroll;
        let area = div()
            .id("overview-area")
            .size_full()
            .track_scroll(scroll)
            .overflow_y_scroll()
            .lock_scroll_axis()
            .child(page);
        div()
            .id("overview-scroll")
            .size_full()
            .relative()
            .child(marks.settle())
            .child(ScrollBounce::new("overview-bounce", scroll, area))
            .vertical_scrollbar(scroll)
    }

    fn render_attention(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let concerns = &self.overview.concerns;
        let is_calm = concerns.iter().all(|(_, tasks)| tasks.is_empty());
        let words = if self.overview.total == 0 {
            "overview.no_tasks"
        } else {
            "overview.all_calm"
        };
        let muted = cx.theme().muted_foreground;
        let tile = app_tokens(cx).pastel(0);
        let is_first = !self.can_describe(cx);
        let lists: Vec<_> = concerns
            .iter()
            .filter(|(_, tasks)| !tasks.is_empty())
            .enumerate()
            .map(|(ix, (concern, tasks))| {
                let concern = self.render_concern(*concern, tasks, cx);
                let start = StartRing::new(&self.focus, rems(0.75));
                // The keyboard goes on from the heading of the first one, unless the
                // line about the project is above it.
                let start = (is_first && ix == 0).then(|| {
                    let place = div().absolute().top_0().h(rems(2.25));
                    place.left(rems(-0.75)).right(rems(-0.75)).child(start)
                });
                let list = div().relative().child(concern).children(start);
                list.into_any_element()
            })
            .collect();
        section("overview.attention", cx)
            .when(is_calm, |section| {
                section.child(
                    h_flex()
                        .gap_3()
                        .type_row()
                        .text_color(muted)
                        .child(IconTile::new(Icon::new(AppIcon::ListChecks), tile, 2.25))
                        .child(div().flex_1().min_w_0().child(text(words))),
                )
            })
            .child(v_flex().gap_4().children(lists))
    }

    fn render_concern(
        &self,
        concern: Concern,
        tasks: &[TaskId],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (id, label) = match concern {
            Concern::Blocked => ("overview-blocked", text("status.blocked")),
            Concern::Late => ("overview-late", text("task.group_late")),
            Concern::ThisWeek => ("overview-week", text("task.group_week")),
        };
        let count = tasks.len();
        let muted = theme.muted_foreground;
        let is_urgent = concern != Concern::ThisWeek;
        let danger = theme.danger;
        let heading = pressable(
            id,
            text_with_all(
                "overview.show_all",
                &[("name", &label), ("count", &count.to_string())],
            ),
            cx,
            cx.listener(move |this, _, window, cx| this.show_only(concern.filter(), window, cx)),
        )
        .h(rems(2.25))
        .gap_2()
        .type_row()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .when(is_urgent, |name| name.text_color(danger))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .type_meta()
                .tabular()
                .text_color(muted)
                .child(count.to_string()),
        )
        .child(Icon::new(IconName::ChevronRight).xsmall().text_color(muted));
        let rows = tasks.iter().take(NAMED);
        let rows: Vec<_> = rows
            .filter_map(|task| self.render_named(concern, *task, cx))
            .collect();
        v_flex().child(heading).children(rows)
    }

    fn render_named(
        &self,
        concern: Concern,
        id: TaskId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let task = data.task(id)?;
        let place = match concern {
            Concern::Blocked => "overview-blocked-task",
            Concern::Late => "overview-late-task",
            Concern::ThisWeek => "overview-week-task",
        };
        let owner = data.member(task.owner);
        let waits = parts::waits_for(task, data).filter(|_| concern == Concern::Blocked);
        let label = [
            Some(SharedString::from(&task.title)),
            waits.clone(),
            owner.map(|owner| (&owner.name).into()),
        ];
        let label: Vec<_> = label.into_iter().flatten().collect();
        let theme = cx.theme();
        let is_selected = self.selected == Some(id);
        let row = pressable(
            (place, id.0),
            label.join(", ").into(),
            cx,
            cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.open_named(id, event, cx);
            }),
        )
        .min_h(rems(2.75))
        .gap_3()
        .when(is_selected, |row| row.bg(theme.list_active))
        .child(StatusGlyph::of(task, data))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .type_row()
                        .child(SharedString::from(&task.title)),
                )
                .children(waits.map(|waits| {
                    div()
                        .truncate()
                        .type_meta()
                        .text_color(theme.muted_foreground)
                        .child(waits)
                })),
        )
        .child(parts::due(task, data.now(), cx))
        .children(owner.map(|owner| PersonToken::new(owner).size(TokenSize::Small)));
        Some(row.into_any_element())
    }

    fn open_named(&mut self, id: TaskId, event: &ClickEvent, cx: &mut Context<Self>) {
        self.selected = Some(id);
        cx.emit(crate::TasksEvent::Open {
            task: id,
            // Whoever came with the keyboard goes on with it there.
            focus: event.is_keyboard(),
        });
        cx.notify();
    }

    fn render_progress(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let stages: Vec<(&Stage, usize)> = self
            .overview
            .stages
            .iter()
            .filter(|(_, count)| *count > 0)
            .filter_map(|(id, count)| Some((data.stage(*id)?, *count)))
            .collect();
        let words = text_with_all(
            "overview.done_of",
            &[
                ("done", &self.overview.done.to_string()),
                ("total", &self.overview.total.to_string()),
            ],
        );
        let last = stages.len().saturating_sub(1);
        let segments = stages.iter().enumerate().map(|(ix, (stage, count))| {
            div()
                .when(ix == 0, Styled::rounded_l_full)
                .when(ix == last, Styled::rounded_r_full)
                .h_full()
                .min_w(rems(0.375))
                .flex_basis(rems(0.))
                .flex_grow(share(*count))
                .bg(stage_tint(stage, cx).ink.opacity(0.8))
        });
        let bar = h_flex()
            .w_full()
            .h(rems(0.625))
            .gap(rems(0.125))
            .children(segments);
        let names: Vec<_> = stages
            .into_iter()
            .map(|(stage, count)| Self::render_stage(stage, count, cx))
            .collect();
        section("overview.progress", cx)
            .child(div().type_row().tabular().child(words))
            .child(bar)
            .child(h_flex().mx(rems(-0.5)).flex_wrap().gap_1().children(names))
    }

    fn render_stage(stage: &Stage, count: usize, cx: &Context<Self>) -> AnyElement {
        let id: StageId = stage.id;
        let label = stage_label(stage);
        let filter = Filter {
            status: Some(StatusFilter::Stage(id)),
            ..Filter::default()
        };
        pressable(
            ("overview-stage", id.0),
            text_with_all(
                "overview.show_all",
                &[("name", &label), ("count", &count.to_string())],
            ),
            cx,
            cx.listener(move |this, _, window, cx| this.show_only(filter.clone(), window, cx)),
        )
        .w_auto()
        .mx_0()
        .px_2()
        .h(rems(2.))
        .gap_2()
        .type_meta()
        .child(StatusGlyph::stage(stage))
        .child(label)
        .child(
            div()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(count.to_string()),
        )
        .into_any_element()
    }

    fn render_loads(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let most = self.overview.loads.first().map_or(1, |load| load.open);
        let rows: Vec<_> = self
            .overview
            .loads
            .iter()
            .filter_map(|load| self.render_load(*load, most, cx))
            .collect();
        section("overview.loads", cx).child(v_flex().children(rows))
    }

    fn render_load(&self, load: Load, most: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let member = self.workspace.read(cx).member(load.member)?;
        let theme = cx.theme();
        let count = text_count("task.one_open", "task.open_count", load.open as u64);
        let row = pressable(
            ("overview-load", load.member.0),
            format!("{}, {count}", member.name).into(),
            cx,
            cx.listener(move |this, _, window, cx| this.show_only(load.filter(), window, cx)),
        )
        .h(rems(2.5))
        .gap_3()
        .type_row()
        .child(PersonToken::new(member).size(TokenSize::Small))
        .child(
            div()
                .flex_none()
                .w(rems(8.5))
                .truncate()
                .child(SharedString::from(&member.name)),
        )
        .child(
            div().flex_1().min_w_0().child(
                div()
                    .h(rems(0.5))
                    .w(relative(share(load.open) / share(most)))
                    .rounded_full()
                    .bg(theme.muted_foreground.opacity(0.45)),
            ),
        )
        .child(
            div()
                .flex_none()
                .w(rems(1.5))
                .text_right()
                .type_meta()
                .tabular()
                .text_color(theme.muted_foreground)
                .child(load.open.to_string()),
        );
        Some(row.into_any_element())
    }

    /// What the project works towards this quarter.
    fn render_goals(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Scope::Project(project) = self.scope else {
            return None;
        };
        let data = self.workspace.read(cx);
        let rows: Vec<_> = data
            .goals_of(project)
            .map(|goal| {
                let id = goal.id;
                let percent = data.goal_progress(goal);
                let status = goal.status();
                let title = SharedString::from(&goal.plan.title);
                let label = format!("{title}, {}, {percent}%", goal_status_label(status));
                pressable(
                    ("overview-goal", id.0),
                    label.into(),
                    cx,
                    cx.listener(move |_, _, _, cx| cx.emit(TasksEvent::OpenGoal(id))),
                )
                .child(
                    v_flex()
                        .w_full()
                        .py_1p5()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_start()
                                .gap_3()
                                .type_row()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(title),
                                )
                                .child(goal_status_mark(status, cx))
                                .child(
                                    div()
                                        .flex_none()
                                        .min_w(rems(2.5))
                                        .text_right()
                                        .tabular()
                                        .child(format!("{percent}%")),
                                ),
                        )
                        .child(ProgressLine::new(percent)),
                )
            })
            .collect();
        (!rows.is_empty()).then(|| {
            section("goal.title", cx)
                .child(v_flex().gap_1().children(rows))
                .into_any_element()
        })
    }

    /// The channels that people link to the project.
    fn render_channels(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Scope::Project(project) = self.scope else {
            return None;
        };
        let channels = self.workspace.read(cx).channels_of(project);
        let rows: Vec<_> = channels
            .map(|chat| {
                let id = chat.id;
                let name = SharedString::from(&chat.name);
                pressable(
                    ("overview-channel", id.0),
                    name.clone(),
                    cx,
                    cx.listener(move |_, _, _, cx| cx.emit(TasksEvent::OpenChat(id))),
                )
                .child(
                    h_flex()
                        .w_full()
                        .py_1()
                        .gap_3()
                        .type_row()
                        .child(conversation_tile(chat, 1.75, cx))
                        .child(div().min_w_0().truncate().child(name)),
                )
            })
            .collect();
        (!rows.is_empty()).then(|| {
            section("nav.channels", cx)
                .child(v_flex().gap_1().children(rows))
                .into_any_element()
        })
    }

    fn render_weeks(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let weeks = &self.overview.weeks;
        let most = weeks.iter().map(|week| week.finished).max();
        let most = most.unwrap_or(0).max(1);
        let last = weeks.len().saturating_sub(1);
        let columns: Vec<_> = weeks
            .iter()
            .enumerate()
            .map(|(ix, week)| Self::render_finished(*week, most, ix == last, cx))
            .collect();
        section("overview.finished", cx)
            .child(h_flex().mx(rems(-0.375)).items_end().children(columns))
    }

    fn render_finished(
        week: Week,
        most: usize,
        is_current: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (from, to) = (midday(week.monday), midday(week.monday + 6));
        let count = week.finished;
        let days = days_label(from, to, true);
        let label = text_with_all(
            "overview.finished_in",
            &[("days", &days), ("count", &count.to_string())],
        );
        let height = share(count) / share(most) * TALLEST;
        let muted = theme.muted_foreground;
        let (month, day) = from.date();
        let below: SharedString = match (is_current, day) {
            (true, _) => text("overview.now"),
            // The month is only worth its room where it begins.
            (false, 1..=7) => format!("{day} {}", short_month(month)).into(),
            (false, _) => day.to_string().into(),
        };
        let tip = label.clone();
        pressable(
            ("overview-week-of", u64::from(week.monday)),
            label,
            cx,
            cx.listener(move |this, _, window, cx| this.show_only(week.filter(), window, cx)),
        )
        .flex_1()
        .mx_0()
        .px_0()
        .py_1()
        .flex_col()
        .gap_1()
        .justify_end()
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(
            div()
                .type_meta()
                .tabular()
                .when(count == 0, |number| number.text_color(muted))
                .child(count.to_string()),
        )
        .child(
            div()
                .w(rems(1.75))
                .h(rems(height.max(0.1875)))
                .rounded(rems(0.375))
                .map(|bar| match count {
                    0 => bar.bg(theme.border),
                    _ if is_current => bar.bg(theme.success),
                    _ => bar.bg(theme.success.opacity(0.5)),
                }),
        )
        .child(
            div()
                .type_meta()
                .tabular()
                .whitespace_nowrap()
                .text_color(muted)
                .child(below),
        )
        .into_any_element()
    }

    fn render_latest(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let section = section("overview.latest", cx);
        let entries: Vec<_> = match self.scope {
            Scope::Project(project) if data.is_on_server() => {
                let Some(latest) = data.latest_past(project) else {
                    return section.child(rest_to_come_line(data, cx));
                };
                let said = latest.iter();
                said.map(|it| (it.task, it.by, it.at, past_sentence(it, data)))
                    .collect()
            }
            _ => {
                let latest = self.overview.latest.iter();
                let latest = latest.filter_map(|(id, ix)| {
                    let it = data.task(*id)?.history.get(*ix)?;
                    Some((*id, it.by, it.at, change_sentence(it.by, &it.what, data)))
                });
                latest.collect()
            }
        };
        let rows: Vec<_> = (0_u64..)
            .zip(entries)
            .filter_map(|(ix, entry)| self.render_change(ix, entry, cx))
            .collect();
        section.child(v_flex().children(rows))
    }

    fn render_change(
        &self,
        ix: u64,
        (id, by, at, what): (TaskId, MemberId, Moment, SharedString),
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let task = data.task(id)?;
        let member = Actor::of(by, data)?;
        let who = if by == data.me() {
            text("history.you")
        } else {
            first_name(by, data)
        };
        let sentence = format!("{who} {what}");
        let when = when_label(at, data.now());
        let muted = cx.theme().muted_foreground;
        let row = pressable(
            ("overview-change", ix),
            format!("{sentence}, {}, {when}", task.title).into(),
            cx,
            cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.open_named(id, event, cx);
            }),
        )
        .py_2()
        .gap_3()
        .child(member.token(TokenSize::Small))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().truncate().type_row().child(sentence))
                .child(
                    div()
                        .truncate()
                        .type_meta()
                        .text_color(muted)
                        .child(SharedString::from(&task.title)),
                ),
        )
        .child(
            div()
                .flex_none()
                .self_start()
                .type_meta()
                .line_height(rems(1.25))
                .tabular()
                .text_color(muted)
                .child(when),
        );
        Some(row.into_any_element())
    }
}

/// A part of the page with its name.
fn section(title: &str, cx: &App) -> Div {
    v_flex().gap_3().child(
        div()
            .type_meta()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().muted_foreground)
            .child(text(title)),
    )
}

/// A row that works like a button. Its words line up with the page, and what
/// marks it reaches a little further.
fn pressable<I, F>(
    id: I,
    label: SharedString,
    cx: &App,
    on_click: F,
) -> impl IntoElement + Styled + ParentElement + FluentBuilder + StatefulInteractiveElement + use<I, F>
where
    I: Into<ElementId>,
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let theme = cx.theme();
    let (hover, ring) = (theme.list_hover, theme.ring);
    h_flex()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_index(0)
        .mx(rems(-0.75))
        .px(rems(0.75))
        .rounded(rems(0.75))
        .border_1()
        .border_color(theme.transparent)
        .focus_visible(|style| style.border_color(ring))
        .cursor_pointer()
        .hover(|style| style.bg(hover))
        .on_click(on_click)
}

/// A small count as a share of something drawn.
fn share(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}
