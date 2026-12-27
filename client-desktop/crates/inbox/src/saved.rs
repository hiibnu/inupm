//! The messages the current member saved for later.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, UniformListScrollHandle,
    Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, WindowExt, button::Button, h_flex, scroll::ScrollableElement, v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems, uniform_list,
};
use inupm_domain::{Conversation, Message, MessagePath, Saved, Workspace, markup::one_line};
use inupm_ui::{
    Actor, IconTile, Returns, Sight, StartRing, TokenSize, TypeScale, app_tokens, exact_list,
    list_sight, message_words, notice, recount_list, return_list, text, text_count, text_with,
    to_come_line,
};

use crate::{
    Clear, OpenItem, SAVED_CONTEXT, SelectNext, SelectPrevious, Undo,
    row::{row_action, time_label},
    view::ROW,
};

/// Identifies the notification that offers undo.
struct Removed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedEvent {
    /// Go to the message.
    Open(MessagePath),
}

pub struct SavedView {
    workspace: Entity<Workspace>,
    /// What can be read, saved last first.
    rows: Vec<MessagePath>,
    selected: Option<MessagePath>,
    /// What was removed here, latest last.
    undo: Vec<Saved>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<SavedEvent> for SavedView {}

impl Focusable for SavedView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Returns for SavedView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let id = |ix: usize| self.rows.get(ix).map(|path| path.id.0);
        let sight = list_sight(&self.scroll, self.rows.len(), id);
        sight.into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        return_list(&self.scroll, sights, self.rows.iter().map(|path| path.id.0));
        cx.notify();
    }
}

impl SavedView {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| this.arrange(cx));
        let mut this = Self {
            workspace,
            rows: Vec::new(),
            selected: None,
            undo: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
        };
        this.arrange(cx);
        this
    }

    /// Messages on screen, saved last first.
    pub fn shown(&self) -> &[MessagePath] {
        &self.rows
    }

    pub fn selected(&self) -> Option<MessagePath> {
        self.selected
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let rows = data.saved().map(|(saved, _)| saved.path).collect();
        let old_rows = std::mem::replace(&mut self.rows, rows);
        recount_list(&self.scroll, old_rows.len(), self.rows.len());
        // When the selected row goes, the next one takes its place.
        if let Some(selected) = self.selected
            && !self.rows.contains(&selected)
        {
            let ix = old_rows.iter().position(|path| *path == selected);
            let (before, after) = old_rows.split_at(ix.unwrap_or(0));
            let mut near = after.iter().chain(before.iter().rev());
            self.selected = near.find(|path| self.rows.contains(path)).copied();
        }
        cx.notify();
    }

    fn selected_row(&self) -> Option<usize> {
        let path = self.selected?;
        self.rows.iter().position(|other| *other == path)
    }

    /// The message that Enter and E are meant for. A focused button keeps
    /// those keys.
    fn with_keyboard(&self, window: &Window) -> Option<MessagePath> {
        self.selected.filter(|_| self.focus.is_focused(window))
    }

    /// The first row, while nothing is selected and the list has the keyboard.
    fn start(&self, window: &Window) -> Option<MessagePath> {
        let is_start = self.selected.is_none() && self.focus.is_focused(window);
        self.rows.first().copied().filter(|_| is_start)
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(path) = self.rows.get(ix) {
            self.selected = Some(*path);
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        match (self.selected_row(), forward) {
            (Some(ix), true) => self.select(ix + 1, cx),
            (Some(ix), false) => self.select(ix.saturating_sub(1), cx),
            (None, _) => self.select(0, cx),
        }
    }

    /// Removes a message from the list and offers to undo it.
    fn remove(&mut self, path: MessagePath, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.unsave(path)
        });
        let Some(gone) = gone else {
            return;
        };
        self.arrange(cx);
        self.undo.push(gone);
        let view = cx.entity().downgrade();
        let note = notice(|| text("saved.removed"))
            .id::<Removed>()
            .action(move |_, _, cx| {
                let view = view.clone();
                Button::new("undo-remove")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("task.undo"))
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let view = view.clone();
                        // Undoing removes this notification, which must finish
                        // its own update first.
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = view.update(cx, |view, cx| view.restore(gone, window, cx));
                        });
                    }))
            })
            .autohide(true);
        window.push_notification(note, cx);
    }

    /// Puts back what was removed, unless that already happened.
    fn restore(&mut self, gone: Saved, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.undo.iter().rposition(|other| *other == gone) else {
            return;
        };
        self.undo.remove(ix);
        self.workspace.update(cx, |workspace, cx| {
            workspace.restore_saved(gone);
            cx.notify();
        });
        self.arrange(cx);
        window.remove_notification::<Removed>(cx);
        if let Some(ix) = self.rows.iter().position(|path| *path == gone.path) {
            self.select(ix, cx);
        }
    }

    // Drawing

    fn render_header(&self, cx: &App) -> impl IntoElement + use<> {
        let count = self.rows.len() as u64;
        h_flex()
            .flex_none()
            .h(rems(4.75))
            .px_6()
            .gap_3()
            .child(tile(2.75, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().truncate().child(text("nav.saved")))
                    .child(
                        div()
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(match count {
                                0 => text("saved.only_you"),
                                _ => text_count("saved.one", "saved.count", count),
                            }),
                    ),
            )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "saved-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let paths = this.rows.get(range).unwrap_or_default();
                paths
                    .iter()
                    .filter_map(|path| this.render_row(*path, cx))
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

    fn render_row(&self, path: MessagePath, cx: &Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let message = data.readable(path)?;
        let author = Actor::of(message.author, data)?;
        let name = author.name();
        let (place, preview) = describe(path, message, data);
        let time = time_label(message.at, data.now());
        let is_selected = self.selected == Some(path);
        let is_start = self.selected.is_none() && self.rows.first() == Some(&path);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let group = SharedString::from(format!("saved-row-{}", path.id.0));
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .gap(rems(0.375))
                    .type_row()
                    .child(
                        div()
                            .flex_none()
                            .max_w(relative(0.6))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(place.clone()),
                    ),
            )
            .child(div().type_row().truncate().child(preview.clone()));

        Some(
            h_flex()
                .id(("saved-item", path.id.0))
                .test_support()
                .group(group.clone())
                .role(Role::ListBoxOption)
                .aria_label(format!("{name}, {place}, {preview}, {time}"))
                .aria_selected(is_selected)
                .w_full()
                .relative()
                .h(rems(ROW))
                .px_3()
                .gap_3()
                .rounded(rems(0.75))
                .cursor_pointer()
                .map(|row| {
                    if is_selected {
                        row.bg(theme.list_active).aria_active_descendant()
                    } else {
                        row.hover(|style| style.bg(hover))
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = Some(path);
                    cx.emit(SavedEvent::Open(path));
                }))
                .child(author.token(TokenSize::Large))
                .child(words)
                .child(Self::render_end(path, time, is_selected, group, cx))
                .children(is_start.then(|| StartRing::new(&self.focus, rems(0.75))))
                .into_any_element(),
        )
    }

    /// When it was written. The command takes that place while the row is
    /// selected or under the pointer.
    fn render_end(
        path: MessagePath,
        time: SharedString,
        is_selected: bool,
        group: SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let remove = row_action(
            ("unsave", path.id.0),
            Icon::new(AppIcon::BookmarkX),
            "saved.remove",
            "E",
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.focus.focus(window, cx);
            this.remove(path, window, cx);
        }));
        div()
            .relative()
            .flex_none()
            .w(rems(5.5))
            .h_full()
            .child(
                h_flex()
                    .size_full()
                    .justify_end()
                    .type_meta()
                    .tabular()
                    .text_color(cx.theme().muted_foreground)
                    .when(is_selected, Styled::invisible)
                    .group_hover(group.clone(), Styled::invisible)
                    .child(time),
            )
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .justify_end()
                    .when(!is_selected, |actions| {
                        actions.invisible().group_hover(group, Styled::visible)
                    })
                    .child(remove),
            )
    }
}

/// Where a message stands, and the start of its text.
fn describe(
    path: MessagePath,
    message: &Message,
    data: &Workspace,
) -> (SharedString, SharedString) {
    let chat = data.conversation(path.chat);
    let place = match chat.and_then(|chat| data.other_person(chat)) {
        // The name stands in front of it already.
        Some(person) if person.id == message.author => text("nav.direct").into(),
        _ => chat.map_or_default(Conversation::title),
    };
    let place = match path.parent {
        Some(_) => text_with("search.in_thread", "place", &place),
        None => place.into(),
    };
    (place, one_line(&message_words(message)).into())
}

fn tile(size: f32, cx: &App) -> IconTile {
    IconTile::new(Icon::new(AppIcon::Bookmark), app_tokens(cx).pastel(3), size)
}

fn empty(cx: &App) -> impl IntoElement + use<> {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_4()
        .px_6()
        .child(tile(4.5, cx))
        .child(
            v_flex()
                .items_center()
                .gap_1()
                .child(div().type_heading().child(text("saved.empty")))
                .child(
                    div()
                        .type_message()
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(text("saved.empty_hint")),
                ),
        )
}

impl Render for SavedView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.workspace.read(cx);
        let missing = (data.missing_saved() > 0).then(|| {
            let line = to_come_line(data, cx);
            h_flex().flex_none().justify_center().py_3().child(line)
        });
        let body = if self.rows.is_empty() && missing.is_some() {
            div().into_any_element()
        } else if self.rows.is_empty() {
            empty(cx).into_any_element()
        } else {
            self.render_list(cx).into_any_element()
        };
        v_flex()
            .size_full()
            .key_context("Saved")
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                if let Some(gone) = this.undo.last().copied() {
                    this.restore(gone, window, cx);
                }
            }))
            .child(self.render_header(cx))
            .child(
                div()
                    .id("saved-list")
                    .key_context(SAVED_CONTEXT)
                    .track_focus(&self.focus)
                    .role(Role::ListBox)
                    .aria_label(text("nav.saved"))
                    .flex_1()
                    .min_h_0()
                    .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
                    .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
                    .on_action(cx.listener(|this, _: &OpenItem, window, cx| {
                        match this.with_keyboard(window).or(this.start(window)) {
                            Some(path) => cx.emit(SavedEvent::Open(path)),
                            None => cx.propagate(),
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Clear, window, cx| {
                        if let Some(path) = this.with_keyboard(window) {
                            this.remove(path, window, cx);
                        }
                    }))
                    .child(body),
            )
            .children(missing)
    }
}
