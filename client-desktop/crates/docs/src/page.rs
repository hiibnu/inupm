//! One document: its name on top, its text, and what is said about it.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Task, TestSupportExt, Window,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme, IconName, Selectable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputState, TextareaState},
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::Composer;
use inupm_domain::{
    Connection, Doc, DocCommentId, DocHome, DocId, DocVersionId, MemberId, TaskId, Workspace,
    page::{self, Part, follow_part, parts},
};
use inupm_ui::{
    Elevation, Marks, Returns, Sight, TypeScale, doc_changed_label, doc_home_label, doc_title,
    id_of_words, notice, text, text_count, text_with, undo_button,
};

use crate::{CloseSide, PAGE_CONTEXT, comments::About, merging::Brought};

/// The width of a comfortable line, with room beside it.
pub(crate) const COLUMN: f32 = 50.;
/// Below this width the side lies over the text instead of beside it.
const ROOMY: f32 = 46.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocEvent {
    /// Show the list that a document is in.
    Leave(DocHome),
    OpenTask(TaskId),
    OpenPerson(MemberId),
    Share(DocId),
    /// Show it in a window of its own.
    Apart(DocId),
    /// Turn a line into a task.
    MakeTask(DocId, usize),
    /// It went away with these words in its fields, which nobody kept.
    Lost(DocId, SharedString),
}

/// What stands beside the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Comments,
    History,
}

/// Identifies the notification that offers undo.
struct Deleted;

/// Lives as long as its document was visited, so nothing half-written is lost.
pub struct DocView {
    pub(crate) id: DocId,
    pub(crate) workspace: Entity<Workspace>,
    pub(crate) is_editing: bool,
    pub(crate) title: Entity<InputState>,
    pub(crate) body: Entity<TextareaState>,
    /// The title and the text that the fields agreed on last with the data.
    pub(crate) known: (Arc<str>, Arc<str>),
    /// What others changed in the fields since they were filled, the title first.
    pub(crate) brought: (Vec<Brought>, Vec<Brought>),
    /// What undo took from the fields beside changes of others, for redo.
    pub(crate) undone: (Vec<Brought>, Vec<Brought>),
    /// Keeps what was typed after a rest.
    pub(crate) save: Option<Task<()>>,
    /// The line that the keys act on.
    pub(crate) selected: Option<usize>,
    /// The text whose lines `selected` and `about` count.
    counted: Arc<str>,
    /// An older version on screen.
    pub(crate) viewing: Option<DocVersionId>,
    pub(crate) side: Option<Side>,
    pub(crate) comment: Entity<Composer>,
    pub(crate) about: About,
    /// The comment that a line led to.
    pub(crate) pointed: Option<DocCommentId>,
    pub(crate) shows_resolved: bool,
    is_narrow: bool,
    pub(crate) scroll: ScrollHandle,
    pub(crate) marks: Marks,
    pub(crate) side_scroll: ScrollHandle,
    pub(crate) history_scroll: ScrollHandle,
    pub(crate) reading: FocusHandle,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<DocEvent> for DocView {}

impl Focusable for DocView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.is_editing {
            self.body.focus_handle(cx)
        } else {
            self.reading.clone()
        }
    }
}

/// Tells the lines of a text apart. They have no ids, but words stay when
/// other lines come and go.
pub(crate) fn numbers(parts: &[Part]) -> Vec<u64> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let numbers = parts.iter().map(|part| {
        let turn = seen.entry(&part.text).or_default();
        *turn += 1;
        id_of_words(&format!("{turn} {}", part.text))
    });
    numbers.collect()
}

impl Returns for DocView {
    fn sights(&self, cx: &App) -> Vec<Sight> {
        let lines = numbers(&self.parts(cx));
        let mut sights = self.marks.sight(&self.scroll, lines.into_iter());
        // Also at its top, because this says that the side is open.
        sights.extend(self.side.map(|side| {
            let part = side.part();
            Sight::of_part(part, self.scroll_of(side))
        }));
        sights
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        let lines = numbers(&self.parts(cx));
        let (text, beside): (Vec<_>, Vec<_>) = sights.iter().partition(|it| it.part == 0);
        self.marks.return_to(&text, lines.into_iter());
        for side in [Side::Comments, Side::History] {
            if let Some(sight) = beside.iter().find(|it| it.part == side.part()) {
                self.side = Some(side);
                sight.return_part(self.scroll_of(side));
            }
        }
        cx.notify();
    }
}

impl Side {
    /// The part of the page in a [`Sight`]. Written into files, so it never
    /// changes. The text is 0.
    fn part(self) -> u16 {
        match self {
            Self::Comments => 1,
            Self::History => 2,
        }
    }
}

impl DocView {
    pub fn new(
        id: DocId,
        workspace: Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx));
        let body = cx.new(|cx| TextareaState::new(window, cx));
        let comment = Self::comment_field(id, &workspace, window, cx);
        let subscriptions = [
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
            cx.subscribe_in(&title, window, |this, _, event, window, cx| {
                this.follow_field(true, event, window, cx);
            }),
            cx.subscribe_in(&body, window, |this, _, event, window, cx| {
                this.follow_field(false, event, window, cx);
            }),
            cx.subscribe_in(&comment, window, |this, _, event, window, cx| {
                this.follow_comment(event, window, cx);
            }),
        ];
        let mut this = Self {
            id,
            workspace,
            is_editing: false,
            title,
            body,
            known: ("".into(), "".into()),
            brought: Default::default(),
            undone: Default::default(),
            save: None,
            selected: None,
            counted: "".into(),
            viewing: None,
            side: None,
            comment,
            about: About::Page,
            pointed: None,
            shows_resolved: false,
            is_narrow: false,
            scroll: ScrollHandle::new(),
            marks: Marks::default(),
            side_scroll: ScrollHandle::new(),
            history_scroll: ScrollHandle::new(),
            reading: cx.focus_handle().tab_stop(true),
            _subscriptions: subscriptions,
        };
        this.fill_fields(window, cx);
        this.counted = this.known.1.clone();
        this.refresh_text(window, cx);
        this
    }

    fn scroll_of(&self, side: Side) -> &ScrollHandle {
        match side {
            Side::Comments => &self.side_scroll,
            Side::History => &self.history_scroll,
        }
    }

    pub fn id(&self) -> DocId {
        self.id
    }

    pub fn is_editing(&self) -> bool {
        self.is_editing
    }

    pub fn side(&self) -> Option<Side> {
        self.side
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |field, cx| {
            field.set_placeholder(text("doc.title_hint"), window, cx);
        });
        self.body.update(cx, |field, cx| {
            field.set_placeholder(text("doc.body_hint"), window, cx);
        });
        self.hint_comment(window, cx);
        cx.notify();
    }

    /// Call when the document goes off screen. One that nobody wrote anything
    /// in does not stay, unless another window shows it.
    pub fn leave(&mut self, is_shown_elsewhere: bool, cx: &mut Context<Self>) {
        self.save_last_words(cx);
        self.is_editing = false;
        self.viewing = None;
        if is_shown_elsewhere {
            return;
        }
        let id = self.id;
        self.workspace.update(cx, |data, cx| {
            let doc = data.doc(id);
            let is_blank = doc.is_some_and(|doc| {
                // On a server others may be writing the first words, and only
                // the number of a version tells whether there were some before.
                let is_first = if data.is_on_server() {
                    doc.author == data.me() && doc.now().id == DocVersionId(1)
                } else {
                    doc.versions().count() == 1
                };
                is_first
                    && doc.title().is_empty()
                    && doc.body().trim().is_empty()
                    && doc.comments().next().is_none()
            });
            if is_blank && data.delete_doc(id) {
                cx.notify();
            }
        });
    }

    pub(crate) fn doc<'a>(&self, cx: &'a App) -> Option<&'a Doc> {
        self.workspace.read(cx).doc(self.id)
    }

    pub(crate) fn can_write(&self, cx: &App) -> bool {
        let data = self.workspace.read(cx);
        data.doc(self.id)
            .is_some_and(|doc| data.can_write_docs(doc.home))
    }

    pub(crate) fn can_comment(&self, cx: &App) -> bool {
        let data = self.workspace.read(cx);
        data.doc(self.id)
            .is_some_and(|doc| data.can_comment_docs(doc.home))
    }

    /// A document that only this person sees cannot be shown on a server.
    pub(crate) fn can_share(&self, cx: &App) -> bool {
        let data = self.workspace.read(cx);
        !data.is_on_server() || !data.is_doc_mine(self.id)
    }

    /// The lines on screen, of an older version if one is shown.
    pub(crate) fn parts(&self, cx: &App) -> Vec<Part> {
        let Some(doc) = self.doc(cx) else {
            return Vec::new();
        };
        let version = self.viewing.and_then(|id| doc.version(id));
        parts(version.map_or(doc.body(), |version| &version.body))
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.doc(cx).is_none() {
            self.lose(window, cx);
            return;
        }
        if !self.can_write(cx) {
            // The place was closed before the last words were kept.
            self.save_last_words(cx);
        }
        let Some(doc) = self.doc(cx) else {
            return;
        };
        let now = (doc.title().clone(), doc.body().clone());
        let counted = std::mem::replace(&mut self.counted, now.1.clone());
        self.viewing = self.viewing.filter(|id| doc.version(*id).is_some());
        if self.is_editing && !self.can_write(cx) {
            // The channel was closed meanwhile. What is typed from now on would
            // be lost.
            self.save = None;
            self.is_editing = false;
            if self.title.focus_handle(cx).is_focused(window)
                || self.body.focus_handle(cx).is_focused(window)
            {
                self.reading.focus(window, cx);
            }
        }
        self.take_in(window, cx);
        if counted != self.counted {
            let place = |ix| follow_part(&counted, &self.counted, ix);
            if self.viewing.is_none() {
                self.selected = self.selected.and_then(place);
            }
            if let About::Part(ix) = self.about {
                let gone = || {
                    let line = parts(&counted).into_iter().nth(ix);
                    line.map_or(About::Page, |it| About::Gone(it.text.into()))
                };
                let about = place(ix).map_or_else(gone, About::Part);
                self.set_about(about, window, cx);
            }
        }
        let count = self.parts(cx).len();
        self.selected = self.selected.filter(|ix| *ix < count);
        self.follow_about(window, cx);
        cx.notify();
    }

    /// The document was deleted, or is out of sight. What was typed last goes
    /// back to whoever typed it.
    fn lose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.give_back(cx);
        let comment = self.comment.read(cx).draft(cx);
        if !comment.trim().is_empty() {
            cx.emit(DocEvent::Lost(self.id, comment));
            self.comment.update(cx, |field, cx| {
                field.set_draft(SharedString::default(), window, cx);
            });
        }
        self.save = None;
        if std::mem::take(&mut self.is_editing) {
            self.reading.focus(window, cx);
        }
        cx.notify();
    }

    /// Hands over what was typed and is not kept.
    fn give_back(&self, cx: &mut Context<Self>) {
        if self.is_changed(cx) {
            let (title, body) = (self.title.read(cx).value(), self.body.read(cx).value());
            let words = format!("{title}\n{body}").trim().to_owned();
            cx.emit(DocEvent::Lost(self.id, words.into()));
        }
    }

    pub(crate) fn show_side(
        &mut self,
        side: Option<Side>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.side = side;
        if side != Some(Side::History) {
            self.viewing = None;
        }
        if side != Some(Side::Comments) {
            self.pointed = None;
        }
        match side {
            Some(Side::Comments) => self.comment.update(cx, |field, cx| field.focus(window, cx)),
            _ if !self.is_editing => self.reading.focus(window, cx),
            _ => {}
        }
        cx.notify();
    }

    fn toggle_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let next = (self.side != Some(side)).then_some(side);
        if next == Some(Side::History) && self.is_editing {
            // The latest words belong to the newest version.
            self.finish(window, cx);
            if self.is_editing {
                return;
            }
        }
        self.show_side(next, window, cx);
    }

    /// Deletes the document, offers to undo it, and leaves.
    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        // It was too long to be kept.
        self.give_back(cx);
        self.is_editing = false;
        let Some(doc) = self.doc(cx) else {
            return;
        };
        let (id, home, title) = (self.id, doc.home, doc_title(doc.title()));
        let is_deleted = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.delete_doc(id)
        });
        if !is_deleted {
            return;
        }
        let workspace = self.workspace.clone();
        let undo = notice(move || text_with("doc.deleted", "name", &title))
            .id1::<Deleted>(("doc-deleted", id.0))
            .action(undo_button("undo-delete-doc", move |_, cx| {
                workspace.update(cx, |data, cx| {
                    if data.return_doc(id) {
                        cx.notify();
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
        cx.emit(DocEvent::Leave(home));
    }

    // Drawing

    /// Whether the text is where it belongs, or who changed it last.
    fn state(&self, doc: &Doc, cx: &App) -> SharedString {
        let data = self.workspace.read(cx);
        let waits = data.is_doc_waiting(self.id).then(|| {
            text(match data.connection() {
                Connection::Offline => "chat.waits_for_connection",
                Connection::Ended => "chat.not_sent",
                Connection::Online | Connection::Failing => "doc.saving",
            })
        });
        if self.is_too_long(cx) {
            let most = page::DOC.to_string();
            text_with("doc.too_long", "count", &most)
        } else if self.is_changed(cx) {
            text("doc.saving")
        } else if let Some(waits) = waits {
            waits
        } else if self.is_editing {
            text("doc.saved")
        } else {
            doc_changed_label(doc, data)
        }
    }

    fn render_header(&self, doc: &Doc, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let home = doc.home;
        let place = doc_home_label(home, data);
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let is_too_long = self.is_too_long(cx);
        let state = self.state(doc, cx);
        let title = if self.is_editing {
            doc_title(self.title.read(cx).value().trim())
        } else {
            doc_title(doc.title())
        };
        let open = doc.open_comments().count();
        let comments = text_count("doc.one_comment", "doc.open_comments", open as u64);
        let can_write = self.can_write(cx);
        h_flex()
            .flex_none()
            .h(rems(4.75))
            .pl_4()
            .pr_6()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("leave-doc")
                    .ghost()
                    .size(rems(2.5))
                    .icon(IconName::ArrowLeft)
                    .accessibility_label(text("doc.back"))
                    .tooltip(text("doc.back"))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(DocEvent::Leave(home)))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().truncate().child(title))
                    .child(
                        div()
                            .id("doc-state")
                            .test_support()
                            .aria_label(state.clone())
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(if is_too_long { danger } else { muted })
                            .child(if is_too_long {
                                state
                            } else {
                                format!("{place} · {state}").into()
                            }),
                    ),
            )
            .child(
                Button::new("doc-comments")
                    .ghost()
                    .icon(AppIcon::MessageSquare)
                    .when(open > 0, |button| button.label(open.to_string()))
                    .selected(self.side == Some(Side::Comments))
                    .accessibility_label(comments.clone())
                    .tooltip(comments)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_side(Side::Comments, window, cx);
                    })),
            )
            .child(
                Button::new("doc-history")
                    .ghost()
                    .icon(AppIcon::FileClock)
                    .selected(self.side == Some(Side::History))
                    .accessibility_label(text("doc.history"))
                    .tooltip(text("doc.history"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_side(Side::History, window, cx);
                    })),
            )
            .child(self.render_menu(can_write, cx))
            .when(can_write, |header| {
                header.child(div().pl_1().child(if self.is_editing {
                    Button::new("finish-doc")
                        .primary()
                        .large()
                        .label(text("doc.done"))
                        .on_click(cx.listener(|this, _, window, cx| this.finish(window, cx)))
                } else {
                    Button::new("edit-doc")
                        .outline()
                        .large()
                        .border_color(cx.theme().border)
                        .label(text("doc.edit"))
                        .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)))
                }))
            })
    }

    fn render_menu(&self, can_write: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (id, view) = (self.id, cx.weak_entity());
        Button::new("doc-menu")
            .ghost()
            .icon(IconName::Ellipsis)
            .accessibility_label(text("doc.more"))
            .tooltip(text("doc.more"))
            .dropdown_menu(move |menu, _, cx| {
                let can_share = view
                    .upgrade()
                    .is_some_and(|this| this.read(cx).can_share(cx));
                let (sharing, deleting) = (view.clone(), view.clone());
                let share = PopupMenuItem::new(text("doc.share")).on_click(move |_, window, cx| {
                    // An error means the document closed.
                    _ = sharing.update(cx, |this, cx| {
                        this.save(cx);
                        cx.defer_in(window, move |_, _, cx| cx.emit(DocEvent::Share(id)));
                    });
                });
                let opening = view.clone();
                let apart =
                    PopupMenuItem::new(text("window.new")).on_click(move |_, window, cx| {
                        // An error means the document closed.
                        _ = opening.update(cx, |this, cx| {
                            this.save(cx);
                            cx.defer_in(window, move |_, _, cx| cx.emit(DocEvent::Apart(id)));
                        });
                    });
                let menu = if can_share { menu.item(share) } else { menu };
                menu.item(apart).when(can_write, |menu| {
                    menu.separator()
                        .item(PopupMenuItem::new(text("doc.delete")).on_click(
                            move |_, window, cx| {
                                // An error means the document closed.
                                _ = deleting.update(cx, |this, cx| this.delete(window, cx));
                            },
                        ))
                })
            })
    }

    /// People who wrote in it, the first author first.
    pub(crate) fn writers(doc: &Doc) -> Vec<MemberId> {
        let mut seen = HashSet::new();
        let writers = std::iter::once(doc.author).chain(doc.versions().map(|it| it.by));
        writers.filter(|id| seen.insert(*id)).collect()
    }
}

/// Tells the page once it becomes narrow or wide.
fn measure(is_narrow: bool, cx: &Context<DocView>) -> impl IntoElement + use<> {
    let view = cx.weak_entity();
    canvas(
        move |bounds, window, cx| {
            let now = bounds.size.width < rems(ROOMY).to_pixels(window.rem_size());
            if now != is_narrow {
                cx.defer(move |cx| {
                    // An error means the document closed.
                    _ = view.update(cx, |this, cx| {
                        this.is_narrow = now;
                        cx.notify();
                    });
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

impl Render for DocView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = v_flex()
            .id("doc-page")
            .test_support()
            .key_context(PAGE_CONTEXT)
            .size_full();
        let Some(doc) = self.doc(cx) else {
            return page.child(
                div()
                    .id("doc-gone")
                    .test_support()
                    .track_focus(&self.reading)
                    .p_6()
                    .type_message()
                    .text_color(cx.theme().muted_foreground)
                    .child(text("doc.gone")),
            );
        };
        let header = self.render_header(doc, cx);
        let body = if self.is_editing {
            self.render_editor(cx).into_any_element()
        } else {
            self.render_reading(cx).into_any_element()
        };
        let side = self.side.map(|side| match side {
            Side::Comments => self.render_comments(cx).into_any_element(),
            Side::History => self.render_history(cx).into_any_element(),
        });
        page.on_action(cx.listener(|this, _: &CloseSide, window, cx| {
            match (this.side, this.selected) {
                (Some(_), _) => this.show_side(None, window, cx),
                (None, Some(_)) => {
                    this.selected = None;
                    cx.notify();
                }
                _ => cx.propagate(),
            }
        }))
        .child(header)
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_start()
                .relative()
                .child(measure(self.is_narrow, cx))
                .child(div().flex_1().min_w_0().h_full().child(body))
                .children(side.map(|side| {
                    div()
                        .flex_none()
                        .w(rems(20.5))
                        .h_full()
                        .border_l_1()
                        .border_color(cx.theme().border)
                        .when(self.is_narrow, |side| {
                            side.absolute()
                                .top_0()
                                .right_0()
                                .occlude()
                                .bg(cx.theme().background)
                                .floating(cx)
                        })
                        .child(side)
                })),
        )
    }
}
