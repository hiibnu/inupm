//! Planning, changing, and joining meetings, and the reminder before one.

use std::rc::Rc;

use gpui_kit::{
    Anchor, AppContext, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Icon, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        notification::Notification,
    },
};
use inupm_domain::{ConversationId, MeetingId, MeetingPlan, REMINDER};
use inupm_inbox::RowWords;
use inupm_ui::{IconTile, app_tokens, notice, plan_label, text, text_with, undo_button};

use super::{
    Place, Shell,
    conversations::Form,
    news::{LeadsTo, notice_body, ring},
};
use crate::{
    meetings::{MeetingForm, meeting_time},
    panel::Panel,
    remote::{CallPlace, Remote},
};

fn reminder_tag(id: MeetingId) -> SharedString {
    format!("meeting-{}", id.0).into()
}

/// Identify the notifications that offer undo.
struct Changed;
struct Cancelled;
/// Identifies the reminder of a meeting.
struct Reminder;

impl Shell {
    /// The meeting in the open right panel.
    pub fn shown_meeting(&self) -> Option<MeetingId> {
        match self.panel {
            Some(Panel::Meeting(id)) if self.is_panel_open => Some(id),
            _ => None,
        }
    }

    pub fn open_meeting(
        &mut self,
        id: MeetingId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).meeting(id).is_none() {
            return;
        }
        if self.shown_meeting() != Some(id) {
            self.open_panel(Panel::Meeting(id), window, cx);
        }
        if focus {
            self.panel_focus.focus(window, cx);
            // Only the keyboard asks for focus, and it never waits.
            self.is_animated = false;
        }
    }

    /// Goes into the call of a meeting.
    pub fn join_meeting(&mut self, id: MeetingId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(server) = self.call_server(cx) {
            self.join_on_server(&server, id, window, cx);
            return;
        }
        let call = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.join_meeting(id)
        });
        if call.is_some() {
            self.go(Place::Call, window, cx);
        } else {
            let sorry = notice(|| text("call.cannot")).autohide(true);
            window.push_notification(sorry, cx);
        }
    }

    fn join_on_server(
        &mut self,
        server: &Entity<Remote>,
        id: MeetingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let mine = data.my_call().filter(|call| call.meeting == Some(id));
        if let Some(call) = mine.map(|call| call.id).or_else(|| data.meeting_call(id)) {
            self.join_call(call, window, cx);
            return;
        }
        let meeting = data.meeting(id).filter(|_| data.can_join_meeting(id));
        if let Some(chat) = meeting.map(|it| it.chat) {
            let place = CallPlace {
                chat,
                meeting: Some(id),
            };
            self.ask_for_call(server, place, None, window, cx);
        } else {
            self.say_no_call("meeting.shut", window, cx);
        }
    }

    pub fn plan_meeting(
        &mut self,
        chat: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.read(cx).can_plan(chat) {
            self.open_meeting_form(chat, Err(String::new()), window, cx);
        }
    }

    /// Opens the form with a title.
    pub(super) fn plan_meeting_called(
        &mut self,
        chat: ConversationId,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_meeting_form(chat, Err(title.to_owned()), window, cx);
    }

    pub(crate) fn edit_meeting(
        &mut self,
        id: MeetingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = self.workspace.read(cx).meeting(id).map(|it| it.chat);
        if let Some(chat) = chat {
            self.open_meeting_form(chat, Ok(id), window, cx);
        }
    }

    /// `known` is the meeting to change, or the title of a new one.
    fn open_meeting_form(
        &mut self,
        chat: ConversationId,
        known: Result<MeetingId, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_command();
        let (known, title) = match known {
            Ok(id) => (Some(id), String::new()),
            Err(title) => (None, title),
        };
        let workspace = self.workspace.clone();
        let meeting = known.and_then(|id| workspace.read(cx).meeting(id).cloned());
        let form = cx.new(|cx| {
            let known = meeting.as_ref().ok_or(title);
            MeetingForm::new(workspace.clone(), chat, known, window, cx)
        });
        let (field, shell) = (form.clone(), cx.weak_entity());
        let (title, confirm) = if known.is_some() {
            ("meeting.edit", "chat.save")
        } else {
            ("meeting.new", "meeting.confirm")
        };
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let plan = form.read(cx).plan(cx);
                let done = workspace.update(cx, |data, cx| {
                    cx.notify();
                    match known {
                        Some(id) => data.edit_meeting(id, plan).map(|old| (id, Some(old))),
                        None => data.plan_meeting(chat, plan).map(|id| (id, None)),
                    }
                });
                match done {
                    Ok((id, before)) => {
                        // An error means the window closed.
                        _ = shell.update(cx, |shell, cx| {
                            shell.finish_command(cx);
                            shell.offer_meeting_undo(id, before, window, cx);
                        });
                        true
                    }
                    Err(problem) => {
                        form.update(cx, |form, cx| form.refuse(problem, window, cx));
                        false
                    }
                }
            }),
        }
        .open(window, cx);
    }

    /// Says when it is, and takes the plan or the change back if asked.
    fn offer_meeting_undo(
        &self,
        id: MeetingId,
        before: Option<MeetingPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = self.workspace.read(cx);
        let Some(meeting) = data.meeting(id) else {
            return;
        };
        let when = plan_label(meeting.at, data.now());
        let key = if before.is_some() {
            "meeting.changed"
        } else {
            "meeting.planned"
        };
        let shell = cx.weak_entity();
        let undo = notice(move || text_with(key, "at", &when))
            .id1::<Changed>(("meeting-changed", id.0))
            .action(undo_button("undo-meeting", move |_, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    let before = before.clone();
                    shell.mark(cx, |data| match before {
                        Some(plan) => data.restore_plan(id, plan),
                        None => data.cancel_meeting(id),
                    });
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    pub(crate) fn cancel_meeting(
        &mut self,
        id: MeetingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_done = self.workspace.update(cx, |data, cx| {
            cx.notify();
            data.cancel_meeting(id)
        });
        if !is_done {
            return;
        }
        window.remove_notification1::<Reminder>(("reminder", id.0), cx);
        let shell = cx.weak_entity();
        let undo = notice(|| text("meeting.cancelled"))
            .id1::<Cancelled>(("meeting-cancelled", id.0))
            .action(undo_button("undo-cancel-meeting", move |_, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    shell.mark(cx, |data| data.restore_meeting(id));
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Reminds of the meetings that begin soon, each once.
    pub(super) fn tell_meetings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_reminders(window, cx);
        if !self.workspace.read(cx).has_reminders() {
            return;
        }
        let due = self.workspace.update(cx, |data, _| data.take_reminders());
        self.live.reminders.extend(&due);
        // One can be due while the window is still being made.
        cx.defer_in(window, move |shell, window, cx| {
            for id in &due {
                shell.remind(*id, window, cx);
            }
            if !due.is_empty() {
                ring(cx);
            }
        });
    }

    /// Takes away what someone need not be reminded of any more: the meeting is
    /// off, moved, out of reach, or they are in it. One that they missed stays.
    fn drop_reminders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let is_of_use = |id: &MeetingId| {
            let soon = data.now().plus_minutes(REMINDER);
            data.meeting(*id).is_some_and(|it| it.at <= soon)
                && data.my_call().is_none_or(|call| call.meeting != Some(*id))
        };
        let (kept, gone) = std::mem::take(&mut self.live.reminders)
            .into_iter()
            .partition::<Vec<_>, _>(is_of_use);
        self.live.reminders = kept;
        for id in gone {
            window.remove_notification1::<Reminder>(("reminder", id.0), cx);
            self.untell_system(&reminder_tag(id), cx);
        }
    }

    fn remind(&mut self, id: MeetingId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(meeting) = data.meeting(id) else {
            return;
        };
        let words = RowWords {
            name: SharedString::from(&meeting.title),
            event: SharedString::default(),
            preview: meeting_time(meeting, data.now()),
            more: None,
        };
        self.tell_system(reminder_tag(id), &words, LeadsTo::Meeting(id), window, cx);
        let (shell, workspace) = (cx.weak_entity(), self.workspace.clone());
        let note = Notification::new()
            .id1::<Reminder>(("reminder", id.0))
            .placement(Anchor::TopRight)
            .content(move |_, _, cx| {
                let data = workspace.read(cx);
                let can_join = data.can_join_meeting(id);
                let meeting = data.any_meeting(id);
                let words = RowWords {
                    name: meeting.map_or_default(|it| SharedString::from(&it.title)),
                    event: SharedString::default(),
                    preview: meeting.map_or_default(|it| meeting_time(it, data.now())),
                    more: None,
                };
                let act = |then: fn(&mut Shell, MeetingId, &mut Window, &mut Context<Shell>)| {
                    let shell = shell.clone();
                    cx.listener(move |note: &mut Notification, _, window, cx| {
                        note.dismiss(window, cx);
                        let shell = shell.clone();
                        // The notice finishes its own update first.
                        window.defer(cx, move |window, cx| {
                            // An error means the window closed.
                            _ = shell.update(cx, |shell, cx| then(shell, id, window, cx));
                        });
                    })
                };
                let join = Button::new("join-reminder")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("meeting.join"))
                    .on_click(act(Shell::join_meeting));
                let show = Button::new("show-reminder")
                    .ghost()
                    .label(text("later.show"))
                    .on_click(act(|shell, id, window, cx| {
                        shell.open_meeting(id, false, window, cx);
                    }));
                let join = can_join.then_some(join);
                let buttons = h_flex().gap_2().children(join).child(show);
                let icon = Icon::new(AppIcon::CalendarDays);
                let tile = IconTile::new(icon, app_tokens(cx).pastel(1), 2.75);
                notice_body(
                    tile.into_any_element(),
                    &words,
                    buttons.into_any_element(),
                    cx,
                )
                .into_any_element()
            })
            // It stays until someone saw it. The meeting does not wait.
            .autohide(false);
        window.push_notification(note, cx);
    }
}
