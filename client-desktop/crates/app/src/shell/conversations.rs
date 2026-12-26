//! Finding, starting, and leaving conversations.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyView, App, AppContext, Context, Entity, ParentElement, SharedString, Window,
    component::{
        Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
    },
};
use inupm_channels::{ChannelsEvent, ChannelsView, NewChannel, PeoplePicker};
use inupm_domain::{Capability, ChannelDraft, ConversationId, MemberId};
use inupm_ui::{RoomyDialog, text};

use super::{Place, Shell};
use crate::panel::Panel;

type Focus = Box<dyn Fn(&mut Window, &mut App)>;
/// Says whether the form was complete and the dialog can close.
type Submit = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

/// A form in a dialog with one button that confirms it.
pub(crate) struct Form {
    pub title: SharedString,
    pub confirm: &'static str,
    pub body: AnyView,
    pub focus: Focus,
    pub submit: Submit,
}

impl Form {
    pub fn open(self, window: &mut Window, cx: &mut App) {
        self.open_with(|_| false, window, cx);
    }

    /// The same for a form that may wait for an answer, which its button shows.
    pub fn open_with(
        self,
        is_waiting: impl Fn(&App) -> bool + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let is_new = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if is_new.replace(false) {
                (self.focus)(window, cx);
            }
            let (enter, click) = (self.submit.clone(), self.submit.clone());
            dialog
                // A choice in a row needs more width with larger text.
                .w(window.rem_size() * 33.)
                .roomy(self.title.clone(), self.body.clone())
                .on_ok(move |_, window, cx| enter(window, cx))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-form")
                                .ghost()
                                .large()
                                .label(text("chat.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("confirm-form")
                                .primary()
                                .large()
                                .loading(is_waiting(cx))
                                .label(text(self.confirm))
                                .on_click(move |_, window, cx| {
                                    if click(window, cx) {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                )
        });
    }
}

impl Shell {
    /// The page with every channel, once it was visited.
    pub fn channels(&self) -> Option<&Entity<ChannelsView>> {
        self.channels.as_ref()
    }

    pub fn open_channels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Channels, window, cx);
    }

    pub(super) fn ensure_channels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.channels.is_some() {
            return;
        }
        let channels = cx.new(|cx| ChannelsView::new(self.workspace.clone(), window, cx));
        self.subscriptions.push(cx.subscribe_in(
            &channels,
            window,
            |this, _, event, window, cx| match event {
                ChannelsEvent::Open(id) => this.open_conversation(*id, window, cx),
                ChannelsEvent::Create(name) => this.open_new_channel(name.clone(), window, cx),
            },
        ));
        self.channels = Some(channels);
    }

    // Starting

    pub fn open_new_channel(
        &mut self,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = cx.new(|cx| NewChannel::new(self.workspace.clone(), name, window, cx));
        let (field, shell) = (form.clone(), cx.weak_entity());
        Form {
            title: text("channel.new_title"),
            confirm: "channel.create_confirm",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some(draft) = form.update(cx, |form, cx| form.draft(window, cx)) else {
                    return false;
                };
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.create_channel(&draft, window, cx));
                true
            }),
        }
        .open(window, cx);
    }

    fn create_channel(
        &mut self,
        draft: &ChannelDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let created = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.create_channel(draft)
        });
        // The form accepts only names that are free.
        if let Ok(id) = created {
            Self::visit_after_dialog(id, window, cx);
        }
    }

    pub fn open_new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        if !data.offers(Capability::DirectMessages) {
            return;
        }
        let people = cx.new(|cx| {
            let workspace = self.workspace.clone();
            PeoplePicker::new(workspace, Vec::new(), "channel.find_people", window, cx)
        });
        let title = text("channel.new_chat_title");
        Self::open_people(people, title, "channel.start_chat", window, cx, {
            |shell, people, window, cx| {
                let id = shell.start_chat(people, cx);
                if let Some(id) = id {
                    Self::visit_after_dialog(id, window, cx);
                }
            }
        });
    }

    /// Asks for people, and goes on with whoever was chosen.
    pub(super) fn open_people(
        people: Entity<PeoplePicker>,
        title: SharedString,
        confirm: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &[MemberId], &mut Window, &mut Context<Self>) + 'static,
    ) {
        let (field, shell) = (people.clone(), cx.weak_entity());
        Form {
            title,
            confirm,
            body: people.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |people, cx| people.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some(chosen) = people.update(cx, PeoplePicker::people) else {
                    people.update(cx, |people, cx| people.focus(window, cx));
                    return false;
                };
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| then(shell, &chosen, window, cx));
                true
            }),
        }
        .open(window, cx);
    }

    pub(super) fn start_chat(
        &mut self,
        people: &[MemberId],
        cx: &mut Context<Self>,
    ) -> Option<ConversationId> {
        self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.start_chat(people)
        })
    }

    /// Opens the chat with one person, or the profile of the current member,
    /// who has no chat with themselves.
    pub fn write_to(&mut self, member: MemberId, window: &mut Window, cx: &mut Context<Self>) {
        match self.start_chat(&[member], cx) {
            Some(id) => {
                self.uncover(window, cx);
                self.open_messages(id, window, cx);
            }
            None => self.open_panel(Panel::Person(member), window, cx),
        }
    }

    /// A dialog gives the keyboard back when it closes, so what comes next
    /// waits for that.
    pub(super) fn visit_after_dialog(
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.defer_in(window, move |this, window, cx| {
            this.open_conversation(id, window, cx);
        });
    }

    // Details

    /// The conversation in the open right panel.
    pub fn shown_details(&self) -> Option<ConversationId> {
        match &self.panel {
            Some(Panel::Conversation(id)) if self.is_panel_open => Some(*id),
            _ => None,
        }
    }

    /// Shows or hides who is in the conversation on screen. For a direct chat
    /// that is the profile of the other person.
    pub(super) fn toggle_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.active_chat().read(cx).conversation();
        let is_keyboard = window.last_input_was_keyboard();
        if self.shown_details() == Some(id) {
            self.close_panel(!is_keyboard, window, cx);
            return;
        }
        self.open_panel(Panel::Conversation(id), window, cx);
        if is_keyboard {
            self.panel_focus.focus(window, cx);
            self.is_animated = false;
        }
    }
}
