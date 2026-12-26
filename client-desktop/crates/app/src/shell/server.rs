//! What the window says about the server: that it waits for the first answer,
//! what was not taken, and why it no longer goes on.

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TestSupportExt, Window,
    component::{
        ActiveTheme, WindowExt,
        button::{Button, ButtonVariants},
        notification::Notification,
        v_flex,
    },
    div, rems,
};
use inupm_domain::{
    Connection, Workspace,
    sync::{Refused, Unsent},
};
use inupm_protocol::{Command, RefusalReason};
use inupm_ui::{TypeScale, notice, text, text_count};

use super::{Shell, workspaces::Cover};
use crate::{
    APP_NAME,
    remote::{self, Remote, RemoteEvent, Stop},
    welcome::SignIn,
};

/// Identifies the notification about the end of the connection.
struct Stopped;

/// In characters. The button copies all of it.
const PREVIEW: usize = 160;

impl Shell {
    /// Shows whatever the server brings from now on.
    pub(super) fn follow_server(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Subscription> {
        let remote = remote::current(cx)?;
        let events = cx.subscribe_in(
            &remote,
            window,
            |this, remote, event, window, cx| match event {
                RemoteEvent::Ready => this.open_from_server(remote, window, cx),
                event if this.hear_account(event, remote, window, cx) => {}
                RemoteEvent::Left => {
                    this.replace_workspace(window, cx, Workspace::open_vacant);
                    this.wait_for_server(window, cx);
                }
                RemoteEvent::Refused { refused, words } => {
                    tell_refused(refused, words, remote, window, cx);
                }
                RemoteEvent::Stopped(stop) => this.tell_stopped(*stop, remote, window, cx),
                _ => {}
            },
        );
        // Without anything to show, the page itself says how far it is.
        let progress = cx.observe(&remote, |this, _, cx| {
            if this.waits_for_server() {
                cx.notify();
            }
        });
        Some(Subscription::join(events, progress))
    }

    /// Once at the start, when the window is complete.
    pub(crate) fn meet_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remote) = remote::current(cx) else {
            return;
        };
        let known = remote.read(cx);
        if !known.has_content() {
            if known.is_leaving() {
                self.focus.focus(window, cx);
                self.cover(Cover::Leaving, cx);
            } else if known.has_session() {
                self.wait_for_server(window, cx);
            } else if !matches!(self.manage.cover, Some(Cover::SignIn(_))) {
                self.show_sign_in(window, cx);
            }
            return;
        }
        Self::tell_unsent(&remote, window, cx);
    }

    /// What happens to the account. False if the event is about something else.
    fn hear_account(
        &mut self,
        event: &RemoteEvent,
        remote: &Entity<Remote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            RemoteEvent::Choose => {
                // Whoever signs in just now chooses there.
                if matches!(self.manage.cover, Some(Cover::SignIn(_))) {
                    return true;
                }
                let inside = remote.read(cx).inside();
                self.show_sign_in(window, cx);
                if let (Some(Cover::SignIn(view)), Some(inside)) = (&self.manage.cover, inside) {
                    view.update(cx, |view, cx| view.go_inside(inside.into(), window, cx));
                }
            }
            RemoteEvent::SessionUnread if remote.read(cx).has_content() => {
                tell_with_sign_in("session.unread", window, cx);
            }
            RemoteEvent::SessionUnread => self.show_session_over(window, cx),
            RemoteEvent::SessionUnsaved => {
                self.tell_account("session.unsaved", window, cx);
            }
            RemoteEvent::Leaving => {
                self.begin_anew(window, cx);
                self.focus.focus(window, cx);
                self.cover(Cover::Leaving, cx);
            }
            RemoteEvent::Forgotten => {
                // Whoever signs in goes on with that.
                let cover = self.manage.cover.take();
                self.begin_anew(window, cx);
                self.manage.cover = cover;
                self.focus_cover(window, cx);
            }
            RemoteEvent::SignedOut { is_clean } => {
                self.begin_anew(window, cx);
                self.show_sign_in(window, cx);
                if !is_clean {
                    cx.defer_in(window, |_, window, cx| {
                        tell_to_stay("session.not_clean", window, cx);
                    });
                }
            }
            RemoteEvent::NobodyInvited => {
                self.tell_account("session.nobody_invited", window, cx);
            }
            _ => return false,
        }
        true
    }

    fn tell_account(&mut self, words: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_covered() {
            self.manage.told_behind.retain(|it| *it != words);
            self.manage.told_behind.push(words);
        }
        tell_to_stay(words, window, cx);
    }

    /// The first step of signing in, with the reason above everything else.
    fn show_session_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sign_in(window, cx);
        if let Some(Cover::SignIn(view)) = &self.manage.cover {
            view.update(cx, SignIn::tell_session_over);
        }
    }

    fn tell_stopped(
        &mut self,
        stop: Stop,
        remote: &Entity<Remote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = remote.read(cx);
        let can_sign_in = stop == Stop::SignedOut && known.can_sign_out(cx);
        match (can_sign_in, known.has_content()) {
            (true, true) => tell_with_sign_in(stop_words(stop), window, cx),
            (true, false) if matches!(self.manage.cover, Some(Cover::SignIn(_))) => {}
            (true, false) => self.show_session_over(window, cx),
            // It stays, because nothing arrives any more.
            (false, _) => {
                let words = notice(move || text(stop_words(stop))).id::<Stopped>();
                window.push_notification(words.autohide(false), cx);
            }
        }
    }

    fn open_from_server(
        &mut self,
        remote: &Entity<Remote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_workspace_with(window, cx, |workspace, cx| {
            remote.update(cx, |remote, _| remote.open(workspace));
        });
        Self::tell_unsent(remote, window, cx);
    }

    /// Words from an earlier run that nobody took back yet.
    fn tell_unsent(remote: &Entity<Remote>, window: &mut Window, cx: &mut Context<Self>) {
        let words = remote.update(cx, |remote, _| remote.left_unsent());
        if words.is_empty() {
            return;
        }
        let count = words.len() as u64;
        let remote = remote.clone();
        cx.defer_in(window, move |_, window, cx| {
            let title = move || text_count("server.one_unsent", "server.unsent", count);
            window.push_notification(with_words(title, words, &remote), cx);
        });
    }

    pub(super) fn render_waiting(&self, cx: &Context<Self>) -> AnyElement {
        let remote = remote::current(cx);
        let remote = remote.as_ref().map(|it| it.read(cx));
        let stopped = remote.and_then(Remote::stopped);
        let is_offline = remote.is_some_and(|it| it.connection() == Connection::Offline);
        let words = match stopped {
            Some(stop) => stop_words(stop),
            None if is_offline => "server.unreachable",
            None => "server.connecting",
        };
        let words = text(words);
        // Someone may wait for a server that they do not reach any more.
        let leave = Self::can_sign_out(self.workspace.read(cx), cx).then(|| {
            Button::new("leave-waiting")
                .ghost()
                .label(text("workspace.sign_out"))
                .on_click(cx.listener(|this, _, window, cx| this.sign_out(window, cx)))
        });
        v_flex()
            .id("server-waiting")
            .test_support()
            .role(Role::Status)
            .aria_label(words.clone())
            .max_w(rems(26.))
            .gap_2()
            .items_center()
            .text_center()
            .child(div().type_title().child(APP_NAME))
            .child(
                div()
                    .type_message()
                    .text_color(cx.theme().muted_foreground)
                    .child(words),
            )
            .children(leave)
            .into_any_element()
    }
}

/// Says something that nobody may miss.
pub(super) fn tell_to_stay(words: &'static str, window: &mut Window, cx: &mut App) {
    struct Told;
    let notice = notice(move || text(words)).id1::<Told>(words);
    window.push_notification(notice.autohide(false), cx);
}

fn stop_words(stop: Stop) -> &'static str {
    match stop {
        Stop::SignedOut => "server.signed_out",
        Stop::Unavailable => "server.unavailable",
        Stop::Outdated => "server.outdated",
    }
}

/// Says that nothing goes to the server, and offers the way back.
fn tell_with_sign_in(words: &'static str, window: &mut Window, cx: &mut Context<Shell>) {
    let shell = cx.weak_entity();
    let words = notice(move || text(words))
        .id::<Stopped>()
        .action(move |_, _, cx| {
            let shell = shell.clone();
            Button::new("sign-in-again")
                .outline()
                .border_color(cx.theme().border)
                .label(text("session.sign_in_again"))
                .on_click(move |_, window, cx| {
                    let shell = shell.clone();
                    // The notification goes away with this.
                    window.defer(cx, move |window, cx| {
                        // An error means the window closed.
                        _ = shell.update(cx, |shell, cx| shell.sign_in_again(window, cx));
                    });
                })
        })
        .autohide(false);
    window.push_notification(words, cx);
}

fn tell_refused(
    refused: &Refused,
    words: &[Unsent],
    remote: &Entity<Remote>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut commands = refused.batches.iter().flat_map(|batch| &batch.commands);
    let first = commands.find(|it| !matches!(it, Command::MarkRead { .. }));
    let what = match first {
        Some(Command::SendMessage { .. }) => "server.refused_message",
        Some(Command::EditMessage { .. }) => "server.refused_edit",
        Some(Command::SetAccess { .. }) => "server.refused_access",
        Some(Command::DeactivateMember { .. }) => "server.refused_deactivate",
        Some(Command::RestoreMember { .. }) => "server.refused_restore",
        Some(Command::ChangeProfile { .. }) => "server.refused_profile",
        Some(Command::RenameWorkspace { .. }) => "server.refused_rename",
        Some(Command::CreateTask(_)) => "server.refused_task",
        Some(
            Command::ChangeTask { .. }
            | Command::PlaceTask { .. }
            | Command::DeleteTask { .. }
            | Command::RestoreTask { .. },
        ) => "server.refused_task_change",
        _ => "server.refused_change",
    };
    let is_about_people = matches!(
        first,
        Some(
            Command::SetAccess { .. }
                | Command::DeactivateMember { .. }
                | Command::RestoreMember { .. }
        )
    );
    let why = match refused.reason {
        RefusalReason::Unavailable if is_about_people => "server.why_people",
        RefusalReason::Unavailable => "server.why_unavailable",
        RefusalReason::Invalid => "server.why_invalid",
        RefusalReason::Unsupported | RefusalReason::Unknown => "server.why_unsupported",
    };
    let title = move || SharedString::from(format!("{} {}", text(what), text(why)));
    if words.is_empty() {
        // Nobody may be looking while their change is taken back.
        window.push_notification(notice(title).autohide(false), cx);
    } else {
        window.push_notification(with_words(title, words.to_vec(), remote), cx);
    }
}

/// Says something about words and hands them back. It stays until someone
/// decides, and until they are copied they stay on the disk as well.
fn with_words(
    title: impl Fn() -> SharedString + 'static,
    words: Vec<Unsent>,
    remote: &Entity<Remote>,
) -> Notification {
    let all: Vec<_> = words.iter().map(|it| it.text.as_str()).collect();
    let all = all.join("\n\n");
    let preview: SharedString = match all.char_indices().nth(PREVIEW) {
        Some((end, _)) => format!("{}…", all[..end].trim_end()).into(),
        None => all.clone().into(),
    };
    let remote = remote.downgrade();
    Notification::new()
        .content(move |_, _, cx| {
            v_flex()
                .gap_2()
                .text_sm()
                .line_height(rems(1.25))
                .child(title())
                .child(
                    div()
                        .pl_3()
                        .border_l_2()
                        .border_color(cx.theme().border)
                        .text_color(cx.theme().muted_foreground)
                        .child(preview.clone()),
                )
                .into_any_element()
        })
        .action(move |_, _, cx| {
            let (all, words, remote) = (all.clone(), words.clone(), remote.clone());
            Button::new("copy-refused")
                .outline()
                .border_color(cx.theme().border)
                .label(text("server.copy"))
                .on_click(cx.listener(move |note, _, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(all.clone()));
                    // An error means that the application ends.
                    _ = remote.update(cx, |remote, cx| remote.let_go(&words, cx));
                    note.dismiss(window, cx);
                }))
        })
}
