//! The page with every project that people share: who each is for, what kind of
//! work it is, how it goes, and how much of it is finished.

use std::{ops::Range, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, UniformListScrollHandle,
    Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        live_region::LiveRegion,
        menu::DropdownMenu,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems, uniform_list,
};
use inupm_domain::{
    Capability, GoalStatus, Permission, Project, ProjectId, ProjectSummary, Query, Workspace,
};
use inupm_ui::{
    Choices, Chosen, FILTER_VALUE, IconTile, ProgressLine, Returns, Sight, TypeScale, app_tokens,
    choose, code_of, exact_list, filter_button, goal_status_label, goal_status_mark, list_sight,
    recount_list, return_list, soft_input, switch_option, text, text_count, text_with,
    text_with_all, value_of,
};

use super::deadline_label;
use crate::pages::{
    CloseEntry, EditEntry, FindEntry, OpenEntry, PROJECTS_CONTEXT, SelectNext, SelectPrevious,
    header, neighbour,
};

/// Every row has one height, so any number of them scrolls at the same cost.
const ROW: f32 = 4.75;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectsEvent {
    Open(ProjectId),
    /// Say who it is for and how it goes.
    Edit(ProjectId),
    Create,
}

/// Which projects are on the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shown {
    #[default]
    Open,
    /// Those that people say are at risk or behind.
    Troubled,
    Overdue,
    Archived,
}

const PARTS: [(&str, Shown); 4] = [
    ("open", Shown::Open),
    ("troubled", Shown::Troubled),
    ("overdue", Shown::Overdue),
    ("archived", Shown::Archived),
];

impl Shown {
    fn accepts(self, project: &Project, summary: &ProjectSummary) -> bool {
        let is_troubled = matches!(
            project.facts.health,
            Some(GoalStatus::AtRisk | GoalStatus::Behind)
        );
        match self {
            Self::Open => !project.is_archived,
            Self::Troubled => !project.is_archived && is_troubled,
            Self::Overdue => summary.is_overdue,
            Self::Archived => project.is_archived,
        }
    }

    /// Whether it asks for what only people say about a project.
    fn needs_facts(self) -> bool {
        matches!(self, Self::Troubled | Self::Overdue)
    }

    fn look(self) -> (&'static str, &'static str, AppIcon) {
        match self {
            Self::Open => ("projects-open", "project.all_open", AppIcon::FolderKanban),
            Self::Troubled => (
                "projects-troubled",
                "project.troubled",
                AppIcon::TriangleAlert,
            ),
            Self::Overdue => ("projects-overdue", "project.overdue", AppIcon::CalendarX),
            Self::Archived => ("projects-archived", "channel.archived", AppIcon::Archive),
        }
    }
}

pub struct ProjectsView {
    workspace: Entity<Workspace>,
    field: Entity<InputState>,
    shown: Shown,
    /// The kind of work that someone asked for. Nothing has it any more if it is
    /// not among `categories`, and then it leaves nothing out.
    asked: Option<Arc<str>>,
    categories: Vec<Arc<str>>,
    /// How many projects of that kind each part has, whatever the words are.
    counts: [usize; PARTS.len()],
    /// In the order of the sidebar.
    rows: Vec<ProjectSummary>,
    selected: Option<ProjectId>,
    /// The keyboard moved the selection since the search began.
    has_stepped: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ProjectsEvent> for ProjectsView {}

impl Focusable for ProjectsView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Returns for ProjectsView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let id = |ix: usize| self.rows.get(ix).map(|it| it.id.0);
        let sight = list_sight(&self.scroll, self.rows.len(), id);
        sight.into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        return_list(&self.scroll, sights, self.rows.iter().map(|it| it.id.0));
        cx.notify();
    }

    fn chosen(&self, cx: &App) -> Chosen {
        let mut chosen = Chosen::default();
        let part = code_of(&PARTS, &self.shown);
        if let Some(part) = part.filter(|_| self.shown != Shown::default()) {
            chosen.add("part", part);
        }
        if let Some(category) = &self.asked {
            chosen.add("category", &**category);
        }
        chosen.add_words(&self.field.read(cx).value());
        chosen
    }

    fn choose_again(&mut self, chosen: &Chosen, window: &mut Window, cx: &mut Context<Self>) {
        let part = chosen.get("part").and_then(|part| value_of(&PARTS, part));
        self.shown = part.unwrap_or_default();
        self.asked = chosen.get("category").map(Arc::from);
        let words = chosen.words().to_owned();
        self.field
            .update(cx, |field, cx| field.set_value(words, window, cx));
        self.arrange(cx);
    }
}

impl ProjectsView {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("project.find")));
        let subscriptions = [
            cx.observe(&workspace, |this, _, cx| this.arrange(cx)),
            cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.start_over(cx);
                }
            }),
        ];
        let mut this = Self {
            workspace,
            field,
            shown: Shown::default(),
            asked: None,
            categories: Vec::new(),
            counts: [0; PARTS.len()],
            rows: Vec::new(),
            selected: None,
            has_stepped: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.arrange(cx);
        this
    }

    /// Projects on screen, in their order.
    pub fn rows(&self) -> Vec<ProjectId> {
        self.rows.iter().map(|it| it.id).collect()
    }

    pub fn selected(&self) -> Option<ProjectId> {
        self.selected
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.set_placeholder(text("project.find"), window, cx);
        });
        cx.notify();
    }

    /// What was asked for, as projects write it now.
    fn category(&self) -> Option<&Arc<str>> {
        let key = self.asked.as_ref()?.to_lowercase();
        self.categories.iter().find(|it| it.to_lowercase() == key)
    }

    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.has_stepped = false;
        self.arrange(cx);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Follows the data. A selected project that is gone hands the selection to
    /// the one that took its place.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let place = self.position().unwrap_or(0);
        let query = Query::new(&self.field.read(cx).value());
        let data = self.workspace.read(cx);
        self.categories = data.project_categories();
        let category = self.category().map(|it| it.to_lowercase());
        let count = self.rows.len();
        self.counts = [0; PARTS.len()];
        self.rows.clear();
        for summary in data.project_summaries() {
            let Some(project) = data.project(summary.id) else {
                continue;
            };
            let is_other = |it: &String| *it != project.facts.category.to_lowercase();
            if category.as_ref().is_some_and(is_other) {
                continue;
            }
            for (count, (_, part)) in self.counts.iter_mut().zip(PARTS) {
                *count += usize::from(part.accepts(project, &summary));
            }
            if self.shown.accepts(project, &summary) && fits(project, &query) {
                self.rows.push(summary);
            }
        }
        recount_list(&self.scroll, count, self.rows.len());
        if self.position().is_none() {
            let last = self.rows.len().saturating_sub(1);
            self.selected = self.rows.get(place.min(last)).map(|it| it.id);
        }
        cx.notify();
    }

    fn position(&self) -> Option<usize> {
        let selected = self.selected?;
        self.rows.iter().position(|it| it.id == selected)
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(next) = neighbour(&self.rows(), self.selected, forward) else {
            return;
        };
        self.selected = Some(next);
        self.has_stepped = true;
        if let Some(ix) = self.position() {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn show(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        self.start_over(cx);
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    fn ask_for(&mut self, category: Option<Arc<str>>, window: &mut Window, cx: &mut Context<Self>) {
        self.asked = category;
        self.start_over(cx);
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Clears the words. Without any, the key means something else.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.read(cx).value().is_empty() {
            cx.propagate();
        } else {
            self.field
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.start_over(cx);
        }
    }

    fn edit_selected(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if let Some(id) = self.selected.filter(|id| data.can_set_project_facts(*id)) {
            cx.emit(ProjectsEvent::Edit(id));
        }
    }

    // Drawing

    fn render_header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let summary = text_count("project.one_shown", "project.shown", self.rows.len() as u64);
        let can_create = self.workspace.read(cx).may(Permission::SetUpProjects);
        header(
            AppIcon::FolderKanban,
            app_tokens(cx).pastel(3),
            text("project.all"),
            summary.clone(),
            cx,
        )
        .child(
            LiveRegion::new("projects-summary", summary)
                .absolute()
                .size_0()
                .overflow_hidden(),
        )
        .children(can_create.then(|| {
            Button::new("create-project")
                .primary()
                .large()
                .icon(IconName::Plus)
                .label(text("project.create"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ProjectsEvent::Create)))
        }))
    }

    fn render_tools(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let has_facts = self.workspace.read(cx).offers(Capability::ProjectFacts);
        let parts = PARTS.into_iter().zip(self.counts);
        let parts = parts.filter(|((_, part), _)| has_facts || !part.needs_facts());
        let options = parts.map(|((_, part), count)| {
            let (id, label, icon) = part.look();
            switch_option(
                id,
                format!("{} {count}", text(label)).into(),
                icon,
                self.shown == part,
                true,
                cx,
                cx.listener(move |this, _, window, cx| this.show(part, window, cx)),
            )
        });
        let options: Vec<_> = options.collect();
        h_flex()
            .flex_none()
            .flex_wrap()
            .px_6()
            .pb_4()
            .gap_3()
            .justify_between()
            .child(
                div().flex_1().min_w(rems(11.)).max_w(rems(30.)).child(
                    soft_input(&self.field, cx)
                        .large()
                        .cleanable(true)
                        .aria_label(text("project.find"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .children(self.render_category(cx))
            .child(
                h_flex()
                    .id("projects-shown")
                    .role(Role::TabList)
                    .flex_none()
                    .p(rems(0.1875))
                    .gap(rems(0.1875))
                    .rounded(rems(0.8125))
                    .bg(cx.theme().tab_bar_segmented)
                    .children(options),
            )
    }

    /// Nothing while no project says what kind of work it is.
    fn render_category(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let all = text("project.all_categories");
        let current = self.category();
        let value = current.map_or_else(|| all.clone(), SharedString::from);
        let current = self.categories.iter().position(|it| Some(it) == current);
        let named = self.categories.iter().enumerate();
        let named = named.map(|(ix, it)| (Some(ix), SharedString::from(it)));
        let choices: Choices<Option<usize>> = [(None, all)].into_iter().chain(named).collect();
        let categories: Rc<[Arc<str>]> = self.categories.as_slice().into();
        let view = cx.weak_entity();
        (!categories.is_empty()).then(|| {
            filter_button(
                "projects-category",
                AppIcon::Tag,
                "project.category",
                value,
                Some(FILTER_VALUE),
                cx,
            )
            .dropdown_menu(move |menu, _, _| {
                let (view, categories) = (view.clone(), Rc::clone(&categories));
                choose(menu, &choices, current, move |ix, window, cx| {
                    let category = ix.and_then(|ix| categories.get(ix)).cloned();
                    let view = view.clone();
                    // The menu first gives the keyboard back.
                    window.defer(cx, move |window, cx| {
                        // An error means that the page closed.
                        _ = view.update(cx, |this, cx| this.ask_for(category, window, cx));
                    });
                })
            })
        })
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "project-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let rows = this.rows.get(range).unwrap_or_default().to_vec();
                rows.into_iter()
                    .map(|it| this.render_row(&it, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .px_3()
        .pb_6();
        div()
            .size_full()
            .relative()
            .child(exact_list(list, &self.scroll))
            .vertical_scrollbar(&self.scroll)
    }

    fn render_row(&self, summary: &ProjectSummary, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let id = summary.id;
        let Some(project) = data.project(id) else {
            return div().h(rems(ROW)).into_any_element();
        };
        let theme = cx.theme();
        let hover = theme.list_hover;
        let is_selected = self.selected == Some(id);
        let edit = data.can_set_project_facts(id).then(|| {
            Button::new(("edit-project", id.0))
                .ghost()
                .icon(AppIcon::Pencil)
                .text_color(theme.muted_foreground)
                .accessibility_label(text_with("project.facts_of", "name", &project.name))
                .tooltip(text("project.facts"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    // The row behind the button opens the project.
                    cx.stop_propagation();
                    this.selected = Some(id);
                    cx.emit(ProjectsEvent::Edit(id));
                }))
        });
        h_flex()
            .id(("project-row", id.0))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(row_label(project, summary, data))
            .aria_selected(is_selected)
            .w_full()
            .h(rems(ROW))
            .px_3()
            .gap_4()
            .rounded(rems(0.75))
            .cursor_pointer()
            .map(|row| {
                if is_selected {
                    row.bg(theme.list_active)
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(id);
                cx.emit(ProjectsEvent::Open(id));
            }))
            .child(IconTile::new(
                Icon::new(AppIcon::FolderKanban),
                app_tokens(cx).pastel(id.0 + 1),
                2.5,
            ))
            .child(render_name(project, cx))
            .child(
                h_flex().flex_none().w(rems(8.)).children(
                    project
                        .facts
                        .health
                        .map(|it| goal_status_mark(Some(it), cx)),
                ),
            )
            .child(render_deadline(project, summary, data, cx))
            .child(render_progress(summary, cx))
            .child(
                h_flex()
                    .flex_none()
                    .min_w(rems(2.25))
                    .justify_end()
                    .children(edit),
            )
            .into_any_element()
    }

    /// The keyboard stays in the field, so a reader has to be told which row it
    /// chose.
    fn render_choice(&self, cx: &App) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let row = self.position().filter(|_| self.has_stepped);
        let row = row.and_then(|ix| self.rows.get(ix));
        let row = row.and_then(|it| Some((data.project(it.id)?, it)));
        let label = row.map_or_default(|(project, it)| row_label(project, it, data));
        LiveRegion::new("project-choice", label)
            .absolute()
            .size_0()
            .overflow_hidden()
    }

    fn render_empty(&self, cx: &App) -> impl IntoElement + use<> {
        let is_searching = !self.field.read(cx).value().trim().is_empty();
        let (title, hint) = match self.shown {
            _ if is_searching || self.category().is_some() => {
                ("project.nothing", "project.nothing_hint")
            }
            Shown::Open => ("project.none", "project.none_hint"),
            Shown::Troubled => ("project.none_troubled", "project.none_troubled_hint"),
            Shown::Overdue => ("project.none_overdue", "project.none_overdue_hint"),
            Shown::Archived => ("project.none_archived", "project.none_archived_hint"),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .px_6()
            .child(IconTile::new(
                Icon::new(AppIcon::FolderKanban),
                app_tokens(cx).pastel(3),
                4.5,
            ))
            .child(
                v_flex()
                    .items_center()
                    .gap_1()
                    .child(div().type_heading().child(text(title)))
                    .child(
                        div()
                            .type_message()
                            .text_center()
                            .text_color(cx.theme().muted_foreground)
                            .child(text(hint)),
                    ),
            )
    }
}

/// The name, and below it who the project is for and what kind of work it is.
fn render_name(project: &Project, cx: &App) -> impl IntoElement + use<> {
    let only = project.is_restricted.then(|| text("project.members_only"));
    let facts = [&project.facts.client, &project.facts.category].into_iter();
    let facts = facts.filter(|it| !it.is_empty()).map(SharedString::from);
    let facts: Vec<_> = only.into_iter().chain(facts).collect();
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .type_row()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(SharedString::from(&project.name)),
        )
        .when(!facts.is_empty(), |words| {
            words.child(
                div()
                    .type_meta()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(facts.join(" · ")),
            )
        })
}

fn render_deadline(
    project: &Project,
    summary: &ProjectSummary,
    data: &Workspace,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let ink = if summary.is_overdue {
        theme.danger
    } else {
        theme.muted_foreground
    };
    let deadline = project.facts.deadline;
    let label = deadline.map(|day| deadline_label(day, summary.is_overdue, data.now()));
    h_flex()
        .flex_none()
        .w(rems(9.))
        .gap_1p5()
        .type_meta()
        .text_color(ink)
        .children(label.map(|label| {
            h_flex()
                .min_w_0()
                .gap_1p5()
                .child(Icon::new(AppIcon::Calendar).small())
                .child(div().min_w_0().truncate().child(label))
        }))
}

fn render_progress(summary: &ProjectSummary, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let percent = (summary.done * 100).checked_div(summary.total);
    let percent = percent.and_then(|it| u32::try_from(it).ok());
    let late = late_label(summary);
    v_flex()
        .flex_none()
        .w(rems(11.))
        .gap_1p5()
        .type_meta()
        .tabular()
        .text_color(theme.muted_foreground)
        .child(
            h_flex()
                .justify_between()
                .gap_2()
                .child(div().min_w_0().truncate().child(done_label(summary)))
                .children(late.map(|late| div().flex_none().text_color(theme.danger).child(late))),
        )
        .children(percent.map(ProgressLine::new))
}

/// Such as "3 dari 12 selesai".
fn done_label(summary: &ProjectSummary) -> SharedString {
    if summary.total == 0 {
        return text("project.no_tasks");
    }
    let (done, all) = (summary.done.to_string(), summary.total.to_string());
    text_with_all("project.tasks_done", &[("done", &done), ("all", &all)])
}

fn late_label(summary: &ProjectSummary) -> Option<SharedString> {
    let late = summary.late as u64;
    (late > 0).then(|| text_count("project.one_late", "project.late", late))
}

fn fits(project: &Project, query: &Query) -> bool {
    let words = || {
        let facts = &project.facts;
        let (client, category) = (&facts.client, &facts.category);
        format!("{} {} {client} {category}", project.name, project.prefix)
    };
    query.is_empty() || query.score(&words()).is_some()
}

fn row_label(project: &Project, summary: &ProjectSummary, data: &Workspace) -> SharedString {
    let facts = &project.facts;
    let mut parts = vec![SharedString::from(&project.name)];
    parts.extend(project.is_restricted.then(|| text("project.members_only")));
    let words = [&facts.client, &facts.category].into_iter();
    parts.extend(words.filter(|it| !it.is_empty()).map(SharedString::from));
    parts.extend(facts.health.map(|it| goal_status_label(Some(it))));
    parts.extend(facts.deadline.map(|day| {
        let due = deadline_label(day, summary.is_overdue, data.now());
        format!("{} {due}", text("project.deadline")).into()
    }));
    parts.push(done_label(summary));
    parts.extend(late_label(summary));
    parts.join(", ").into()
}

impl Render for ProjectsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.rows.is_empty() {
            self.render_empty(cx).into_any_element()
        } else {
            self.render_list(cx).into_any_element()
        };
        v_flex()
            .size_full()
            .relative()
            .key_context(PROJECTS_CONTEXT)
            // A click beside the controls leaves the keyboard in the field.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &OpenEntry, _, cx| {
                if let Some(id) = this.selected {
                    cx.emit(ProjectsEvent::Open(id));
                }
            }))
            .on_action(cx.listener(|this, _: &EditEntry, _, cx| this.edit_selected(cx)))
            .on_action(cx.listener(|this, _: &CloseEntry, window, cx| this.clear(window, cx)))
            .on_action(cx.listener(|this, _: &FindEntry, window, cx| {
                this.field.update(cx, |field, cx| {
                    field.focus(window, cx);
                    field.select_all(window, cx);
                });
            }))
            .child(self.render_header(cx))
            .child(self.render_tools(cx))
            .child(self.render_choice(cx))
            .child(
                div()
                    .id("project-list")
                    .role(Role::ListBox)
                    .aria_label(text("project.all"))
                    .flex_1()
                    .min_h_0()
                    .child(body),
            )
    }
}
