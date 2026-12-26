//! Asking people from outside to join, by email or with a link. Nothing is sent
//! in this mock, so an invitation waits until someone withdraws it.

use crate::codec::stored;
use std::sync::Arc;

use inupm_protocol::limits::clean_email;

use crate::{Access, AuditKind, ConversationId, InviteId, MemberId, Moment, Permission, Workspace};

/// At once, so a pasted list stays readable.
const MOST: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub id: InviteId,
    pub email: Arc<str>,
    pub access: Access,
    /// The channel that a guest will see.
    pub chat: Option<ConversationId>,
    pub by: MemberId,
    /// When it was sent last.
    pub at: Moment,
    is_withdrawn: bool,
    /// Whether someone accepted it or turned it down.
    is_answered: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InviteDraft {
    /// Addresses with anything between them that is no part of one.
    pub emails: String,
    pub access: Access,
    pub chat: Option<ConversationId>,
}

/// The first thing that keeps an invitation from being sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InviteProblem {
    Missing,
    TooMany,
    /// This is no address.
    Wrong(String),
    /// Someone with this address works here, or did.
    Member(String),
    Waiting(String),
    /// A guest needs a channel.
    NoChannel,
    NotAllowed,
}

/// Lets everyone in who has it, as an ordinary member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteLink {
    pub is_on: bool,
    /// Counts how often it was renewed. An older link no longer works.
    turn: u64,
}

impl Default for InviteLink {
    fn default() -> Self {
        Self {
            is_on: true,
            turn: 1,
        }
    }
}

/// The addresses in a text, each once and in lower case. Names count as wrong
/// addresses, unless the text is a list like `Rina <rina@contoh.id>`.
fn read_emails(text: &str) -> Vec<String> {
    let mut emails: Vec<String> = Vec::new();
    let has_names = text.contains('<');
    let parts = text.split(|it: char| it.is_whitespace() || matches!(it, ',' | ';' | '<' | '>'));
    for part in parts.filter(|it| !it.is_empty() && (!has_names || it.contains('@'))) {
        let email = part.to_lowercase();
        if !emails.contains(&email) {
            emails.push(email);
        }
    }
    emails
}

/// Whether a text looks like an address. Only sending something proves it.
pub(crate) fn is_email(text: &str) -> bool {
    let Some((name, host)) = text.split_once('@') else {
        return false;
    };
    let is_plain = |it: char| it.is_alphanumeric() || matches!(it, '.' | '-' | '_' | '+');
    let mut labels = host.split('.');
    !name.is_empty()
        && name.chars().all(is_plain)
        && host.contains('.')
        && labels.all(|it| !it.is_empty() && it.chars().all(|it| it.is_alphanumeric() || it == '-'))
}

impl InviteDraft {
    /// Checks everything that can be told without the server that sends them.
    pub fn check_addresses(&self) -> Result<Vec<String>, InviteProblem> {
        let emails = read_emails(&self.emails);
        if emails.is_empty() {
            return Err(InviteProblem::Missing);
        }
        if emails.len() > MOST {
            return Err(InviteProblem::TooMany);
        }
        let clean = |email: String| clean_email(&email).ok_or(InviteProblem::Wrong(email));
        let emails = emails.into_iter().map(clean).collect::<Result<_, _>>()?;
        if self.access == Access::Guest && self.chat.is_none() {
            return Err(InviteProblem::NoChannel);
        }
        Ok(emails)
    }
}

impl Workspace {
    /// Those that wait for an answer, the newest first.
    pub fn invites(&self) -> impl Iterator<Item = &Invite> {
        let invites = self.invites.iter().rev();
        invites.filter(|invite| !invite.is_withdrawn && !invite.is_answered)
    }

    pub(crate) fn end_invite(&mut self, id: InviteId) {
        if let Some(invite) = self.invites.iter_mut().find(|it| it.id == id) {
            invite.is_answered = true;
        }
    }

    /// Checks the addresses that someone typed.
    pub fn check_invite(&self, draft: &InviteDraft) -> Result<Vec<String>, InviteProblem> {
        let emails = read_emails(&draft.emails);
        if !self.may(Permission::InvitePeople) || draft.access == Access::Owner {
            return Err(InviteProblem::NotAllowed);
        }
        if emails.is_empty() {
            return Err(InviteProblem::Missing);
        }
        if emails.len() > MOST {
            return Err(InviteProblem::TooMany);
        }
        for email in &emails {
            if !is_email(email) {
                return Err(InviteProblem::Wrong(email.clone()));
            }
            if self.is_known_address(email) {
                return Err(InviteProblem::Member(email.clone()));
            }
            if self.invites().any(|it| *it.email == **email) {
                return Err(InviteProblem::Waiting(email.clone()));
            }
        }
        let chat = draft.chat.filter(|chat| self.can_write(*chat));
        if draft.access == Access::Guest && chat.is_none() {
            return Err(InviteProblem::NoChannel);
        }
        Ok(emails)
    }

    /// Whether someone who works here, or did, has an address.
    fn is_known_address(&self, email: &str) -> bool {
        let mut people = self.members.iter().chain(&self.former_members);
        *self.owner == *email || people.any(|it| it.contact.email.to_lowercase() == email)
    }

    pub fn invite(&mut self, draft: &InviteDraft) -> Result<Vec<InviteId>, InviteProblem> {
        let emails = self.check_invite(draft)?;
        let mut ids = Vec::with_capacity(emails.len());
        for email in emails {
            let (id, email) = (InviteId(self.next_keep()), Arc::<str>::from(email));
            self.invites.push(Invite {
                id,
                email: email.clone(),
                access: draft.access,
                chat: draft.chat.filter(|_| draft.access == Access::Guest),
                by: self.me,
                at: self.now(),
                is_withdrawn: false,
                is_answered: false,
            });
            self.note_audit(AuditKind::Invited(email, draft.access));
            ids.push(id);
        }
        Ok(ids)
    }

    /// Withdraws an invitation, or lets it count again. That fails while the
    /// same address has another one, or once whoever has it works here.
    pub fn set_invite_withdrawn(&mut self, id: InviteId, is_withdrawn: bool) -> bool {
        let Some(ix) = self.invites.iter().position(|it| it.id == id) else {
            return false;
        };
        let (email, access) = (self.invites[ix].email.clone(), self.invites[ix].access);
        let is_waiting = self.invites().any(|it| it.email == email);
        let is_known = self.is_known_address(&email);
        if self.invites[ix].is_withdrawn == is_withdrawn
            || self.invites[ix].is_answered
            || !is_withdrawn && (is_waiting || is_known)
            || !self.may(Permission::InvitePeople)
        {
            return false;
        }
        self.invites[ix].is_withdrawn = is_withdrawn;
        self.note_audit(if is_withdrawn {
            AuditKind::InviteWithdrawn(email)
        } else {
            AuditKind::Invited(email, access)
        });
        true
    }

    /// Sends a waiting invitation once more.
    pub fn send_invite_again(&mut self, id: InviteId) -> bool {
        let now = self.now();
        let is_allowed = self.may(Permission::InvitePeople);
        let invite = self.invites.iter_mut().find(|it| it.id == id);
        let invite = invite.filter(|it| is_allowed && !it.is_withdrawn && !it.is_answered);
        invite.is_some_and(|invite| {
            invite.at = now;
            true
        })
    }

    pub fn invite_link(&self) -> &InviteLink {
        &self.invite_link
    }

    /// The address behind the link. Its host belongs to nobody.
    pub fn invite_address(&self) -> String {
        const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz023456789";
        let mut seed = (self.id.0 + 1)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(self.invite_link.turn.wrapping_mul(0xbf58_476d_1ce4_e5b9));
        let code: String = (0..10)
            .map(|_| {
                seed = seed.rotate_left(13).wrapping_mul(0x94d0_49bb_1331_11eb);
                char::from(LETTERS[(seed >> 59) as usize])
            })
            .collect();
        let slug = crate::channel_name(&self.name);
        format!("https://inupm.example/{slug}/gabung/{code}")
    }

    pub fn set_invite_link(&mut self, is_on: bool) -> bool {
        let is_changed = self.may(Permission::InvitePeople) && self.invite_link.is_on != is_on;
        if is_changed {
            self.invite_link.is_on = is_on;
            self.note_audit(AuditKind::Link(is_on));
        }
        is_changed
    }

    /// Replaces the link, so the one that people have no longer works. Returns
    /// what [`Self::restore_invite_link`] needs.
    pub fn renew_invite_link(&mut self) -> Option<InviteLink> {
        if !self.may(Permission::InvitePeople) {
            return None;
        }
        let next = InviteLink {
            is_on: true,
            turn: self.invite_link.turn + 1,
        };
        self.note_audit(AuditKind::LinkRenewed);
        Some(std::mem::replace(&mut self.invite_link, next))
    }

    pub fn restore_invite_link(&mut self, before: InviteLink) -> bool {
        let is_changed = self.invite_link != before;
        if is_changed {
            self.invite_link = before;
            self.note_audit(AuditKind::LinkRenewed);
        }
        is_changed
    }
}

stored! {
    struct Invite { id, email, access, chat, by, at, is_withdrawn, is_answered }
    struct InviteLink { is_on, turn }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    fn draft(emails: &str) -> InviteDraft {
        InviteDraft {
            emails: emails.into(),
            ..InviteDraft::default()
        }
    }

    #[test]
    fn addresses_are_told_from_other_words() {
        for good in ["rina@contoh.co.id", "a.b+c@x-y.id"] {
            assert!(is_email(good), "{good}");
        }
        for bad in [
            "rina",
            "rina@",
            "@contoh.id",
            "rina@contoh",
            "a b@c.id",
            "a@b..id",
        ] {
            assert!(!is_email(bad), "{bad}");
        }
        let list = "Rina <RINA@contoh.id>, tomi@contoh.id;\nrina@contoh.id";
        let emails = read_emails(list);
        assert_eq!(emails, ["rina@contoh.id", "tomi@contoh.id"]);
        assert_eq!(read_emails("rina, tomi"), ["rina", "tomi"]);
    }

    #[test]
    fn an_invitation_waits_until_it_is_withdrawn() {
        let mut data = mock::workspace();
        let before = data.invites().count();
        let ids = data.invite(&draft("rina@contoh.id tomi@contoh.id"));
        let ids = ids.expect("two addresses");
        assert_eq!(data.invites().count(), before + 2);
        assert_eq!(
            data.invite(&draft("Tomi@contoh.id")),
            Err(InviteProblem::Waiting("tomi@contoh.id".into()))
        );
        assert!(data.set_invite_withdrawn(ids[1], true));
        assert!(!data.set_invite_withdrawn(ids[1], true));
        assert!(!data.send_invite_again(ids[1]) && data.send_invite_again(ids[0]));
        // A newer invitation to the same address stands in the way.
        data.invite(&draft("tomi@contoh.id")).expect("free again");
        assert!(!data.set_invite_withdrawn(ids[1], false));
        assert_eq!(data.invites().count(), before + 2);
    }

    #[test]
    fn an_invitation_has_to_make_sense() {
        let mut data = mock::workspace();
        let known = data
            .member(MemberId(2))
            .expect("Rani")
            .contact
            .email
            .clone();
        for (typed, problem) in [
            ("  ", InviteProblem::Missing),
            ("rina", InviteProblem::Wrong("rina".into())),
            (&*known, InviteProblem::Member(known.to_lowercase())),
        ] {
            assert_eq!(data.check_invite(&draft(typed)), Err(problem));
        }
        let mut guest = InviteDraft {
            access: Access::Guest,
            ..draft("tamu@contoh.id")
        };
        assert_eq!(data.check_invite(&guest), Err(InviteProblem::NoChannel));
        guest.chat = Some(ConversationId(1));
        assert!(data.invite(&guest).is_ok());
        let owner = InviteDraft {
            access: Access::Owner,
            ..draft("bos@contoh.id")
        };
        assert_eq!(data.check_invite(&owner), Err(InviteProblem::NotAllowed));
    }

    #[test]
    fn a_renewed_link_can_go_back() {
        let mut data = mock::workspace();
        let first = data.invite_address();
        assert_eq!(first, data.invite_address());
        assert!(data.set_invite_link(false) && !data.set_invite_link(false));
        let before = data.renew_invite_link().expect("an owner");
        assert!(data.invite_link().is_on && data.invite_address() != first);
        assert!(data.restore_invite_link(before));
        assert_eq!(data.invite_address(), first);
        assert!(!data.invite_link().is_on);
    }
}
