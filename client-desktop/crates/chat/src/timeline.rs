mod parts;
mod returning;
mod rows;

use std::{collections::HashMap, path::PathBuf};

use gpui_kit::{
    AnyElement, AnyView, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, SharedString,
    StyleRefinement, Styled, Subscription, WeakEntity, Window, canvas,
    component::{
        ActiveTheme,
        message_scroller::{MessageScroller, MessageScrollerState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
};
use inupm_domain::{
    Attachment, Capability, ChatTab, Conversation, ConversationId, ConversationKind, DraftPlace,
    Member, MessageId, SendPlace, TalkPlace, Workspace,
};
use inupm_ui::{TypeScale, files::drop_area, resting_line, text, text_with, typing_line};

use crate::{
    Composer, ComposerEvent,
    closed::closed_bar,
    delivery::connection_line,
    find::{FindBar, FindEvent},
    host::{Ask, Editors, MessageHost},
    target::Target,
    waiting::waiting_line,
};

use self::{parts::Scroll, rows::render_row};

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
    /// Where someone goes as soon as it is loaded.
    coming: Option<MessageId>,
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
                    ComposerEvent::Writing(place) => {
                        cx.emit(ChatEvent::Ask(Ask::Writing(*place)));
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
            coming: None,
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
        self.coming = None;
        self.conversation = next;
        self.ensure_scroller(cx);

        self.composer.update(cx, |composer, cx| {
            composer.write_to(DraftPlace::Chat(next), window, cx);
        });
        self.refresh_text(window, cx);
        cx.notify();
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
        self.go_to_newest(cx);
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
        let part = self.part(self.conversation, cx);
        let count = self.message_count(cx);
        let timeline = match self.scroller().cloned() {
            Some(scroller) if count > 0 => {
                let workspace = self.workspace.clone();
                let conversation = self.conversation;
                let view = cx.entity().downgrade();
                MessageScroller::new(("timeline", conversation.0), scroller, move |ix, _, cx| {
                    let row = render_row(&workspace, conversation, ix, &view, (&words, target), cx);
                    let has_gap = (ix == 0 && !part.is_start, ix + 1 == count && !part.is_end);
                    if has_gap == (false, false) {
                        return row;
                    }
                    let gap = |is_earlier| Self::render_gap(&view, is_earlier, cx);
                    v_flex()
                        .w_full()
                        .children(has_gap.0.then(|| gap(true)))
                        .child(row)
                        .children(has_gap.1.then(|| gap(false)))
                        .into_any_element()
                })
                // Rows carry their own spacing, because grouped messages sit closer.
                .with_row_style(StyleRefinement::default().px_0().pb_0())
                .with_jump_button_label(text("chat.latest"))
                .jump_button(part.is_end)
                .size_full()
                .into_any_element()
            }
            _ if !part.is_start => Self::render_gap(&cx.weak_entity(), true, cx),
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
                            .relative()
                            .size_full()
                            // A click between messages leaves the keyboard
                            // where it is.
                            .on_any_mouse_down(|_, window, _| window.prevent_default())
                            .child(timeline)
                            .children(self.render_way_back(cx)),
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
