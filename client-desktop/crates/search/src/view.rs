use std::{cell::Cell, ops::Range, rc::Rc};

use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, UniformListScrollHandle,
    Window,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::InputState,
        live_region::LiveRegion,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems, uniform_list,
};
use inupm_domain::{
    Capability, CommentId, DocId, FileId, FilePlace, FileScope, Finder, GoalId, LooksAt,
    MessageFilter, MessagePath, Query, Reach, Results, TaskId, Workspace,
};
use inupm_ui::{
    DOC_ROW, IconTile, Returns, Sight, TypeScale, app_tokens, doc_label, exact_list,
    files::{FILE_ROW, file_label},
    list_sight, recount_list, return_list, side_tab, side_tabs, soft_input, text, text_count,
};

use crate::{CONTEXT, ClearSearch, Focus, OpenResult, SelectNext, SelectPrevious, row::Found};

/// Every row has one height, so any number of them scrolls at the same cost.
pub(crate) const ROW: f32 = 4.75;

/// More than this needs no exact number in a tab.
const MOST: usize = 999;

/// What someone looks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchKind {
    #[default]
    Messages,
    Files,
    Docs,
    /// On tasks.
    Comments,
    Goals,
}

impl SearchKind {
    fn is_offered(self, data: &Workspace) -> bool {
        match self {
            Self::Messages => true,
            Self::Files => data.offers(Capability::Files),
            Self::Docs => data.offers(Capability::Documents),
            Self::Comments => data.offers(Capability::Comments),
            Self::Goals => data.can_set_goals(),
        }
    }

    pub const ALL: [Self; 5] = [
        Self::Messages,
        Self::Files,
        Self::Docs,
        Self::Comments,
        Self::Goals,
    ];

    /// The id of its tab and the key of its name.
    const fn tab(self) -> (&'static str, &'static str) {
        match self {
            Self::Messages => ("find-messages", "tabs.messages"),
            Self::Files => ("find-files", "tabs.files"),
            Self::Docs => ("find-docs", "tabs.docs"),
            Self::Comments => ("find-comments", "tabs.comments"),
            Self::Goals => ("find-goals", "tabs.goals"),
        }
    }

    const fn row_height(self) -> f32 {
        match self {
            Self::Messages | Self::Comments | Self::Goals => ROW,
            Self::Files => FILE_ROW,
            Self::Docs => DOC_ROW,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundRow {
    Message(MessagePath),
    File(FilePlace, FileId),
    Doc(DocId),
    Comment(TaskId, CommentId),
    Goal(GoalId),
}

impl FoundRow {
    fn number(&self) -> u64 {
        match self {
            Self::Message(path) => path.id.0,
            Self::File(_, id) => id.0,
            Self::Doc(id) => id.0,
            Self::Comment(_, id) => id.0,
            Self::Goal(id) => id.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SearchEvent {
    /// Go to a message or a reply.
    Open(MessagePath),
    OpenFile(FilePlace, FileId),
    OpenDoc(DocId),
    OpenComment(TaskId, CommentId),
    OpenGoal(GoalId),
    /// Ask for the first or the last day, near this point.
    PickDay(Edge, Point<Pixels>),
}

/// One end of the days in which something was said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    First,
    Last,
}

/// Finds what was written anywhere by its words, its author, its place, and its
/// day.
pub struct SearchView {
    pub(crate) workspace: Entity<Workspace>,
    finder: Finder,
    pub(crate) field: Entity<InputState>,
    pub(crate) query: Query,
    pub(crate) filter: MessageFilter,
    pub(crate) kind: SearchKind,
    /// What fits of the kind on screen, newest first.
    found: Vec<FoundRow>,
    /// How much fits of every kind, in the order of the tabs. Without words and
    /// filters it says nothing.
    counts: Option<[usize; 5]>,
    /// How much of what fits is in the list.
    results: Results<()>,
    /// Where the results came from when this page asked last.
    looked_at: LooksAt,
    pub(crate) selected: Option<FoundRow>,
    /// The corner below the filter for days, where its calendar opens.
    pub(crate) when_corner: Rc<Cell<Point<Pixels>>>,
    /// The keyboard moved the selection since the search began.
    has_stepped: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<SearchEvent> for SearchView {}

impl Focusable for SearchView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Returns for SearchView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let id = |ix: usize| self.found.get(ix).map(FoundRow::number);
        let sight = list_sight(&self.scroll, self.found.len(), id);
        sight.into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        return_list(
            &self.scroll,
            sights,
            self.found.iter().map(FoundRow::number),
        );
        cx.notify();
    }
}

impl SearchView {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field =
            cx.new(|cx| InputState::new(window, cx).placeholder(text("search.placeholder")));
        let subscriptions = [
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
            cx.subscribe(&field, |this, field, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = Query::new(&field.read(cx).value());
                    this.start_over(cx);
                }
            }),
            cx.on_release(|this, cx| {
                this.workspace
                    .update(cx, |data, _| data.stop_looking(this.finder));
            }),
        ];
        Self {
            finder: Finder(cx.entity_id().as_u64()),
            workspace,
            field,
            query: Query::default(),
            filter: MessageFilter::default(),
            kind: SearchKind::default(),
            found: Vec::new(),
            counts: None,
            results: Results::default(),
            looked_at: LooksAt::Everything,
            when_corner: Rc::default(),
            selected: None,
            has_stepped: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Messages on screen, newest first.
    pub fn found(&self) -> Vec<MessagePath> {
        let messages = self.found.iter().filter_map(|row| match row {
            FoundRow::Message(path) => Some(*path),
            _ => None,
        });
        messages.collect()
    }

    /// Everything on screen, whatever its kind.
    pub fn rows(&self) -> &[FoundRow] {
        &self.found
    }

    /// The selected message.
    pub fn selected(&self) -> Option<MessagePath> {
        match self.selected? {
            FoundRow::Message(path) => Some(path),
            _ => None,
        }
    }

    /// How much of what fits is in the list.
    pub fn reach(&self) -> Reach {
        self.results.reach
    }

    pub fn kind(&self) -> SearchKind {
        self.kind
    }

    /// Looks for something else with the same words and filters.
    pub fn show(&mut self, kind: SearchKind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.start_over(cx);
    }

    pub fn words(&self, cx: &App) -> SharedString {
        self.field.read(cx).value()
    }

    pub fn filter(&self) -> MessageFilter {
        self.filter
    }

    /// Starts a new search.
    pub fn search(
        &mut self,
        words: impl Into<SharedString>,
        filter: MessageFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = words.into();
        self.query = Query::new(&words);
        self.filter = filter;
        self.field
            .update(cx, |field, cx| field.set_value(words, window, cx));
        self.start_over(cx);
    }

    /// Moves the keyboard to the field, ready to type something else.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.set_placeholder(text("search.placeholder"), window, cx);
        });
    }

    /// Shows other results from the newest on.
    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.ask(cx);
        self.selected = None;
        self.has_stepped = false;
        self.arrange(cx);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Asks a server, if the workspace is on one that can answer.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let words = self.field.read(cx).value();
        let (finder, filter, is_idle) = (self.finder, self.filter, self.is_idle());
        self.looked_at = self.workspace.update(cx, |data, cx| {
            let everywhere = FileScope::Everywhere;
            let mut is_new = data.look_for_messages(finder, &words, filter, false);
            if is_idle {
                is_new |= data.stop_looking(finder);
            } else {
                is_new |= data.look_for_comments(finder, &words, filter);
            }
            if !is_idle && data.offers(Capability::Files) {
                is_new |= data.look_for_files(finder, &words, everywhere, None, filter);
            }
            if is_new {
                cx.notify();
            }
            data.looks_at()
        });
    }

    /// Asks again once a server can answer.
    fn follow_connection(&mut self, cx: &mut Context<Self>) {
        let now = self.workspace.read(cx).looks_at();
        if now != self.looked_at {
            self.looked_at = now;
            if now == LooksAt::Server {
                self.ask(cx);
            }
        }
    }

    /// Follows the data. Rows that come or go above a reader who has scrolled
    /// do not move what they see.
    fn follow(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.follow_connection(cx);
        let handle = self.scroll.0.borrow().base_handle.clone();
        let mut offset = handle.offset();
        let row = rems(self.kind.row_height()).to_pixels(window.rem_size());
        let is_above = |ix: &usize| row * (ix + 1) <= -offset.y;
        let top = (0..self.found.len()).take_while(is_above).count();
        let first = self.found.get(top).copied();
        self.arrange(cx);
        let now = self.found.iter().position(|path| Some(*path) == first);
        if let Some(now) = now
            && offset.y < px(0.)
        {
            offset.y += row * top - row * now;
            handle.set_offset(offset);
        }
    }

    /// Finds what fits the words and the filters. A selected message that
    /// is gone hands the selection to the one that took its place.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let place = self.position().unwrap_or(0);
        // A private channel someone left is no longer a place to look in.
        let data = self.workspace.read(cx);
        self.filter.place = self.filter.place.filter(|id| data.is_visible(*id));
        let data = self.workspace.read(cx);
        // Someone who becomes a guest has no goals to look for.
        if !self.kind.is_offered(data) {
            self.kind = SearchKind::Messages;
        }
        let lists = SearchKind::ALL.map(|kind| {
            // Without a question the tabs show no counts, so one list is enough.
            let is_needed = !self.is_idle() || kind == self.kind;
            if is_needed {
                self.find(kind, data)
            } else {
                Results::default()
            }
        });
        self.counts = (!self.is_idle()).then(|| lists.each_ref().map(|it| it.count));
        let mut lists = SearchKind::ALL.into_iter().zip(lists);
        let shown = lists.find(|(kind, _)| *kind == self.kind);
        let shown = shown.map_or_default(|(_, results)| results);
        let count = self.found.len();
        (self.found, self.results) = shown.split();
        recount_list(&self.scroll, count, self.found.len());
        if self.position().is_none() {
            let last = self.found.len().saturating_sub(1);
            self.selected = self.found.get(place.min(last)).copied();
        }
        cx.notify();
    }

    fn is_looking(&self) -> bool {
        !self.is_idle() && self.results.reach == Reach::Looking
    }

    /// Whether nothing was asked for.
    pub(crate) fn is_idle(&self) -> bool {
        self.query.is_blank() && !self.filter.is_active()
    }

    fn find(&self, kind: SearchKind, data: &Workspace) -> Results<FoundRow> {
        let (query, filter) = (&self.query, self.filter);
        match kind {
            SearchKind::Messages => {
                let here = data.find_messages(query, filter);
                let found = data.with_found_messages(self.finder, here);
                found.map(FoundRow::Message)
            }
            SearchKind::Files => {
                let here = data.find_shared_files(query, filter);
                let found = data.with_found_files(self.finder, here);
                found.map(|it| FoundRow::File(it.place, it.file.id))
            }
            SearchKind::Docs => {
                let found = data.find_written_docs(query, filter).into_iter();
                found
                    .map(|doc| FoundRow::Doc(doc.id))
                    .collect::<Vec<_>>()
                    .into()
            }
            SearchKind::Comments => {
                let here = data.find_comments(query, filter);
                let found = data.with_found_comments(self.finder, here);
                found.map(|(task, id)| FoundRow::Comment(task, id))
            }
            SearchKind::Goals => {
                let found = data.find_goals(query, filter).into_iter();
                found.map(FoundRow::Goal).collect::<Vec<_>>().into()
            }
        }
    }

    pub(crate) fn open(&mut self, row: FoundRow, cx: &mut Context<Self>) {
        self.selected = Some(row);
        // Only words that led somewhere are worth keeping.
        let words = self.field.read(cx).value();
        self.workspace.update(cx, |data, cx| {
            if data.note_search(&words) {
                cx.notify();
            }
        });
        cx.emit(match row {
            FoundRow::Message(path) => SearchEvent::Open(path),
            FoundRow::File(place, file) => SearchEvent::OpenFile(place, file),
            FoundRow::Doc(id) => SearchEvent::OpenDoc(id),
            FoundRow::Comment(task, id) => SearchEvent::OpenComment(task, id),
            FoundRow::Goal(id) => SearchEvent::OpenGoal(id),
        });
        cx.notify();
    }

    fn position(&self) -> Option<usize> {
        let selected = self.selected?;
        self.found.iter().position(|path| *path == selected)
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let last = self.found.len().saturating_sub(1);
        let next = match (self.position(), forward) {
            (Some(ix), true) => (ix + 1).min(last),
            (Some(ix), false) => ix.saturating_sub(1),
            (None, _) => 0,
        };
        if let Some(path) = self.found.get(next) {
            self.selected = Some(*path);
            self.has_stepped = true;
            self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    pub(crate) fn set_filter(
        &mut self,
        filter: MessageFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.filter = filter;
        self.start_over(cx);
        // The menu that asked for this gives the keyboard back as it closes.
        cx.defer_in(window, |this, window, cx| {
            this.field.update(cx, |field, cx| field.focus(window, cx));
        });
    }

    /// Clears the words. Without any, the key means something else.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.read(cx).value().is_empty() {
            cx.propagate();
        } else {
            let filter = self.filter;
            self.search("", filter, window, cx);
        }
    }

    // Drawing

    fn render_header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let count = self.results.count as u64;
        let summary = match self.kind {
            SearchKind::Messages if self.is_idle() => text("search.hint"),
            SearchKind::Messages => text_count("search.one_found", "search.found", count),
            SearchKind::Files => text_count("files.one", "files.count", count),
            SearchKind::Docs => text_count("doc.one", "doc.count", count),
            SearchKind::Comments => text_count("search.one_comment", "search.comments", count),
            SearchKind::Goals => text_count("search.one_goal", "search.goals", count),
        };
        // The tabs say how much was found.
        let is_exact = self.counts.is_some_and(|_| self.results.count <= MOST);
        let after = match self.results.reach {
            _ if self.is_idle() => Some(summary.clone()),
            Reach::Looking => Some(text("search.looking")),
            Reach::OnlyLoaded => Some(text("search.only_loaded")),
            Reach::Whole => (!is_exact).then(|| summary.clone()),
        };
        // Whoever hears it has to know as well that this is not all.
        let summary: SharedString = match self.results.reach {
            Reach::OnlyLoaded if !self.is_idle() => {
                format!("{summary}. {}", text("search.only_loaded")).into()
            }
            _ => summary,
        };
        let kinds = SearchKind::ALL.into_iter().enumerate().map(|(ix, kind)| {
            let (id, name) = kind.tab();
            let count = self.counts.map(|counts| counts[ix]);
            let label = count.map_or_else(
                || text(name),
                |count| match count {
                    ..=MOST => format!("{} {count}", text(name)).into(),
                    _ => format!("{} {MOST}+", text(name)).into(),
                },
            );
            let show = cx.listener(move |this, _, window, cx| {
                this.show(kind, cx);
                this.field.update(cx, |field, cx| field.focus(window, cx));
            });
            (kind, side_tab(id, label, kind == self.kind, cx, show))
        });
        let data = self.workspace.read(cx);
        let kinds = kinds.filter_map(|(kind, tab)| kind.is_offered(data).then_some(tab));
        let kinds = side_tabs(kinds.collect(), after, cx);
        h_flex()
            .flex_none()
            .h(rems(4.75))
            .px_6()
            .gap_3()
            .child(IconTile::new(
                Icon::new(IconName::Search),
                app_tokens(cx).pastel(2),
                2.75,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().truncate().child(text("search.title")))
                    .child(
                        div()
                            .id("search-summary")
                            .test_support()
                            .aria_label(summary.clone())
                            .child(kinds)
                            .child(
                                LiveRegion::new("search-summary-status", summary)
                                    .absolute()
                                    .size_0()
                                    .overflow_hidden(),
                            ),
                    ),
            )
    }

    fn render_tools(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .flex_wrap()
            .px_6()
            .pb_4()
            .gap_2()
            .justify_between()
            .child(
                div().flex_1().min_w(rems(9.)).max_w(rems(30.)).child(
                    soft_input(&self.field, cx)
                        .large()
                        .cleanable(true)
                        .aria_label(text("search.placeholder"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .flex_wrap()
                    .gap_1()
                    .child(self.render_author_filter(cx))
                    .child(self.render_place_filter(cx))
                    .child(self.render_days_filter(cx))
                    .child(self.render_content_filter(cx)),
            )
    }

    /// The next page of what a server found.
    fn render_more(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let kind = self.kind;
        self.results.has_more.then(|| {
            h_flex().flex_none().py_2().justify_center().child(
                Button::new("more-results")
                    .ghost()
                    .label(text("search.more"))
                    .loading(self.results.is_loading)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let finder = this.finder;
                        this.workspace.update(cx, |data, cx| {
                            let is_new = match kind {
                                SearchKind::Comments => data.find_more_comments(finder),
                                _ => data.find_more(finder, kind == SearchKind::Files),
                            };
                            if is_new {
                                cx.notify();
                            }
                        });
                    })),
            )
        })
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "search-rows",
            self.found.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let rows = this.found.get(range).unwrap_or_default().to_vec();
                rows.into_iter()
                    .map(|row| this.render_row(row, cx))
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

    /// The keyboard stays in the field, so a reader has to be told which row it
    /// chose.
    fn render_choice(&self, cx: &App) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let selected = self.selected.filter(|_| self.has_stepped);
        let label = selected.and_then(|row| match row {
            FoundRow::Message(path) => {
                Found::message(path, &self.query, data).map(|found| found.label().into())
            }
            FoundRow::File(place, id) => {
                let found = data.found_file(place, id)?;
                Some(file_label(&found, data))
            }
            FoundRow::Doc(id) => data.doc(id).map(|doc| doc_label(doc, data)),
            FoundRow::Comment(task, id) => {
                let found = Found::comment(task, id, &self.query, data);
                found.map(|found| found.label().into())
            }
            FoundRow::Goal(id) => {
                Found::goal(id, &self.query, data).map(|found| found.label().into())
            }
        });
        let label: SharedString = label.unwrap_or_default();
        LiveRegion::new("search-choice", label)
            .absolute()
            .size_0()
            .overflow_hidden()
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_filtered = self.filter.is_active();
        let is_blank = self.query.is_blank();
        let (title, hint) = match (is_blank, is_filtered) {
            _ if self.is_looking() => ("search.looking", "search.looking_hint"),
            _ if self.kind == SearchKind::Files => ("files.no_match", "search.nothing_hint"),
            _ if self.kind == SearchKind::Docs => ("doc.no_match", "search.nothing_hint"),
            (false, _) | (_, true) if self.kind == SearchKind::Comments => {
                ("search.no_comment", "search.nothing_hint")
            }
            (false, _) | (_, true) if self.kind == SearchKind::Goals => {
                ("search.no_goal", "search.nothing_hint")
            }
            (true, false) => ("search.start", "search.start_hint"),
            (_, true) => ("search.nothing", "search.nothing_filtered"),
            (false, false) => ("search.nothing", "search.nothing_hint"),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .px_6()
            .child(IconTile::new(
                Icon::new(IconName::Search),
                app_tokens(cx).pastel(2),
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
            .children(self.is_idle().then(|| self.render_recent(cx)).flatten())
            .when(is_filtered, |empty| {
                empty.child(
                    Button::new("clear-search-filter")
                        .outline()
                        .border_color(cx.theme().border)
                        .label(text("search.clear_filter"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_filter(MessageFilter::default(), window, cx);
                        })),
                )
            })
    }
}

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.found.is_empty() {
            self.render_empty(cx).into_any_element()
        } else {
            self.render_list(cx).into_any_element()
        };
        v_flex()
            .size_full()
            .relative()
            .key_context(CONTEXT)
            // A click beside the controls leaves the keyboard in the field.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &OpenResult, _, cx| {
                if let Some(row) = this.selected {
                    this.open(row, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ClearSearch, window, cx| this.clear(window, cx)))
            .on_action(cx.listener(|this, _: &Focus, window, cx| this.focus(window, cx)))
            .child(self.render_header(cx))
            .child(self.render_tools(cx))
            .child(self.render_choice(cx))
            .child(
                div()
                    .id("search-list")
                    .role(Role::ListBox)
                    .aria_label(text("search.title"))
                    .flex_1()
                    .min_h_0()
                    .child(body),
            )
            .children(self.render_more(cx))
    }
}
