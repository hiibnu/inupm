use std::{cell::Cell, ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Role, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    UniformListScrollHandle, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Sizable, button::Button, h_flex,
        scroll::ScrollableElement, v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems, uniform_list,
};
pub use inupm_domain::InboxList as Filter;
use inupm_domain::{InboxGroup, InboxId, InboxItem, TaskId, Workspace};
use inupm_ui::{
    IconTile, Returns, Sight, StartRing, StatusGlyph, TypeScale, app_tokens, exact_list,
    list_sight, more_button, plan_title, recount_list, rest_to_come_line, return_list,
    switch_option, task_status_label, text, text_with,
};

use crate::{
    CONTEXT, Clear, GoToSource, NextFilter, OpenItem, PeekItem, PreviousFilter, PutOff, SelectNext,
    SelectPrevious, ToggleRead, Undo,
    row::{RowWords, face, note_corner, row_action, summary, time_label},
};

/// Every row has one height, so any number of them scrolls at the same cost.
pub(crate) const ROW: f32 = 4.75;

/// Below this, older rows come without being asked for.
const FEW: usize = 10;

/// What can be taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Cleared(Vec<InboxId>),
    /// Put off or brought back, with how it was before.
    Moved(Vec<InboxItem>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxEvent {
    /// Show the source. `focus` moves the keyboard there too.
    Open { item: InboxId, focus: bool },
    /// Show the source, or hide it when it is already shown.
    Peek(InboxId),
    /// Leave the inbox for the place the item comes from.
    Visit(InboxId),
    /// The selection moved, or nothing is left to select. An open panel should
    /// follow.
    Selected(Option<InboxId>),
    /// Undo brought an item back and selected it. It keeps its read state.
    Restored(InboxId),
    /// Ask until when the row of this item stays away, at this point.
    Later(InboxId, Point<Pixels>),
}

pub struct InboxView {
    pub(crate) workspace: Entity<Workspace>,
    pub(crate) filter: Filter,
    /// What passes the filter, newest first.
    pub(crate) rows: Vec<InboxGroup>,
    /// A server has older ones, so the list ends with a button for them.
    has_more: bool,
    pub(crate) selected: Option<InboxId>,
    /// What happened to rows here, latest last.
    pub(crate) undo: Vec<Step>,
    /// The corner below the end of the selected row.
    pub(crate) corner: Rc<Cell<Point<Pixels>>>,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<InboxEvent> for InboxView {}

impl Focusable for InboxView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Returns for InboxView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let id = |ix: usize| Some(self.rows.get(ix)?.lead.id.0);
        let sight = list_sight(&self.scroll, self.rows.len(), id);
        sight.into_iter().collect()
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        // Something newer may speak for the row by now.
        let ids = self.rows.iter().map(|row| {
            let mut items = row.items.iter().map(|id| id.0);
            let same = items.find(|id| sights.first().is_some_and(|it| it.id == *id));
            same.unwrap_or(row.lead.id.0)
        });
        return_list(&self.scroll, sights, ids);
        cx.notify();
    }
}

impl InboxView {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| this.arrange(cx));
        let mut this = Self {
            workspace,
            filter: Filter::default(),
            rows: Vec::new(),
            has_more: false,
            selected: None,
            undo: Vec::new(),
            corner: Rc::default(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
        };
        this.arrange(cx);
        this
    }

    pub fn filter(&self) -> Filter {
        self.filter
    }

    pub fn selected(&self) -> Option<InboxId> {
        self.selected
    }

    /// Selects the row about a task, if one is on screen.
    pub fn select_task(&mut self, task: TaskId, cx: &mut Context<Self>) {
        let mut rows = self.rows.iter();
        let row = rows.find(|row| row.lead.source.task() == Some(task));
        if let Some(id) = row.map(|row| row.lead.id) {
            self.select(Some(id), cx);
        }
    }

    /// The items that speak for the rows on screen, newest first.
    pub fn shown(&self) -> Vec<InboxId> {
        self.rows.iter().map(|row| row.lead.id).collect()
    }

    /// Everything that the row of an item stands for.
    pub(crate) fn items_with(&self, id: InboxId) -> Vec<InboxId> {
        let row = self.row_of(id).and_then(|ix| self.rows.get(ix));
        row.map_or_else(|| vec![id], |row| row.items.clone())
    }

    fn row_of(&self, id: InboxId) -> Option<usize> {
        self.rows.iter().position(|row| row.items.contains(&id))
    }

    pub(crate) fn arrange(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let rows = data.inbox_list(self.filter);
        let part = data.inbox_part(self.filter);
        let has_more = part.is_known && !part.window.is_end;
        // Clearing must not end at an empty page while more is waiting.
        let is_short = has_more && rows.len() < FEW && data.can_load();
        let old_rows = std::mem::replace(&mut self.rows, rows);
        let had_rest = std::mem::replace(&mut self.has_more, has_more);
        recount_list(
            &self.scroll,
            old_rows.len() + usize::from(had_rest),
            self.rows.len() + usize::from(has_more),
        );
        if is_short {
            self.load_more(cx);
        }
        let data = self.workspace.read(cx);
        let Some(id) = self.selected else {
            cx.notify();
            return;
        };
        let is_waiting = |id| data.inbox_item(id).is_some_and(|item| !item.is_cleared);
        let old_ix = old_rows.iter().position(|row| row.items.contains(&id));
        self.selected = if let Some(ix) = self.row_of(id) {
            // Something newer may speak for the row now.
            Some(self.rows[ix].lead.id)
        } else if let Some(ix) = old_ix.filter(|_| data.inbox_item(id).is_none()) {
            // Its task was deleted. The keyboard goes on from where it was.
            let (before, after) = old_rows.split_at(ix);
            let near = after.iter().chain(before.iter().rev());
            let mut near = near.map(|row| row.lead.id);
            near.find(|id| self.row_of(*id).is_some())
        } else {
            Some(id).filter(|id| is_waiting(*id))
        };
        cx.notify();
    }

    /// Asks for the rows below those that are here.
    fn load_more(&self, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| {
            if workspace.load_more_inbox(self.filter) {
                cx.notify();
            }
        });
    }

    pub(crate) fn update(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Workspace) -> bool,
    ) {
        self.workspace.update(cx, |workspace, cx| {
            if edit(workspace) {
                cx.notify();
            }
        });
        self.arrange(cx);
    }

    pub fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.arrange(cx);
        if let Some(ix) = self.selected_row() {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        } else {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    fn step_filter(&mut self, forward: bool, cx: &mut Context<Self>) {
        let current = Filter::ALL.iter().position(|item| *item == self.filter);
        let next = current.and_then(|ix| {
            if forward {
                ix.checked_add(1)
            } else {
                ix.checked_sub(1)
            }
        });
        if let Some(&filter) = next.and_then(|ix| Filter::ALL.get(ix)) {
            self.set_filter(filter, cx);
        }
    }

    // Selection

    pub(crate) fn selected_row(&self) -> Option<usize> {
        self.row_of(self.selected?)
    }

    /// The item that Enter and Space are meant for. A focused button keeps
    /// those keys.
    fn item_with_keyboard(&self, window: &Window) -> Option<InboxId> {
        self.selected
            .filter(|_| self.focus.is_focused(window) && self.selected_row().is_some())
    }

    /// The first row, while nothing is selected and the list has the keyboard.
    fn start(&self, window: &Window) -> Option<InboxId> {
        let is_start = self.selected_row().is_none() && self.focus.is_focused(window);
        let first = self.rows.first().filter(|_| is_start);
        first.map(|row| row.lead.id)
    }

    pub(crate) fn select(&mut self, id: Option<InboxId>, cx: &mut Context<Self>) {
        self.selected = id;
        if let Some(ix) = self.selected_row() {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
        cx.emit(InboxEvent::Selected(id));
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let next = match (self.selected_row(), forward) {
            (Some(ix), true) => ix + 1,
            (Some(0), false) => return,
            (Some(ix), false) => ix - 1,
            (None, _) => 0,
        };
        if let Some(id) = self.rows.get(next).map(|row| row.lead.id) {
            self.select(Some(id), cx);
        }
        if next + 1 >= self.rows.len() {
            self.load_more(cx);
        }
    }

    fn click(&mut self, item: InboxId, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(item);
        self.focus.focus(window, cx);
        cx.emit(InboxEvent::Open { item, focus: false });
        cx.notify();
    }

    // Drawing

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let part = data.inbox_part(Filter::All);
        let unread = if data.is_on_server() {
            part.unread
        } else {
            data.inbox().filter(|item| item.is_unread()).count()
        };
        let summary = if !part.is_known {
            SharedString::default()
        } else if unread == 0 {
            text("inbox.all_read")
        } else {
            text_with("inbox.unread", "count", &unread.to_string())
        };
        let has_read = !self.read_items().is_empty();
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .h(rems(4.75))
            .px_6()
            .gap_3()
            .child(IconTile::new(
                Icon::new(AppIcon::Inbox),
                app_tokens(cx).pastel(1),
                2.75,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().truncate().child(text("nav.inbox")))
                    .child(
                        div()
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(summary),
                    ),
            )
            .child(
                Button::new("clear-read")
                    .outline()
                    .large()
                    .border_color(theme.border)
                    .label(text("inbox.clear_read"))
                    .disabled(!has_read)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let ids = this.read_items();
                        this.focus.focus(window, cx);
                        this.clear(&ids, window, cx);
                    })),
            )
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let options = [
            ("inbox-all", "inbox.filter_all", AppIcon::Inbox, Filter::All),
            (
                "inbox-mentions",
                "inbox.filter_mentions",
                AppIcon::AtSign,
                Filter::Mentions,
            ),
            (
                "inbox-tasks",
                "inbox.filter_tasks",
                AppIcon::ListTodo,
                Filter::Tasks,
            ),
            (
                "inbox-later",
                "inbox.filter_later",
                AppIcon::Clock,
                Filter::Later,
            ),
        ];
        let options = options.map(|(id, label, icon, filter)| {
            switch_option(
                id,
                text(label),
                icon,
                self.filter == filter,
                true,
                cx,
                cx.listener(move |this, _, window, cx| {
                    this.set_filter(filter, cx);
                    this.focus.focus(window, cx);
                }),
            )
        });
        h_flex().flex_none().px_6().pb_4().child(
            h_flex()
                .id("inbox-filter")
                .role(Role::TabList)
                .p(rems(0.1875))
                .gap(rems(0.1875))
                .rounded(rems(0.8125))
                .bg(cx.theme().tab_bar_segmented)
                .children(options),
        )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = uniform_list(
            "inbox-rows",
            self.rows.len() + usize::from(self.has_more),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range
                    .map(|ix| match this.rows.get(ix).cloned() {
                        Some(row) => this.render_row(&row, cx),
                        None => this.render_more(cx),
                    })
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

    /// As high as a row, because all of them have to be.
    fn render_more(&self, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let is_loading = data.inbox_part(self.filter).window.is_loading;
        let more = more_button("more-inbox", text("inbox.more"), is_loading, data);
        h_flex()
            .h(rems(ROW))
            .justify_center()
            .child(more.on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.load_more(cx);
            })))
            .into_any_element()
    }

    fn render_row(&self, row: &InboxGroup, cx: &mut Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let (item, id) = (row.lead, row.lead.id);
        let words = RowWords::of(row, data);
        let RowWords { name, event, .. } = words.clone();
        let is_later = self.filter == Filter::Later;
        let time = match item.later.filter(|_| is_later) {
            Some(at) => plan_title(at, data.now()),
            None => time_label(item.shown_at(), data.now()),
        };
        let status = item.source.task().and_then(|task| data.task(task));
        let glyph = status.map(|task| StatusGlyph::of(task, data));
        let face = face(Some(item.reason), item.from, data, cx);
        let is_selected = self.selected == Some(id);
        let is_start = self.selected_row().is_none()
            && self.rows.first().is_some_and(|first| first.lead.id == id);
        let is_unread = row.is_unread;
        let news = is_unread.then(|| text("nav.unread"));
        let label = [
            news,
            Some(format!("{name} {event}").into()),
            Some(words.preview.clone()),
            words.more.clone(),
            status.map(|task| task_status_label(task, data)),
            Some(time.clone()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
        let theme = cx.theme();
        let (muted, hover, dot) = (theme.muted_foreground, theme.list_hover, theme.link);
        let selection = theme.list_active;
        let group = SharedString::from(format!("inbox-row-{}", id.0));

        h_flex()
            .id(("inbox-item", id.0))
            .test_support()
            .group(group.clone())
            .role(Role::ListBoxOption)
            .aria_label(label)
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
                    row.bg(selection).aria_active_descendant()
                } else {
                    row.hover(|style| style.bg(hover))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| this.click(id, window, cx)))
            .child(
                div()
                    .flex_none()
                    .size_2()
                    .rounded_full()
                    .when(is_unread, |mark| mark.bg(dot)),
            )
            .child(face)
            .child(summary(words, glyph, is_unread, muted))
            .child(self.render_end(row, time, is_selected, group, cx))
            .children((is_selected || is_start).then(|| note_corner(&self.corner)))
            .children(is_start.then(|| StartRing::new(&self.focus, rems(0.75))))
            .into_any_element()
    }

    /// When it happened. The row's commands take that place while the row is
    /// selected or under the pointer.
    fn render_end(
        &self,
        row: &InboxGroup,
        time: SharedString,
        is_selected: bool,
        group: SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        div()
            .relative()
            .flex_none()
            .w(rems(7.5))
            .h_full()
            .child(
                h_flex()
                    .size_full()
                    .justify_end()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .when(is_selected, Styled::invisible)
                    .group_hover(group.clone(), Styled::invisible)
                    .child(time),
            )
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .justify_end()
                    .gap_1()
                    .when(!is_selected, |actions| {
                        actions.invisible().group_hover(group, Styled::visible)
                    })
                    .child(self.render_later_button(row.lead.id, cx))
                    .child(Self::render_read_button(row, cx))
                    .child(Self::render_clear_button(row.lead.id, cx)),
            )
    }

    /// Puts the row off, or brings it back.
    fn render_later_button(&self, id: InboxId, cx: &Context<Self>) -> impl IntoElement + use<> {
        let is_later = self.filter == Filter::Later;
        let (icon, label) = if is_later {
            (AppIcon::Inbox, "inbox.bring_back")
        } else {
            (AppIcon::Clock, "inbox.later")
        };
        row_action(("inbox-later", id.0), Icon::new(icon), label, "H").on_click(cx.listener(
            move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.put_off_or_wake(id, event.position(), window, cx);
            },
        ))
    }

    fn render_read_button(row: &InboxGroup, cx: &Context<Self>) -> impl IntoElement + use<> {
        let id = row.lead.id;
        let (icon, label) = if row.is_unread {
            (AppIcon::MailOpen, "inbox.mark_read")
        } else {
            (AppIcon::Mail, "inbox.mark_unread")
        };
        row_action(("inbox-read", id.0), Icon::new(icon), label, "U").on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.toggle_read(id, cx);
            },
        ))
    }

    fn render_clear_button(id: InboxId, cx: &Context<Self>) -> impl IntoElement + use<> {
        let icon = Icon::new(IconName::Check);
        row_action(("inbox-clear", id.0), icon, "inbox.clear", "E").on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.clear(&this.items_with(id), window, cx);
            },
        ))
    }

    fn render_empty(&self, cx: &App) -> AnyElement {
        let data = self.workspace.read(cx);
        let part = data.inbox_part(self.filter);
        if !part.is_known || self.has_more {
            let line = rest_to_come_line(data, cx);
            return div().p_6().child(line).into_any_element();
        }
        let (title, hint) = match self.filter {
            Filter::All => ("inbox.empty", Some("inbox.empty_hint")),
            Filter::Mentions => ("inbox.no_mentions", None),
            Filter::Tasks => ("inbox.no_tasks", None),
            Filter::Later => ("inbox.no_later", Some("inbox.no_later_hint")),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .px_6()
            .child(IconTile::new(
                Icon::new(AppIcon::Inbox),
                app_tokens(cx).pastel(1),
                4.5,
            ))
            .child(
                v_flex()
                    .items_center()
                    .gap_1()
                    .child(div().type_heading().child(text(title)))
                    .children(hint.map(|hint| {
                        div()
                            .type_message()
                            .text_center()
                            .text_color(cx.theme().muted_foreground)
                            .child(text(hint))
                    })),
            )
            .into_any_element()
    }
}

impl Render for InboxView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.rows.is_empty() {
            self.render_empty(cx)
        } else {
            self.render_list(cx).into_any_element()
        };
        v_flex()
            .size_full()
            .key_context("Inbox")
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo(window, cx)))
            .child(self.render_header(cx))
            .child(self.render_filters(cx))
            .child(
                div()
                    .id("inbox-list")
                    .key_context(CONTEXT)
                    .track_focus(&self.focus)
                    .role(Role::ListBox)
                    .aria_label(text("nav.inbox"))
                    .flex_1()
                    .min_h_0()
                    .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
                    .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
                    .on_action(
                        cx.listener(|this, _: &NextFilter, _, cx| this.step_filter(true, cx)),
                    )
                    .on_action(
                        cx.listener(|this, _: &PreviousFilter, _, cx| this.step_filter(false, cx)),
                    )
                    .on_action(cx.listener(|this, _: &OpenItem, window, cx| {
                        match this.item_with_keyboard(window).or(this.start(window)) {
                            Some(item) => cx.emit(InboxEvent::Open { item, focus: true }),
                            None => cx.propagate(),
                        }
                    }))
                    .on_action(cx.listener(|this, _: &PeekItem, window, cx| {
                        match this.item_with_keyboard(window).or(this.start(window)) {
                            Some(item) => cx.emit(InboxEvent::Peek(item)),
                            None => cx.propagate(),
                        }
                    }))
                    .on_action(cx.listener(|this, _: &GoToSource, window, cx| {
                        if let Some(item) = this.item_with_keyboard(window).or(this.start(window)) {
                            cx.emit(InboxEvent::Visit(item));
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Clear, window, cx| {
                        if let Some(item) = this.item_with_keyboard(window) {
                            this.clear(&this.items_with(item), window, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &ToggleRead, window, cx| {
                        if let Some(item) = this.item_with_keyboard(window).or(this.start(window)) {
                            this.toggle_read(item, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &PutOff, window, cx| {
                        if let Some(item) = this.item_with_keyboard(window).or(this.start(window)) {
                            this.put_off_or_wake(item, this.corner.get(), window, cx);
                        }
                    }))
                    .child(body),
            )
    }
}
