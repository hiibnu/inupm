//! The right panel and the threads in it.

use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Styled, Window,
    component::{
        ActiveTheme, IconName,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, rems,
};
use inupm_chat::ThreadView;
use inupm_domain::{ConversationId, MessageId};
use inupm_ui::{Elevation, TypeScale, text};

use super::{COLLAPSE_BELOW, Mode, PANEL_WIDTH, Place, Shell, frame::card};
use crate::panel::Panel;

impl Shell {
    /// Closes the panel of something that no longer exists.
    pub(super) fn follow_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_apart() {
            self.run_rules(cx);
        }
        let data = self.workspace.read(cx);
        self.unsent.retain(|task, _| data.task(*task).is_some());
        self.unsent_reasons
            .retain(|id, _| data.approval(*id).is_some());
        let is_gone = self
            .shown_task(cx)
            .is_some_and(|task| data.task(task).is_none())
            || self.shown_thread(cx).is_some_and(|(chat, message)| {
                !data.is_visible(chat) || !self.is_thread_there(chat, message, cx)
            })
            || self
                .shown_approval(cx)
                .is_some_and(|id| data.approval(id).is_none())
            || self
                .shown_meeting()
                .is_some_and(|id| data.meeting(id).is_none())
            || self.shown_goal().is_some_and(|id| data.goal(id).is_none())
            || self.shown_rule().is_some_and(|id| data.rule(id).is_none())
            || matches!(&self.panel, Some(Panel::Updates(panel)) if !panel.read(cx).is_theirs(cx));
        if is_gone && self.is_panel_open {
            self.close_panel(false, window, cx);
        }
        self.forget_unseen(window, cx);
        self.leave_call_page(window, cx);
        self.see_fresh(window, cx);
        self.name_window(window, cx);
        self.keep_time(window, cx);
        cx.notify();
    }

    /// Whether the right panel lies over the work surface, because there is no
    /// room next to it.
    pub(super) fn is_panel_floating(&self, window: &Window) -> bool {
        // The sidebar and the rail are missing in a window for one thing, and
        // two conversations need more than one.
        let mut room = COLLAPSE_BELOW + px(160.);
        if self.is_apart() {
            room -= px(360.);
        }
        if self.beside().is_some() {
            room += px(360.);
        }
        window.viewport_size().width < room
    }

    /// Gives the right panel its width the first time it is docked. The kit
    /// ignores the preferred size of a panel that starts hidden, and it can
    /// only be resized once a frame has shown it.
    pub(super) fn size_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_panel_sized || !self.is_panel_open {
            return;
        }
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, window, cx| {
                let is_docked = this.panel_width(cx).is_some_and(|width| width > px(0.));
                if is_docked && !this.is_panel_sized {
                    this.is_panel_sized = true;
                    this.layout.update(cx, |layout, cx| {
                        layout.resize_panel(2, PANEL_WIDTH, window, cx);
                    });
                }
            });
        });
    }

    /// The conversation and first message of the thread in the open panel.
    pub fn shown_thread(&self, cx: &App) -> Option<(ConversationId, MessageId)> {
        match &self.panel {
            Some(Panel::Thread(thread)) if self.is_panel_open => Some(thread_key(thread, cx)),
            _ => None,
        }
    }

    /// Whether the first message of the thread in the panel is here, or was not
    /// loaded yet.
    fn is_thread_there(&self, chat: ConversationId, message: MessageId, cx: &App) -> bool {
        self.workspace.read(cx).message(chat, message).is_some()
            || matches!(&self.panel, Some(Panel::Thread(it)) if it.read(cx).is_coming())
    }

    /// Shows a thread in the right panel, which also marks it as read.
    pub fn open_thread(
        &mut self,
        chat: ConversationId,
        message: MessageId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_thread(chat, message, window, cx);
        self.mark(cx, |workspace| workspace.read_thread(chat, message));
        if focus && let Some(Panel::Thread(thread)) = &self.panel {
            thread.update(cx, |thread, cx| thread.focus(window, cx));
        }
    }

    pub(super) fn show_thread(
        &mut self,
        chat: ConversationId,
        message: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = (chat, message);
        if self.shown_thread(cx) != Some(key) {
            let mut unsent = self.unsent_replies.iter();
            let kept = match &self.panel {
                Some(Panel::Thread(thread)) if thread_key(thread, cx) == key => {
                    Some(thread.clone())
                }
                _ => unsent
                    .position(|thread| thread_key(thread, cx) == key)
                    .map(|ix| self.unsent_replies.swap_remove(ix)),
            };
            let thread = kept.unwrap_or_else(|| {
                let workspace = self.workspace.clone();
                let thread = cx.new(|cx| ThreadView::new(workspace, chat, message, window, cx));
                cx.subscribe_in(&thread, window, |this, _, ask, window, cx| {
                    this.follow_ask(*ask, window, cx);
                })
                .detach();
                thread
            });
            self.open_panel(Panel::Thread(thread), window, cx);
        }
    }

    /// Where the keyboard returns when the panel closes. Someone who used the
    /// pointer expects to go on typing in the main area instead.
    pub(super) fn opener(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        if self.is_panel_open {
            return self.opener.clone();
        }
        window
            .last_input_was_keyboard()
            .then(|| window.focused(cx))
            .flatten()
    }

    pub fn open_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_new_workspace();
        self.opener = self.opener(window, cx);
        let had_keyboard = self.is_panel_open && self.panel_focus.contains_focused(window, cx);
        self.is_animated = !self.is_panel_open;
        self.keep_unsent(window, cx);
        self.reset_panel_scroll(&panel, cx);
        self.panel = Some(panel);
        self.is_panel_open = true;
        self.follow_panel(cx);
        if had_keyboard {
            match &self.panel {
                Some(Panel::Task(panel)) => panel.focus_handle(cx).focus(window, cx),
                Some(Panel::Approval(panel)) => panel.focus_handle(cx).focus(window, cx),
                Some(Panel::Thread(thread)) => {
                    thread.update(cx, |thread, cx| thread.focus(window, cx));
                }
                _ => self.panel_focus.focus(window, cx),
            }
        }
        self.size_panel(window, cx);
        cx.notify();
    }

    /// Remembers the panel about to be replaced if someone was still writing.
    pub(super) fn keep_unsent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Panel::Task(old)) = &self.panel {
            old.update(cx, |old, cx| old.save_fields(window, cx));
        }
        match &self.panel {
            Some(Panel::Task(old)) if old.read(cx).has_unsent_text(cx) => {
                self.unsent.insert(old.read(cx).task(), old.clone());
            }
            Some(Panel::Approval(old)) if old.read(cx).has_unsent_text(cx) => {
                self.unsent_reasons
                    .insert(old.read(cx).approval(), old.clone());
            }
            Some(Panel::Thread(old)) if old.read(cx).has_open_change(cx) => {
                self.unsent_replies.push(old.clone());
            }
            _ => {}
        }
    }

    pub(super) fn close_panel(
        &mut self,
        is_animated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_panel_open {
            cx.propagate();
            return;
        }
        self.is_animated = is_animated;
        self.is_panel_open = false;
        if let Some(Panel::Updates(panel)) = &self.panel {
            panel.update(cx, |panel, _| panel.rest());
        }
        let opener = self.opener.take();
        let is_elsewhere = window.focused(cx).is_some_and(|focused| {
            focused.is_rendered(window) && !self.panel_focus.contains(&focused, window)
        });
        if !is_elsewhere {
            match opener.filter(|opener| opener.is_rendered(window)) {
                Some(opener) => opener.focus(window, cx),
                None => self.focus_main(window, cx),
            }
        }
        cx.notify();
    }

    /// Closes a panel that floats, so it does not cover what comes next.
    pub(super) fn uncover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_panel_open && self.is_panel_floating(window) {
            self.close_panel(false, window, cx);
        }
    }

    pub(super) fn render_panel(
        &self,
        progress: f32,
        is_overlay: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let panel = self.panel.as_ref()?;
        let title = panel.title(self.workspace.read(cx), cx);
        let office = self.office.as_ref();
        let office = office.filter(|_| self.mode == Mode::Office);
        let here = match (self.mode, self.here()) {
            (Mode::Work, Place::Conversation(id)) => Some(id),
            _ => None,
        };
        let shell = cx.weak_entity();
        let body = panel.body(
            &self.workspace,
            office,
            here,
            &shell,
            &self.panel_scroll,
            cx,
        );
        // A thread read elsewhere can lead to its conversation.
        let away = self
            .shown_thread(cx)
            .filter(|(chat, _)| !self.is_on_screen(*chat));
        Some(
            card(cx)
                .when(is_overlay, |card| {
                    card.border_1().border_color(cx.theme().border).floating(cx)
                })
                .opacity(progress)
                .child(
                    v_flex()
                        .track_focus(&self.panel_focus)
                        .size_full()
                        .relative()
                        .left(rems(1. - progress))
                        .child(
                            h_flex()
                                .flex_none()
                                .h(rems(4.75))
                                .pl_6()
                                .pr_4()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .type_heading()
                                        .tabular()
                                        .child(title),
                                )
                                .children(away.map(|(chat, message)| {
                                    Button::new("go-to-conversation")
                                        .ghost()
                                        .label(text("chat.go_to_conversation"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.go_to_message(chat, message, window, cx);
                                        }))
                                }))
                                .children(self.render_follow(cx))
                                .children(self.render_apart(cx))
                                .child(
                                    Button::new("close-panel")
                                        .ghost()
                                        .icon(IconName::Close)
                                        .accessibility_label(text("nav.close_panel"))
                                        .tooltip(text("nav.close_panel"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_panel(true, window, cx);
                                        })),
                                ),
                        )
                        .child(div().flex_1().min_h_0().child(body)),
                ),
        )
    }
}

pub(super) fn thread_key(thread: &Entity<ThreadView>, cx: &App) -> (ConversationId, MessageId) {
    let thread = thread.read(cx);
    (thread.conversation(), thread.parent())
}
