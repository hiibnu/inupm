//! The threads that the current member follows, to read and answer in one place.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    rems,
};
use inupm_chat::{
    Ask, Composer, ComposerEvent, MessageRow, QuoteCard, SlashCommand, brought_card, event_line,
    mentionable,
};
use inupm_domain::{
    Attachment, Connection, ConversationId, DraftPlace, FileId, FilePlace, Message, MessageId,
    MessagePath, Moment, SendPlace, Workspace,
};
use inupm_ui::{
    Actor, Elevation, Marks, Returns, Sight, StartRing, Tint, TypeScale, app_tokens,
    files::FileGroup, notice, plan_label, text, text_count, text_with, undo_button,
};

use crate::{
    pages::{
        self, CloseEntry, DeleteEntry, MarkRead, OpenEntry, ReplyEntry, SelectNext, SelectPrevious,
        THREADS_CONTEXT, UndoEntry,
    },
    reveal::keep_in_sight,
};

/// Threads on screen before someone asks for more.
const PAGE: usize = 20;
/// Replies that a card shows when nothing is new.
const LAST: usize = 2;
/// The most new replies on a card. The rest is in the thread.
const NEW: usize = 5;

/// Identifies the notification that offers undo.
struct Unfollowed;

/// A conversation, and the first message of a thread in it.
type Key = (ConversationId, MessageId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadsEvent {
    /// Show the whole thread. `focus` moves the keyboard there too.
    Open { thread: Key, focus: bool },
    /// The selection moved. An open panel should follow.
    Selected(Key),
    /// Show a picture large.
    ShowPicture(FilePlace, FileId),
    /// Something that a message brings leads somewhere.
    Ask(Ask),
    /// The draft of a thread waits for this time, or for one to be chosen.
    Later(SendPlace, Option<Moment>),
    /// Do what the command in the draft asks for.
    Run(SendPlace, SlashCommand),
}

/// The answer someone writes on the page.
struct Reply {
    thread: Key,
    composer: Entity<Composer>,
    _events: Subscription,
}

pub struct ThreadsView {
    workspace: Entity<Workspace>,
    /// Those with something new first. The order stays while someone reads.
    threads: Vec<Key>,
    shown: usize,
    selected: Option<Key>,
    reply: Option<Reply>,
    /// Threads left here, latest last.
    undo: Vec<Key>,
    scroll: ScrollHandle,
    marks: Marks,
    /// The selection moved by key and may be out of sight.
    wants_sight: Rc<Cell<bool>>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<ThreadsEvent> for ThreadsView {}

impl Focusable for ThreadsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Returns for ThreadsView {
    fn sights(&self, _: &App) -> Vec<Sight> {
        self.marks
            .sight(&self.scroll, self.threads.iter().map(|it| it.1.0))
    }

    fn return_to(&mut self, sights: &[Sight], cx: &mut Context<Self>) {
        let ids = self.threads.iter().map(|it| it.1.0);
        if let Some(ix) = sights.first().and_then(|sight| sight.find(ids)) {
            self.shown = self.shown.max(ix + 1);
        }
        self.marks
            .return_to(sights, self.threads.iter().map(|it| it.1.0));
        cx.notify();
    }
}

impl ThreadsView {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&workspace, |this, _, cx| this.follow(cx));
        let mut this = Self {
            workspace,
            threads: Vec::new(),
            shown: PAGE,
            selected: None,
            reply: None,
            undo: Vec::new(),
            scroll: ScrollHandle::new(),
            marks: Marks::default(),
            wants_sight: Rc::default(),
            focus: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
        };
        this.arrange(cx);
        this
    }

    /// Threads on the page from top to bottom.
    pub fn shown(&self) -> &[Key] {
        &self.threads
    }

    pub fn selected(&self) -> Option<Key> {
        self.selected
    }

    /// Where the open answer stands.
    pub fn reply_field(&self) -> Option<&Entity<Composer>> {
        self.reply.as_ref().map(|reply| &reply.composer)
    }

    /// Sorts again. Call when the page opens.
    pub fn arrange(&mut self, cx: &mut Context<Self>) {
        self.threads = self.followed(cx);
        self.selected = self.selected.filter(|it| self.threads.contains(it));
        cx.notify();
    }

    /// Updates text held outside `render`. Call after the language changes.
    pub fn refresh_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reply) = &self.reply {
            reply.composer.update(cx, |composer, cx| {
                composer.set_placeholder(text("chat.write_reply"), window, cx);
            });
        }
    }

    fn followed(&self, cx: &App) -> Vec<Key> {
        let threads = self.workspace.read(cx).followed_threads().into_iter();
        threads.map(|it| (it.chat, it.parent)).collect()
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let now = self.followed(cx);
        let is_new = |thread: &&Key| !self.threads.contains(thread);
        let new: Vec<Key> = now.iter().filter(is_new).copied().collect();
        let old = self.threads.iter().filter(|it| now.contains(it)).copied();
        let threads: Vec<Key> = new.into_iter().chain(old).collect();
        self.selected = self.selected.and_then(|thread| {
            if threads.contains(&thread) {
                Some(thread)
            } else {
                pages::heir(&self.threads, &threads, thread)
            }
        });
        self.reply.take_if(|it| !threads.contains(&it.thread));
        self.threads = threads;
        cx.notify();
    }

    fn step(&mut self, forward: bool, window: &Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            cx.propagate();
            return;
        }
        self.wants_sight.set(true);
        if let Some(thread) = pages::neighbour(&self.threads, self.selected, forward) {
            self.selected = Some(thread);
            if let Some(ix) = self.threads.iter().position(|it| *it == thread) {
                self.shown = self.shown.max(ix + 1);
            }
            cx.emit(ThreadsEvent::Selected(thread));
            cx.notify();
        }
    }

    /// The thread that a key is meant for. A focused button keeps its keys.
    fn with_keyboard(&self, window: &Window) -> Option<Key> {
        self.selected.filter(|_| self.focus.is_focused(window))
    }

    /// The same, or the first one, which has the outline without a selection.
    fn with_outline(&self, window: &Window) -> Option<Key> {
        let target = self.selected.or(self.threads.first().copied());
        target.filter(|_| self.focus.is_focused(window))
    }

    fn open_reply(&mut self, thread: Key, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(thread);
        self.wants_sight.set(true);
        cx.notify();
        if let Some(reply) = self.reply.as_ref().filter(|it| it.thread == thread) {
            reply.composer.update(cx, |it, cx| it.focus(window, cx));
            return;
        }
        let (chat, parent) = thread;
        let workspace = self.workspace.clone();
        let people = mentionable(workspace.read(cx));
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(workspace, window, cx).compact();
            composer.set_placeholder(text("chat.write_reply"), window, cx);
            composer.set_people(people);
            composer.write_to(DraftPlace::Thread(chat, parent), window, cx);
            composer.focus(window, cx);
            composer
        });
        let events =
            cx.subscribe_in(
                &composer,
                window,
                move |this, _, event, window, cx| match event {
                    ComposerEvent::Submitted(words, files) => {
                        this.workspace.update(cx, |workspace, cx| {
                            workspace.reply_with(chat, parent, words, files.clone(), false);
                            cx.notify();
                        });
                        this.close_reply(window, cx);
                    }
                    ComposerEvent::Later(at) => {
                        cx.emit(ThreadsEvent::Later(SendPlace::thread(chat, parent), *at));
                    }
                    ComposerEvent::ShowPicture(place, file) => {
                        cx.emit(ThreadsEvent::ShowPicture(*place, *file));
                    }
                    ComposerEvent::Run(command) => {
                        let place = SendPlace::thread(chat, parent);
                        cx.emit(ThreadsEvent::Run(place, *command));
                    }
                    ComposerEvent::Writing(place) => {
                        cx.emit(ThreadsEvent::Ask(Ask::Writing(*place)));
                    }
                    ComposerEvent::Cancelled | ComposerEvent::EditLast => {}
                },
            );
        self.reply = Some(Reply {
            thread,
            composer,
            _events: events,
        });
    }

    /// Gives the keyboard back to the list. The words stay as a draft.
    fn close_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reply.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    fn mark_read(&self, (chat, parent): Key, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| {
            if workspace.read_thread(chat, parent) {
                cx.notify();
            }
        });
    }

    fn unfollow(&mut self, thread: Key, window: &mut Window, cx: &mut Context<Self>) {
        self.undo.push(thread);
        self.set_followed(thread, false, cx);
        self.focus.focus(window, cx);
        let view = cx.weak_entity();
        let undo = notice(|| text("thread.unfollowed"))
            .id1::<Unfollowed>(("unfollowed", thread.1.0))
            .action(undo_button("undo-unfollow", move |_, cx| {
                // An error means the window closed.
                _ = view.update(cx, |view, cx| view.follow_again(thread, cx));
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    fn follow_again(&mut self, thread: Key, cx: &mut Context<Self>) {
        self.undo.retain(|it| *it != thread);
        self.selected = Some(thread);
        self.set_followed(thread, true, cx);
    }

    fn set_followed(&self, (chat, parent): Key, is_followed: bool, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| {
            workspace.set_followed(chat, parent, is_followed);
            cx.notify();
        });
    }
}

/// The replies on a card, and how many come before them.
fn shown_replies(message: &Message, unread: usize) -> (usize, &[Message]) {
    let here = &message.replies;
    let count = unread.clamp(LAST, NEW).min(here.len());
    // Some of them may not be here.
    (message.reply_count() - count, &here[here.len() - count..])
}

impl ThreadsView {
    fn render_card(&self, thread: Key, cx: &Context<Self>) -> Option<AnyElement> {
        let data = self.workspace.read(cx);
        let (chat, parent) = thread;
        let message = data.message(chat, parent)?;
        let place = data.conversation(chat)?.title();
        let unread = data.unread_replies(chat, parent);
        let news =
            (unread > 0).then(|| text_count("thread.one_new", "thread.new_count", unread as u64));
        let is_selected = self.selected == Some(thread);
        let is_start = self.selected.is_none() && self.threads.first() == Some(&thread);
        let author = Actor::of(message.author, data).map_or_default(|it| it.name());
        let label = [Some(place.clone().into()), Some(author), news.clone()];
        let label = label.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let theme = cx.theme();
        let hover = theme.list_hover;
        Some(
            v_flex()
                .id(("thread", parent.0))
                .test_support()
                .role(Role::ListBoxOption)
                .aria_label(label)
                .aria_selected(is_selected)
                .relative()
                .w_full()
                .rounded(rems(1.))
                .border_1()
                // A tint would swallow the messages on the card.
                .border_color(if is_selected {
                    theme.ring
                } else {
                    theme.border
                })
                .bg(theme.background)
                .raised(cx)
                .cursor_pointer()
                .when(
                    is_selected,
                    StatefulInteractiveElement::aria_active_descendant,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.selected = Some(thread);
                    this.focus.focus(window, cx);
                    cx.emit(ThreadsEvent::Open {
                        thread,
                        focus: false,
                    });
                    cx.notify();
                }))
                .child(
                    // Its colour is translucent, so it lies on the card.
                    v_flex()
                        .pt_3()
                        .pb_4()
                        .rounded(rems(1.))
                        .when(!is_selected, |face| face.hover(|style| style.bg(hover)))
                        .child(Self::render_top(thread, place.into(), news, cx))
                        .children(self.render_messages(thread.0, message, unread, cx))
                        .child(self.render_end(thread, cx)),
                )
                .children(is_start.then(|| StartRing::new(&self.focus, rems(1.))))
                .children(is_selected.then(|| keep_in_sight(&self.scroll, &self.wants_sight)))
                .child(self.marks.note(parent.0, &self.scroll))
                .into_any_element(),
        )
    }

    /// Where the thread is, what is new, and the way out of it.
    fn render_top(
        thread: Key,
        place: SharedString,
        news: Option<SharedString>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (muted, dot) = (theme.muted_foreground, theme.link);
        h_flex()
            .pl_6()
            .pr_3()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(place),
            )
            .children(news.map(|news| {
                h_flex()
                    .flex_none()
                    .gap_1p5()
                    .type_meta()
                    .tabular()
                    .text_color(muted)
                    .child(div().size_2().rounded_full().bg(dot))
                    .child(news)
            }))
            .child(div().flex_1())
            .child(
                Button::new(("unfollow", thread.1.0))
                    .ghost()
                    .icon(Icon::new(AppIcon::BellOff).text_color(muted))
                    .accessibility_label(text("thread.unfollow"))
                    .tooltip(text("thread.unfollow"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.unfollow(thread, window, cx);
                    })),
            )
    }

    fn render_messages(
        &self,
        chat: ConversationId,
        first: &Message,
        unread: usize,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let data = self.workspace.read(cx);
        let (hidden, replies) = shown_replies(first, unread);
        let row = |message: &Message, starts_group: bool| {
            let parent = (message.id != first.id).then_some(first.id);
            let place = FilePlace::Message(MessagePath {
                chat,
                parent,
                id: message.id,
            });
            let mut row = MessageRow::new(message, data)
                .dated(message.at, data.now())
                .own(message.author == data.me());
            let group = |files: &[Attachment]| {
                let view = cx.weak_entity();
                let show = move |place, file, _: &mut Window, cx: &mut App| {
                    // An error means the page closed.
                    _ = view.update(cx, |_, cx| cx.emit(ThreadsEvent::ShowPicture(place, file)));
                };
                FileGroup::new(&self.workspace, place, files, show)
            };
            if !message.files.is_empty() {
                row = row.files(group(&message.files));
            }
            let view = cx.weak_entity();
            let ask = move |ask, cx: &mut App| {
                // A click there is not one on the card.
                cx.stop_propagation();
                // An error means the page closed.
                _ = view.update(cx, |_, cx| cx.emit(ThreadsEvent::Ask(ask)));
            };
            if let Some(quote) = &message.quote {
                let mut card = QuoteCard::new(quote, data);
                if !quote.files.is_empty() {
                    card = card.files(group(&quote.files));
                }
                let source = quote.source().filter(|it| data.can_visit(*it));
                let ask = ask.clone();
                row = row.quote(if let Some(source) = source {
                    let id = format!("quote-{}", message.id.0);
                    card.on_open(id, move |_, cx| ask(Ask::Visit(source), cx))
                } else {
                    card
                });
            }
            // Without its card, a message without words would say nothing.
            if message.brings_card()
                && let Some(card) = brought_card(message, data, false, ask, cx)
            {
                row = row.below(card);
            }
            match Actor::of(message.author, data).filter(|_| starts_group) {
                Some(author) => row.sender(author),
                None => row,
            }
            .into_any_element()
        };
        let start = match &first.event {
            Some(event) => event_line(first, event, None, data, cx).into_any_element(),
            None => row(first, true),
        };
        let mut rows = vec![start];
        if hidden > 0 {
            rows.push(
                div()
                    .pl(rems(5.))
                    .pt_3()
                    .type_meta()
                    .tabular()
                    .text_color(cx.theme().muted_foreground)
                    .child(text_count(
                        "thread.one_earlier",
                        "thread.earlier",
                        hidden as u64,
                    ))
                    .into_any_element(),
            );
        }
        let mut previous: Option<&Message> = None;
        for reply in replies {
            let continues = previous.is_some_and(|previous| reply.continues(previous));
            rows.push(row(reply, !continues));
            previous = Some(reply);
        }
        rows
    }

    fn render_end(&self, thread: Key, cx: &Context<Self>) -> impl IntoElement + use<> {
        let data = self.workspace.read(cx);
        let (chat, parent) = thread;
        let reply = self.reply.as_ref().filter(|it| it.thread == thread);
        let mut waiting = data
            .scheduled_for(SendPlace::thread(chat, parent))
            .into_iter();
        let waiting = waiting.next().map(|it| plan_label(it.at, data.now()));
        let can_write = data.can_write(chat);
        let has_draft = data.draft(DraftPlace::Thread(chat, parent)).is_some();
        let muted = cx.theme().muted_foreground;
        div().pl(rems(5.)).pr_6().pt_4().map(|end| match reply {
            Some(reply) => end.child(
                div()
                    .id("thread-reply")
                    // A click in the field is not one on the card.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(reply.composer.clone()),
            ),
            None => end.child(
                h_flex()
                    .gap_2()
                    .children(can_write.then(|| {
                        Button::new(("reply-thread", parent.0))
                            .secondary()
                            .icon(AppIcon::Reply)
                            .label(text(if has_draft {
                                "thread.go_on"
                            } else {
                                "thread.reply"
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_reply(thread, window, cx);
                            }))
                    }))
                    .child(
                        Button::new(("open-thread", parent.0))
                            .ghost()
                            .label(text("thread.open"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.selected = Some(thread);
                                this.focus.focus(window, cx);
                                let focus = window.last_input_was_keyboard();
                                cx.emit(ThreadsEvent::Open { thread, focus });
                                cx.notify();
                            })),
                    )
                    .children(waiting.map(|at| {
                        h_flex()
                            .min_w_0()
                            .gap_1p5()
                            .type_meta()
                            .text_color(muted)
                            .child(Icon::new(AppIcon::Clock).xsmall())
                            .child(div().min_w_0().truncate().child(text_with(
                                "later.one_waits",
                                "at",
                                &at,
                            )))
                    })),
            ),
        })
    }

    fn render_more(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let here = self.workspace.read(cx).threads_here();
        let has_more = self.threads.len() > self.shown || !here.is_end;
        has_more.then(|| {
            h_flex().justify_center().child(
                Button::new("more-threads")
                    .ghost()
                    .label(text("thread.more"))
                    .loading(here.is_loading)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shown += PAGE;
                        // Those that come are older, so they stand at the end.
                        let is_all = this.threads.len() <= this.shown;
                        this.workspace.update(cx, |workspace, cx| {
                            if is_all && workspace.load_threads() {
                                cx.notify();
                            }
                        });
                        cx.notify();
                    })),
            )
        })
    }
}

impl ThreadsView {
    fn render_body(&self, cards: Vec<AnyElement>, tint: Tint, cx: &Context<Self>) -> AnyElement {
        let data = self.workspace.read(cx);
        let here = data.threads_here();
        if cards.is_empty() && !(here.is_end && self.threads.is_empty()) {
            let words = match data.connection() {
                Connection::Online | Connection::Failing => "thread.loading",
                Connection::Offline | Connection::Ended => "thread.not_loaded",
            };
            div()
                .id("threads-loading")
                .test_support()
                .role(Role::Status)
                .p_6()
                .type_message()
                .text_color(cx.theme().muted_foreground)
                .child(text(words))
                .into_any_element()
        } else if cards.is_empty() {
            pages::empty(
                AppIcon::MessageCircle,
                tint,
                text("thread.empty"),
                text("thread.empty_hint"),
                cx,
            )
            .into_any_element()
        } else {
            div()
                .id("thread-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(
                    v_flex()
                        .px_6()
                        .pt_2()
                        .pb_8()
                        .gap_4()
                        .children(cards)
                        .children(self.render_more(cx)),
                )
                .into_any_element()
        }
    }
}

impl Render for ThreadsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.workspace.read(cx);
        let threads = self.threads.iter();
        let unread = threads.filter(|it| data.unread_replies(it.0, it.1) > 0);
        let unread = unread.count();
        let below = match (self.threads.len(), unread) {
            (0, _) => text("thread.only_followed"),
            (_, 0) => text("thread.all_read"),
            _ => text_count("thread.one_unread", "thread.unread", unread as u64),
        };
        let tint = app_tokens(cx).pastel(2);
        let shown = self.threads.iter().take(self.shown);
        let cards: Vec<_> = shown.filter_map(|it| self.render_card(*it, cx)).collect();
        let body = self.render_body(cards, tint, cx);
        let title = text("thread.title");
        let top = pages::header(AppIcon::MessageCircle, tint, title.clone(), below, cx);
        v_flex().size_full().child(top).child(
            div()
                .id("thread-list")
                .key_context(THREADS_CONTEXT)
                .track_focus(&self.focus)
                .role(Role::ListBox)
                .aria_label(title)
                .relative()
                .flex_1()
                .min_h_0()
                .on_action(cx.listener(|this, _: &SelectNext, window, cx| {
                    this.step(true, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SelectPrevious, window, cx| {
                    this.step(false, window, cx);
                }))
                .on_action(cx.listener(|this, _: &OpenEntry, window, cx| {
                    if this.focus.is_focused(window) {
                        this.selected = this.selected.or(this.threads.first().copied());
                    }
                    match this.with_keyboard(window) {
                        Some(thread) => cx.emit(ThreadsEvent::Open {
                            thread,
                            focus: true,
                        }),
                        None => cx.propagate(),
                    }
                }))
                .on_action(cx.listener(|this, _: &ReplyEntry, window, cx| {
                    if let Some(thread) = this.with_outline(window) {
                        this.open_reply(thread, window, cx);
                    } else {
                        // Someone writes in a field on a card.
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &MarkRead, window, cx| {
                    if let Some(thread) = this.with_outline(window) {
                        this.mark_read(thread, cx);
                    } else {
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &DeleteEntry, window, cx| {
                    if let Some(thread) = this.with_keyboard(window) {
                        this.unfollow(thread, window, cx);
                    } else {
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &UndoEntry, _, cx| {
                    if let Some(thread) = this.undo.pop() {
                        this.follow_again(thread, cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &CloseEntry, window, cx| {
                    this.close_reply(window, cx);
                }))
                .child(body)
                .vertical_scrollbar(&self.scroll),
        )
    }
}
