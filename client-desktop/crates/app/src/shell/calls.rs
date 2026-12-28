//! Calls: starting and leaving them, the page of the one that runs, and the
//! colleagues who come, pick up, and call back.

use std::time::Duration;

use gpui_kit::{
    Anchor, App, AppContext, Context, Div, Entity, Focusable, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Task, Window,
    component::{
        ActiveTheme, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        notification::Notification,
    },
};
use inupm_chat::OpenCall;
use inupm_domain::{Call, CallId, CallState, Connection, ConversationId, MemberId, Workspace};
use inupm_inbox::RowWords;
use inupm_media::Line;
use inupm_ui::{PersonToken, notice, text, text_with};

use super::{
    Mode, Place, Shell,
    news::{LeadsTo, notice_body, ring},
    tasks::TaskSource,
};
use crate::{
    calls::{CallView, LeaveCall, ToggleMute},
    remote::{self, CallNews, CallPlace, Remote, Stay},
};

/// Until a colleague picks up.
const PICKS_UP: Duration = Duration::from_millis(2600);
/// Until someone who calls gives up after that.
const RINGS_OUT: Duration = Duration::from_millis(9400);
/// How long a call from a colleague rings.
const RINGS: Duration = Duration::from_secs(25);
/// Between one colleague who comes and the next.
const COMES: Duration = Duration::from_millis(2800);
/// Between the promise to call back and the call.
const CALLS_BACK: Duration = Duration::from_millis(2500);

/// Identifies the notice about a call that rings.
struct Incoming;
/// The same outside the window.
const INCOMING: &str = "call";
/// Identifies what is said about a call that did not begin or that ended.
struct Told;

/// What the calls wait for.
#[derive(Default)]
pub(super) struct Calling {
    /// The page, built on first visit.
    pub(super) view: Option<Entity<CallView>>,
    /// The call that waits for a colleague, until someone gives up.
    ring: Option<(CallId, Task<()>)>,
    /// The one from a colleague. It can ring during another one.
    coming: Option<(CallId, Task<()>)>,
    /// The next colleague on the way.
    comes: Option<Task<()>>,
    /// A colleague who is about to call back.
    back: Option<Task<()>>,
}

impl Shell {
    /// The page of the call, once it was visited.
    pub fn call_view(&self) -> Option<&Entity<CallView>> {
        self.live.calls.view.as_ref()
    }

    pub(super) fn ensure_call(&mut self, cx: &mut Context<Self>) {
        if self.live.calls.view.is_none() {
            let (workspace, shell) = (self.workspace.clone(), cx.weak_entity());
            self.live.calls.view = Some(cx.new(|cx| CallView::new(workspace, shell, cx)));
        }
    }

    pub(super) fn is_at_call(&self) -> bool {
        self.mode == Mode::Work && self.place == Place::Call
    }

    /// The server that calls are asked of, unless they are played here.
    pub(super) fn call_server(&self, cx: &App) -> Option<Entity<Remote>> {
        remote::current(cx).filter(|_| self.workspace.read(cx).is_on_server())
    }

    /// Whether the page of the call has something to show, also while the server
    /// did not answer yet.
    pub(super) fn has_call(&self, cx: &App) -> bool {
        let server = self.call_server(cx);
        self.workspace.read(cx).my_call().is_some()
            || server.is_some_and(|it| it.read(cx).called_place().is_some())
    }

    /// How the media of the call are connected, if it has any.
    pub(super) fn call_line(&self, cx: &App) -> Option<Line> {
        let server = self.call_server(cx)?;
        server.read(cx).stay().map(Stay::line)
    }

    /// Lets people speak on the page of the call only while someone sees it. A
    /// window behind another application can still be looked at, so pictures of
    /// a server stop only once nothing of it is visible.
    pub(super) fn watch_call(&self, window: &Window, cx: &mut Context<Self>) {
        let is_looked_at = if self.workspace.read(cx).is_on_server() {
            // The driver draws windows that lie behind others.
            window.is_visible() || cfg!(feature = "driver")
        } else {
            window.is_window_active()
        };
        let is_seen = self.is_at_call() && is_looked_at;
        if let Some(view) = self.call_view() {
            view.update(cx, |view, cx| view.set_seen(is_seen, cx));
        }
    }

    // Starting and leaving

    /// Goes to the call, or answers the one that rings.
    pub fn open_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let coming = data.incoming_call();
        if let Some(server) = self.call_server(cx) {
            let coming = coming.and_then(|call| Some((place_of(call)?, call.id)));
            if let Some((place, id)) = coming {
                self.ask_for_call(&server, place, Some(id), window, cx);
                return;
            }
        } else if coming.is_some() {
            self.workspace.update(cx, |data, cx| {
                data.accept_call();
                cx.notify();
            });
        }
        if self.has_call(cx) {
            self.go(Place::Call, window, cx);
        } else {
            cx.propagate();
        }
    }

    /// Shows the page at once, and the call on it as soon as the server answers.
    pub(super) fn ask_for_call(
        &mut self,
        server: &Entity<Remote>,
        place: CallPlace,
        call: Option<CallId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.remove_notification::<Told>(cx);
        server.update(cx, |remote, cx| remote.call(place, call, cx));
        self.go(Place::Call, window, cx);
        self.follow_calls(window, cx);
    }

    fn call_on_server(
        &mut self,
        server: &Entity<Remote>,
        chat: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        if data.my_call().is_some_and(|call| call.chat == Some(chat)) {
            self.go(Place::Call, window, cx);
            return;
        }
        let coming = data.incoming_call().filter(|it| it.chat == Some(chat));
        // Whoever calls does not mean a meeting.
        let running = data.call_in_chat(chat).filter(|it| it.meeting.is_none());
        let known = coming.or(running);
        let known = known.map(|call| call.id);
        if known.is_some_and(|id| data.can_join_call(id)) || data.can_call(chat) {
            let place = CallPlace {
                chat,
                meeting: None,
            };
            self.ask_for_call(server, place, known, window, cx);
        } else {
            self.say_no_call("call.not_here", window, cx);
        }
    }

    /// Calls in a conversation, or joins who talks there.
    pub fn call_in(&mut self, chat: ConversationId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(server) = self.call_server(cx) {
            self.call_on_server(&server, chat, window, cx);
            return;
        }
        let call = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.start_call(chat)
        });
        if call.is_some() {
            self.go(Place::Call, window, cx);
        } else {
            say("call.cannot", window, cx);
        }
    }

    /// Joins a call that runs, also that of a meeting.
    pub fn join_call(&mut self, id: CallId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let is_mine = data.my_call().is_some_and(|call| call.id == id);
        let place = data.call(id).and_then(place_of);
        let place = place.filter(|_| data.can_join_call(id));
        let is_in = match (self.call_server(cx), place) {
            (Some(server), Some(place)) if !is_mine => {
                self.ask_for_call(&server, place, Some(id), window, cx);
                return;
            }
            (Some(_), _) => is_mine,
            (None, _) => self.workspace.update(cx, |data, cx| {
                cx.notify();
                data.join_call(id)
            }),
        };
        if is_in {
            self.go(Place::Call, window, cx);
        } else {
            self.say_no_call("call.gone", window, cx);
        }
    }

    /// Says that there is no way in, or that only the connection is missing.
    pub(super) fn say_no_call(
        &self,
        why: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_online = self.workspace.read(cx).connection() == Connection::Online;
        say(if is_online { why } else { "call.cannot" }, window, cx);
    }

    pub fn call_person(&mut self, member: MemberId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.start_chat(&[member], cx) {
            self.call_in(chat, window, cx);
        }
    }

    /// Writes to someone who did not pick up.
    pub(super) fn ask_to_call_back(&mut self, chat: ConversationId, cx: &mut Context<Self>) {
        let words = text("call.call_me");
        self.mark(cx, |data| {
            data.post_with(chat, &words, Vec::new()).is_some()
        });
    }

    /// Leaves the call, or declines the one that rings.
    pub fn leave_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(server) = self.call_server(cx) {
            let coming = self.workspace.read(cx).incoming_call().map(|it| it.id);
            let coming = coming.filter(|id| !server.read(cx).is_answering(*id));
            if let Some(id) = coming {
                server.update(cx, |remote, cx| remote.decline_call(id, cx));
            } else if server.update(cx, Remote::stop_calling) {
                self.leave_call_page(window, cx);
                // The one that was about to be answered rings on.
                self.follow_calls(window, cx);
                return;
            }
        }
        let is_changed = self.workspace.update(cx, |data, cx| {
            let is_changed = data.decline_call() || data.leave_call();
            if is_changed {
                cx.notify();
            }
            is_changed
        });
        if is_changed {
            self.leave_call_page(window, cx);
        } else {
            cx.propagate();
        }
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if self.workspace.read(cx).my_call().is_some() {
            self.mark(cx, Workspace::toggle_mute);
        } else {
            cx.propagate();
        }
    }

    /// The page of a call that is over leads nowhere, so this goes back to where
    /// the call began.
    pub(super) fn leave_call_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_call(cx) {
            return;
        }
        let is_there = |place: &Place| *place != Place::Call;
        self.visited.retain(is_there);
        self.keep_steps(is_there);
        if self.place == Place::Call {
            let last = self.back.pop();
            let last = last.unwrap_or(Place::Conversation(self.chat.read(cx).conversation()));
            self.forward.pop_if(|next| *next == last);
            if self.mode == Mode::Work {
                self.arrive(last, window, cx);
            } else {
                self.place = last;
            }
        }
    }

    // What comes of a call

    /// Shows the chat of the call beside it.
    pub fn open_call_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.open_call_chat()
        });
        if let Some(path) = path {
            self.open_thread(path.chat, path.id, true, window, cx);
        }
    }

    /// Opens the notes of the call in the documents of its conversation.
    pub fn open_call_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(id) = data.my_call().map(|call| call.id) else {
            return;
        };
        let is_new = data.call_notes(id).is_none();
        let title = data.call_title(id).unwrap_or_default();
        let title = text_with("call.notes_title", "title", &title);
        let notes = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.write_call_notes(id, &title)
        });
        if let Some(notes) = notes {
            self.open_doc(notes, window, cx);
            if let Some(doc) = self.doc().cloned().filter(|_| is_new) {
                doc.update(cx, |doc, cx| doc.edit(window, cx));
            }
        }
    }

    pub fn new_call_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(call) = data.my_call() else {
            return;
        };
        let (id, chat) = (call.id, call.chat);
        let Some(mut draft) = self.blank_draft(window, cx) else {
            return;
        };
        if let Some(project) = chat.and_then(|chat| self.workspace.read(cx).recent_project(chat)) {
            draft.project = project;
        }
        self.open_new_task(draft, Some(TaskSource::Call(id)), window, cx);
    }

    // Colleagues

    /// Follows every call: who picks up, who comes, and who gives up.
    pub(super) fn follow_calls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.update(cx, |data, _| data.take_lost_call()) {
            say("call.lost", window, cx);
        }
        self.follow_coming(window, cx);
        if self.workspace.read(cx).is_on_server() {
            return;
        }
        self.follow_ring(cx);
        self.await_others(cx);
        self.await_callback(cx);
    }

    /// Waits until the other one picks up, or someone gives up.
    fn follow_ring(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let ringing = data.my_call().filter(|it| it.state == CallState::Ringing);
        let Some(id) = ringing.map(|call| call.id) else {
            self.live.calls.ring = None;
            return;
        };
        if self.live.calls.ring.as_ref().is_some_and(|it| it.0 == id) {
            return;
        }
        let can_answer = Self::colleagues_answer(cx);
        let ring = cx.spawn(async move |shell, cx| {
            let timer = cx.background_executor().clone();
            timer.timer(PICKS_UP).await;
            let has_answered = shell.update(cx, |shell, cx| {
                shell.workspace.update(cx, |data, cx| {
                    let has_answered = can_answer && data.pick_up();
                    if has_answered {
                        cx.notify();
                    }
                    has_answered
                })
            });
            if has_answered.unwrap_or(true) {
                return;
            }
            timer.timer(RINGS_OUT).await;
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.mark(cx, |data| data.stop_ringing(id));
            });
        });
        self.live.calls.ring = Some((id, ring));
    }

    /// Tells of a call from a colleague as long as it rings.
    fn follow_coming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let coming = self.workspace.read(cx).incoming_call().map(|call| call.id);
        let server = self.call_server(cx);
        let is_answered = |id| server.is_some_and(|it| it.read(cx).is_answering(id));
        let Some(id) = coming.filter(|id| !is_answered(*id)) else {
            if self.live.calls.coming.take().is_some() {
                window.remove_notification::<Incoming>(cx);
                self.untell_system(INCOMING, cx);
            }
            return;
        };
        if self.live.calls.coming.as_ref().is_some_and(|it| it.0 == id) {
            return;
        }
        self.tell_call(id, window, cx);
        let ring = cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(RINGS).await;
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.mark(cx, |data| data.stop_ringing(id));
            });
        });
        self.live.calls.coming = Some((id, ring));
    }

    /// Tells that someone calls. It stays as long as it rings.
    fn tell_call(&mut self, id: CallId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let caller = data.call(id).and_then(|call| data.member(call.by));
        let Some(caller) = caller.cloned() else {
            return;
        };
        let words = RowWords {
            name: SharedString::from(&caller.name),
            event: SharedString::default(),
            preview: text("call.calls_you"),
            more: None,
        };
        self.tell_system(INCOMING.into(), &words, LeadsTo::Call, window, cx);
        let shell = cx.weak_entity();
        let note = Notification::new()
            .id::<Incoming>()
            .placement(Anchor::TopRight)
            .content(move |_, _, cx| {
                let act = |then: fn(&mut Shell, &mut Window, &mut Context<Shell>)| {
                    let shell = shell.clone();
                    cx.listener(move |note: &mut Notification, _, window, cx| {
                        note.dismiss(window, cx);
                        let shell = shell.clone();
                        // The notice finishes its own update first.
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = shell.update(cx, |shell, cx| then(shell, window, cx));
                        });
                    })
                };
                let answer = Button::new("answer-call")
                    .primary()
                    .label(text("call.answer"))
                    .tooltip_with_action(text("call.answer"), &OpenCall, Some("Shell"))
                    .on_click(act(Shell::open_call));
                let decline = Button::new("decline-call")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("call.decline"))
                    .tooltip_with_action(text("call.decline"), &LeaveCall, Some("Shell"))
                    .on_click(act(Shell::leave_call));
                let buttons = h_flex().gap_2().child(answer).child(decline);
                let face = PersonToken::new(&caller).into_any_element();
                notice_body(face, &words, buttons.into_any_element(), cx).into_any_element()
            })
            .autohide(false);
        window.push_notification(note, cx);
        ring(cx);
    }

    /// Says why a call did not begin, or ended without the person. The page of it
    /// goes away, and what was about to be answered rings on.
    pub(super) fn tell_call_news(
        &mut self,
        news: CallNews,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_call_page(window, cx);
        self.follow_calls(window, cx);
        let words = match news {
            CallNews::Full => "call.full",
            CallNews::Gone => "call.gone",
            CallNews::NotHere => "call.not_here",
            CallNews::MeetingFull => "meeting.full",
            CallNews::MeetingShut => "meeting.shut",
            CallNews::TooMany => "call.too_many",
            CallNews::Failing => "call.failing",
            CallNews::Lost(_) => "call.cut_off",
            CallNews::Elsewhere => "call.elsewhere",
            CallNews::NoAccess => "call.no_access",
            CallNews::Over => "call.over",
            CallNews::Unanswered => "call.unanswered",
            CallNews::Declined => "call.declined",
        };
        let CallNews::Lost(place) = news else {
            say(words, window, cx);
            return;
        };
        let shell = cx.weak_entity();
        let again = notice(move || text(words))
            .id::<Told>()
            .action(move |_, _, cx| {
                let shell = shell.clone();
                Button::new("call-reconnect")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("call.reconnect"))
                    .on_click(move |_, window, cx| {
                        let shell = shell.clone();
                        // The notification goes away with this.
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = shell.update(cx, |shell, cx| match place.meeting {
                                Some(id) => shell.join_meeting(id, window, cx),
                                None => shell.call_in(place.chat, window, cx),
                            });
                        });
                    })
            })
            .autohide(false);
        window.push_notification(again, cx);
    }

    fn await_others(&mut self, cx: &mut Context<Self>) {
        if !self.workspace.read(cx).awaits_others() || !Self::colleagues_answer(cx) {
            self.live.calls.comes = None;
            return;
        }
        if self.live.calls.comes.is_some() {
            return;
        }
        self.live.calls.comes = Some(cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(COMES).await;
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.live.calls.comes = None;
                shell.workspace.update(cx, |data, cx| {
                    data.let_one_join();
                    cx.notify();
                });
            });
        }));
    }

    /// Lets a colleague call who was asked to.
    fn await_callback(&mut self, cx: &mut Context<Self>) {
        let member = self
            .workspace
            .update(cx, |data, _| data.take_callback())
            .filter(|_| Self::colleagues_answer(cx));
        let Some(member) = member else {
            return;
        };
        self.live.calls.back = Some(cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(CALLS_BACK).await;
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.mark(cx, |data| data.ring_by(member).is_some());
            });
        }));
    }

    pub(super) fn listen_for_calls(root: Div, cx: &Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &OpenCall, window, cx| {
            this.after_menu(window, cx, Self::open_call);
        }))
        .on_action(cx.listener(|this, _: &LeaveCall, window, cx| {
            this.after_menu(window, cx, Self::leave_call);
        }))
        .on_action(cx.listener(|this, _: &ToggleMute, _, cx| this.toggle_mute(cx)))
    }

    pub(super) fn focus_call(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.call_view() {
            Some(view) => view.focus_handle(cx).focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }
}

fn place_of(call: &Call) -> Option<CallPlace> {
    Some(CallPlace {
        chat: call.chat?,
        meeting: call.meeting,
    })
}

fn say(words: &'static str, window: &mut Window, cx: &mut App) {
    let words = notice(move || text(words)).id::<Told>().autohide(true);
    window.push_notification(words, cx);
}
