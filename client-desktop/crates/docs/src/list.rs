//! The documents of a channel or a project.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollStrategy,
    StatefulInteractiveElement, Styled, Subscription, UniformListScrollHandle, Window,
    assets::IconName as AppIcon,
    base::input::InputEvent,
    component::{
        ActiveTheme, Icon, IconName, Sizable, button::Button, h_flex, input::InputState,
        live_region::LiveRegion, scroll::ScrollableElement, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems, uniform_list,
};
use inupm_domain::{DocHome, DocId, Query, Workspace};
use inupm_ui::{
    Chosen, DOC_ROW, IconTile, Returns, Sight, TypeScale, app_tokens, doc_label, doc_row,
    exact_list, list_sight, recount_list, return_list, soft_input, text, text_count,
};

use crate::{ClearSearch, Focus, LIST_CONTEXT, NewDoc, OpenDoc, SelectNext, SelectPrevious};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocsEvent {
    Open(DocId),
    /// Start a new document here.
    Create(DocHome),
}

/// The documents of one place, with a search.
pub struct DocsView {
    workspace: Entity<Workspace>,
    home: DocHome,
    field: Entity<InputState>,
    /// The one changed last comes first.
    rows: Vec<DocId>,
    selected: Option<DocId>,
    /// The keyboard moved the selection since the search began.
    has_stepped: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DocsEvent> for DocsView {}

impl Focusable for DocsView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Returns for DocsView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let id = |ix: usize| self.rows.get(ix).map(|id| id.0);
        let sight = list_sight(&self.scroll, self.rows.len(), id);
        sight.into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        return_list(&self.scroll, sights, self.rows.iter().map(|id| id.0));
        cx.notify();
    }

    fn chosen(&self, cx: &App) -> Chosen {
        let mut chosen = Chosen::default();
        chosen.add_words(&self.field.read(cx).value());
        chosen
    }

    fn choose_again(&mut self, chosen: &Chosen, window: &mut Window, cx: &mut Context<Self>) {
        let words = chosen.words().to_owned();
        self.field
            .update(cx, |field, cx| field.set_value(words, window, cx));
        self.arrange(cx);
    }
}

impl DocsView {
    pub fn new(
        workspace: Entity<Workspace>,
        home: DocHome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(text("doc.search")));
        let subscriptions = [
            cx.observe(&workspace, |this, _, cx| this.arrange(cx)),
            cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.selected = None;
                    this.has_stepped = false;
                    this.arrange(cx);
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
            }),
        ];
        let mut this = Self {
            workspace,
            home,
            field,
            rows: Vec::new(),
            selected: None,
            has_stepped: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.arrange(cx);
        this
    }

    /// Documents on screen, the one changed last first.
    pub fn rows(&self) -> &[DocId] {
        &self.rows
    }

    pub fn selected(&self) -> Option<DocId> {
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
            field.set_placeholder(text("doc.search"), window, cx);
        });
        cx.notify();
    }

    fn query(&self, cx: &App) -> Query {
        Query::new(&self.field.read(cx).value())
    }

    /// Follows the data. A selected document that is gone hands the selection
    /// to the one that took its place.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let place = self.position().unwrap_or(0);
        let query = self.query(cx);
        let found = self.workspace.read(cx).find_docs(Some(self.home), &query);
        let count = self.rows.len();
        self.rows = found.iter().map(|doc| doc.id).collect();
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

    /// Clears the words. Without any, the key means something else.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.read(cx).value().is_empty() {
            cx.propagate();
        } else {
            self.field
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.arrange(cx);
        }
    }

    fn create(&self, cx: &mut Context<Self>) {
        if self.workspace.read(cx).can_write_docs(self.home) {
            cx.emit(DocsEvent::Create(self.home));
        }
    }

    // Drawing

    fn render_tools(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let can_write = self.workspace.read(cx).can_write_docs(self.home);
        let summary = text_count("doc.one", "doc.count", self.rows.len() as u64);
        h_flex()
            .flex_none()
            .px_6()
            .pt_4()
            .pb_4()
            .gap_3()
            .child(
                div().flex_1().min_w(rems(11.)).max_w(rems(30.)).child(
                    soft_input(&self.field, cx)
                        .large()
                        .cleanable(true)
                        .aria_label(text("doc.search"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .child(
                LiveRegion::new("docs-summary", summary)
                    .absolute()
                    .size_0()
                    .overflow_hidden(),
            )
            .child(div().flex_1())
            .when(can_write, |tools| {
                tools.child(
                    Button::new("new-doc")
                        .outline()
                        .large()
                        .border_color(cx.theme().border)
                        .icon(IconName::Plus)
                        .label(text("doc.new"))
                        .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                )
            })
    }

    fn render_row(&self, id: DocId, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let Some(doc) = data.doc(id) else {
            return div().h(rems(DOC_ROW)).into_any_element();
        };
        // A channel also lists what belongs to its project.
        let has_home = doc.home != self.home;
        let is_selected = self.selected == Some(id);
        let open = doc.open_comments().count();
        let comments = (open > 0).then(|| {
            h_flex()
                .flex_none()
                .gap_1p5()
                .type_meta()
                .tabular()
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(AppIcon::MessageSquare).small())
                .child(open.to_string())
        });
        doc_row(doc, &self.query(cx), is_selected, has_home, data, cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(id);
                cx.emit(DocsEvent::Open(id));
            }))
            .children(comments)
            .into_any_element()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "doc-rows",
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
        let doc = selected.and_then(|id| data.doc(id));
        let label = doc.map_or_default(|doc| doc_label(doc, data));
        LiveRegion::new("doc-choice", label)
            .absolute()
            .size_0()
            .overflow_hidden()
    }

    fn render_empty(&self, cx: &App) -> impl IntoElement + use<> {
        let (title, hint) = if self.query(cx).is_blank() {
            ("doc.none", "doc.none_hint")
        } else {
            ("doc.no_match", "doc.no_match_hint")
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .px_6()
            .pb_12()
            .child(IconTile::new(
                Icon::new(AppIcon::NotebookText),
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
                            .max_w(rems(28.))
                            .type_message()
                            .text_center()
                            .text_color(cx.theme().muted_foreground)
                            .child(text(hint)),
                    ),
            )
    }
}

impl Render for DocsView {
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
            .on_action(cx.listener(|this, _: &OpenDoc, _, cx| {
                if let Some(id) = this.selected {
                    cx.emit(DocsEvent::Open(id));
                }
            }))
            .on_action(cx.listener(|this, _: &NewDoc, _, cx| this.create(cx)))
            .on_action(cx.listener(|this, _: &ClearSearch, window, cx| this.clear(window, cx)))
            .on_action(cx.listener(|this, _: &Focus, window, cx| this.focus(window, cx)))
            .child(self.render_tools(cx))
            .child(self.render_choice(cx))
            .child(
                div()
                    .id("doc-list")
                    .role(Role::ListBox)
                    .aria_label(text("doc.title"))
                    .flex_1()
                    .min_h_0()
                    .child(body),
            )
    }
}
