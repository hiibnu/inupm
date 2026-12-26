mod returning;

use std::{collections::HashMap, ops::Range, path::PathBuf, rc::Rc};

use gpui_kit::{
    AnyElement, AnyView, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, ListAlignment, ParentElement,
    Render, SharedString, StyleRefinement, Styled, Subscription, WeakEntity, Window,
    assets::IconName as AppIcon,
    canvas,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        message_scroller::{MessageScroller, MessageScrollerState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
};
use inupm_domain::{
    Attachment, Capability, ChatTab, Conversation, ConversationId, ConversationKind, DraftPlace,
    Member, Message, MessageId, MessagePath, Query, SendPlace, TalkPlace, Workspace,
    markup::one_line,
};
use inupm_ui::{
    Actor, AvatarStack, Elevation, PersonToken, TokenSize, TypeScale, date_label, files::drop_area,
    resting_line, text, text_count, text_with, typing_line,
};

use crate::{
    Composer, ComposerEvent,
    call_line::event_actions,
    closed::closed_bar,
    delivery::{connection_line, delivery_line},
    event_line::event_line,
    find::{FindBar, FindEvent},
    host::{Ask, Editors, Host, MessageHost, message_block, task_card},
    message_row::{Found, MessageRow},
    target::Target,
    waiting::waiting_line,
};

/// More rows than fit on a tall display.
const VISIBLE_ROWS: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatEvent {
    OpenThread(MessageId),
    Ask(Ask),
    /// Show the pinned messages of this conversation.
    ShowPins,
    /// Search this conversation and its threads for the words in the bar.
    SearchAll,
    /// Open the bar that finds words in this conversation.
    Find,
    /// Show who is in this conversation and what can be done with it.
    ShowDetails,
    /// Show another side of this conversation.
    ShowTab(ChatTab),
    /// Give the room to the conversation beside this one.
    Close,
}

/// Where a conversation is scrolled to, and the rows it was laid out with.
struct Scroll {
    state: Entity<MessageScrollerState>,
    rows: Vec<MessageId>,
}

/// The open bar that finds words, and what listens to it.
struct Find {
    bar: Entity<FindBar>,
    _subscriptions: [Subscription; 2],
}

/// One conversation at a time. Scroll position is kept for each.
pub struct ChatView {
    pub(crate) workspace: Entity<Workspace>,
    pub(crate) conversation: ConversationId,
    scrollers: HashMap<ConversationId, Scroll>,
    composer: Entity<Composer>,
    editors: Editors,
    /// Takes the keyboard when the row that had it scrolls out of the list.
    rest: FocusHandle,
    closed_focus: FocusHandle,
    /// The open field that had it before.
    writing: Option<MessageId>,
    find: Option<Find>,
    /// The side that is open.
    pub(crate) tab: ChatTab,
    /// Stands here instead of the messages.
    page: Option<AnyView>,
    target: Option<Target>,
    /// Whether another conversation stands beside this one.
    pub(crate) is_split: bool,
    pub(crate) room: Room,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ChatEvent> for ChatView {}

impl ChatView {
    pub fn new(
        workspace: Entity<Workspace>,
        conversation: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| Composer::new(workspace.clone(), window, cx));
        let subscriptions = [
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow_messages(window, cx);
                this.leave_rest(window, cx);
                this.sync_rows(cx);
            }),
            cx.subscribe_in(
                &composer,
                window,
                |this, _, event, window, cx| match event {
                    ComposerEvent::Submitted(body, files) => this.post(body, files.clone(), cx),
                    ComposerEvent::ShowPicture(place, file) => {
                        cx.emit(ChatEvent::Ask(Ask::ShowPicture(*place, *file)));
                    }
                    ComposerEvent::EditLast => this.edit_last(window, cx),
                    ComposerEvent::Later(at) => {
                        let place = SendPlace::chat(this.conversation);
                        cx.emit(ChatEvent::Ask(Ask::Later(place, *at)));
                    }
                    ComposerEvent::Run(command) => {
                        let place = SendPlace::chat(this.conversation);
                        cx.emit(ChatEvent::Ask(Ask::Run(place, *command)));
                    }
                    ComposerEvent::Cancelled => {}
                },
            ),
        ];
        let mut this = Self {
            workspace,
            conversation,
            scrollers: HashMap::new(),
            composer,
            editors: Editors::new(),
            rest: cx.focus_handle(),
            closed_focus: cx.focus_handle(),
            writing: None,
            find: None,
            tab: ChatTab::Messages,
            page: None,
            target: None,
            is_split: false,
            room: Room::Wide,
            _subscriptions: subscriptions,
        };
        this.ensure_scroller(cx);
        this.refresh_text(window, cx);
        let people = mentionable(this.workspace.read(cx));
        this.composer.update(cx, |composer, cx| {
            composer.set_people(people);
            composer.write_to(DraftPlace::Chat(conversation), window, cx);
        });
        this
    }

    pub fn conversation(&self) -> ConversationId {
        self.conversation
    }

    pub fn composer(&self) -> &Entity<Composer> {
        &self.composer
    }

    /// Shows another side of the conversation below its name, or its messages.
    pub fn set_page(&mut self, tab: ChatTab, page: Option<AnyView>, cx: &mut Context<Self>) {
        self.tab = tab;
        self.page = page;
        cx.notify();
    }

    /// Beside another conversation there is less room, and a way to close it.
    pub fn set_split(&mut self, is_split: bool, cx: &mut Context<Self>) {
        if self.is_split != is_split {
            self.is_split = is_split;
            cx.notify();
        }
    }

    /// Whether the messages are on screen.
    pub fn shows_messages(&self) -> bool {
        self.page.is_none()
    }

    /// Moves the keyboard to where someone writes, or to what stands there.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
    }

    pub fn scroller(&self) -> Option<&Entity<MessageScrollerState>> {
        self.scrollers
            .get(&self.conversation)
            .map(|scroll| &scroll.state)
    }

    /// Switches the conversation. Whoever owns the page decides when the
    /// previous one counts as read.
    pub fn show(&mut self, next: ConversationId, window: &mut Window, cx: &mut Context<Self>) {
        if next == self.conversation {
            return;
        }
        self.find = None;
        self.target = None;
        self.conversation = next;
        self.ensure_scroller(cx);

        self.composer.update(cx, |composer, cx| {
            composer.write_to(DraftPlace::Chat(next), window, cx);
        });
        self.refresh_text(window, cx);
        cx.notify();
    }

    pub fn scroll_to(&mut self, message: MessageId, cx: &mut Context<Self>) {
        let position = self
            .workspace
            .read(cx)
            .conversation(self.conversation)
            .and_then(|chat| chat.messages.iter().position(|item| item.id == message));
        if let (Some(ix), Some(scroller)) = (position, self.scroller().cloned()) {
            scroller.update(cx, |scroller, cx| scroller.scroll_to_item(ix, cx));
        }
    }

    /// Takes the reader to a message and points it out for a moment.
    pub fn point_to(&mut self, message: MessageId, cx: &mut Context<Self>) {
        self.scroll_to(message, cx);
        self.target = Some(Target::new(message, cx, |this| this.target = None));
    }

    /// The bar that finds words here, while it is open.
    pub fn find_bar(&self) -> Option<&Entity<FindBar>> {
        self.find.as_ref().map(|find| &find.bar)
    }

    /// Opens the bar that finds words here, or returns the keyboard to it.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            let workspace = self.workspace.clone();
            let bar = cx.new(|cx| FindBar::new(workspace, self.conversation, window, cx));
            let subscriptions = [
                // The words are marked in the messages.
                cx.observe(&bar, |_, _, cx| cx.notify()),
                cx.subscribe_in(&bar, window, |this, _, event, window, cx| match *event {
                    FindEvent::Moved(message) => {
                        this.target = None;
                        this.scroll_to(message, cx);
                    }
                    FindEvent::SearchAll => cx.emit(ChatEvent::SearchAll),
                    FindEvent::Closed => {
                        this.find = None;
                        this.focus_composer(window, cx);
                        cx.notify();
                    }
                }),
            ];
            self.find = Some(Find {
                bar,
                _subscriptions: subscriptions,
            });
            cx.notify();
        }
        if let Some(find) = &self.find {
            find.bar.update(cx, |bar, cx| bar.focus(window, cx));
        }
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = text_with("chat.write_to", "name", &self.title(cx));
        self.composer.update(cx, |composer, cx| {
            composer.set_placeholder(placeholder, window, cx);
        });
        if let Some(find) = &self.find {
            find.bar.update(cx, |bar, cx| bar.refresh_text(window, cx));
        }
        self.refresh_editors(window, cx);
    }

    /// Remembers which open field lost the keyboard.
    pub fn note_lost_focus(&mut self, lost: &FocusHandle, cx: &App) {
        let mut editors = self.editors.iter();
        let edit = editors.find(|(_, edit)| edit.field.read(cx).field_focus(cx) == *lost);
        self.writing = edit.map(|(id, _)| *id);
    }

    /// Where nobody can write no field is left to go on in, so the keyboard
    /// belongs on what stands there instead.
    pub fn leave_rest(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rest.is_focused(window) && !self.can_write_here(cx) {
            self.closed_focus.focus(window, cx);
        }
    }

    /// Typing goes on in the field that scrolled away, or in the composer.
    fn resume_typing(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Also called for keys pressed inside a row.
        if !self.rest.is_focused(window) {
            return;
        }
        let shown = self
            .writing
            .take()
            .filter(|id| self.rows(self.conversation, cx).any(|row| row == *id));
        match shown.and_then(|id| Some((id, self.editors.get(&id)?.field.clone()))) {
            Some((id, field)) => {
                self.scroll_to(id, cx);
                field.update(cx, |field, cx| field.focus(window, cx));
            }
            None => self.focus_composer(window, cx),
        }
        cx.stop_propagation();
        cx.notify();
        let keystroke = event.keystroke.clone();
        // Whether anything handles the key does not matter here.
        window.defer(cx, move |window, cx| {
            window.dispatch_keystroke(keystroke, cx);
        });
    }

    fn ensure_scroller(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<_> = self.rows(self.conversation, cx).collect();
        self.scrollers.entry(self.conversation).or_insert_with(|| {
            let state = cx.new(|cx| {
                MessageScrollerState::new(rows.len(), cx).with_alignment(ListAlignment::Bottom)
            });
            Scroll { state, rows }
        });
    }

    fn rows<'a>(
        &self,
        conversation: ConversationId,
        cx: &'a App,
    ) -> impl Iterator<Item = MessageId> + use<'a> {
        let chat = self.workspace.read(cx).conversation(conversation);
        chat.into_iter()
            .flat_map(|chat| chat.messages.iter().map(|message| message.id))
    }

    fn message_count(&self, cx: &App) -> usize {
        self.workspace
            .read(cx)
            .conversation(self.conversation)
            .map_or(0, |chat| chat.messages.len())
    }

    /// Follows changes to the data in every conversation that was open, because
    /// an undo can reach one that is no longer shown. Only the rows that came
    /// or went are replaced, so the reader stays where they were.
    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let mut scrollers = std::mem::take(&mut self.scrollers);
        for (conversation, scroll) in &mut scrollers {
            let change = difference(&scroll.rows, self.rows(*conversation, cx));
            if let Some((old, new)) = change {
                scroll.state.update(cx, |state, cx| {
                    state.splice(old.clone(), new.len(), cx);
                });
                scroll.rows.splice(old, new);
            }
        }
        self.scrollers = scrollers;
        if let Some(scroller) = self.scroller().cloned() {
            scroller.update(cx, |scroller, cx| {
                // A visible row changes height with its text and its replies.
                let first = scroller.logical_scroll_top().item_ix.saturating_sub(1);
                let count = scroller.item_count();
                scroller.remeasure_items(first.min(count)..(first + VISIBLE_ROWS).min(count), cx);
            });
        }
        cx.notify();
    }

    /// Opens the newest message of the current member for a change.
    fn edit_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        /// Surely visible when the timeline shows its end.
        const NEAR: usize = 3;
        let last = self
            .workspace
            .read(cx)
            .last_of_mine(self.conversation, None);
        let Some(path) = last else {
            return;
        };
        let is_near = self
            .rows(self.conversation, cx)
            .skip(self.message_count(cx).saturating_sub(NEAR))
            .any(|id| id == path.id);
        let is_at_end = self
            .scroller()
            .is_some_and(|scroller| !scroller.read(cx).is_scrolled_up());
        if !(is_near && is_at_end) {
            self.scroll_to(path.id, cx);
        }
        self.edit(path, window, cx);
    }

    fn post(&mut self, body: &str, files: Vec<Attachment>, cx: &mut Context<Self>) {
        let conversation = self.conversation;
        self.workspace.update(cx, |workspace, cx| {
            workspace.post_with(conversation, body, files);
            cx.notify();
        });
        self.sync_rows(cx);
        if let Some(scroller) = self.scroller().cloned() {
            scroller.update(cx, MessageScrollerState::scroll_to_end);
        }
    }

    pub(crate) fn title(&self, cx: &App) -> SharedString {
        self.workspace
            .read(cx)
            .conversation(self.conversation)
            .map_or_default(|chat| chat.title().into())
    }
}

impl ChatView {
    /// Makes all of it a place to drop files.
    fn take_drops(&self, frame: Div, cx: &mut Context<Self>) -> Div {
        let takes_files = self.workspace.read(cx).offers(Capability::Files);
        if !self.can_write_here(cx) || !takes_files {
            return frame;
        }
        let drop = cx.listener(|this, paths: &Vec<PathBuf>, window, cx| {
            if this.page.is_some() {
                // The files wait above the field for a message.
                cx.emit(ChatEvent::ShowTab(ChatTab::Messages));
            }
            this.composer.update(cx, |composer, cx| {
                composer.attach_paths(paths.clone(), window, cx);
            });
        });
        let words = text_with("files.drop_in", "name", &self.title(cx));
        drop_area(
            frame,
            words,
            move |paths, window, cx| drop(&paths, window, cx),
            cx,
        )
    }
}

/// How much stands next to the name of the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Room {
    /// Only the essentials.
    Narrow,
    /// Everything but the faces.
    Medium,
    Wide,
}

impl Room {
    /// For a width in rem.
    fn of(width: f32) -> Self {
        if width < 24. {
            Self::Narrow
        } else if width < 46. {
            Self::Medium
        } else {
            Self::Wide
        }
    }
}

impl ChatView {
    /// Who is writing, or that the other person wants to be left alone.
    fn render_partner(&self, cx: &App) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let place = TalkPlace::Chat(self.conversation);
        if let Some(line) = typing_line(data, place, cx) {
            return Some(line.into_any_element());
        }
        let ConversationKind::Direct(partner) = data.conversation(self.conversation)?.kind else {
            return None;
        };
        let line = resting_line(data, data.member(partner)?, cx)?;
        Some(line.into_any_element())
    }
}

impl Render for ChatView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = v_flex()
            .size_full()
            .relative()
            .child(measure(self.room, cx))
            .children(self.render_header(cx));
        if let Some(page) = &self.page {
            let page = div().flex_1().min_h_0().child(page.clone());
            return self.take_drops(frame.child(page), cx);
        }
        let title = self.title(cx);
        let chat = self.workspace.read(cx).conversation(self.conversation);
        let empty = if chat.is_some_and(Conversation::is_channel) {
            "chat.empty"
        } else {
            "chat.empty_with"
        };
        let bar = self.find_bar().map(|bar| bar.read(cx));
        let words = bar
            .filter(|bar| !bar.query().is_empty())
            .map(|bar| bar.query().clone());
        let target = self.target.as_ref().map(Target::message);
        let target = target.or(bar.and_then(FindBar::current));
        let timeline = match self.scroller().cloned() {
            Some(scroller) if self.message_count(cx) > 0 => {
                let workspace = self.workspace.clone();
                let conversation = self.conversation;
                let view = cx.entity().downgrade();
                MessageScroller::new(("timeline", conversation.0), scroller, move |ix, _, cx| {
                    render_row(&workspace, conversation, ix, &view, (&words, target), cx)
                })
                // Rows carry their own spacing, because grouped messages sit closer.
                .with_row_style(StyleRefinement::default().px_0().pb_0())
                .with_jump_button_label(text("chat.latest"))
                .size_full()
                .into_any_element()
            }
            _ => div()
                .p_6()
                .type_message()
                .text_color(cx.theme().muted_foreground)
                .child(text_with(empty, "name", &title))
                .into_any_element(),
        };

        let can_write = self.can_write_here(cx);
        let closed = (!can_write).then(|| closed_bar(self, cx)).flatten();
        let frame = frame
            .children(self.find_bar().cloned())
            .child(
                div()
                    .track_focus(&self.rest)
                    .on_key_down(cx.listener(Self::resume_typing))
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .size_full()
                            // A click between messages leaves the keyboard
                            // where it is.
                            .on_any_mouse_down(|_, window, _| window.prevent_default())
                            .child(timeline),
                    ),
            )
            .child(div().flex_none().pt_2().map(|end| {
                let end = if self.room == Room::Narrow {
                    end.px_3().pb_3()
                } else {
                    end.px_6().pb_6()
                };
                match closed {
                    Some(bar) => end.child(bar),
                    None => end
                        .children(connection_line(self.workspace.read(cx), cx))
                        .children(waiting_line(
                            self.workspace.read(cx),
                            SendPlace::chat(self.conversation),
                            cx,
                        ))
                        .children(self.render_partner(cx))
                        .child(self.composer.clone()),
                }
            }));
        self.take_drops(frame, cx)
    }
}

/// Tells the view once there is more or less room.
fn measure(room: Room, cx: &Context<ChatView>) -> impl IntoElement + use<> {
    let view = cx.weak_entity();
    canvas(
        move |bounds, window, cx| {
            let now = Room::of(bounds.size.width / window.rem_size());
            if now != room {
                cx.defer(move |cx| {
                    // An error means the view closed.
                    _ = view.update(cx, |this, cx| {
                        this.room = now;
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

/// Everyone who can be mentioned: all but the current member.
pub fn mentionable(workspace: &Workspace) -> Vec<Member> {
    let members = workspace.members().iter();
    members
        .filter(|member| member.id != workspace.me())
        .cloned()
        .collect()
}

pub(crate) fn emit(view: &WeakEntity<ChatView>, event: ChatEvent, cx: &mut App) {
    // An error means the view closed, so nobody is left to handle the event.
    _ = view.update(cx, |_, cx| cx.emit(event));
}

/// The rows that differ: which old ones to take out, and what comes instead.
fn difference(
    old: &[MessageId],
    new: impl Iterator<Item = MessageId>,
) -> Option<(Range<usize>, Vec<MessageId>)> {
    let mut new = new.peekable();
    let mut start = 0;
    while old.get(start).is_some() && old.get(start) == new.peek() {
        start += 1;
        new.next();
    }
    let mut new: Vec<_> = new.collect();
    let old = &old[start..];
    if old.is_empty() && new.is_empty() {
        return None;
    }
    let same = old.iter().rev().zip(new.iter().rev());
    let same = same.take_while(|(old, new)| old == new).count();
    new.truncate(new.len() - same);
    Some((start..start + old.len() - same, new))
}

impl MessageHost for ChatView {
    const IS_NARROW: bool = false;

    fn workspace(&self) -> &Entity<Workspace> {
        &self.workspace
    }

    fn composer(&self) -> &Entity<Composer> {
        &self.composer
    }

    fn editors(&mut self) -> &mut Editors {
        &mut self.editors
    }

    fn place(&self) -> ConversationId {
        self.conversation
    }

    fn closed_focus(&self) -> &FocusHandle {
        &self.closed_focus
    }

    fn can_write_here(&self, cx: &App) -> bool {
        self.workspace.read(cx).can_post(self.conversation)
    }

    fn ask(ask: Ask, cx: &mut Context<Self>) {
        cx.emit(ChatEvent::Ask(ask));
    }

    fn unread_action() -> Option<fn(&mut Self, MessageId, &mut Context<Self>)> {
        Some(|this, id, cx| {
            let chat = this.conversation;
            this.keep(cx, |data| data.mark_unread_from(chat, id));
        })
    }

    fn reply_action() -> Option<fn(&mut Self, MessageId, &mut Context<Self>)> {
        Some(|this, id, cx| {
            let message = this.workspace.read(cx).message(this.conversation, id);
            // What a thread shows here is answered in the thread.
            let said_in = message.and_then(|message| message.said_in?.parent);
            cx.emit(ChatEvent::OpenThread(said_in.unwrap_or(id)));
        })
    }
}

fn render_row(
    workspace: &Entity<Workspace>,
    conversation: ConversationId,
    ix: usize,
    view: &WeakEntity<ChatView>,
    (words, target): (&Option<Rc<Query>>, Option<MessageId>),
    cx: &App,
) -> AnyElement {
    let data = workspace.read(cx);
    let Some(chat) = data.conversation(conversation) else {
        return div().into_any_element();
    };
    let Some(message) = chat.messages.get(ix) else {
        return div().into_any_element();
    };

    if let Some(event) = &message.event {
        let actions = event_actions(message, event, data, view);
        let line = event_line(message, event, actions, data, cx);
        return row_frame(chat, ix, line, data, cx);
    }
    let id = message.id;
    let mut row = MessageRow::new(message, data)
        .own(message.author == data.me())
        .found(Found {
            words: words.clone(),
            is_target: target == Some(id),
        });
    if chat.starts_group(ix)
        && let Some(author) = Actor::of(message.author, data)
    {
        row = row.sender(author);
    }
    if let Some(card) = task_card(message, data, target == Some(id), view, cx) {
        row = row.below(card);
    }
    let path = MessagePath::in_chat(conversation, id);
    if let Some(line) = delivery_line(message, path, data, view, cx) {
        row = row.below(line);
    }
    if !message.replies.is_empty() {
        row = row.below(render_replies(message, data, view.clone(), cx));
    }

    if let Some(thread) = message.said_in.and_then(|path| path.parent) {
        row = row.below(render_origin(id, thread, conversation, data, view.clone()));
    }

    let Some(host) = view.upgrade() else {
        return div().into_any_element();
    };
    let host = Host {
        workspace: workspace.clone(),
        editor: host
            .read(cx)
            .editors
            .get(&id)
            .map(|edit| edit.field.clone()),
        view: host,
    };
    let block = message_block(row, ("message", id.0), path, message, host, cx);
    row_frame(chat, ix, block, data, cx)
}

/// Puts the dividers that belong above a row on top of it.
fn row_frame(
    chat: &Conversation,
    ix: usize,
    block: impl IntoElement,
    data: &Workspace,
    cx: &App,
) -> AnyElement {
    let message = &chat.messages[ix];
    let is_first_unread = chat.first_unread == Some(message.id);
    let day = chat
        .starts_day(ix)
        .then(|| date_label(message.at, data.now()));
    let theme = cx.theme();
    v_flex()
        .w_full()
        .children(day.map(|day| divider(day, theme.muted_foreground, theme.border, cx)))
        .children(
            is_first_unread
                .then(|| divider(text("chat.unread"), theme.link, theme.link.opacity(0.4), cx)),
        )
        .child(block)
        .into_any_element()
}

/// Leads from a reply that the conversation shows too to its thread.
fn render_origin(
    id: MessageId,
    thread: MessageId,
    conversation: ConversationId,
    data: &Workspace,
    view: WeakEntity<ChatView>,
) -> impl IntoElement + use<> {
    let first = data.message(conversation, thread);
    let first = first.map_or_default(|first| one_line(&first.text()));
    let label = text_with("thread.origin", "text", &first);
    h_flex().max_w_full().child(
        Button::new(("open-origin", id.0))
            .ghost()
            .small()
            .max_w_full()
            .icon(AppIcon::CornerDownRight)
            .accessibility_label(label.clone())
            .child(div().min_w_0().truncate().child(label))
            .on_click(move |_, _, cx| emit(&view, ChatEvent::OpenThread(thread), cx)),
    )
}

fn render_replies(
    message: &Message,
    workspace: &Workspace,
    view: WeakEntity<ChatView>,
    cx: &App,
) -> impl IntoElement + use<> {
    const FACES: usize = 3;
    let id = message.id;
    let label = text_count(
        "chat.one_reply",
        "chat.replies",
        message.replies.len() as u64,
    );
    let mut authors = Vec::with_capacity(FACES);
    for reply in &message.replies {
        if authors.len() < FACES && !authors.contains(&reply.author) {
            authors.push(reply.author);
        }
    }
    let faces = authors
        .into_iter()
        .filter_map(|id| workspace.member(id))
        .map(|member| PersonToken::new(member).size(TokenSize::Small))
        .collect();
    h_flex().child(
        Button::new(("replies", id.0))
            .ghost()
            .h_9()
            .px_2()
            .accessibility_label(label.clone())
            .child(
                h_flex()
                    .gap_2()
                    .child(AvatarStack::new(faces, 0, cx.theme().background))
                    .child(
                        div()
                            .type_meta()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().link)
                            .child(label),
                    ),
            )
            .on_click(move |_, _, cx| emit(&view, ChatEvent::OpenThread(id), cx)),
    )
}

/// A label on a line across the timeline.
fn divider(label: SharedString, ink: Hsla, line: Hsla, cx: &App) -> impl IntoElement {
    let rule = || div().flex_1().h_px().bg(line);
    h_flex()
        .px_6()
        .pt_6()
        .pb_2()
        .child(rule())
        .child(
            div()
                .px_4()
                .py_1p5()
                .rounded_full()
                .border_1()
                .border_color(line)
                .bg(cx.theme().popover)
                .raised(cx)
                .type_meta()
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(label),
        )
        .child(rule())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rows_that_came_or_went_are_replaced() {
        let ids = |ids: &[u64]| ids.iter().copied().map(MessageId).collect::<Vec<_>>();
        let change = |old: &[u64], new: &[u64]| {
            difference(&ids(old), ids(new).into_iter())
                .map(|(range, new)| (range, new.iter().map(|id| id.0).collect::<Vec<_>>()))
        };
        assert_eq!(change(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(change(&[], &[]), None);
        assert_eq!(change(&[1, 2], &[1, 2, 3]), Some((2..2, vec![3])));
        assert_eq!(change(&[1, 2, 3], &[1, 3]), Some((1..2, vec![])));
        assert_eq!(change(&[1, 3], &[1, 2, 3]), Some((1..1, vec![2])));
        assert_eq!(change(&[1], &[]), Some((0..1, vec![])));
        assert_eq!(change(&[1, 2, 3], &[1, 4, 3]), Some((1..2, vec![4])));
    }
}
