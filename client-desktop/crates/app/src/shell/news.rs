//! What happens while the application is open: colleagues answer, times pass,
//! and notices tell about it.

use std::{collections::HashMap, time::Duration};

use gpui_kit::{
    Anchor, AnyElement, App, Context, Entity, FontWeight, Global, IntoElement, ParentElement,
    SharedString, Styled, SystemNotification, Task, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        notification::Notification,
        v_flex,
    },
    div, rems,
};
use inupm_domain::{
    Arrival, Connection, Conversation, ConversationId, ConversationKind, DraftPlace, InboxList,
    InboxReason, InboxSource, Manner, MeetingId, MessageId, TalkPlace, Workspace,
};
use inupm_inbox::{RowWords, face};
use inupm_ui::{
    Answers, Chime, IconTile, News, Preferences, TypeScale, app_tokens, text, text_with,
};

use super::{
    Mode, Place, Shell,
    calls::Calling,
    refused::Untaken,
    windows::{in_main, is_apart},
};
use crate::panel::Panel;

/// Identifies the notices, one per thing they are about.
struct Notice;

/// Set where colleagues may answer. Tests and measurements leave it out, so
/// nothing happens there by itself.
struct LiveAnswers;

impl Global for LiveAnswers {}

/// Lets colleagues of this mock answer. Call once at startup.
pub fn let_colleagues_answer(cx: &mut App) {
    cx.set_global(LiveAnswers);
}

/// Makes the sound of a notice. Tests and scripts leave it out, so they are silent.
struct Ringer(Box<dyn Fn()>);

impl Global for Ringer {}

/// Lets notices make a sound. Call once at startup.
pub fn let_notices_ring(cx: &mut App, ring: impl Fn() + 'static) {
    cx.set_global(Ringer(Box::new(ring)));
}

/// Shows how much waits outside the window. Tests and scripts leave it out.
struct Counter(Box<dyn Fn(usize)>);

impl Global for Counter {}

/// Lets the icon of the application show how much waits. Call once at startup.
pub fn let_count_show(cx: &mut App, show: impl Fn(usize) + 'static) {
    cx.set_global(Counter(Box::new(show)));
}

pub(super) fn show_count(count: usize, cx: &App) {
    if let Some(Counter(show)) = cx.try_global() {
        show(count);
    }
}

/// Goes where a notice of the system leads as soon as someone chooses it. Call once
/// at startup.
pub fn follow_system_notices(cx: &mut App) {
    cx.on_system_notification_response(|response, cx| {
        cx.activate(true);
        in_main(cx, |shell, window, cx| {
            shell.follow_told(&response.tag, window, cx);
        });
    });
}

/// Where a notice of the system leads.
#[derive(Clone, Copy)]
pub(super) enum LeadsTo {
    News(InboxSource),
    Inbox,
    Meeting(MeetingId),
    /// To the notice in the window, which has the buttons.
    Call,
}

/// What the shell waits for, and what it told last.
#[derive(Default)]
pub(super) struct Live {
    /// The next moment at which something ends, returns, or begins.
    wake: Option<Task<()>>,
    /// Sends the next message that waits for its time.
    pub(super) next_send: Option<Task<()>>,
    /// Waits for the answer to the messages on their way.
    pub(super) delivery: Option<Task<()>>,
    /// A colleague who is about to answer.
    answer: Option<Task<()>>,
    /// What the latest notice was about, and its key.
    pub(super) latest: Option<(InboxSource, SharedString)>,
    /// What the system was asked to show, by the tag it has there.
    told: HashMap<SharedString, LeadsTo>,
    /// The last message that was on screen in each conversation while someone worked here.
    seen: HashMap<ConversationId, Option<MessageId>>,
    pub(super) calls: Calling,
    /// What the server did not take, while it is on screen.
    pub(super) untaken: Option<Entity<Untaken>>,
    /// The drafts of which someone was told that only this computer has them.
    pub(super) kept_here: Vec<DraftPlace>,
    /// The meetings that someone was reminded of.
    pub(super) reminders: Vec<MeetingId>,
}

impl Shell {
    // Time

    /// Time changes no data, so nothing else would end a status, bring back
    /// what was put off, or repaint an idle window.
    pub(super) fn await_wake(&mut self, cx: &mut Context<Self>) {
        let minutes = self.workspace.read(cx).next_wake();
        let wait = Duration::from_mins(minutes.into()) + Duration::from_secs(1);
        self.live.wake = Some(cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(wait).await;
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.workspace.update(cx, |workspace, cx| {
                    workspace.follow_clock();
                    cx.notify();
                });
            });
        }));
    }

    // Answers

    /// Whether colleagues do anything by themselves.
    pub(super) fn colleagues_answer(cx: &App) -> bool {
        cx.has_global::<LiveAnswers>() && Preferences::get(cx).answers == Answers::On
    }

    /// Lets a colleague answer the last thing the current member did: first
    /// they are seen typing, then they say it.
    pub(super) fn await_answer(&mut self, cx: &mut Context<Self>) {
        const NOTICES: Duration = Duration::from_millis(1200);
        const TYPES: Duration = Duration::from_millis(2600);
        let may_answer = Self::colleagues_answer(cx)
            && self.workspace.read(cx).connection() == Connection::Online;
        if !may_answer || self.live.answer.is_some() || !self.workspace.read(cx).has_cue() {
            return;
        }
        let cue = self
            .workspace
            .update(cx, |workspace, _| workspace.take_cue());
        let Some(cue) = cue else {
            return;
        };
        self.live.answer = Some(cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(NOTICES).await;
            let is_typing = shell.update(cx, |shell, cx| {
                shell.workspace.update(cx, |workspace, cx| {
                    let is_typing = workspace.start_typing(cue);
                    cx.notify();
                    is_typing
                })
            });
            if is_typing.unwrap_or(false) {
                cx.background_executor().timer(TYPES).await;
            }
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.live.answer = None;
                shell.workspace.update(cx, |workspace, cx| {
                    workspace.answer_cue(cue);
                    cx.notify();
                });
            });
        }));
    }

    /// What someone says right in front of the current member is read at once.
    pub(super) fn see_fresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.is_window_active() {
            let shown: Vec<_> = self
                .on_screen()
                .filter(|it| self.is_reading(*it, cx))
                .collect();
            let data = self.workspace.read(cx);
            for id in shown {
                let chat = data.conversation(id);
                let last = chat.and_then(|it| it.messages.last()).map(|it| it.id);
                self.live.seen.insert(id, last);
            }
        }
        let place = self.workspace.read(cx).fresh_place();
        if place.is_some_and(|place| window.is_window_active() && self.sees(place, cx)) {
            self.mark(cx, Workspace::see_fresh);
        }
    }

    fn sees(&self, place: TalkPlace, cx: &App) -> bool {
        match place {
            TalkPlace::Chat(id) => self.is_reading(id, cx),
            TalkPlace::Thread(chat, message) => self.shown_thread(cx) == Some((chat, message)),
            TalkPlace::Task(id) => {
                self.shown_task(cx) == Some(id)
                    || self.mode == Mode::Work && self.place == Place::Task(id)
            }
            TalkPlace::Doc(id) => self.mode == Mode::Work && self.place == Place::Doc(id),
        }
    }

    // Notices

    /// Tells about what arrived, unless the preferences keep it quiet. A lot at
    /// once is one notice.
    pub(super) fn tell_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).has_arrivals() {
            return;
        }
        let (news, manner) = self.workspace.update(cx, |workspace, _| {
            (workspace.take_arrivals(), workspace.take_manner())
        });
        let Manner::AtMost(few) = manner else {
            self.tell_missed(window, cx);
            return;
        };
        let wanted = Preferences::get(cx).news;
        let mut news: Vec<_> = news
            .into_iter()
            .filter(|news| match wanted {
                News::All => true,
                News::Mentions => news.reason == Some(InboxReason::Mention),
                News::Nothing => false,
            })
            .filter(|news| !self.is_told_elsewhere(news, window, cx))
            .collect();
        news.dedup_by_key(|news| news.source.subject());
        let Some(last) = news.last() else {
            return;
        };
        self.live.latest = Some((last.source, key_of(last)));
        if news.len() > few {
            self.tell_many(news.len(), window, cx);
        } else {
            for news in news {
                self.tell(news, window, cx);
            }
        }
        ring(cx);
    }

    /// So much happened meanwhile that only its number is worth a notice.
    fn tell_missed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.inbox_count(cx);
        let is_shown =
            window.is_window_active() && self.mode == Mode::Work && self.place == Place::Inbox;
        if count == 0 || is_shown {
            return;
        }
        self.live.latest = None;
        self.tell_many(count, window, cx);
        ring(cx);
    }

    /// Whether it is on screen here, or in a window of its own.
    fn is_told_elsewhere(&self, news: &Arrival, window: &Window, cx: &App) -> bool {
        if window.is_window_active() {
            place_of(news.source).is_some_and(|place| self.sees(place, cx))
        } else {
            let chat = news.source.path().map(|path| path.chat);
            chat.is_some_and(|chat| is_apart(chat, cx))
        }
    }

    fn tell(&mut self, news: Arrival, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let words = RowWords::of_arrival(&news, data);
        let source = news.source;
        let can_reply = can_reply(source, data);
        self.tell_system(key_of(&news), &words, LeadsTo::News(source), window, cx);
        let (shell, workspace) = (cx.weak_entity(), self.workspace.clone());
        let note = Notification::new()
            .id1::<Notice>(key_of(&news))
            .placement(Anchor::TopRight)
            .content(move |_, _, cx| {
                let go = |id: &'static str, label: &str, is_reply: bool| {
                    let shell = shell.clone();
                    let button = Button::new(id).label(text(label));
                    let button = if is_reply {
                        button.ghost()
                    } else {
                        button.outline().border_color(cx.theme().border)
                    };
                    button.on_click(cx.listener(move |note, _, window, cx| {
                        note.dismiss(window, cx);
                        let shell = shell.clone();
                        // The notice finishes its own update first.
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = shell.update(cx, |shell, cx| {
                                shell.follow_news(source, is_reply, window, cx);
                            });
                        });
                    }))
                };
                let buttons = h_flex()
                    .gap_2()
                    .child(go("open-news", "notify.open", false))
                    .children(can_reply.then(|| go("reply-news", "notify.reply", true)));
                let face = face(news.reason, news.from, workspace.read(cx), cx);
                notice_body(face, &words, buttons.into_any_element(), cx).into_any_element()
            })
            .autohide(true);
        window.push_notification(note, cx);
    }

    fn tell_many(&mut self, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        let words = RowWords {
            name: text_with("notify.many", "count", &count.to_string()),
            event: SharedString::default(),
            preview: text("notify.many_hint"),
            more: None,
        };
        self.tell_system("inbox".into(), &words, LeadsTo::Inbox, window, cx);
        let shell = cx.weak_entity();
        let note = Notification::new()
            .id::<Notice>()
            .placement(Anchor::TopRight)
            .content(move |_, _, cx| {
                let shell = shell.clone();
                let open = Button::new("open-inbox")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("notify.open"))
                    .on_click(cx.listener(move |note, _, window, cx| {
                        note.dismiss(window, cx);
                        let shell = shell.clone();
                        // The notice finishes its own update first.
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = shell.update(cx, |shell, cx| {
                                shell.go(Place::Inbox, window, cx);
                            });
                        });
                    }));
                let tile = IconTile::new(Icon::new(AppIcon::Inbox), app_tokens(cx).pastel(1), 2.75);
                let open = h_flex().child(open).into_any_element();
                notice_body(tile.into_any_element(), &words, open, cx).into_any_element()
            })
            .autohide(true);
        window.push_notification(note, cx);
    }

    // Notices of the system

    /// Says it also outside the window, unless someone is working in it. One with
    /// the same tag takes the place of the last. A script works in no window, and
    /// must not make the system ask for permission.
    pub(super) fn tell_system(
        &mut self,
        tag: SharedString,
        words: &RowWords,
        leads_to: LeadsTo,
        window: &Window,
        cx: &App,
    ) {
        if window.is_window_active() || cfg!(feature = "driver") {
            return;
        }
        let lines = [&words.event, &words.preview].map(SharedString::as_str);
        let body = lines.into_iter().filter(|line| !line.is_empty());
        cx.show_system_notification(SystemNotification {
            tag: tag.clone(),
            title: words.name.clone(),
            body: as_plain(body.collect::<Vec<_>>().join("\n")).into(),
            actions: Vec::new(),
        });
        // The Dock has a count instead.
        if !cfg!(target_os = "macos") {
            window.request_attention();
        }
        self.live.told.insert(tag, leads_to);
    }

    /// Takes a notice of the system away, once it says nothing true any more.
    pub(super) fn untell_system(&mut self, tag: &str, cx: &App) {
        if self.live.told.remove(tag).is_some() {
            cx.dismiss_system_notification(tag).detach();
        }
    }

    /// The same for all of them, before another workspace or account comes in.
    pub(super) fn untell_all(&mut self, cx: &App) {
        for tag in std::mem::take(&mut self.live.told).into_keys() {
            cx.dismiss_system_notification(&tag).detach();
        }
    }

    /// One that is not known any more only brings the window to the front.
    fn follow_told(&mut self, tag: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        match self.live.told.remove(tag) {
            Some(LeadsTo::News(source)) => {
                window.remove_notification1::<Notice>(tag.clone(), cx);
                self.follow_news(source, false, window, cx);
            }
            Some(LeadsTo::Inbox) => {
                window.remove_notification::<Notice>(cx);
                self.go(Place::Inbox, window, cx);
            }
            Some(LeadsTo::Meeting(id)) => self.open_meeting(id, false, window, cx),
            Some(LeadsTo::Call) | None => {}
        }
    }

    /// Goes to what a notice was about. To reply, the keyboard waits in the
    /// field there.
    pub(super) fn follow_news(
        &mut self,
        source: InboxSource,
        is_reply: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.visit_source(source, window, cx);
        let task = source.task().filter(|_| is_reply);
        if task.is_some()
            && let Some(Panel::Task(panel)) = &self.panel
        {
            panel.update(cx, |panel, cx| panel.focus_comment(window, cx));
        }
        // A thread that happens to be open is not where a message was said.
        let is_in_thread = source.path().is_some_and(|path| path.parent.is_some());
        if is_in_thread
            && let Some(Panel::Thread(thread)) = &self.panel
            && self.is_panel_open
        {
            thread.update(cx, |thread, cx| thread.focus(window, cx));
        }
    }

    /// Goes to what the latest notice was about, from the keyboard.
    pub(super) fn open_latest_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.live.latest.clone() {
            Some((source, key)) => {
                window.remove_notification1::<Notice>(key, cx);
                window.remove_notification::<Notice>(cx);
                self.follow_news(source, true, window, cx);
            }
            None => self.go(Place::Inbox, window, cx),
        }
    }

    /// How much waits, for the name of the window and the icon: rows of the inbox, and
    /// private conversations with something new, which never are in there.
    pub(super) fn waiting_count(&self, cx: &App) -> usize {
        let data = self.workspace.read(cx);
        let inbox = self.inbox_count(cx);
        if Preferences::get(cx).news != News::All || is_left_alone(data) {
            return inbox;
        }
        // What is on screen stays unread until they leave it, and only counts for what came
        // while they looked elsewhere.
        let is_read = |chat: &Conversation| {
            let last = chat.messages.last().map(|it| it.id);
            let is_seen =
                self.is_reading(chat.id, cx) && self.live.seen.get(&chat.id) == Some(&last);
            (is_seen || is_apart(chat.id, cx)) && !chat.mine.is_kept_unread
        };
        // A request that waits for them is a row of the inbox as well.
        let is_request = |chat: &Conversation| {
            let asked = chat.messages.last().and_then(|it| it.asked.as_ref());
            let approval = asked.and_then(|it| data.approval(it.id));
            approval.is_some_and(|it| it.is_turn_of(data.me()))
        };
        let chats = data.joined_conversations();
        let chats = chats.filter(|it| it.kind != ConversationKind::Channel && it.has_news());
        // A mention in one is a row of the inbox already.
        let chats = chats.filter(|it| data.unread_mentions(it.id) == 0);
        inbox + chats.filter(|it| !is_read(it) && !is_request(it)).count()
    }

    fn inbox_count(&self, cx: &App) -> usize {
        let data = self.workspace.read(cx);
        let wanted = Preferences::get(cx).news;
        if wanted == News::Nothing || is_left_alone(data) {
            return 0;
        }
        if data.is_on_server() {
            let list = if wanted == News::All {
                InboxList::All
            } else {
                InboxList::Mentions
            };
            return data.inbox_part(list).unread;
        }
        let rows = data.inbox_rows(|item| {
            item.is_unread()
                && !data.is_muted(item)
                && (wanted == News::All || item.reason == InboxReason::Mention)
        });
        rows.len()
    }
}

/// Whether the current member wants to be, or nobody is in.
fn is_left_alone(data: &Workspace) -> bool {
    !data.is_signed_in() || data.quiet_until(data.me()).is_some()
}

pub(super) fn ring(cx: &App) {
    if Preferences::get(cx).chime == Chime::On
        && let Some(Ringer(ring)) = cx.try_global()
    {
        ring();
    }
}

/// Desktops of Linux read tags in the text of a notice, and what a colleague wrote
/// may hold some.
fn as_plain(words: String) -> String {
    if cfg!(any(target_os = "macos", windows)) {
        return words;
    }
    let words = words.replace('&', "&amp;");
    words.replace('<', "&lt;").replace('>', "&gt;")
}

/// A conversation speaks with one notice, whoever says something in it. So does
/// everything else that has news.
fn key_of(news: &Arrival) -> SharedString {
    match (news.reason, news.source.path()) {
        (None, Some(path)) => format!("chat-{}", path.chat.0).into(),
        _ => format!("{:?}", news.source.subject()).into(),
    }
}

/// Where it can be seen, if that is a place to read.
fn place_of(source: InboxSource) -> Option<TalkPlace> {
    match source {
        InboxSource::Message {
            chat,
            parent: Some(parent),
            ..
        } => Some(TalkPlace::Thread(chat, parent)),
        InboxSource::Message { chat, .. } => Some(TalkPlace::Chat(chat)),
        InboxSource::Task(task) | InboxSource::Comment(task, _) => Some(TalkPlace::Task(task)),
        InboxSource::DocComment(doc, _) => Some(TalkPlace::Doc(doc)),
        _ => None,
    }
}

/// Whether there is a field where one could answer.
fn can_reply(source: InboxSource, data: &Workspace) -> bool {
    match source {
        InboxSource::Message { chat, .. } => data.can_write(chat),
        InboxSource::Comment(..) => true,
        _ => false,
    }
}

pub(super) fn notice_body(
    face: AnyElement,
    words: &RowWords,
    buttons: AnyElement,
    cx: &App,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    h_flex().w_full().items_start().gap_3().child(face).child(
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .type_row()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(words.name.clone()),
            )
            .children((!words.event.is_empty()).then(|| {
                div()
                    .type_meta()
                    .text_color(muted)
                    .truncate()
                    .child(words.event.clone())
            }))
            .child(
                div()
                    .type_row()
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(words.preview.clone()),
            )
            .child(div().pt(rems(0.5)).child(buttons)),
    )
}
