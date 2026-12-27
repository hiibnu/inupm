//! Everything the current member wrote and did not send, and what waits for
//! its time.

mod waiting;

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, WindowExt, button::Button, h_flex, scroll::ScrollableElement, v_flex,
    },
    div,
    prelude::FluentBuilder,
    relative, rems,
};
use inupm_domain::{
    ConversationId, ConversationKind, Draft, DraftPlace, Scheduled, ScheduledId, Workspace,
    markup::one_line,
};
use inupm_ui::{
    Actor, IconTile, Marks, PersonToken, Returns, Sight, StartRing, TypeScale, app_tokens,
    conversation_tile, id_of_words, notice, text, text_count, text_with,
};

use crate::{
    Clear, DRAFTS_CONTEXT, OpenItem, Reschedule, SelectNext, SelectPrevious, SendNow, Undo,
    row::{row_action, time_label},
    view::ROW,
};

/// The size of what stands in front of a row, like a [`PersonToken`].
const TILE: f32 = 2.75;

/// Identifies the notification that offers undo.
struct Discarded;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftsEvent {
    /// Go on writing.
    Open(DraftPlace),
    /// Change the words of a waiting message.
    Edit(ScheduledId),
    SendNow(ScheduledId),
    /// Ask for another time, below this point.
    Move(ScheduledId, Point<Pixels>),
}

/// One row of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Draft(DraftPlace),
    Waiting(ScheduledId),
}

impl Entry {
    fn number(self) -> u64 {
        let (kind, id) = match self {
            Self::Draft(place) => key(place),
            Self::Waiting(id) => ("waiting", id.0),
        };
        id_of_words(&format!("{kind} {id}"))
    }
}

/// Something that was taken away here.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Gone {
    Draft(Draft),
    Waiting(Scheduled),
}

pub struct DraftsView {
    workspace: Entity<Workspace>,
    /// The draft changed last first, then what goes out next. The order stays
    /// while someone writes in the panel next to it.
    rows: Vec<Entry>,
    selected: Option<Entry>,
    /// What was taken away here, latest last.
    undo: Vec<Gone>,
    scroll: ScrollHandle,
    marks: Marks,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<DraftsEvent> for DraftsView {}

impl Focusable for DraftsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Returns for DraftsView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        let rows = self.rows.iter().map(|entry| entry.number());
        self.marks.sight(&self.scroll, rows)
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        let rows = self.rows.iter().map(|entry| entry.number());
        self.marks.return_to(sights, rows);
        cx.notify();
    }
}

impl DraftsView {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| this.arrange(cx));
        let mut this = Self {
            workspace,
            rows: Vec::new(),
            selected: None,
            undo: Vec::new(),
            scroll: ScrollHandle::new(),
            marks: Marks::default(),
            focus: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
        };
        this.arrange(cx);
        this
    }

    /// Drafts on screen from top to bottom.
    pub fn shown(&self) -> Vec<DraftPlace> {
        let drafts = self.rows.iter().filter_map(|entry| match entry {
            Entry::Draft(place) => Some(*place),
            Entry::Waiting(_) => None,
        });
        drafts.collect()
    }

    /// Waiting messages on screen from top to bottom.
    pub fn waiting(&self) -> Vec<ScheduledId> {
        let waiting = self.rows.iter().filter_map(|entry| match entry {
            Entry::Waiting(id) => Some(*id),
            Entry::Draft(_) => None,
        });
        waiting.collect()
    }

    pub fn selected(&self) -> Option<DraftPlace> {
        match self.selected {
            Some(Entry::Draft(place)) => Some(place),
            _ => None,
        }
    }

    /// Follows the workspace. Also call it when the page opens, because the
    /// order of drafts changes without a notice.
    pub fn arrange(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        // Words from another device may stand where this one has no draft.
        let others = data.places_with_other_words().into_iter();
        let others = others.filter(|place| data.draft(*place).is_none());
        let drafts = data.drafts().map(|draft| draft.place);
        let drafts = drafts.chain(others).map(Entry::Draft);
        let waiting = data.all_scheduled().into_iter();
        let waiting = waiting.map(|it| Entry::Waiting(it.id));
        let rows = drafts.chain(waiting).collect();
        let old_rows = std::mem::replace(&mut self.rows, rows);
        // When the selected row goes, the next one takes its place.
        if let Some(selected) = self.selected
            && !self.rows.contains(&selected)
        {
            let ix = old_rows.iter().position(|place| *place == selected);
            let (before, after) = old_rows.split_at(ix.unwrap_or(0));
            let mut near = after.iter().chain(before.iter().rev());
            self.selected = near.find(|place| self.rows.contains(place)).copied();
        }
        cx.notify();
    }

    fn selected_row(&self) -> Option<usize> {
        let place = self.selected?;
        self.rows.iter().position(|other| *other == place)
    }

    /// The draft that Enter and Backspace are meant for. A focused button keeps
    /// those keys.
    fn with_keyboard(&self, window: &Window) -> Option<Entry> {
        self.selected.filter(|_| self.focus.is_focused(window))
    }

    /// The first row, while nothing is selected and the list has the keyboard.
    fn start(&self, window: &Window) -> Option<Entry> {
        let is_start = self.selected.is_none() && self.focus.is_focused(window);
        self.rows.first().copied().filter(|_| is_start)
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(place) = self.rows.get(ix) {
            self.selected = Some(*place);
            self.scroll.scroll_to_item(self.child_of(ix));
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

    /// Where the waiting messages start, if there are both kinds of rows.
    fn waiting_start(&self) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.position(|entry| matches!(entry, Entry::Waiting(_)))
    }

    /// The place of a row among everything in the list. Headings come before
    /// each kind once something waits.
    fn child_of(&self, ix: usize) -> usize {
        match self.waiting_start() {
            None => ix,
            Some(start) if ix < start => ix + 1,
            Some(0) => ix + 1,
            Some(_) => ix + 2,
        }
    }

    fn open(&mut self, entry: Entry, cx: &mut Context<Self>) {
        self.selected = Some(entry);
        cx.emit(match entry {
            Entry::Draft(place) => DraftsEvent::Open(place),
            Entry::Waiting(id) => DraftsEvent::Edit(id),
        });
        cx.notify();
    }

    /// Discards a draft, or cancels a waiting message, and offers to undo it.
    fn discard(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            match entry {
                Entry::Draft(place) => workspace.discard_draft(place).map(Gone::Draft),
                Entry::Waiting(id) => workspace.cancel_scheduled(id).map(Gone::Waiting),
            }
        });
        let Some(gone) = gone else {
            return;
        };
        self.arrange(cx);
        self.undo.push(gone.clone());
        let view = cx.entity().downgrade();
        let words = match gone {
            Gone::Draft(_) => "drafts.discarded",
            Gone::Waiting(_) => "later.cancelled",
        };
        let note = notice(move || text(words))
            .id::<Discarded>()
            .action(move |_, _, cx| {
                let (view, gone) = (view.clone(), gone.clone());
                // Its time may pass while this is on screen.
                let is_late = view
                    .read_with(cx, |view, cx| view.goes_out_at_once(&gone, cx))
                    // An error means the window closed.
                    .unwrap_or(false);
                let label = if is_late {
                    "later.undo_and_send"
                } else {
                    "task.undo"
                };
                Button::new("undo-discard")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text(label))
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let (view, gone) = (view.clone(), gone.clone());
                        // Undoing removes this notification, which must finish
                        // its own update first.
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = view.update(cx, |view, cx| view.restore(&gone, window, cx));
                        });
                    }))
            })
            .autohide(true);
        window.push_notification(note, cx);
    }

    /// Whether a server sends it as soon as it is back.
    fn goes_out_at_once(&self, gone: &Gone, cx: &App) -> bool {
        let data = self.workspace.read(cx);
        matches!(gone, Gone::Waiting(it)
            if data.is_on_server() && it.problem.is_none() && it.at <= data.now())
    }

    /// Puts back what was discarded, unless that already happened.
    fn restore(&mut self, gone: &Gone, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.undo.iter().rposition(|other| other == gone) else {
            return;
        };
        let gone = self.undo.remove(ix);
        let entry = match &gone {
            Gone::Draft(draft) => Entry::Draft(draft.place),
            Gone::Waiting(it) => Entry::Waiting(it.id),
        };
        self.workspace.update(cx, |workspace, cx| {
            match gone {
                Gone::Draft(draft) => workspace.restore_draft(draft),
                Gone::Waiting(it) => workspace.restore_scheduled(it),
            };
            cx.notify();
        });
        self.arrange(cx);
        window.remove_notification::<Discarded>(cx);
        if let Some(ix) = self.rows.iter().position(|other| *other == entry) {
            self.select(ix, cx);
        }
    }

    // Drawing

    fn render_header(&self, cx: &App) -> impl IntoElement + use<> {
        let waiting = self.waiting().len() as u64;
        let drafts = self.rows.len() as u64 - waiting;
        let counts = [
            (drafts > 0).then(|| text_count("drafts.one", "drafts.count", drafts)),
            (waiting > 0).then(|| text_count("later.one", "later.count", waiting)),
        ];
        let counts: Vec<_> = counts.into_iter().flatten().collect();
        h_flex()
            .flex_none()
            .h(rems(4.75))
            .px_6()
            .gap_3()
            .child(tile(TILE, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_heading().truncate().child(text("nav.drafts")))
                    .child(
                        div()
                            .type_meta()
                            .tabular()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(if counts.is_empty() {
                                text("drafts.only_you")
                            } else {
                                counts.join(" · ").into()
                            }),
                    ),
            )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let start = self.waiting_start();
        let mut rows = Vec::with_capacity(self.rows.len() + 2);
        for (ix, entry) in self.rows.iter().enumerate() {
            if ix == 0 && start.is_some_and(|start| start > 0) {
                rows.push(heading("drafts.section", cx));
            }
            if start == Some(ix) {
                rows.push(heading("later.section", cx));
            }
            let row = match *entry {
                Entry::Draft(place) => self.render_row(place, cx),
                Entry::Waiting(id) => self.render_waiting(id, cx),
            };
            // An empty child keeps the places of the others.
            rows.push(row.unwrap_or_else(|| div().into_any_element()));
        }
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("draft-rows")
                    .flex()
                    .flex_col()
                    .size_full()
                    .px_3()
                    .pb_6()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // Direct children, so the scroll handle can find each one.
                    .children(rows),
            )
            .vertical_scrollbar(&self.scroll)
    }

    fn render_row(&self, place: DraftPlace, cx: &Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let (words, time) = match data.draft(place) {
            Some(draft) => (draft.words().to_string(), time_label(draft.at, data.now())),
            None => (
                data.other_words(place).next()?.text.to_string(),
                SharedString::default(),
            ),
        };
        let can_discard = data.draft(place).is_some();
        let mark = draft_mark(data, place);
        let (name, detail) = describe(place, data)?;
        let preview = SharedString::from(one_line(&words));
        let entry = Entry::Draft(place);
        let is_selected = self.selected == Some(entry);
        let is_start = self.selected.is_none() && self.rows.first() == Some(&entry);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let (kind, id) = key(place);
        let group = SharedString::from(format!("{kind}-row-{id}"));
        let words =
            v_flex()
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
                                .max_w(relative(if detail.is_some() { 0.6 } else { 1. }))
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name.clone()),
                        )
                        .children(detail.clone().map(|detail| {
                            div().min_w_0().truncate().text_color(muted).child(detail)
                        })),
                )
                .child(div().type_row().truncate().child(preview.clone()));
        let label = [
            Some(name),
            detail,
            Some(preview),
            mark.clone(),
            Some(time.clone()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");

        Some(
            h_flex()
                .id((kind, id))
                .test_support()
                .group(group.clone())
                .role(Role::ListBoxOption)
                .aria_label(label)
                .aria_selected(is_selected)
                .flex_none()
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
                .on_click(cx.listener(move |this, _, _, cx| this.open(entry, cx)))
                .child(leading(place, data, cx)?)
                .child(words)
                .children(
                    mark.map(|mark| div().flex_none().type_meta().text_color(muted).child(mark)),
                )
                .child(Self::render_end(
                    (place, can_discard),
                    time,
                    is_selected,
                    group,
                    cx,
                ))
                .children(is_start.then(|| StartRing::new(&self.focus, rems(0.75))))
                .child(self.marks.note(entry.number(), &self.scroll))
                .into_any_element(),
        )
    }

    /// When it was changed. The command takes that place while the row is
    /// selected or under the pointer.
    fn render_end(
        (place, can_discard): (DraftPlace, bool),
        time: SharedString,
        is_selected: bool,
        group: SharedString,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = match place {
            DraftPlace::Chat(chat) => ("discard-chat", chat.0),
            DraftPlace::Thread(_, message) => ("discard-thread", message.0),
            DraftPlace::Task(task) => ("discard-task", task.0),
        };
        let discard = row_action(id, Icon::new(AppIcon::Trash), "drafts.discard", "⌫").on_click(
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.discard(Entry::Draft(place), window, cx);
            }),
        );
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
                    .children(can_discard.then_some(discard)),
            )
    }
}

fn heading(label: &str, cx: &App) -> AnyElement {
    div()
        .flex_none()
        .px_3()
        .pt_4()
        .pb_2()
        .type_meta()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text(label))
        .into_any_element()
}

/// Identifies the row of a draft.
fn key(place: DraftPlace) -> (&'static str, u64) {
    match place {
        DraftPlace::Chat(chat) => ("chat-draft", chat.0),
        DraftPlace::Thread(_, message) => ("thread-draft", message.0),
        DraftPlace::Task(task) => ("task-draft", task.0),
    }
}

/// Where a draft goes: the place, and more for a reply or a comment.
fn describe(place: DraftPlace, data: &Workspace) -> Option<(SharedString, Option<SharedString>)> {
    let title = |chat| Some(SharedString::from(data.conversation(chat)?.title()));
    Some(match place {
        DraftPlace::Chat(chat) => (title(chat)?, None),
        DraftPlace::Thread(chat, message) => {
            let author = Actor::of(data.message(chat, message)?.author, data)?;
            let detail = text_with("drafts.reply_to", "name", &author.name());
            (title(chat)?, Some(detail))
        }
        DraftPlace::Task(task) => {
            let task = data.task(task)?;
            let detail = text_with("drafts.comment_on", "key", &task.key);
            (SharedString::from(&task.title), Some(detail))
        }
    })
}

/// What a page says about the draft of a place, if it is unlike the others.
fn draft_mark(data: &Workspace, place: DraftPlace) -> Option<SharedString> {
    if data.is_draft_refused(place) {
        return Some(text("drafts.only_here"));
    }
    let has_others = data.other_words(place).next().is_some();
    has_others.then(|| text("drafts.has_others"))
}

/// The same picture that the sidebar shows for the place.
fn leading(place: DraftPlace, data: &Workspace, cx: &App) -> Option<AnyElement> {
    let of_chat = |id: ConversationId| {
        let chat = data.conversation(id)?;
        Some(match chat.kind {
            ConversationKind::Direct(member) => {
                PersonToken::new(data.member(member)?).into_any_element()
            }
            _ => conversation_tile(chat, TILE, cx).into_any_element(),
        })
    };
    match place {
        DraftPlace::Chat(chat) | DraftPlace::Thread(chat, _) => of_chat(chat),
        DraftPlace::Task(task) => {
            let tint = app_tokens(cx).pastel(data.task(task)?.project.0 + 1);
            let icon = Icon::new(AppIcon::ListTodo);
            Some(IconTile::new(icon, tint, TILE).into_any_element())
        }
    }
}

fn tile(size: f32, cx: &App) -> IconTile {
    IconTile::new(Icon::new(AppIcon::Pencil), app_tokens(cx).pastel(4), size)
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
                .child(div().type_heading().child(text("drafts.empty")))
                .child(
                    div()
                        .type_message()
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(text("drafts.empty_hint")),
                ),
        )
}

impl Render for DraftsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.rows.is_empty() {
            empty(cx).into_any_element()
        } else {
            self.render_list(cx).into_any_element()
        };
        v_flex()
            .size_full()
            .key_context("Drafts")
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                if let Some(gone) = this.undo.last().cloned() {
                    this.restore(&gone, window, cx);
                }
            }))
            .child(self.render_header(cx))
            .child(
                div()
                    .id("drafts-list")
                    .key_context(DRAFTS_CONTEXT)
                    .track_focus(&self.focus)
                    .role(Role::ListBox)
                    .aria_label(text("nav.drafts"))
                    .flex_1()
                    .min_h_0()
                    .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(true, cx)))
                    .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(false, cx)))
                    .on_action(cx.listener(|this, _: &OpenItem, window, cx| {
                        match this.with_keyboard(window).or(this.start(window)) {
                            Some(entry) => this.open(entry, cx),
                            None => cx.propagate(),
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Clear, window, cx| {
                        if let Some(entry) = this.with_keyboard(window) {
                            this.discard(entry, window, cx);
                        }
                    }))
                    .on_action(cx.listener(|this, _: &SendNow, window, cx| {
                        if let Some(Entry::Waiting(id)) = this.with_keyboard(window) {
                            cx.emit(DraftsEvent::SendNow(id));
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Reschedule, window, cx| {
                        let entry = this.with_keyboard(window).or(this.start(window));
                        if let Some(Entry::Waiting(id)) = entry {
                            cx.emit(DraftsEvent::Move(id, this.below_selected()));
                        }
                    }))
                    .child(body),
            )
    }
}
