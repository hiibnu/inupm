//! Messages that wait for their time.

use std::{
    rc::Rc,
    time::{Duration, SystemTime},
};

use gpui_kit::{
    AppContext, Context, Entity, FocusHandle, Focusable, Pixels, Point, SharedString, Subscription,
    Window, component::WindowExt, px,
};
use inupm_chat::{Composer, ComposerEvent};
use inupm_domain::{Connection, Dates, Due, InboxId, Moment, ScheduledId, SendPlace, Workspace};
use inupm_tasks::{Calendar, DateField};
use inupm_ui::{RoomyDialog, notice, plan_label, text, text_with, undo_button};

use super::Shell;
use crate::panel::Panel;

/// Identify the notifications that offer undo.
struct Scheduled;
struct Moved;
struct Sent;

/// What a chosen time is for.
#[derive(Clone, Copy)]
pub(super) enum Waiting {
    /// The draft of this place.
    New(SendPlace),
    /// A message that already waits.
    Known(ScheduledId),
    /// Something in the inbox, which stays away until then.
    Item(InboxId),
    /// The end of the status being written in the settings.
    Status,
}

impl Shell {
    /// Keeps the draft of a place for later. Without a time it asks for one.
    pub(super) fn send_later(
        &mut self,
        place: SendPlace,
        at: Option<Moment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(at) = at {
            self.schedule(place, at, window, cx);
            return;
        }
        let answer = self.threads.as_ref();
        let answer = answer.and_then(|threads| threads.read(cx).reply_field().cloned());
        let thread = place.parent.map(|parent| (place.chat, parent));
        let composer = match &self.panel {
            _ if thread.is_none() => self.view_of(place.chat).read(cx).composer().clone(),
            Some(Panel::Thread(panel)) if self.shown_thread(cx) == thread => {
                panel.read(cx).composer().clone()
            }
            _ => match answer {
                Some(answer) => answer,
                None => return,
            },
        };
        self.ask_send_time(place, &composer, window, cx);
    }

    /// Asks beside the field that someone writes in.
    pub(super) fn ask_send_time(
        &mut self,
        place: SendPlace,
        composer: &Entity<Composer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = composer.read(cx);
        let (corner, home) = (composer.corner(), composer.field_focus(cx));
        self.pick_time(Waiting::New(place), corner, home, window, cx);
    }

    pub(super) fn pick_time(
        &mut self,
        what: Waiting,
        at: Point<Pixels>,
        home: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let now = data.now();
        let known = match what {
            Waiting::Known(id) => data.scheduled(id).map(|it| it.at),
            Waiting::Status => Some(now.plus_minutes(120)),
            Waiting::New(_) | Waiting::Item(_) => None,
        };
        let time = known.unwrap_or(now.next_mornings().0);
        let dates = Dates {
            start: None,
            due: Some(Due::at(time)),
        };
        let field = match what {
            Waiting::New(_) | Waiting::Known(_) => DateField::Later,
            Waiting::Item(_) | Waiting::Status => DateField::Until,
        };
        let shell = cx.weak_entity();
        self.time_picker = Some(Calendar::open(
            at,
            (now, dates, field),
            home,
            window,
            cx,
            |this: &mut Self| this.time_picker = None,
            move |dates, window, cx| {
                let Some(due) = dates.due else {
                    return;
                };
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| match what {
                    Waiting::New(place) => shell.schedule(place, due.moment(), window, cx),
                    Waiting::Known(id) => shell.move_scheduled(id, due.moment(), window, cx),
                    Waiting::Item(id) => shell.put_off(id, due.moment(), window, cx),
                    Waiting::Status => shell.end_status_at(due.moment(), cx),
                });
            },
        ));
        cx.notify();
    }

    fn schedule(
        &mut self,
        place: SendPlace,
        at: Moment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.workspace.update(cx, |workspace, cx| {
            let id = workspace.schedule_draft(place, at)?;
            cx.notify();
            Some(id)
        });
        let Some(id) = id else {
            return;
        };
        let thread = place.parent.map(|parent| (place.chat, parent));
        if let Some(Panel::Thread(panel)) = &self.panel
            && self.shown_thread(cx) == thread
        {
            panel.update(cx, inupm_chat::ThreadView::start_over);
        }
        let when = self.when(at, cx);
        let shell = cx.weak_entity();
        let undo = notice(move || text_with("later.done", "at", &when))
            .id1::<Scheduled>(("scheduled", id.0))
            .action(undo_button("undo-later", move |_, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.mark(cx, |workspace| workspace.unschedule(id));
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    fn when(&self, at: Moment, cx: &gpui_kit::App) -> SharedString {
        plan_label(at, self.workspace.read(cx).now())
    }

    /// Asks for another time, next to where the command was given.
    pub(super) fn open_move_scheduled(
        &mut self,
        id: ScheduledId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drafts) = &self.drafts {
            let home = drafts.focus_handle(cx);
            self.pick_time(Waiting::Known(id), at, home, window, cx);
        }
    }

    /// The same for one that could not be sent, wherever someone is.
    pub(super) fn ask_other_time(
        &mut self,
        id: ScheduledId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = self.focus.clone();
        self.pick_time(Waiting::Known(id), at, home, window, cx);
    }

    fn move_scheduled(
        &mut self,
        id: ScheduledId,
        at: Moment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.workspace.update(cx, |workspace, cx| {
            let before = workspace.move_scheduled(id, at)?;
            cx.notify();
            Some(before)
        });
        let Some(before) = before else {
            return;
        };
        let when = self.when(at, cx);
        let shell = cx.weak_entity();
        let undo = notice(move || text_with("later.moved", "at", &when))
            .id1::<Moved>(("moved", id.0))
            .action(undo_button("undo-move-later", move |_, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.mark(cx, |workspace| {
                        workspace.move_scheduled(id, before).is_some()
                    });
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    pub(super) fn send_scheduled_now(
        &mut self,
        id: ScheduledId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = self.workspace.read(cx).scheduled(id).cloned();
        let sent = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.send_scheduled(id)
        });
        let (Some(known), Some(path)) = (known, sent) else {
            let sorry = notice(|| text("later.cannot_send")).autohide(true);
            window.push_notification(sorry, cx);
            return;
        };
        let chat = self.workspace.read(cx).conversation(path.chat);
        let place = chat.map_or_default(inupm_domain::Conversation::title);
        let sent = notice(move || text_with("later.sent", "place", &place))
            .id1::<Sent>(("sent-now", id.0))
            .autohide(true);
        // Its files belong to the sent message for good.
        if self.workspace.read(cx).is_on_server() && !known.files.is_empty() {
            window.push_notification(sent, cx);
            return;
        }
        let shell = cx.weak_entity();
        let undo = sent.action(undo_button("undo-send-now", move |_, cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                let known = known.clone();
                shell.mark(cx, |workspace| workspace.unsend(path, known));
            });
        }));
        window.push_notification(undo, cx);
    }

    /// Changes the words of a waiting message in the same field that writes
    /// messages.
    pub(super) fn open_edit_scheduled(
        &mut self,
        id: ScheduledId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let Some(waiting) = data.scheduled(id) else {
            return;
        };
        let (body, place) = (SharedString::from(&waiting.text), waiting.place);
        let has_files = !waiting.files.is_empty();
        let people = inupm_chat::mentionable(data);
        let workspace = self.workspace.clone();
        let editor = cx.new(|cx| {
            let mut editor = Composer::new(workspace, window, cx)
                .in_chat(place.chat)
                .editing(body, true, window, cx)
                .optional(has_files);
            editor.set_people(people);
            editor
        });
        cx.subscribe_in(&editor, window, move |shell, _, event, window, cx| {
            match event {
                ComposerEvent::Submitted(words, _) => {
                    shell.keep_edit(id, place, words, window, cx);
                }
                ComposerEvent::Cancelled => {}
                ComposerEvent::EditLast
                | ComposerEvent::Later(_)
                | ComposerEvent::Run(_)
                | ComposerEvent::Writing(_)
                | ComposerEvent::ShowPicture(..) => return,
            }
            window.close_dialog(cx);
        })
        .detach();
        let is_new = Rc::new(std::cell::Cell::new(true));
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            }
            dialog.w(px(568.)).roomy(text("later.edit"), editor.clone())
        });
    }

    /// The message may have gone out while someone changed it. Their words stay
    /// as a draft then.
    fn keep_edit(
        &mut self,
        id: ScheduledId,
        place: SendPlace,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).scheduled(id).is_some() {
            self.mark(cx, |workspace| {
                workspace.edit_scheduled(id, words).is_some()
            });
            return;
        }
        self.workspace.update(cx, |workspace, cx| {
            let place = place.draft_place();
            let known = workspace.draft(place).map(|draft| draft.text.clone());
            let known = known.filter(|text| !text.trim().is_empty());
            let all = known.map_or_else(|| words.to_owned(), |known| format!("{known}\n{words}"));
            workspace.set_draft(place, &all);
            cx.notify();
        });
        let sorry = notice(|| text("later.waits_no_more")).autohide(true);
        window.push_notification(sorry, cx);
    }

    /// Waits for the next message that is due. The clock changes no data, so
    /// nothing else would send it.
    pub(super) fn await_send(&mut self, cx: &mut Context<Self>) {
        let left = self.workspace.read(cx).next_send();
        self.live.next_send = left.map(|minutes| {
            let wait = Duration::from_mins(minutes.into()) + Duration::from_secs(1);
            cx.spawn(async move |shell, cx| {
                cx.background_executor().timer(wait).await;
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.workspace.update(cx, |workspace, cx| {
                        workspace.send_due();
                        cx.notify();
                    });
                });
            })
        });
    }

    /// Lets rules answer what they noticed.
    pub(super) fn run_rules(&self, cx: &mut Context<Self>) {
        self.mark(cx, |workspace| {
            let has_any = workspace.has_rules_to_run();
            if has_any {
                workspace.run_rules();
            }
            has_any
        });
    }

    /// The timers stand still while the computer sleeps, and so does the clock.
    pub(super) fn follow_sleep(cx: &mut Context<Self>) -> Subscription {
        let shell = cx.weak_entity();
        cx.on_system_wake(move |cx| {
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.mark(cx, |workspace| workspace.catch_up(SystemTime::now()));
            });
        })
    }

    /// Starts what happens by the clock. One window is enough for that.
    /// It may tell something at once, so the window has to be complete.
    pub(super) fn keep_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_apart() || !self.workspace.read(cx).is_signed_in() {
            return;
        }
        // What came due while another workspace was open waits already.
        self.run_rules(cx);
        self.await_wake(cx);
        self.await_send(cx);
        self.tell_unsendable(window, cx);
        self.await_delivery(cx);
        self.tell_repeats(window, cx);
        self.await_answer(cx);
        self.follow_calls(window, cx);
        self.tell_news(window, cx);
        self.tell_meetings(window, cx);
    }

    /// Lets the simulated server answer what is on its way, a moment later.
    pub(super) fn await_delivery(&mut self, cx: &mut Context<Self>) {
        const ANSWER: Duration = Duration::from_millis(700);
        let data = self.workspace.read(cx);
        if data.connection() == Connection::Offline || data.queued().next().is_none() {
            self.live.delivery = None;
            return;
        }
        if self.live.delivery.is_some() {
            return;
        }
        self.live.delivery = Some(cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(ANSWER).await;
            // An error means the window closed.
            _ = shell.update(cx, |shell, cx| {
                shell.live.delivery = None;
                shell.mark(cx, Workspace::deliver);
            });
        }));
    }
}
