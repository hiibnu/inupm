//! Calls: starting and leaving them, the page of the one that runs, and the
//! colleagues who come, pick up, and call back.

use std::time::Duration;

use gpui_kit::{
    Anchor, AppContext, Context, Div, Entity, Focusable, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, Task, Window,
    component::{
        ActiveTheme, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        notification::Notification,
    },
};
use inupm_chat::OpenCall;
use inupm_domain::{CallId, CallState, ConversationId, MemberId, Workspace};
use inupm_inbox::RowWords;
use inupm_ui::{Chime, PersonToken, Preferences, notice, text, text_with};

use super::{Mode, Place, Shell, news::notice_body, tasks::TaskSource};
use crate::calls::{CallView, LeaveCall, ToggleMute};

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

    /// Lets people speak on the page of the call only while someone sees it.
    pub(super) fn watch_call(&self, window: &Window, cx: &mut Context<Self>) {
        let is_seen = self.is_at_call() && window.is_window_active();
        if let Some(view) = self.call_view() {
            view.update(cx, |view, cx| view.set_seen(is_seen, cx));
        }
    }

    // Starting and leaving

    /// Goes to the call, or answers the one that rings.
    pub fn open_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if data.incoming_call().is_some() {
            self.workspace.update(cx, |data, cx| {
                data.accept_call();
                cx.notify();
            });
        }
        if self.workspace.read(cx).my_call().is_some() {
            self.go(Place::Call, window, cx);
        } else {
            cx.propagate();
        }
    }

    /// Calls in a conversation, or joins who talks there.
    pub fn call_in(&mut self, chat: ConversationId, window: &mut Window, cx: &mut Context<Self>) {
        let call = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.start_call(chat)
        });
        if call.is_some() {
            self.go(Place::Call, window, cx);
        } else {
            let sorry = notice(|| text("call.cannot")).autohide(true);
            window.push_notification(sorry, cx);
        }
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
        if self.workspace.read(cx).my_call().is_some() {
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
            let why = notice(|| text("call.lost")).autohide(true);
            window.push_notification(why, cx);
        }
        self.follow_ring(cx);
        self.follow_coming(window, cx);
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
        let Some(id) = coming else {
            if self.live.calls.coming.take().is_some() {
                window.remove_notification::<Incoming>(cx);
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
    fn tell_call(&self, id: CallId, window: &mut Window, cx: &mut Context<Self>) {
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
        if Preferences::get(cx).chime == Chime::On {
            window.play_system_bell();
        }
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
