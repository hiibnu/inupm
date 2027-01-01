//! What people change about the conversations they are in.

use std::rc::Rc;

use gpui_kit::{AppContext, Context, SharedString, Window, component::WindowExt};
use inupm_channels::{EditChannel, PeoplePicker};
use inupm_domain::{
    ChannelSettings, ChatChange, ConversationId, ConversationKind, MemberId, MessagePath,
    ProjectId, RuleHome, Workspace,
};
use inupm_ui::{Hearing, notice, text, text_with, undo_button};

use super::{Mode, Place, Shell, Subject, conversations::Form};

/// Identifies the notification about a change of a conversation.
struct ChatChanged;

/// What someone chose in the details of a conversation.
#[derive(Clone, Copy, Debug)]
pub(crate) enum DetailsAction {
    Edit,
    AddPeople,
    Remove(MemberId),
    /// Whether someone is a manager from now on.
    Manager(MemberId, bool),
    /// How much it may tell about.
    Hear(Hearing),
    /// Link the channel to a project, or to none.
    Project(Option<ProjectId>),
    Archive(bool),
    Leave,
    /// Show the rules that run here.
    Rules,
    /// Go to a pinned message.
    Visit(MessagePath),
    Unpin(MessagePath),
}

impl Shell {
    pub(crate) fn follow_details(
        &mut self,
        id: ConversationId,
        action: DetailsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            DetailsAction::Edit => self.open_edit_channel(id, window, cx),
            DetailsAction::AddPeople => self.open_add_people(id, window, cx),
            DetailsAction::Remove(member) => self.remove_person(id, member, window, cx),
            DetailsAction::Manager(member, is_manager) => {
                self.change_chat(cx, |data| data.set_manager(id, member, is_manager));
            }
            DetailsAction::Hear(hearing) => self.mark(cx, |data| hearing.apply(id, data)),
            DetailsAction::Project(project) => {
                self.change_chat(cx, |data| data.set_channel_project(id, project));
            }
            DetailsAction::Archive(is_archived) => {
                let change = self.change_chat(cx, |data| data.set_archived(id, is_archived));
                self.uncover(window, cx);
                if let Some(change) = change.filter(|_| is_archived) {
                    let words = || text("channel.archived_note");
                    self.offer_chat_undo(change, "undo-archive", words, window, cx);
                }
            }
            DetailsAction::Rules => self.open_rules(Some(RuleHome::Channel(id)), window, cx),
            DetailsAction::Leave => self.leave_chat(id, window, cx),
            DetailsAction::Visit(path) => {
                self.uncover(window, cx);
                self.go_to_path(path, window, cx);
            }
            DetailsAction::Unpin(path) => self.unpin(path, window, cx),
        }
    }

    fn change_chat(
        &self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Workspace) -> Option<ChatChange>,
    ) -> Option<ChatChange> {
        self.workspace.update(cx, |workspace, cx| {
            let change = change(workspace)?;
            cx.notify();
            Some(change)
        })
    }

    /// Says what happened to a conversation, and takes it back if asked to.
    fn offer_chat_undo(
        &self,
        change: ChatChange,
        button: &'static str,
        words: impl Fn() -> SharedString + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = cx.weak_entity();
        // The page someone was taken to when the conversation went out of reach.
        let left_for = self.place;
        let undo = notice(words)
            .id1::<ChatChanged>((button, change.chat().0))
            .action(undo_button(button, move |window, cx| {
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| {
                    let id = change.chat();
                    let was_visible = shell.workspace.read(cx).is_visible(id);
                    shell.mark(cx, |workspace| {
                        // The lines go away even if the change was overtaken.
                        workspace.undo_chat_change(&change);
                        true
                    });
                    if !was_visible && shell.mode == Mode::Work && shell.place == left_for {
                        shell.open_conversation(id, window, cx);
                    }
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    pub(super) fn open_edit_channel(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.workspace.read(cx).channel_settings(id) else {
            return;
        };
        let workspace = self.workspace.clone();
        let form = cx.new(|cx| EditChannel::new(workspace, id, settings, window, cx));
        let (field, shell) = (form.clone(), cx.weak_entity());
        Form {
            title: text("channel.edit_title"),
            confirm: "channel.save",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let Some(settings) = form.update(cx, |form, cx| form.settings(window, cx)) else {
                    return false;
                };
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.edit_channel(id, &settings, cx));
                true
            }),
        }
        .open(window, cx);
    }

    fn edit_channel(
        &mut self,
        id: ConversationId,
        settings: &ChannelSettings,
        cx: &mut Context<Self>,
    ) {
        // The form accepts only names that are free.
        self.change_chat(cx, |data| data.edit_channel(id, settings).ok().flatten());
    }

    /// Asks who joins a conversation. A chat between two people stays as it is,
    /// and a group starts next to it.
    fn open_add_people(&mut self, id: ConversationId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.workspace.read(cx).conversation(id) else {
            return;
        };
        let direct = match chat.kind {
            ConversationKind::Direct(member) => Some(member),
            _ => None,
        };
        let (title, confirm) = if direct.is_some() {
            ("channel.group_with", "channel.start_chat")
        } else {
            ("channel.add_to", "channel.add")
        };
        let title = text_with(title, "name", &chat.title());
        let there = direct.map_or_else(|| chat.members.clone(), |member| vec![member]);
        let people = cx.new(|cx| {
            let workspace = self.workspace.clone();
            PeoplePicker::new(workspace, there, "channel.find_people", window, cx)
        });
        Self::open_people(people, title, confirm, window, cx, {
            move |shell, people, window, cx| {
                let Some(member) = direct else {
                    shell.change_chat(cx, |data| data.add_people(id, people));
                    return;
                };
                let mut all = vec![member];
                all.extend(people);
                if let Some(group) = shell.start_chat(&all, cx) {
                    Self::visit_after_dialog(group, window, cx);
                }
            }
        });
    }

    fn remove_person(
        &mut self,
        id: ConversationId,
        member: MemberId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.workspace.read(cx).member(member);
        let name = name.map_or_default(|member| member.name.to_string());
        if let Some(change) = self.change_chat(cx, |data| data.remove_person(id, member)) {
            let words = move || text_with("channel.removed_note", "name", &name);
            self.offer_chat_undo(change, "undo-remove", words, window, cx);
            // The row that had the keyboard is gone.
            self.panel_focus.focus(window, cx);
        }
    }

    /// Leaves a channel or a group. An open channel stays on screen and can be
    /// joined again. Anything else is out of reach from now on.
    pub(super) fn leave_chat(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(change) = self.change_chat(cx, |data| data.leave_chat(id)) else {
            return;
        };
        let data = self.workspace.read(cx);
        let Some(chat) = data.conversation(id) else {
            return;
        };
        let words = if chat.is_channel() {
            "channel.left"
        } else {
            "channel.left_group"
        };
        if data.can_see(chat) {
            self.uncover(window, cx);
        } else {
            self.turn_from(id, window, cx);
        }
        self.offer_chat_undo(change, "undo-leave", move || text(words), window, cx);
    }

    /// Goes elsewhere because a conversation is out of reach, and forgets that
    /// it was visited.
    pub(super) fn turn_from(
        &mut self,
        id: ConversationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trim_history(cx);
        self.drop_beside(id, cx);
        if self.subject == Some(Subject::Conversation(id)) {
            // A window of its own only says so, and shows it again after undo.
            self.panel = None;
            self.is_panel_open = false;
            self.focus.focus(window, cx);
            return;
        }
        if self.place != Place::Conversation(id) {
            self.drop_strays(window, cx);
            self.focus_main(window, cx);
            return;
        }
        self.leave_page(window, cx);
    }

    /// Goes to the conversation that was open last, because what is on screen
    /// is out of reach.
    pub(super) fn leave_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut visited = self.visited.iter().copied();
        let next = visited.find(|place| matches!(place, Place::Conversation(_)));
        let next = next.or_else(|| {
            self.listed(cx)
                .next()
                .map(|chat| Place::Conversation(chat.id))
        });
        let next = next.unwrap_or(Place::Channels);
        // Back must not lead to the page that is on screen anyway.
        for places in [&mut self.back, &mut self.forward] {
            while places.last() == Some(&next) {
                places.pop();
            }
        }
        self.arrive(next, window, cx);
    }
}
