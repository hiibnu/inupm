//! When a text is sent, the question before a crowd gets it, and the button
//! that puts emoji in it.

use gpui_kit::{
    Anchor, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    assets::IconName as AppIcon,
    component::{
        ActiveTheme, Disableable, FocusTrapElement, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        live_region::LiveRegion,
        menu::{DropdownMenu, PopupMenuItem},
        popover::Popover,
    },
    div, rems,
};
use inupm_domain::{Capability, DraftPlace, Emoji, Moment, NewFile};
use inupm_ui::{TypeScale, emoji_text, plan_title, text, text_with};

use super::{Composer, ComposerEvent};
use crate::{
    emoji::{EmojiEvent, EmojiPanel},
    slash::{self, SlashCommand},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum When {
    Now,
    /// At this time, or at one to be chosen.
    Later(Option<Moment>),
}

/// Asked before a message calls more than a handful of people.
#[derive(Clone, Copy, Debug)]
pub(super) struct Question {
    people: usize,
    when: When,
}

/// The panel above the button, while it is open.
pub(super) struct OpenEmoji {
    panel: Entity<EmojiPanel>,
    _events: Subscription,
}

impl Composer {
    /// Sends the text or keeps it for later. The second time in a row answers
    /// the question about a crowd.
    pub(super) fn submit(&mut self, when: When, window: &mut Window, cx: &mut Context<Self>) {
        // The button does not need the keyboard here, so the words may have
        // gone on in another window.
        self.follow_draft(window, cx);
        let draft = self.draft(cx);
        if draft.trim().is_empty() && !self.is_optional && self.files(cx).is_empty() {
            return;
        }
        if self.is_edit() {
            if self.is_changed(cx) {
                cx.emit(ComposerEvent::Submitted(draft, Vec::new()));
            } else {
                // The message may have changed elsewhere in the meantime.
                cx.emit(ComposerEvent::Cancelled);
            }
            return;
        }
        if self.unknown.is_none()
            && let Some(typed) = self.typed_command(cx)
        {
            if typed.command == Some(SlashCommand::Later) && !typed.rest.is_empty() {
                self.set_draft(typed.rest.into(), window, cx);
                let when = match when {
                    When::Now => When::Later(None),
                    When::Later(_) => when,
                };
                // The field first tells that its text changed.
                cx.defer_in(window, move |this, window, cx| {
                    this.submit(when, window, cx);
                });
            } else if let Some(command) = typed.command {
                // Whoever follows reads what is written from the draft.
                self.keep(cx);
                cx.emit(ComposerEvent::Run(command));
            } else {
                self.unknown = Some(typed.word.into());
                self.focus(window, cx);
            }
            cx.notify();
            return;
        }
        self.unknown = None;
        let when = if let Some(question) = self.question.take() {
            question.when
        } else {
            let data = self.workspace.read(cx);
            let crowd = self.chat.and_then(|chat| data.crowd(chat, &draft));
            if let Some(people) = crowd {
                self.question = Some(Question { people, when });
                self.focus(window, cx);
                cx.notify();
                return;
            }
            when
        };
        match when {
            When::Now => {
                let place = self.kept.as_ref().map(|kept| kept.place);
                let files = place.map_or_default(|place| {
                    let taken = self.workspace.update(cx, |data, _| data.take_draft(place));
                    if let Some(kept) = &mut self.kept {
                        kept.known = SharedString::default();
                    }
                    taken
                });
                self.set_draft(SharedString::default(), window, cx);
                self.problems.clear();
                cx.emit(ComposerEvent::Submitted(draft, files));
            }
            When::Later(at) => {
                self.keep(cx);
                cx.emit(ComposerEvent::Later(at));
            }
        }
        cx.notify();
    }

    pub(super) fn drop_question(&mut self, cx: &mut Context<Self>) {
        self.question = None;
        self.unknown = None;
        cx.notify();
    }

    /// Commands work where a message would go.
    pub(super) fn takes_commands(&self) -> bool {
        !self.is_edit() && self.is_message()
    }

    fn typed_command(&self, cx: &gpui_kit::App) -> Option<slash::Typed> {
        let typed = self.takes_commands().then(|| slash::parse(&self.draft(cx)));
        let data = self.workspace.read(cx);
        typed.flatten().map(|typed| slash::Typed {
            command: typed.command.filter(|command| command.is_known(data)),
            ..typed
        })
    }

    /// Nothing is called like that. The text stays, and may be a message after
    /// all.
    pub(super) fn render_unknown(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let words = text_with("slash.unknown", "name", self.unknown.as_ref()?);
        let theme = cx.theme();
        Some(
            h_flex()
                .id("unknown-command")
                .test_support()
                .aria_label(words.clone())
                .mx_1()
                .mt_1()
                .px_3()
                .py_2()
                .gap_2p5()
                .rounded(rems(0.75))
                .bg(theme.muted)
                .child(
                    Icon::new(AppIcon::Info)
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .type_row()
                        .child(LiveRegion::new("unknown-words", words)),
                )
                .child(
                    Button::new("send-anyway")
                        .ghost()
                        .small()
                        .label(text("slash.send_anyway"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit(When::Now, window, cx);
                        })),
                ),
        )
    }

    /// Only what goes to a conversation can wait for its time.
    fn is_message(&self) -> bool {
        let place = self.kept.as_ref().map(|kept| kept.place);
        matches!(place, Some(DraftPlace::Chat(_) | DraftPlace::Thread(..)))
    }

    pub(super) fn render_question(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let question = self.question?;
        let count = question.people.to_string();
        let words = match question.when {
            When::Now => "mention.question",
            When::Later(_) => "mention.question_later",
        };
        let words = text_with(words, "count", &count);
        let theme = cx.theme();
        Some(
            h_flex()
                .id("crowd-question")
                .test_support()
                .aria_label(words.clone())
                .mx_1()
                .mt_1()
                .px_3()
                .py_2()
                .gap_2p5()
                .rounded(rems(0.75))
                .bg(theme.muted)
                .child(
                    Icon::new(AppIcon::Users)
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .type_row()
                        .child(LiveRegion::new("crowd-words", words)),
                )
                .child(
                    Button::new("crowd-back")
                        .ghost()
                        .small()
                        .label(text("chat.cancel"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.drop_question(cx);
                            this.focus(window, cx);
                        })),
                ),
        )
    }

    pub(super) fn send_buttons(
        &self,
        is_empty: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let send = Button::new("send")
            .disabled(is_empty)
            .on_click(cx.listener(|this, _, window, cx| this.submit(When::Now, window, cx)));
        let send = match self.question {
            Some(question) => {
                let count = question.people.to_string();
                let label = match question.when {
                    When::Now => "mention.send",
                    When::Later(_) => "mention.schedule",
                };
                send.h(rems(2.25)).label(text_with(label, "count", &count))
            }
            None => send
                .icon(AppIcon::ArrowUp)
                .size(rems(2.25))
                .accessibility_label(text("chat.send"))
                .tooltip(text("chat.send")),
        };
        let send = if is_empty {
            send.secondary()
        } else {
            send.primary()
        };
        let data = self.workspace.read(cx);
        let can_wait = self.is_message() && data.offers(Capability::ScheduledMessages);
        let later = (can_wait && self.question.is_none())
            .then(|| self.later_button(is_empty, cx).into_any_element());
        h_flex().flex_none().gap_0p5().children(later).child(send)
    }

    fn later_button(&self, is_empty: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let workspace = self.workspace.clone();
        Button::new("send-later")
            .ghost()
            .icon(AppIcon::Clock)
            .size(rems(2.25))
            .disabled(is_empty)
            .accessibility_label(text("later.action"))
            .tooltip(text("later.action"))
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, cx| {
                let now = workspace.read(cx).now();
                let (tomorrow, monday) = now.next_mornings();
                let item = |label: SharedString, at: Option<Moment>| {
                    let view = view.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        view.update(cx, |this, cx| {
                            this.focus(window, cx);
                            this.submit(When::Later(at), window, cx);
                        });
                    })
                };
                let menu = menu
                    .label(text("later.action"))
                    .item(item(plan_title(tomorrow, now), Some(tomorrow)));
                let menu = match monday {
                    Some(monday) => menu.item(item(plan_title(monday, now), Some(monday))),
                    None => menu,
                };
                menu.separator().item(item(text("later.pick"), None))
            })
    }

    /// Opens above the button and closes with the first emoji.
    pub(super) fn emoji_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let panel = self.emoji.as_ref().map(|emoji| emoji.panel.clone());
        let popover = Popover::new("emoji-popover")
            .anchor(Anchor::BottomLeft)
            .p_2()
            .open(panel.is_some())
            .on_open_change(move |is_open, window, cx| {
                // An error means the field is gone.
                _ = view.update(cx, |this, cx| this.set_emoji_open(*is_open, window, cx));
            })
            .trigger(
                Button::new("emoji-button")
                    .ghost()
                    .icon(AppIcon::FaceSlightlySmiling)
                    .size(rems(2.25))
                    .accessibility_label(text("emoji.title"))
                    .tooltip(text("emoji.title")),
            );
        match panel {
            Some(panel) => {
                let field = panel.focus_handle(cx);
                popover.track_focus(&field).content(move |_, _, _| {
                    div()
                        .child(panel.clone())
                        .focus_trap("composer-emoji", &field)
                })
            }
            None => popover,
        }
    }

    fn set_emoji_open(&mut self, is_open: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if !is_open {
            self.emoji = None;
            return;
        }
        let workspace = self.workspace.clone();
        let takes_files = self.takes_files(cx);
        let panel = cx.new(|cx| {
            let panel = EmojiPanel::new(workspace, window, cx);
            if takes_files {
                panel.with_gifs()
            } else {
                panel
            }
        });
        let events = cx.subscribe_in(&panel, window, |this, _, event, window, cx| {
            this.emoji = None;
            this.focus(window, cx);
            match event {
                EmojiEvent::Picked(emoji) => this.insert_emoji(emoji, window, cx),
                EmojiEvent::Gif(gif) => this.send_gif(gif.clone(), cx),
                EmojiEvent::Closed => {}
            }
            cx.notify();
        });
        panel.focus_handle(cx).focus(window, cx);
        self.emoji = Some(OpenEmoji {
            panel,
            _events: events,
        });
    }

    /// Goes on its own, at once. What stands in the draft stays there.
    fn send_gif(&mut self, gif: NewFile, cx: &mut Context<Self>) {
        self.keep(cx);
        let files = self
            .workspace
            .update(cx, |data, _| data.name_files(vec![gif]));
        cx.emit(ComposerEvent::Submitted(SharedString::default(), files));
    }

    fn insert_emoji(&mut self, emoji: &Emoji, window: &mut Window, cx: &mut Context<Self>) {
        let words = emoji_text(emoji, self.workspace.read(cx));
        self.input.update(cx, |input, cx| {
            input.replace(words, window, cx);
        });
    }
}
