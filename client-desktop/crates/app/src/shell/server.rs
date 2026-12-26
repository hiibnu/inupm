//! What the window says about the server: that it waits for the first answer,
//! what was not taken, and why it no longer goes on.

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt,
    Window,
    component::{ActiveTheme, WindowExt, button::Button, notification::Notification, v_flex},
    div, rems,
};
use inupm_domain::{
    Connection, mock,
    sync::{Refused, Unsent},
};
use inupm_protocol::{Command, RefusalReason};
use inupm_ui::{TypeScale, notice, text, text_count};

use super::Shell;
use crate::{
    APP_NAME,
    remote::{self, Remote, RemoteEvent, Stop},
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
                RemoteEvent::Left => {
                    this.replace_workspace(window, cx, |workspace| {
                        if !workspace.leave_unlinked() {
                            *workspace = mock::first_start();
                        }
                    });
                    this.wait_for_server(window, cx);
                }
                RemoteEvent::Refused { refused, words } => {
                    tell_refused(refused, words, remote, window, cx);
                }
                RemoteEvent::Stopped(stop) => tell_stopped(*stop, window, cx),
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
        if !remote.read(cx).has_content() {
            self.wait_for_server(window, cx);
            return;
        }
        Self::tell_unsent(&remote, window, cx);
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

    pub(super) fn render_waiting(cx: &App) -> AnyElement {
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
        v_flex()
            .id("server-waiting")
            .test_support()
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
            .into_any_element()
    }
}

fn stop_words(stop: Stop) -> &'static str {
    match stop {
        Stop::SignedOut => "server.signed_out",
        Stop::Unavailable => "server.unavailable",
        Stop::Outdated => "server.outdated",
    }
}

fn tell_stopped(stop: Stop, window: &mut Window, cx: &mut App) {
    // It stays, because nothing arrives any more.
    let words = notice(move || text(stop_words(stop))).id::<Stopped>();
    window.push_notification(words.autohide(false), cx);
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
        Some(Command::CreateTask(_)) => "server.refused_task",
        Some(
            Command::ChangeTask { .. }
            | Command::PlaceTask { .. }
            | Command::DeleteTask { .. }
            | Command::RestoreTask { .. },
        ) => "server.refused_task_change",
        _ => "server.refused_change",
    };
    let why = match refused.reason {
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
