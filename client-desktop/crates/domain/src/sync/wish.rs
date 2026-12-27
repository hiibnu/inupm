//! What only a server may decide: who someone is there, and what the workspace
//! is called. It is not found by comparing, because the screen does not show it
//! before the server said yes.

use inupm_protocol::{self as wire, Command};

use super::Replica;
use crate::{Access, MemberId, Permission, Workspace, WorkspaceDraft, WorkspaceProblem};

#[derive(Clone, Debug, Default)]
pub(crate) struct Wishes {
    /// Not in the queue of the copy yet.
    new: Vec<Command>,
    /// About whom something in the queue is.
    asked: Vec<MemberId>,
}

impl Wishes {
    pub fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.new)
    }

    /// Returns whether it is about others than before.
    pub fn note(&mut self, asked: impl Iterator<Item = MemberId>) -> bool {
        let asked: Vec<_> = asked.collect();
        let is_other = self.asked != asked;
        self.asked = asked;
        is_other
    }
}

/// Whose standing a command decides about.
pub(super) fn member_of(command: &Command) -> Option<MemberId> {
    match command {
        Command::SetAccess { member, .. }
        | Command::DeactivateMember { member }
        | Command::RestoreMember { member } => Some((*member).into()),
        _ => None,
    }
}

pub(crate) fn set_access(id: MemberId, to: Access, only_if: Option<Access>) -> Option<Command> {
    Some(Command::SetAccess {
        member: id.on_wire()?,
        to: to.into(),
        only_if: only_if.map(wire::Access::from),
    })
}

impl Replica {
    /// Says how much of the inbox someone had in front of them, which only the
    /// copy knows.
    pub(super) fn fill_wishes(&self, wishes: Vec<Command>, commands: &[Command]) -> Vec<Command> {
        let fill = |mut wish| {
            match &mut wish {
                Command::ReadInbox { up_to, .. }
                | Command::MarkInbox { up_to, .. }
                | Command::ClearInbox { up_to, .. }
                | Command::PutOff { up_to, .. } => *up_to = self.cursor,
                Command::MarkRead { conversation, seen } => {
                    let is_same = |it: &Command| {
                        matches!(it, Command::MarkRead { conversation: other, .. }
                            if other == conversation)
                    };
                    let chat = self.view.chats.get(&(*conversation).into());
                    // Whoever reads an older part did not see the end.
                    let chat = chat.filter(|it| it.timeline.island.is_none())?;
                    if commands.iter().any(is_same) {
                        return None;
                    }
                    *seen = wire::Position(chat.last_line()?);
                }
                _ => {}
            }
            Some(wish)
        };
        wishes.into_iter().filter_map(fill).collect()
    }
}

impl Workspace {
    /// Asks the server for something. False where nothing would carry it there.
    pub(crate) fn wish(&mut self, command: Command) -> bool {
        let has_way = self.link.is_some();
        if has_way {
            self.wishes.new.push(command);
        }
        has_way
    }

    /// Whether something may change here: at once where this computer decides,
    /// and elsewhere only together with asking the server.
    pub(crate) fn decides(&mut self, command: impl FnOnce() -> Command) -> bool {
        !self.is_on_server() || self.wish(command())
    }

    /// Whether the server was asked about someone and did not answer yet.
    pub fn waits_for(&self, id: MemberId) -> bool {
        let mut new = self.wishes.new.iter().filter_map(member_of);
        self.wishes.asked.contains(&id) || new.any(|it| it == id)
    }

    /// Only a server lets a workspace change its name so far.
    pub fn can_rename(&self) -> bool {
        self.is_on_server()
            && self.offers(wire::Capability::WorkspaceName)
            && matches!(self.access(), Access::Owner | Access::Admin)
    }

    pub fn rename(&mut self, name: &str) -> Result<(), WorkspaceProblem> {
        let draft = WorkspaceDraft {
            name: name.into(),
            ..WorkspaceDraft::default()
        };
        let name = draft.check_name()?;
        if self.can_rename()
            && *self.name != *name
            && self.wish(Command::RenameWorkspace { name: name.clone() })
        {
            self.name = name.into();
        }
        Ok(())
    }

    /// Whether the current member may do anything at all about invitations.
    pub fn invites_on_server(&self) -> bool {
        self.is_on_server() && self.may(Permission::InvitePeople)
    }
}
