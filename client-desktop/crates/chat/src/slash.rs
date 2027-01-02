//! What a message that starts with a `/` asks for.

use std::ops::Range;

use gpui_kit::{SharedString, assets::IconName as AppIcon};
use inupm_domain::{Capability, Connection, ConversationId, Permission, Workspace};
use inupm_ui::{Locale, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashCommand {
    Task,
    Remind,
    Approval,
    Meeting,
    Call,
    Status,
    Mute,
    Invite,
    Later,
}

impl SlashCommand {
    pub const ALL: [Self; 9] = [
        Self::Task,
        Self::Remind,
        Self::Approval,
        Self::Meeting,
        Self::Call,
        Self::Status,
        Self::Mute,
        Self::Invite,
        Self::Later,
    ];

    /// How it is written, in Indonesian and in English. Both always work.
    pub const fn names(self) -> [&'static str; 2] {
        match self {
            Self::Task => ["tugas", "task"],
            Self::Remind => ["ingatkan", "remind"],
            Self::Approval => ["persetujuan", "approval"],
            Self::Meeting => ["rapat", "meeting"],
            Self::Call => ["panggil", "call"],
            Self::Status => ["status", "status"],
            Self::Mute => ["bisukan", "mute"],
            Self::Invite => ["undang", "invite"],
            Self::Later => ["kirimnanti", "sendlater"],
        }
    }

    /// Its name in the language of the interface.
    pub fn name(self) -> &'static str {
        self.names()[usize::from(Locale::current() == Locale::English)]
    }

    pub fn hint(self) -> SharedString {
        text(match self {
            Self::Task => "slash.task",
            Self::Remind => "slash.remind",
            Self::Approval => "slash.approval",
            Self::Meeting => "slash.meeting",
            Self::Call => "slash.call",
            Self::Status => "slash.status",
            Self::Mute => "slash.mute",
            Self::Invite => "slash.invite",
            Self::Later => "slash.later",
        })
    }

    pub(crate) const fn icon(self) -> AppIcon {
        match self {
            Self::Task => AppIcon::ListTodo,
            Self::Remind => AppIcon::Bell,
            Self::Approval => AppIcon::Stamp,
            Self::Meeting => AppIcon::CalendarPlus,
            Self::Call => AppIcon::Phone,
            Self::Status => AppIcon::UserRound,
            Self::Mute => AppIcon::BellOff,
            Self::Invite => AppIcon::UserPlus,
            Self::Later => AppIcon::Clock,
        }
    }

    /// Whether the workspace knows what it is about at all.
    pub fn is_known(self, data: &Workspace) -> bool {
        data.offers(match self {
            Self::Task | Self::Remind => Capability::Tasks,
            Self::Approval => Capability::Approvals,
            Self::Meeting => Capability::Meetings,
            Self::Call => Capability::Calls,
            Self::Status => Capability::Presence,
            Self::Later => Capability::ScheduledMessages,
            Self::Mute | Self::Invite => return true,
        })
    }

    /// Whether it can do anything in a conversation.
    pub fn is_offered(self, chat: ConversationId, data: &Workspace) -> bool {
        let is_possible = match self {
            Self::Task | Self::Remind => {
                let mut projects = data.projects().into_iter();
                projects.any(|project| data.can_work_in(project.id))
            }
            Self::Meeting => data.can_plan(chat),
            // The name of someone may follow, wherever this is.
            Self::Call => data.connection() == Connection::Online,
            Self::Invite => {
                data.may(Permission::InvitePeople)
                    || data
                        .conversation(chat)
                        .is_some_and(|chat| data.can_add_people(chat))
            }
            Self::Approval | Self::Status | Self::Mute | Self::Later => true,
        };
        is_possible && self.is_known(data)
    }

    pub(crate) fn fits(self, letters: &str) -> bool {
        let letters = letters.to_lowercase();
        self.names().iter().any(|name| name.starts_with(&letters))
    }

    pub(crate) fn is_called(self, word: &str) -> bool {
        self.names().contains(&&*word.to_lowercase())
    }
}

/// A command as someone typed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    /// What follows the `/`.
    pub word: String,
    /// `None` if nothing is called like that.
    pub command: Option<SlashCommand>,
    /// The words after it.
    pub rest: String,
}

/// Reads a command. A path such as `/usr/bin` is a message like any other.
pub fn parse(draft: &str) -> Option<Typed> {
    let after = draft.trim().strip_prefix('/')?;
    let end = after.find(char::is_whitespace).unwrap_or(after.len());
    let (word, rest) = after.split_at(end);
    if word.is_empty() || !word.chars().all(char::is_alphanumeric) {
        return None;
    }
    let mut all = SlashCommand::ALL.into_iter();
    Some(Typed {
        word: word.to_owned(),
        command: all.find(|command| command.is_called(word)),
        rest: rest.trim().to_owned(),
    })
}

/// The `/` that starts a text and the letters up to the caret.
pub(crate) fn typed(draft: &str, caret: usize) -> Option<Range<usize>> {
    let letters = draft.get(..caret)?.strip_prefix('/')?;
    letters
        .chars()
        .all(char::is_alphanumeric)
        .then_some(0..caret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_call_the_same_command() {
        for command in SlashCommand::ALL {
            for name in command.names() {
                let typed = parse(&format!("/{name} beli lakban ")).expect("a command");
                assert_eq!(typed.command, Some(command));
                assert_eq!(typed.rest, "beli lakban");
            }
        }
        let alone = parse(" /TUGAS").expect("a command");
        assert_eq!(
            (alone.command, &*alone.rest),
            (Some(SlashCommand::Task), "")
        );
    }

    #[test]
    fn an_unknown_word_is_no_command_and_a_path_is_a_message() {
        let typed = parse("/tugasku beli").expect("a word");
        assert_eq!((typed.command, &*typed.word), (None, "tugasku"));
        for text in ["/usr/bin", "/", "/ tugas", "9/10", "Halo /tugas", "/3,5"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn no_name_is_the_start_of_another_command() {
        for command in SlashCommand::ALL {
            for name in command.names() {
                let fit = SlashCommand::ALL.into_iter().filter(|it| it.fits(name));
                assert_eq!(fit.collect::<Vec<_>>(), [command], "{name}");
            }
        }
    }

    #[test]
    fn only_the_first_word_asks_for_the_list() {
        assert_eq!(typed("/tu", 3), Some(0..3));
        assert_eq!(typed("/", 1), Some(0..1));
        assert_eq!(typed("/tugas beli", 9), None);
        assert_eq!(typed("a /tu", 5), None);
        assert_eq!(typed("/usr/", 5), None);
    }
}
