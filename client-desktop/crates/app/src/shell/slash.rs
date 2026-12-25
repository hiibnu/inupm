//! What the commands of the composer do. Each hands its words to a part of the
//! application that is there anyway.

use gpui_kit::{Context, SharedString, Window, component::WindowExt};
use inupm_chat::{SlashCommand, parse_command};
use inupm_domain::{
    Access, ConversationId, DraftPlace, Due, MemberId, Permission, SendPlace, Status, Workspace,
};
use inupm_settings::Section;
use inupm_ui::{Hearing, notice, text, text_with, undo_button};

use super::{Shell, managing::DetailsAction};
use crate::{approvals::Origin, members::open_invite};

/// Identify the notifications that offer undo.
struct StatusSet;
struct Muted;

/// A command whose form is open. Its words stay in the draft until the form is
/// confirmed, so nobody loses them.
pub(super) struct Running {
    place: DraftPlace,
    draft: SharedString,
}

impl Shell {
    pub(super) fn run_slash(
        &mut self,
        place: SendPlace,
        command: SlashCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = place.chat;
        let data = self.workspace.read(cx);
        let Some(draft) = data.draft(place.draft_place()) else {
            return;
        };
        let draft = SharedString::from(&draft.text);
        let words = parse_command(&draft).map_or_default(|typed| typed.rest);
        if !command.is_offered(chat, data) {
            say(text("slash.not_here"), window, cx);
            return;
        }
        match command {
            SlashCommand::Task | SlashCommand::Remind => {
                let words = on_one_line(&words);
                let is_reminder = command == SlashCommand::Remind;
                self.start_task(chat, words, is_reminder, window, cx);
            }
            SlashCommand::Approval => {
                let origin = Origin {
                    title: on_one_line(&words),
                    task: None,
                    chat: Some((chat, place.parent)),
                };
                self.ask_approval(origin, window, cx);
            }
            SlashCommand::Meeting => {
                self.plan_meeting_called(chat, &on_one_line(&words), window, cx);
            }
            SlashCommand::Call => return self.call_by_name(place, &words, window, cx),
            SlashCommand::Status => {
                return self.say_status(place, &on_one_line(&words), window, cx);
            }
            SlashCommand::Mute => return self.toggle_muted(place, &words, window, cx),
            SlashCommand::Invite => {
                let data = self.workspace.read(cx);
                let has_address = words.contains('@');
                if has_address && !data.may(Permission::InvitePeople) {
                    say(text("member.not_allowed"), window, cx);
                    return;
                }
                if has_address {
                    let shell = cx.weak_entity();
                    let done = move |cx: &mut gpui_kit::App| {
                        // An error means the window closed.
                        _ = shell.update(cx, Self::finish_command);
                    };
                    let emails = Some(words.into());
                    let access = Access::Member;
                    let workspace = self.workspace.clone();
                    open_invite(&workspace, (access, Some(chat)), emails, done, window, cx);
                } else {
                    self.follow_details(chat, DetailsAction::AddPeople, window, cx);
                    // Whoever is chosen there has nothing to do with the words.
                    self.leave_words(place, &words, cx);
                    return;
                }
            }
            // With words the composer sends them on by itself.
            SlashCommand::Later => {
                say(text("slash.no_message"), window, cx);
                return;
            }
        }
        self.manage.running = Some(Running {
            place: place.draft_place(),
            draft,
        });
    }

    /// Forgets the command, because another form opens.
    pub(super) fn drop_command(&mut self) {
        self.manage.running = None;
    }

    /// Its form was confirmed, so the words have found their place.
    pub(super) fn finish_command(&mut self, cx: &mut Context<Self>) {
        let Some(running) = self.manage.running.take() else {
            return;
        };
        self.mark(cx, |data| {
            let draft = data.draft(running.place);
            draft.is_some_and(|draft| *draft.text == *running.draft)
                && data.set_draft(running.place, "")
        });
    }

    /// Takes the command away and leaves the words that it had no use for.
    fn leave_words(&self, place: SendPlace, words: &str, cx: &mut Context<Self>) {
        self.workspace.update(cx, |data, cx| {
            data.set_draft(place.draft_place(), words);
            cx.notify();
        });
    }

    fn start_task(
        &mut self,
        chat: ConversationId,
        title: String,
        is_reminder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut draft) = self.blank_draft(window, cx) else {
            return;
        };
        let data = self.workspace.read(cx);
        let project = data.channel_project(chat);
        let project = project.or_else(|| data.recent_project(chat));
        draft.project = project.unwrap_or(draft.project);
        draft.title = title;
        if is_reminder {
            draft.due = Some(Due::at(data.now().next_mornings().0));
        }
        self.open_new_task(draft, None, window, cx);
    }

    /// Calls here, or the person whose name follows.
    fn call_by_name(
        &mut self,
        place: SendPlace,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if name.is_empty() {
            if !self.workspace.read(cx).can_call(place.chat) {
                say(text("slash.not_here"), window, cx);
                return;
            }
            self.leave_words(place, "", cx);
            self.call_in(place.chat, window, cx);
            return;
        }
        match person_called(name, self.workspace.read(cx)) {
            Some(member) => {
                self.leave_words(place, "", cx);
                self.call_person(member, window, cx);
            }
            None => say(text_with("slash.nobody", "name", name), window, cx),
        }
    }

    /// Says what the current member is doing. Without words the settings ask.
    fn say_status(
        &mut self,
        place: SendPlace,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_words(place, "", cx);
        if words.is_empty() {
            self.open_settings(Some(Section::Status), window, cx);
            return;
        }
        let before = self.workspace.update(cx, |data, cx| {
            let before = data.status(data.me()).cloned();
            data.set_my_status(words, None);
            cx.notify();
            before
        });
        let (words, workspace) = (words.to_owned(), self.workspace.clone());
        let undo = notice(move || text_with("slash.status_set", "status", &words))
            .id1::<StatusSet>("status-set")
            .action(undo_button("undo-status", move |_, cx| {
                let before = before.clone();
                workspace.update(cx, |data, cx| {
                    let Status { text, until } = before.unwrap_or_else(|| Status {
                        text: "".into(),
                        until: None,
                    });
                    data.set_my_status(&text, until);
                    cx.notify();
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }

    /// Mutes the conversation, or lets it tell everything again.
    fn toggle_muted(
        &mut self,
        place: SendPlace,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = place.chat;
        let Some(chat) = self.workspace.read(cx).conversation(id) else {
            return;
        };
        let (is_muted, name) = (chat.is_muted(), chat.title().clone());
        let before = match chat.muted_until() {
            Some(until) => Hearing::MutedUntil(until),
            None => Hearing::Level(chat.attention()),
        };
        self.leave_words(place, words, cx);
        self.mark(cx, |data| {
            data.set_muted(id, !is_muted);
            true
        });
        let key = if is_muted {
            "slash.heard"
        } else {
            "slash.muted"
        };
        let workspace = self.workspace.clone();
        let undo = notice(move || text_with(key, "place", &name))
            .id1::<Muted>(("muted", id.0))
            .action(undo_button("undo-mute", move |_, cx| {
                workspace.update(cx, |data, cx| {
                    before.apply(id, data);
                    cx.notify();
                });
            }))
            .autohide(true);
        window.push_notification(undo, cx);
    }
}

/// Titles and statuses have no second line.
fn on_one_line(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The only colleague whose name has a word that begins like this.
fn person_called(typed: &str, data: &Workspace) -> Option<MemberId> {
    let typed = typed.trim_start_matches('@').to_lowercase();
    let others = || {
        let all = data.members().iter();
        all.filter(|member| member.id != data.me())
    };
    if let Some(known) = others().find(|member| member.name.to_lowercase() == typed) {
        return Some(known.id);
    }
    let mut fit = others().filter(|member| {
        let name = member.name.to_lowercase();
        let mention = data.mention_name(member).to_lowercase();
        mention == typed || name.starts_with(&typed)
    });
    let first = fit.next()?;
    fit.next().is_none().then_some(first.id)
}

fn say(words: SharedString, window: &mut Window, cx: &mut Context<Shell>) {
    let sorry = notice(move || words.clone()).autohide(true);
    window.push_notification(sorry, cx);
}
