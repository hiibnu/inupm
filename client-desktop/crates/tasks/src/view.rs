mod chosen;
mod empty;
mod filters;
mod header;
mod menu;
mod returning;
mod views;

use std::{cell::Cell, collections::HashSet, rc::Rc};

use gpui_kit::{
    AnyElement, AnyView, App, AppContext, Bounds, Context, Div, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Rems, Render, Role,
    ScrollHandle, ScrollStrategy, Stateful, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, WeakEntity, Window,
    base::input::InputEvent,
    canvas,
    component::{input::InputState, v_flex},
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_domain::{
    Capability, ConversationId, Due, End, Filter, GoalId, Group, Grouping, Layout, MeetingId,
    Overview, ProjectId, Row, Scope, Sort, TagId, TaskId, ViewId, ViewSetup, Workspace, covers,
    grouped, rows, select,
};
use inupm_ui::{Marks, StartRing, recount_list, start_list_at, text};

use crate::{
    AskApproval, CONTEXT, CancelDrag, ChangeDue, ChangeOwner, ChangePriority, ChangeRepeat,
    ChangeStatus, ChangeTags, ChooseHelpers, ChooseView, CreateTask, DeleteTask, DuplicateTask,
    DuplicateWithParts, EarlierDue, EarlierStart, Find, LaterDue, LaterStart, LookCloser,
    LookWider, MoveDown, MoveLeft, MoveRight, MoveTask, MoveUp, NextMonth, OpenTask, PeekTask,
    PreviousMonth, RelateTask, SelectLeft, SelectNext, SelectPrevious, SelectRight, ShareTask,
    TaskAction, ToggleWeek, ToggleWhole,
    agenda::Agenda,
    board::{Column, DropSpot, Landing},
    menus::{self, Floating, Property},
    month::MonthState,
    timeline::TimelineState,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TasksEvent {
    /// Show the task. `focus` moves the keyboard there too.
    Open {
        task: TaskId,
        focus: bool,
    },
    /// Show the task, or hide it when it is already shown.
    Peek(TaskId),
    Act(TaskId, TaskAction),
    /// The selection moved. An open task panel should follow.
    Selected(TaskId),
    /// Show a goal that the project works towards.
    OpenGoal(GoalId),
    OpenMeeting {
        meeting: MeetingId,
        focus: bool,
    },
    /// Go to a channel that works on the project.
    OpenChat(ConversationId),
    /// Show another side of the project.
    ShowTab(ProjectId, ProjectTab),
    /// Show the statuses, fields, and templates of the project.
    SetUp(ProjectId),
    /// Say who the project is for and how it goes.
    Describe(ProjectId),
    /// Say who works on the project.
    ChoosePeople(ProjectId),
    /// Show what people said about how the project goes.
    ReadUpdates(ProjectId),
    /// Copy how the project is doing.
    CopyReport(ProjectId),
    /// Open an archived project again.
    Reopen(ProjectId),
    Create {
        project: Option<ProjectId>,
        /// Where it starts out, for example in a column.
        group: Option<Group>,
        due: Option<Due>,
    },
}

/// The sides of a project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProjectTab {
    #[default]
    Tasks,
    Files,
    Docs,
}

impl ProjectTab {
    pub fn is_offered(self, data: &Workspace) -> bool {
        match self {
            Self::Tasks => true,
            Self::Files => data.offers(Capability::Files),
            Self::Docs => data.offers(Capability::Documents),
        }
    }
}

/// Where an element was drawn last.
pub type Spot = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Below this width the header shows icons without words, to leave room for
/// the title.
const COMPACT: Rems = rems(38.75);
/// Below this width the layouts are icons too.
const SNUG: Rems = rems(47.);
/// From this width on, a person and a tag are one click away. Below it they
/// are in the menu with the other filters.
const WIDE: Rems = rems(60.);
/// From this width on, every layout has its name.
const ROOMY: Rems = rems(68.);

/// How much room a page has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Width {
    Compact,
    Snug,
    Medium,
    Wide,
    Roomy,
}

/// One page of tasks: the current member's own, or a project's.
pub struct TasksView {
    pub(crate) workspace: Entity<Workspace>,
    pub(crate) scope: Scope,
    setup: ViewSetup,
    pub(crate) overview: Overview,
    pub(crate) overview_scroll: (ScrollHandle, Marks),
    /// The saved view that the page started from.
    view: Option<ViewId>,
    views_spot: Spot,
    /// The tags on this page, by name.
    tags: Vec<TagId>,
    folded: Vec<Group>,
    search: Entity<InputState>,
    pub(crate) selected: Option<TaskId>,
    pub(crate) rows: Vec<Row>,
    pub(crate) list_scroll: UniformListScrollHandle,
    pub(crate) columns: Vec<Column>,
    pub(crate) board_scroll: ScrollHandle,
    pub(crate) month: MonthState,
    pub(crate) timeline: TimelineState,
    pub(crate) to_reveal: Option<TaskId>,
    pub(crate) drop_spot: Option<DropSpot>,
    /// Only meaningful while a drag is active.
    pub(crate) dragging: Option<TaskId>,
    pub(crate) landed: Option<Landing>,
    /// Where the selected task was drawn, to open its menus there.
    pub(crate) selected_bounds: Spot,
    menu: Option<Floating>,
    calendar: Option<Floating>,
    tag_picker: Option<Floating>,
    /// How many projects were archived when the data changed last.
    archived_count: usize,
    pub(crate) width: Width,
    /// Whether anyone helps with a task on this page, which takes a column.
    pub(crate) has_helpers: bool,
    /// Stands here instead of the tasks.
    page: Option<(ProjectTab, AnyView)>,
    pub(crate) focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<TasksEvent> for TasksView {}

impl Focusable for TasksView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TasksView {
    pub fn new(
        workspace: Entity<Workspace>,
        scope: Scope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(text("task.search")));
        let archived_count = workspace.read(cx).archived_projects().len();
        let subscriptions = [
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow_archived(window, cx);
                this.arrange(cx);
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, search, event, window, cx| match event {
                    InputEvent::Change => {
                        this.setup.filter.query = search.read(cx).value().into();
                        this.arrange(cx);
                    }
                    InputEvent::PressEnter { .. } => {
                        this.focus.focus(window, cx);
                        if !this.is_selection_shown() {
                            this.step(true, cx);
                        }
                    }
                    _ => {}
                },
            ),
        ];
        let now = workspace.read(cx).now();
        let mut this = Self {
            workspace,
            scope,
            setup: ViewSetup::first(scope),
            overview: Overview::default(),
            overview_scroll: Default::default(),
            view: None,
            views_spot: Rc::default(),
            tags: Vec::new(),
            folded: vec![],
            search,
            selected: None,
            rows: Vec::new(),
            list_scroll: UniformListScrollHandle::new(),
            columns: Vec::new(),
            board_scroll: ScrollHandle::new(),
            month: MonthState::new(now.date().0),
            timeline: TimelineState::new(now.day()),
            to_reveal: None,
            drop_spot: None,
            dragging: None,
            landed: None,
            selected_bounds: Rc::default(),
            menu: None,
            calendar: None,
            tag_picker: None,
            archived_count,
            width: Width::Medium,
            has_helpers: false,
            page: None,
            focus: cx.focus_handle().tab_stop(true),
            _subscriptions: subscriptions,
        };
        this.arrange(cx);
        this
    }

    /// Shows another side of the project below its name, or its tasks.
    pub fn set_page(&mut self, page: Option<(ProjectTab, AnyView)>, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    /// The project whose overview is on screen.
    pub fn shown_overview(&self) -> Option<ProjectId> {
        match self.scope {
            Scope::Project(id) if self.page.is_none() && self.layout() == Layout::Overview => {
                Some(id)
            }
            _ => None,
        }
    }

    pub fn layout(&self) -> Layout {
        self.setup.layout
    }

    pub(crate) fn is_compact(&self) -> bool {
        self.width == Width::Compact
    }

    pub(crate) fn is_snug(&self) -> bool {
        self.width <= Width::Snug
    }

    pub fn selected(&self) -> Option<TaskId> {
        self.selected
    }

    /// Tasks on screen in display order, from the first column or day to the
    /// last.
    pub fn shown(&self) -> Vec<TaskId> {
        match self.setup.layout {
            Layout::List => self
                .rows
                .iter()
                .filter_map(|row| match row {
                    Row::Task(id) => Some(*id),
                    Row::Heading { .. } => None,
                })
                .collect(),
            Layout::Board => self
                .columns
                .iter()
                .flat_map(|column| column.tasks.iter().copied())
                .collect(),
            Layout::Calendar => self.month.shown().collect(),
            Layout::Timeline => self.timeline_shown(),
            Layout::Overview => Vec::new(),
        }
    }

    /// Whether the page can select a task. The calendar turns to its month.
    pub fn holds(&self, id: TaskId) -> bool {
        match self.setup.layout {
            Layout::Calendar => self.month.agenda.find(id).is_some(),
            _ => self.shown().contains(&id),
        }
    }

    /// Puts a row at the top: of the list, or of every column of the board. Not
    /// every layout has rows.
    pub fn scroll_to_row(&mut self, row: usize, cx: &mut Context<Self>) {
        match self.setup.layout {
            Layout::List => start_list_at(&self.list_scroll, row, px(0.)),
            Layout::Board => self.columns.iter().for_each(|column| column.scroll_to(row)),
            Layout::Timeline => start_list_at(&self.timeline.scroll, row, px(0.)),
            Layout::Calendar | Layout::Overview => {}
        }
        cx.notify();
    }

    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        self.setup.layout = layout;
        self.arrange(cx);
        if let Some(id) = self.selected {
            self.reveal(id);
        }
    }

    fn set_grouping(&mut self, grouping: Grouping, cx: &mut Context<Self>) {
        self.setup.grouping = grouping;
        self.arrange(cx);
        if let Some(id) = self.selected {
            self.reveal(id);
        }
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| {
            search.set_placeholder(text("task.search"), window, cx);
        });
    }

    /// Selects a task, brings it into view, and tells the owner of the page.
    pub fn select(&mut self, id: TaskId, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.reveal(id);
        cx.emit(TasksEvent::Selected(id));
        cx.notify();
    }

    /// Closes what would change the selected task once its project was archived
    /// from elsewhere.
    fn follow_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let count = data.archived_projects().len();
        let has_more = std::mem::replace(&mut self.archived_count, count) < count;
        let is_fixed = self.selected.is_some_and(|id| !data.can_change_task(id));
        if !has_more || !is_fixed {
            return;
        }
        let open = [&mut self.menu, &mut self.calendar, &mut self.tag_picker];
        let had_any = open.map(|it| it.take().is_some()).contains(&true);
        if had_any && self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
    }

    /// Follows the data and the filters. Everything drawn comes from here.
    pub(crate) fn arrange(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let before = self.selected;
        let scope = self.scope;
        let is_here = |id| data.task(id).is_some_and(|task| covers(scope, task, data));
        if let Some(id) = self.selected
            && !is_here(id)
        {
            // It was deleted, moved, or given away. The keyboard goes on from
            // where it was.
            let shown = self.shown();
            let ix = shown.iter().position(|other| *other == id);
            self.selected = ix.and_then(|ix| {
                let (before, after) = shown.split_at(ix);
                let mut near = after.iter().chain(before.iter().rev());
                near.find(|id| is_here(**id)).copied()
            });
        }
        self.tags = tags_on_page(data, self.scope);
        // A merged tag goes on as the other one, and a deleted one filters
        // nothing.
        self.setup.filter = self.setup.filter.living(data);
        let tasks = select(data, self.scope, &self.setup.filter, self.setup.sort);
        let grouping = self.grouping();
        self.has_helpers = tasks.iter().any(|task| task.helpers().next().is_some());
        let count = self.rows.len();
        match self.setup.layout {
            Layout::Overview => {
                if let Scope::Project(project) = self.scope {
                    self.overview = data.overview(project);
                }
            }
            Layout::List => {
                self.rows = rows(data, &tasks, (scope, grouping), &self.folded);
                recount_list(&self.list_scroll, count, self.rows.len());
            }
            Layout::Timeline => {
                let dated = tasks.iter().filter(|task| task.due.is_some()).copied();
                let dated: Vec<_> = dated.collect();
                self.rows = rows(data, &dated, (scope, grouping), &self.folded);
                recount_list(&self.timeline.scroll, count, self.rows.len());
                self.timeline.follow(&self.rows);
                self.month.agenda = Agenda::new(&tasks);
            }
            Layout::Board => {
                let groups = grouped(data, &tasks, scope, grouping).into_iter();
                self.columns = groups
                    .map(|(group, tasks)| {
                        // A column that stays keeps its scroll position.
                        let own = self.columns.iter().position(|it| it.group == group);
                        let own = own.map(|ix| self.columns.swap_remove(ix));
                        let mut column = own.unwrap_or_else(|| Column::new(group));
                        column.fill(tasks);
                        column
                    })
                    .collect();
            }
            Layout::Calendar => {
                let agenda = Agenda::new(&tasks);
                // A task that was on screen stays there when its date changes,
                // and the next one after a deletion can be weeks away. Finished
                // work moves within its day, which matters only in view.
                let moved = self.selected.filter(|id| {
                    let (from, to) = (self.month.agenda.find(*id), agenda.find(*id));
                    let slots = (from.map(|from| from.0), to.map(|to| to.0));
                    let was_seen = self.month.in_sight.get() == Some(*id);
                    self.is_selection_shown()
                        && (slots.0 != slots.1 || before != Some(*id) || was_seen && from != to)
                });
                self.month.agenda = agenda;
                if let Some(id) = moved {
                    self.month.reveal(id);
                }
            }
        }
        cx.notify();
    }

    /// What the rows or columns on screen are grouped by.
    pub(crate) fn grouping(&self) -> Grouping {
        self.setup.grouping.on(self.setup.layout)
    }

    pub(crate) fn is_arranged_by_hand(&self) -> bool {
        self.setup.sort == Sort::Manual
    }

    /// Shows the page in another way, as if it was just opened like that.
    pub(crate) fn start_over(
        &mut self,
        setup: ViewSetup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view = None;
        self.setup = setup;
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.arrange(cx);
        self.scroll_to_row(0, cx);
    }

    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup.filter = Filter::default();
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.arrange(cx);
    }

    pub(crate) fn update_task(
        &self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Workspace) -> bool,
    ) {
        menus::edit(&self.workspace, cx, edit);
    }

    // Selection

    pub(crate) fn is_selection_shown(&self) -> bool {
        self.selected.is_some_and(|id| self.shown().contains(&id))
    }

    /// The task that Enter and Space are meant for. A focused heading or
    /// button inside the list keeps those keys.
    fn task_with_keyboard(&self, window: &Window) -> Option<TaskId> {
        self.selected
            .filter(|_| self.focus.is_focused(window) && self.is_selection_shown())
    }

    /// Shows on the first task that the keyboard starts there.
    pub(crate) fn start_ring(&self, id: TaskId, corner: Rems) -> Vec<AnyElement> {
        let is_start = self.first_shown() == Some(id) && !self.is_selection_shown();
        if !is_start {
            return Vec::new();
        }
        // A menu that a key opens belongs beside it.
        let spot = note_bounds(&self.selected_bounds).into_any_element();
        let ring = StartRing::new(&self.focus, corner).into_any_element();
        vec![spot, ring]
    }

    /// Selects the task with the outline, so that a key means what it shows.
    pub(crate) fn take_start(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.focus.is_focused(window)
            && !self.is_selection_shown()
            && let Some(id) = self.first_shown()
        {
            self.select(id, cx);
        }
    }

    fn first_shown(&self) -> Option<TaskId> {
        match self.setup.layout {
            Layout::List => self.rows.iter().find_map(|row| match row {
                Row::Task(id) => Some(*id),
                Row::Heading { .. } => None,
            }),
            Layout::Board => {
                let mut tasks = self.columns.iter().flat_map(|column| &column.tasks);
                tasks.next().copied()
            }
            _ => self.shown().first().copied(),
        }
    }

    /// Column and position of the selected card.
    fn selected_card(&self) -> Option<(usize, usize)> {
        let id = self.selected?;
        self.columns
            .iter()
            .enumerate()
            .find_map(|(column, tasks)| Some((column, tasks.position(id)?)))
    }

    /// The selected card, when the board is on screen.
    pub(crate) fn board_selection(&self) -> Option<(usize, usize)> {
        (self.setup.layout == Layout::Board)
            .then(|| self.selected_card())
            .flatten()
    }

    fn reveal(&mut self, id: TaskId) {
        match self.setup.layout {
            Layout::List => {
                if let Some(ix) = self.rows.iter().position(|row| *row == Row::Task(id)) {
                    self.list_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                }
            }
            Layout::Board => self.reveal_card(id),
            Layout::Calendar => self.month.reveal(id),
            Layout::Timeline => self.reveal_bar(id),
            Layout::Overview => {}
        }
    }

    /// Moves the selection down or up, within a column on the board. In the
    /// calendar it goes on into other months.
    pub(crate) fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let ids = match (self.setup.layout, self.selected_card()) {
            (Layout::Board, Some((column, _))) => self.columns[column].tasks.clone(),
            (Layout::Calendar, _) => match self.selected.filter(|_| self.is_selection_shown()) {
                Some(id) => self.month.path(id),
                None => self.shown(),
            },
            _ => self.shown(),
        };
        let current = self
            .selected
            .and_then(|id| ids.iter().position(|other| *other == id));
        let next = match (current, forward) {
            (Some(ix), true) => ids.get(ix + 1),
            (Some(ix), false) => ix.checked_sub(1).and_then(|ix| ids.get(ix)),
            (None, _) => ids.first(),
        };
        let mut next = next.copied();
        if self.setup.layout == Layout::Calendar && ids.is_empty() {
            next = self.month.nearest();
        }
        if let Some(id) = next {
            self.select(id, cx);
        }
    }

    /// Moves the selection to the nearest column or day that has tasks, or the
    /// timeline to other days.
    fn step_column(&mut self, forward: bool, cx: &mut Context<Self>) {
        match self.setup.layout {
            Layout::List | Layout::Overview => return,
            Layout::Board => {}
            Layout::Calendar => return self.step_day(forward, cx),
            Layout::Timeline => return self.turn_days(false, forward, cx),
        }
        let Some((column, ix)) = self.selected_card() else {
            self.step(true, cx);
            return;
        };
        let mut others: Vec<&Column> = if forward {
            self.columns[column + 1..].iter().collect()
        } else {
            self.columns[..column].iter().rev().collect()
        };
        others.retain(|column| !column.tasks.is_empty());
        if let Some(tasks) = others.first().map(|column| &column.tasks) {
            let id = tasks[ix.min(tasks.len() - 1)];
            self.select(id, cx);
        }
    }

    fn turn_by_key(&mut self, forward: bool, cx: &mut Context<Self>) {
        match self.setup.layout {
            Layout::Calendar => self.turn_page(forward, cx),
            Layout::Timeline => self.turn_days(true, forward, cx),
            _ => cx.propagate(),
        }
    }

    pub(crate) fn click(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.focus.focus(window, cx);
        cx.emit(TasksEvent::Open {
            task: id,
            focus: false,
        });
        cx.notify();
    }

    pub(crate) fn create(&self, group: Option<Group>, cx: &mut Context<Self>) {
        self.create_due(group, None, cx);
    }

    pub(crate) fn create_due(
        &self,
        group: Option<Group>,
        due: Option<Due>,
        cx: &mut Context<Self>,
    ) {
        if !self.takes_tasks(cx) {
            return;
        }
        let project = match self.scope {
            Scope::Mine => None,
            Scope::Project(project) => Some(project),
            Scope::Channel(chat) => self.workspace.read(cx).channel_project(chat),
        };
        cx.emit(TasksEvent::Create {
            project,
            group,
            due,
        });
    }

    // Drawing

    /// Around the tasks, with everything the keyboard does there.
    fn render_area(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let area = div()
            .id("task-area")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .role(if self.layout() == Layout::Overview {
                Role::Group
            } else {
                Role::ListBox
            })
            .aria_label(text("nav.tasks"))
            .flex_1()
            .min_h_0()
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| {
                // Everything on the overview is a button.
                match this.layout() {
                    Layout::Overview => window.focus_next(cx),
                    _ => this.step(true, cx),
                }
            }))
            .on_action(
                cx.listener(|this, _: &SelectPrevious, window, cx| match this.layout() {
                    Layout::Overview => window.focus_prev(cx),
                    _ => this.step(false, cx),
                }),
            )
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.step_column(true, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.step_column(false, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, window, cx| {
                this.nudge(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveUp, window, cx| {
                this.nudge(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveRight, window, cx| {
                this.shift(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveLeft, window, cx| {
                this.shift(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextMonth, _, cx| {
                this.turn_by_key(true, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousMonth, _, cx| {
                this.turn_by_key(false, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleWeek, _, cx| {
                if this.setup.layout == Layout::Calendar {
                    this.show_by_month(!this.month.weeks.is_month(), cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenTask, window, cx| {
                let start = this.first_shown().filter(|_| this.focus.is_focused(window));
                match this.task_with_keyboard(window).or(start) {
                    Some(task) => cx.emit(TasksEvent::Open { task, focus: true }),
                    None => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|this, _: &PeekTask, window, cx| {
                this.take_start(window, cx);
                match this.task_with_keyboard(window) {
                    Some(task) => cx.emit(TasksEvent::Peek(task)),
                    None => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|this, _: &ChangeStatus, window, cx| {
                this.choose(Property::Status, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChangeOwner, window, cx| {
                this.choose(Property::Owner, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChangePriority, window, cx| {
                this.choose(Property::Priority, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChangeDue, window, cx| {
                this.choose(Property::Due, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChangeRepeat, window, cx| {
                this.choose_repeat(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChooseView, window, cx| {
                this.choose_view(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChangeTags, window, cx| {
                this.choose_tags(window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveTask, window, cx| {
                if this.workspace.read(cx).offers(Capability::TaskDetails) {
                    this.choose(Property::Project, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CreateTask, _, cx| {
                this.create(None, cx);
            }))
            .on_action(cx.listener(|this, _: &CancelDrag, window, cx| {
                this.cancel_drag(window, cx);
            }));
        Self::listen_for_days(Self::listen_for_acts(area, cx), cx)
    }

    /// The keys of the timeline.
    fn listen_for_days(area: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        area.on_action(cx.listener(|this, _: &LookCloser, window, cx| {
            this.zoom_by_key(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &LookWider, window, cx| {
            this.zoom_by_key(false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &EarlierStart, _, cx| {
            this.stretch_bar(End::Start, false, cx);
        }))
        .on_action(cx.listener(|this, _: &LaterStart, _, cx| {
            this.stretch_bar(End::Start, true, cx);
        }))
        .on_action(cx.listener(|this, _: &EarlierDue, _, cx| {
            this.stretch_bar(End::Due, false, cx);
        }))
        .on_action(cx.listener(|this, _: &LaterDue, _, cx| {
            this.stretch_bar(End::Due, true, cx);
        }))
    }

    /// The keys that end in [`TasksEvent::Act`].
    fn listen_for_acts(area: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        area.on_action(cx.listener(|this, _: &ChooseHelpers, window, cx| {
            this.act_by_key(|_, _| TaskAction::Helpers, window, cx);
        }))
        .on_action(cx.listener(|this, _: &RelateTask, window, cx| {
            this.act_by_key(|_, _| TaskAction::Relate, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleWhole, window, cx| {
            this.act_by_key(TaskAction::toggle_whole, window, cx);
        }))
        .on_action(cx.listener(|this, _: &DuplicateTask, window, cx| {
            this.act_by_key(|_, _| TaskAction::Duplicate, window, cx);
        }))
        .on_action(cx.listener(|this, _: &DuplicateWithParts, window, cx| {
            this.act_by_key(|_, _| TaskAction::DuplicateWithParts, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShareTask, window, cx| {
            this.act_by_key(|_, _| TaskAction::Share, window, cx);
        }))
        .on_action(cx.listener(|this, _: &AskApproval, window, cx| {
            this.act_by_key(|_, _| TaskAction::AskApproval, window, cx);
        }))
        .on_action(cx.listener(|this, _: &DeleteTask, window, cx| {
            // This needs a selection that nobody can miss.
            if this.task_with_keyboard(window).is_some() {
                this.act_by_key(|_, _| TaskAction::Delete, window, cx);
            }
        }))
    }
}

impl Render for TasksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = match self.setup.layout {
            Layout::List => self.rows.is_empty(),
            // An empty board still offers its columns, unless a filter hides everything.
            Layout::Board => {
                self.setup.filter.is_active()
                    && self.columns.iter().all(|column| column.tasks.is_empty())
            }
            Layout::Calendar => self.setup.filter.is_active() && self.month.agenda.is_empty(),
            Layout::Timeline => self.month.agenda.is_empty(),
            Layout::Overview => false,
        };
        let body = match self.setup.layout {
            _ if is_empty => self.render_empty(cx).into_any_element(),
            Layout::List => self.render_list(cx).into_any_element(),
            Layout::Board => self.render_board(window, cx).into_any_element(),
            Layout::Calendar => self.render_month(window, cx).into_any_element(),
            Layout::Timeline => self.render_timeline(window, cx).into_any_element(),
            Layout::Overview => self.render_overview(cx).into_any_element(),
        };
        let is_overview = self.layout() == Layout::Overview;
        let page = self.page.as_ref().map(|(_, page)| page.clone());
        if let Some(page) = page {
            return v_flex()
                .size_full()
                .relative()
                .child(self.render_header(cx))
                .child(div().flex_1().min_h_0().child(page))
                .children(self.render_archived(cx))
                .child(watch_width(cx.entity().downgrade()));
        }
        let has_header = !matches!(self.scope, Scope::Channel(_));
        v_flex()
            .size_full()
            .relative()
            .key_context("Tasks")
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                if this.layout() == Layout::Overview {
                    // Only the other layouts have a field to search in.
                    this.set_layout(Layout::List, cx);
                }
                this.search
                    .update(cx, |search, cx| search.focus(window, cx));
            }))
            .when(has_header, |page| page.child(self.render_header(cx)))
            .when(!is_overview, |page| {
                page.child(self.render_tools(cx))
                    .children(self.render_chips(cx))
            })
            .child(self.render_area(cx).relative().child(body))
            .children(self.render_archived(cx))
            .children(self.menu.as_ref().map(Floating::render))
            .children(self.calendar.as_ref().map(Floating::render))
            .children(self.tag_picker.as_ref().map(Floating::render))
            .child(watch_width(cx.entity().downgrade()))
    }
}

/// Notes how much room the page has. The width is known only while drawing, so
/// the change waits for the next frame.
fn watch_width(view: WeakEntity<TasksView>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let is_below = |limit: Rems| bounds.size.width < limit.to_pixels(window.rem_size());
            let width = if is_below(COMPACT) {
                Width::Compact
            } else if is_below(SNUG) {
                Width::Snug
            } else if is_below(WIDE) {
                Width::Medium
            } else if is_below(ROOMY) {
                Width::Wide
            } else {
                Width::Roomy
            };
            // An error means the page closed.
            if view
                .read_with(cx, |view, _| view.width != width)
                .unwrap_or(false)
            {
                window.on_next_frame(move |_, cx| {
                    _ = view.update(cx, |view, cx| {
                        view.width = width;
                        cx.notify();
                    });
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .w_full()
    .h_0()
}

/// Notes where an element is drawn. Put it inside that element.
pub fn note_bounds(cell: &Spot) -> impl IntoElement + use<> {
    let cell = cell.clone();
    canvas(move |bounds, _, _| cell.set(Some(bounds)), |_, (), _, _| {})
        .absolute()
        .size_full()
}

fn tags_on_page(data: &Workspace, scope: Scope) -> Vec<TagId> {
    let tasks = select(data, scope, &Filter::default(), Sort::Manual);
    let used: HashSet<_> = tasks.iter().flat_map(|task| data.tags_on(task)).collect();
    let mut tags: Vec<_> = used.into_iter().filter_map(|id| data.tag(id)).collect();
    tags.sort_by_key(|tag| tag.name.to_lowercase());
    tags.into_iter().map(|tag| tag.id).collect()
}
