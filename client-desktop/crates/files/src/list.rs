//! Every file of a conversation, or of a project.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollStrategy,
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
    Capability, FileId, FileKind, FilePlace, FileScope, Finder, LooksAt, MessageFilter, Query,
    Reach, Results, Workspace,
};
use inupm_ui::{
    Choices, Chosen, FILTER_VALUE, IconTile, Returns, Sight, TypeScale, app_tokens, choose,
    code_of, exact_list,
    files::{FILE_ROW, file_kind_label, file_label, file_menu, file_row, is_shown, open_file},
    filter_button, list_sight, recount_list, return_list, soft_input, text, text_count, value_of,
};

use crate::{ClearSearch, Focus, LIST_CONTEXT, OpenFile, SelectNext, SelectPrevious, VisitFile};

const KINDS: [(&str, FileKind); 7] = [
    ("picture", FileKind::Picture),
    ("document", FileKind::Document),
    ("sheet", FileKind::Sheet),
    ("slides", FileKind::Slides),
    ("media", FileKind::Media),
    ("archive", FileKind::Archive),
    ("other", FileKind::Other),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesEvent {
    /// Show a picture large. The others are those of the list.
    ShowPicture {
        pictures: Vec<(FilePlace, FileId)>,
        first: FileId,
    },
    /// Go to the message, the comment, or the task that has a file.
    Visit(FilePlace),
}

/// The files of one place, with a search.
pub struct FilesView {
    workspace: Entity<Workspace>,
    finder: Finder,
    scope: FileScope,
    field: Entity<InputState>,
    kind: Option<FileKind>,
    /// The newest first.
    rows: Vec<(FilePlace, FileId)>,
    results: Results<()>,
    /// Where the files came from when this list asked last.
    looked_at: LooksAt,
    selected: Option<(FilePlace, FileId)>,
    /// The keyboard moved the selection since the search began.
    has_stepped: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<FilesEvent> for FilesView {}

impl Focusable for FilesView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Returns for FilesView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let id = |ix: usize| self.rows.get(ix).map(|(_, id)| id.0);
        let sight = list_sight(&self.scroll, self.rows.len(), id);
        sight.into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        return_list(&self.scroll, sights, self.rows.iter().map(|(_, id)| id.0));
        cx.notify();
    }

    fn chosen(&self, cx: &App) -> Chosen {
        let mut chosen = Chosen::default();
        if let Some(kind) = self.kind.and_then(|kind| code_of(&KINDS, &kind)) {
            chosen.add("kind", kind);
        }
        chosen.add_words(&self.field.read(cx).value());
        chosen
    }

    fn choose_again(&mut self, chosen: &Chosen, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = chosen.get("kind").and_then(|kind| value_of(&KINDS, kind));
        let words = chosen.words().to_owned();
        self.field
            .update(cx, |field, cx| field.set_value(words, window, cx));
        self.ask(cx);
        self.arrange(cx);
    }
}

impl FilesView {
    pub fn new(
        workspace: Entity<Workspace>,
        scope: FileScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("files.search")));
        let subscriptions = [
            cx.observe(&workspace, |this, _, cx| {
                let now = this.workspace.read(cx).looks_at();
                if now != this.looked_at {
                    this.looked_at = now;
                    if now == LooksAt::Server {
                        this.ask(cx);
                    }
                }
                this.arrange(cx);
            }),
            cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.start_over(cx);
                }
            }),
            cx.on_release(|this, cx| {
                this.workspace
                    .update(cx, |data, _| data.stop_looking(this.finder));
            }),
        ];
        let mut this = Self {
            finder: Finder(cx.entity_id().as_u64()),
            workspace,
            scope,
            field,
            kind: None,
            rows: Vec::new(),
            results: Results::default(),
            looked_at: LooksAt::Everything,
            selected: None,
            has_stepped: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.ask(cx);
        this.arrange(cx);
        this
    }

    /// Files on screen, the newest first.
    pub fn rows(&self) -> &[(FilePlace, FileId)] {
        &self.rows
    }

    pub fn selected(&self) -> Option<(FilePlace, FileId)> {
        self.selected
    }

    /// Moves the keyboard to the field.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.set_placeholder(text("files.search"), window, cx);
        });
        cx.notify();
    }

    fn query(&self, cx: &App) -> Query {
        Query::new(&self.field.read(cx).value())
    }

    /// Asks a server, if the workspace is on one that can answer.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let words = self.field.read(cx).value();
        let (finder, scope, kind) = (self.finder, self.scope, self.kind);
        self.looked_at = self.workspace.update(cx, |data, cx| {
            let all = MessageFilter::default();
            if data.offers(Capability::Files)
                && data.look_for_files(finder, &words, scope, kind, all)
            {
                cx.notify();
            }
            data.looks_at()
        });
    }

    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.ask(cx);
        self.selected = None;
        self.has_stepped = false;
        self.arrange(cx);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Follows the data. A selected file that is gone hands the selection to
    /// the one that took its place.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let place = self.position().unwrap_or(0);
        let query = self.query(cx);
        let data = self.workspace.read(cx);
        let here = data.find_files(self.scope, &query, self.kind);
        let found = data.with_found_files(self.finder, here);
        let count = self.rows.len();
        (self.rows, self.results) = found.map(|it| (it.place, it.file.id)).split();
        recount_list(&self.scroll, count, self.rows.len());
        if self.position().is_none() {
            let last = self.rows.len().saturating_sub(1);
            self.selected = self.rows.get(place.min(last)).copied();
        }
        cx.notify();
    }

    fn position(&self) -> Option<usize> {
        let selected = self.selected?;
        self.rows.iter().position(|it| *it == selected)
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        let next = match (self.position(), forward) {
            (Some(ix), true) => (ix + 1).min(last),
            (Some(ix), false) => ix.saturating_sub(1),
            (None, _) => 0,
        };
        if let Some(row) = self.rows.get(next) {
            self.selected = Some(*row);
            self.has_stepped = true;
            self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn set_kind(&mut self, kind: Option<FileKind>, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = kind;
        self.start_over(cx);
        // The menu that asked for this gives the keyboard back as it closes.
        cx.defer_in(window, |this, window, cx| {
            this.field.update(cx, |field, cx| field.focus(window, cx));
        });
    }

    fn open(&mut self, row: (FilePlace, FileId), window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(row);
        cx.notify();
        let data = self.workspace.read(cx);
        let Some(file) = data.file_at(row.0, row.1).cloned() else {
            return;
        };
        if !is_shown(&file) {
            open_file(&file, window, cx);
            return;
        }
        let pictures = self.rows.iter().filter(|(place, id)| {
            let file = data.file_at(*place, *id);
            file.is_some_and(is_shown)
        });
        let (pictures, first) = (pictures.copied().collect(), row.1);
        cx.emit(FilesEvent::ShowPicture { pictures, first });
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

    // Drawing

    fn render_tools(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let current = self.kind;
        let label = current.map_or_else(|| text("files.kind_all"), file_kind_label);
        let mut choices: Choices<Option<FileKind>> = vec![(None, text("files.kind_all"))];
        choices.extend(FileKind::ALL.map(|kind| (Some(kind), file_kind_label(kind))));
        let view = cx.weak_entity();
        h_flex()
            .flex_none()
            .px_6()
            .pt_4()
            .pb_4()
            .gap_3()
            .child(
                div().w(rems(30.)).min_w(rems(11.)).child(
                    soft_input(&self.field, cx)
                        .large()
                        .cleanable(true)
                        .aria_label(text("files.search"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .child(
                filter_button(
                    "file-kind",
                    AppIcon::File,
                    "files.kind",
                    label,
                    Some(FILTER_VALUE),
                    cx,
                )
                .dropdown_menu(move |menu, _, _| {
                    let view = view.clone();
                    choose(menu, &choices, current, move |kind, window, cx| {
                        // An error means the page closed.
                        _ = view.update(cx, |this, cx| this.set_kind(kind, window, cx));
                    })
                }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
                    .type_meta()
                    .tabular()
                    .text_color(cx.theme().muted_foreground)
                    .child(LiveRegion::new(
                        "files-summary",
                        match self.results.reach {
                            Reach::Whole => {
                                text_count("files.one", "files.count", self.results.count as u64)
                            }
                            Reach::Looking => text("search.looking"),
                            Reach::OnlyLoaded => text("files.only_loaded"),
                        },
                    )),
            )
    }

    fn render_row(&self, row: (FilePlace, FileId), cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let (place, id) = row;
        let Some(found) = data.found_file(place, id) else {
            return div().h(rems(FILE_ROW)).into_any_element();
        };
        let has_place = !matches!(self.scope, FileScope::Chat(_));
        let is_selected = self.selected == Some(row);
        let muted = cx.theme().muted_foreground;
        let (icon, go) = match place {
            FilePlace::Message(_) => (AppIcon::MessageSquare, "files.go"),
            _ => (AppIcon::ListTodo, "files.go_task"),
        };
        let (workspace, file) = (self.workspace.clone(), found.file.clone());
        file_row(&found, &self.query(cx), is_selected, has_place, data, cx)
            .on_click(cx.listener(move |this, _, window, cx| this.open(row, window, cx)))
            .child(
                // The row behind the buttons opens the file.
                h_flex()
                    .flex_none()
                    .occlude()
                    .child(
                        Button::new(("visit-file", id.0))
                            .ghost()
                            .icon(icon)
                            .text_color(muted)
                            .accessibility_label(text(go))
                            .tooltip(text(go))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected = Some(row);
                                cx.emit(FilesEvent::Visit(place));
                            })),
                    )
                    .child(
                        Button::new(("file-row-menu", id.0))
                            .ghost()
                            .icon(IconName::Ellipsis)
                            .text_color(muted)
                            .accessibility_label(text("files.more"))
                            .tooltip(text("files.more"))
                            .dropdown_menu(move |menu, _, cx| {
                                file_menu(menu, &workspace, place, &file, cx)
                            }),
                    ),
            )
            .into_any_element()
    }

    /// The next page of what a server has.
    fn render_more(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        self.results.has_more.then(|| {
            h_flex().flex_none().py_2().justify_center().child(
                Button::new("more-files")
                    .ghost()
                    .label(text("search.more"))
                    .loading(self.results.is_loading)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let finder = this.finder;
                        this.workspace.update(cx, |data, cx| {
                            if data.find_more(finder, true) {
                                cx.notify();
                            }
                        });
                    })),
            )
        })
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "file-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let rows = this.rows.get(range).unwrap_or_default().to_vec();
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
        let found = selected.and_then(|(place, id)| data.found_file(place, id));
        let label = found.map_or_default(|found| file_label(&found, data));
        LiveRegion::new("file-choice", label)
            .absolute()
            .size_0()
            .overflow_hidden()
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_filtered = self.kind.is_some() || !self.query(cx).is_blank();
        let (title, hint) = match (is_filtered, self.scope) {
            _ if self.results.reach == Reach::Looking => ("search.looking", "search.looking_hint"),
            (true, _) => ("files.no_match", "files.no_match_hint"),
            (false, FileScope::Project(_)) => ("files.none", "files.none_hint_project"),
            (false, _) => ("files.none", "files.none_hint_chat"),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .px_6()
            .pb_12()
            .child(IconTile::new(
                Icon::new(AppIcon::Paperclip),
                app_tokens(cx).pastel(1),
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
            .when(self.kind.is_some(), |empty| {
                empty.child(
                    Button::new("all-kinds")
                        .outline()
                        .border_color(cx.theme().border)
                        .label(text("files.kind_all"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_kind(None, window, cx);
                        })),
                )
            })
    }
}

impl Render for FilesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.rows.is_empty() {
            self.render_empty(cx).into_any_element()
        } else {
            self.render_list(cx).into_any_element()
        };
        v_flex()
            .size_full()
            .relative()
            .key_context(LIST_CONTEXT)
            // A click beside the controls leaves the keyboard in the field.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &OpenFile, window, cx| {
                if let Some(row) = this.selected {
                    this.open(row, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &VisitFile, _, cx| {
                if let Some((place, _)) = this.selected {
                    cx.emit(FilesEvent::Visit(place));
                }
            }))
            .on_action(cx.listener(|this, _: &ClearSearch, window, cx| this.clear(window, cx)))
            .on_action(cx.listener(|this, _: &Focus, window, cx| this.focus(window, cx)))
            .child(self.render_tools(cx))
            .child(self.render_choice(cx))
            .child(
                div()
                    .id("file-list")
                    .test_support()
                    .role(Role::ListBox)
                    .aria_label(text("files.title"))
                    .flex_1()
                    .min_h_0()
                    .child(body),
            )
            .children(self.render_more(cx))
    }
}
