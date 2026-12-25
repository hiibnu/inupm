//! The page of followed threads, and following the one in the panel.

use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, Window,
    assets::IconName as AppIcon,
    component::button::{Button, ButtonVariants},
};
use inupm_ui::text;

use super::{Mode, Place, Shell};
use crate::threads::{ThreadsEvent, ThreadsView};

impl Shell {
    /// The page of followed threads, once it was visited.
    pub fn threads(&self) -> Option<&Entity<ThreadsView>> {
        self.threads.as_ref()
    }

    pub fn open_threads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Threads, window, cx);
    }

    pub(super) fn ensure_threads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(threads) = &self.threads {
            threads.update(cx, ThreadsView::arrange);
            return;
        }
        let threads = cx.new(|cx| ThreadsView::new(self.workspace.clone(), cx));
        self.subscriptions.push(cx.subscribe_in(
            &threads,
            window,
            |this, page, event, window, cx| match *event {
                ThreadsEvent::Open {
                    thread: (chat, message),
                    focus,
                } => {
                    this.open_thread(chat, message, focus, window, cx);
                    this.is_animated &= !focus;
                }
                ThreadsEvent::Selected((chat, message)) => {
                    if this.is_threads_followed(cx) {
                        this.open_thread(chat, message, false, window, cx);
                    }
                }
                ThreadsEvent::ShowPicture(place, file) => {
                    this.show_picture(place, file, window, cx);
                }
                ThreadsEvent::Ask(ask) => this.follow_ask(ask, window, cx),
                ThreadsEvent::Later(place, at) => {
                    // The panel may show the same thread with a field of its own.
                    match page.read(cx).reply_field().cloned() {
                        Some(field) if at.is_none() => {
                            this.ask_send_time(place, &field, window, cx);
                        }
                        _ => this.send_later(place, at, window, cx),
                    }
                }
                ThreadsEvent::Run(place, command) => {
                    this.run_slash(place, command, window, cx);
                }
            },
        ));
        self.threads = Some(threads);
    }

    /// Whether the page is on screen with a thread next to it.
    fn is_threads_followed(&self, cx: &App) -> bool {
        self.mode == Mode::Work && self.place == Place::Threads && self.shown_thread(cx).is_some()
    }

    /// Follows the thread in the panel, or leaves it.
    pub(super) fn render_follow(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let (chat, message) = self.shown_thread(cx)?;
        let is_followed = self.workspace.read(cx).follows(chat, message);
        let (icon, label) = if is_followed {
            (AppIcon::Bell, "thread.unfollow")
        } else {
            (AppIcon::BellOff, "thread.follow")
        };
        Some(
            Button::new("follow-thread")
                .ghost()
                .icon(icon)
                .accessibility_label(text(label))
                .tooltip(text(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.mark(cx, |workspace| {
                        workspace.set_followed(chat, message, !is_followed)
                    });
                })),
        )
    }
}
