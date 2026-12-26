use std::{cell::Cell, path::PathBuf, rc::Rc};

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, ScrollHandle, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt, Window, canvas,
    component::{
        ActiveTheme, Disableable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use inupm_domain::{
    Capability, Connection, ConversationId, ConversationKind, DraftPlace, Going, Message,
    MessageId, MessagePath, SendPlace, TalkPlace, Workspace,
};
use inupm_ui::{Actor, Depth, files::drop_area, text, text_with, typing_line};

use crate::{
    Composer, ComposerEvent,
    call_line::event_actions,
    closed::closed_bar,
    delivery::{connection_line, delivery_line},
    event_line::event_line,
    gap::gap,
    host::{Ask, Editors, Host, MessageHost, message_block, task_card},
    message_row::{Found, MessageRow},
    target::Target,
    timeline::mentionable,
    waiting::waiting_line,
};

/// The first message and a divider come before the replies.
const REPLIES_START: usize = 2;

/// What stays in view while the thread finds its shape.
#[derive(Clone, Copy)]
enum Revealed {
    Message(MessageId),
    Depth(Depth),
}

/// The replies to one message.
pub struct ThreadView {
    workspace: Entity<Workspace>,
    conversation: ConversationId,
    parent: MessageId,
    composer: Entity<Composer>,
    closed_focus: FocusHandle,
    editors: Editors,
    /// Whether the next reply is shown in the conversation as well.
    is_also_in_chat: bool,
    scroll: ScrollHandle,
    /// What to keep in view until someone scrolls. Text wraps again when the
    /// panel gets its width, which moves everything below it.
    revealed: Option<Revealed>,
    width: Rc<Cell<Pixels>>,
    target: Option<Target>,
    /// Whether the first message was here. Until then it may be on its way.
    has_begun: bool,
    /// The reply that someone goes to as soon as it is loaded.
    coming: Option<MessageId>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Ask> for ThreadView {}

impl ThreadView {
    pub fn new(
        workspace: Entity<Workspace>,
        conversation: ConversationId,
        parent: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let people = mentionable(workspace.read(cx));
        let composer = cx.new(|cx| Composer::new(workspace.clone(), window, cx).compact());
        composer.update(cx, |composer, cx| {
            composer.set_placeholder(text("chat.write_reply"), window, cx);
            composer.set_people(people);
            composer.write_to(DraftPlace::Thread(conversation, parent), window, cx);
        });
        let subscriptions = [
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.follow_messages(window, cx);
                this.follow_coming(cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &composer,
                window,
                |this, _, event, window, cx| match event {
                    ComposerEvent::EditLast => this.edit_last(window, cx),
                    ComposerEvent::Writing(place) => cx.emit(Ask::Writing(*place)),
                    ComposerEvent::Cancelled => {}
                    ComposerEvent::Submitted(body, files) => {
                        let is_also_in_chat = std::mem::take(&mut this.is_also_in_chat);
                        this.workspace.update(cx, |workspace, cx| {
                            let (chat, parent) = (this.conversation, this.parent);
                            let files = files.clone();
                            workspace.reply_with(chat, parent, body, files, is_also_in_chat);
                            workspace.go_to_newest((chat, Some(parent)));
                            cx.notify();
                        });
                        (this.revealed, this.coming) = (None, None);
                        this.scroll.scroll_to_bottom();
                    }
                    ComposerEvent::ShowPicture(place, file) => {
                        cx.emit(Ask::ShowPicture(*place, *file));
                    }
                    ComposerEvent::Later(at) => cx.emit(Ask::Later(this.send_place(), *at)),
                    ComposerEvent::Run(command) => cx.emit(Ask::Run(this.send_place(), *command)),
                },
            ),
        ];
        let first = workspace.read(cx).message(conversation, parent);
        let has_begun = first.is_some() || !workspace.read(cx).is_on_server();
        Self {
            workspace,
            conversation,
            parent,
            composer,
            closed_focus: cx.focus_handle(),
            editors: Editors::new(),
            is_also_in_chat: false,
            scroll: ScrollHandle::new(),
            revealed: None,
            width: Rc::default(),
            target: None,
            has_begun,
            coming: None,
            _subscriptions: subscriptions,
        }
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| {
            composer.set_placeholder(text("chat.write_reply"), window, cx);
        });
        self.refresh_editors(window, cx);
    }

    /// Call once a reply waits for its time. What was chosen for it does not
    /// hold for the next one.
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        self.is_also_in_chat = false;
        cx.notify();
    }

    fn send_place(&self) -> SendPlace {
        SendPlace {
            is_also_in_chat: self.is_also_in_chat,
            ..SendPlace::thread(self.conversation, self.parent)
        }
    }

    /// Moves the keyboard to the reply field.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
    }

    /// Scrolls to the first message or to one of the replies.
    pub fn reveal(&mut self, message: MessageId, cx: &mut Context<Self>) {
        let path = self.path(message);
        let going = self.workspace.update(cx, |workspace, cx| {
            let is_first = path.parent.is_none();
            let going = if is_first {
                Going::Here
            } else {
                workspace.go_to(path)
            };
            if going == Going::Coming {
                cx.notify();
            }
            going
        });
        self.coming = (going == Going::Coming).then_some(message);
        self.revealed = (going == Going::Here).then_some(Revealed::Message(message));
        self.scroll_to_revealed(cx);
    }

    /// Where a message stands among the children of the list.
    fn row_of(&self, message: MessageId, cx: &App) -> Option<usize> {
        if message == self.parent {
            return Some(0);
        }
        let data = self.workspace.read(cx);
        let parent = data.message(self.conversation, self.parent)?;
        let ix = parent.replies.iter().position(|it| it.id == message)?;
        let has_gap = !parent.reply_window().is_start;
        Some(REPLIES_START + usize::from(has_gap) + ix)
    }

    /// Goes on to a reply that was not here when someone went to it.
    fn follow_coming(&mut self, cx: &mut Context<Self>) {
        self.has_begun |= self.first(cx).is_some();
        if let Some(message) = self.coming
            && self.row_of(message, cx).is_some()
        {
            self.point_to(message, cx);
        }
    }

    fn first<'a>(&self, cx: &'a App) -> Option<&'a Message> {
        let data = self.workspace.read(cx);
        data.message(self.conversation, self.parent)
    }

    /// Whether the thread may still be loaded.
    pub fn is_coming(&self) -> bool {
        !self.has_begun
    }

    /// The reply that someone waited for is not there any more.
    pub fn stop_waiting_for(&mut self, message: MessageId) {
        self.coming.take_if(|it| *it == message);
    }

    fn load(&mut self, is_earlier: bool, cx: &mut Context<Self>) {
        let row = (self.conversation, Some(self.parent));
        self.workspace.update(cx, |workspace, cx| {
            let is_asked = if is_earlier {
                workspace.load_earlier(row)
            } else {
                workspace.load_later(row)
            };
            if is_asked {
                cx.notify();
            }
        });
    }

    /// Asked for by hand, because the first message stands above it and the
    /// replies below would move away.
    fn render_earlier(&self, window: inupm_domain::Window, cx: &Context<Self>) -> AnyElement {
        let is_offline = self.workspace.read(cx).connection() == Connection::Offline;
        div()
            .flex_none()
            .px_6()
            .pt_3()
            .child(
                Button::new("earlier-replies")
                    .ghost()
                    .loading(window.is_loading && !is_offline)
                    .disabled(is_offline)
                    .label(text(if is_offline {
                        "chat.more_later"
                    } else {
                        "thread.load_earlier"
                    }))
                    .on_click(cx.listener(|this, _, _, cx| this.load(true, cx))),
            )
            .into_any_element()
    }

    /// Takes the reader to a message and points it out for a moment.
    pub fn point_to(&mut self, message: MessageId, cx: &mut Context<Self>) {
        self.reveal(message, cx);
        if self.coming.is_none() {
            self.target = Some(Target::new(message, cx, |this| this.target = None));
        }
    }

    fn scroll_to_revealed(&self, cx: &mut Context<Self>) {
        match self.revealed {
            Some(Revealed::Message(id)) => {
                if let Some(ix) = self.row_of(id, cx) {
                    self.scroll.scroll_to_item(ix);
                }
            }
            Some(Revealed::Depth(depth)) => depth.go(&self.scroll),
            None => return,
        }
        cx.notify();
    }

    /// How far down it is scrolled, or was before it is drawn again.
    pub fn depth(&self) -> Depth {
        let is_drawn = self.scroll.bounds().size.height > px(0.);
        match self.revealed {
            Some(Revealed::Depth(depth)) if !is_drawn => depth,
            _ => Depth::of_growing(&self.scroll),
        }
    }

    pub fn return_to(&mut self, depth: Depth, cx: &mut Context<Self>) {
        if !depth.is_start() {
            self.revealed = Some(Revealed::Depth(depth));
            self.scroll_to_revealed(cx);
        }
    }

    /// Repeats the scroll after a frame that changed the width.
    fn watch_width(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity().downgrade();
        let known = self.width.clone();
        canvas(
            move |bounds, window, _| {
                if known.replace(bounds.size.width) != bounds.size.width {
                    window.on_next_frame(move |_, cx| {
                        // An error means the thread closed.
                        _ = view.update(cx, |view, cx| view.scroll_to_revealed(cx));
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .w_full()
        .h_0()
    }

    /// Whether closing this thread would lose a change to a message. A new
    /// reply is safe in the workspace.
    pub fn has_open_change(&self, cx: &App) -> bool {
        let mut edits = self.editors.values();
        edits.any(|edit| edit.field.read(cx).is_changed(cx))
    }

    fn path(&self, id: MessageId) -> MessagePath {
        MessagePath {
            chat: self.conversation,
            parent: (id != self.parent).then_some(self.parent),
            id,
        }
    }

    /// Offers to show the next reply to everyone, not only to those who read
    /// the thread.
    fn render_also(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let data = self.workspace.read(cx);
        let chat = data.conversation(self.conversation)?;
        let label = match chat.kind {
            // Two people read everything anyway.
            ConversationKind::Direct(_) => return None,
            _ if !data.can_post(chat.id) => return None,
            _ => text_with("thread.also", "place", &chat.title()),
        };
        Some(
            div().px_2().pt_3().child(
                Checkbox::new("also-in-chat")
                    .label(label)
                    .checked(self.is_also_in_chat)
                    .on_click(cx.listener(|this, is_on: &bool, _, cx| {
                        this.is_also_in_chat = *is_on;
                        cx.notify();
                    })),
            ),
        )
    }

    /// Opens the newest reply of the current member for a change.
    fn edit_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if let Some(path) = data.last_of_mine(self.conversation, Some(self.parent)) {
            self.reveal(path.id, cx);
            self.edit(path, window, cx);
        }
    }

    pub fn composer(&self) -> &Entity<Composer> {
        &self.composer
    }

    pub fn parent(&self) -> MessageId {
        self.parent
    }

    pub fn conversation(&self) -> ConversationId {
        self.conversation
    }
}

impl MessageHost for ThreadView {
    const IS_NARROW: bool = true;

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

    fn ask(ask: Ask, cx: &mut Context<Self>) {
        cx.emit(ask);
    }
}

/// Between what the thread is about and the replies.
fn rule(cx: &App) -> AnyElement {
    div()
        .flex_none()
        .mx_6()
        .mt_5()
        .h_px()
        .bg(cx.theme().border)
        .into_any_element()
}

impl ThreadView {
    /// The first message and its replies, as far as they are here.
    fn render_rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let workspace = self.workspace.read(cx);
        let mut rows = Vec::new();
        if let Some(parent) = workspace.message(self.conversation, self.parent) {
            let part = parent.reply_window();
            // Something may have to be said before the first reply.
            let begin = |rows: &mut Vec<AnyElement>| {
                rows.push(rule(cx));
                if part.is_start {
                    return;
                }
                rows.push(if parent.replies.is_empty() {
                    let load = |this: &mut Self, cx: &mut Context<Self>| this.load(true, cx);
                    gap("replies", workspace, cx.weak_entity(), load, cx)
                } else {
                    self.render_earlier(part, cx)
                });
            };
            let mut previous = None;
            for message in std::iter::once(parent).chain(&parent.replies) {
                if let Some(event) = &message.event {
                    let view = cx.weak_entity();
                    let actions = event_actions(message, event, workspace, &view);
                    let line = event_line(message, event, actions, workspace, cx);
                    rows.push(div().flex_none().pb_1().child(line).into_any_element());
                    begin(&mut rows);
                    previous = Some(message);
                    continue;
                }
                let is_target = self.target.as_ref().map(Target::message) == Some(message.id);
                let mut row = MessageRow::new(message, workspace)
                    .dated(message.at, workspace.now())
                    .own(message.author == workspace.me())
                    .found(Found {
                        words: None,
                        is_target,
                    });
                let view = cx.weak_entity();
                if let Some(card) = task_card(message, workspace, is_target, &view, cx) {
                    row = row.below(card);
                }
                let path = self.path(message.id);
                if let Some(line) = delivery_line(message, path, workspace, &view, cx) {
                    row = row.below(line);
                }
                let continues = previous.is_some_and(|previous| message.continues(previous));
                if !continues && let Some(author) = Actor::of(message.author, workspace) {
                    row = row.sender(author);
                }
                let editor = self.editors.get(&message.id);
                let host = Host {
                    view: cx.entity(),
                    workspace: self.workspace.clone(),
                    editor: editor.map(|edit| edit.field.clone()),
                };
                rows.push(
                    div()
                        .id(("thread-message", message.id.0))
                        .test_support()
                        .flex_none()
                        .child(message_block(row, "message", path, message, host, cx))
                        .into_any_element(),
                );
                if previous.is_none() {
                    begin(&mut rows);
                }
                previous = Some(message);
            }
            if !part.is_end {
                let load = |this: &mut Self, cx: &mut Context<Self>| this.load(false, cx);
                rows.push(gap("later-replies", workspace, cx.weak_entity(), load, cx));
            }
        }
        rows
    }
}

impl Render for ThreadView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.render_rows(cx);
        let can_write = self.workspace.read(cx).can_write(self.conversation);
        let closed = (!can_write).then(|| closed_bar(self, cx)).flatten();
        let composer = self.composer.clone();
        let drop = move |paths: Vec<PathBuf>, window: &mut Window, cx: &mut App| {
            composer.update(cx, |composer, cx| composer.attach_paths(paths, window, cx));
        };
        let frame = v_flex()
            .id("thread")
            .test_support()
            .relative()
            .size_full()
            .child(self.watch_width(cx))
            .child(
                div()
                    .id("thread-messages")
                    .test_support()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|this, _, _, _| this.revealed = None))
                    // Direct children, so the scroll handle can find each one.
                    .children(rows)
                    .child(div().flex_none().h_4()),
            )
            .child(div().flex_none().px_5().pt_2().pb_5().map(|end| {
                match closed {
                    Some(bar) => end.child(bar),
                    None => end
                        .children(connection_line(self.workspace.read(cx), cx))
                        .children(waiting_line(self.workspace.read(cx), self.send_place(), cx))
                        .children(typing_line(
                            self.workspace.read(cx),
                            TalkPlace::Thread(self.conversation, self.parent),
                            cx,
                        ))
                        .child(self.composer.clone())
                        .children(self.render_also(cx)),
                }
            }));
        let takes_files = self.workspace.read(cx).offers(Capability::Files);
        if can_write && takes_files {
            drop_area(frame, text("files.drop_reply"), drop, cx)
        } else {
            frame
        }
    }
}
