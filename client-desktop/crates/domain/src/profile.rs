//! What the current member says about themselves.

use inupm_protocol::{self as wire, Capability, Command, ProfileField, limits};

use crate::{
    Contact, Look, Member, MemberId, Moment, Presence, Status, Workspace,
    sync::convert::{availability, wire_contact, wire_look},
};

impl Workspace {
    /// Whether something about the current member may change now. On a server
    /// it is asked for, if that knows such a thing.
    pub(crate) fn tells(&mut self, needs: Capability, to: ProfileField) -> bool {
        self.offers(needs) && self.decides(|| Command::ChangeProfile { to })
    }

    pub(crate) fn edit_me(&mut self, edit: impl FnOnce(&mut Member)) {
        if let Some(&ix) = self.member_ix.get(&self.me) {
            edit(&mut self.members[ix]);
        }
    }

    pub fn set_my_presence(&mut self, presence: Presence) {
        let is_other = self
            .member(self.me)
            .is_some_and(|it| it.presence != presence);
        let Some(value) = availability(presence).filter(|_| is_other) else {
            // Only this computer alone can say that someone is away.
            if !self.is_on_server() {
                self.edit_me(|me| me.presence = presence);
            }
            return;
        };
        if self.tells(Capability::Presence, ProfileField::Availability { value }) {
            self.edit_me(|me| me.presence = presence);
        }
    }

    pub fn set_my_look(&mut self, look: Look) {
        let is_other = self.member(self.me).is_some_and(|it| it.look != look);
        let value = wire_look(look);
        if is_other && self.tells(Capability::Look, ProfileField::Look { value }) {
            self.edit_me(|me| me.look = look);
        }
    }

    /// Everyone needs a name, so an empty one changes nothing, and neither does
    /// one that is too long.
    pub fn set_my_name(&mut self, name: &str) -> bool {
        let Ok(name) = Member::check_name(name) else {
            return false;
        };
        let is_other = self.member(self.me).is_some_and(|it| *it.name != name);
        let to = ProfileField::Name {
            value: name.clone(),
        };
        if is_other && self.decides(|| Command::ChangeProfile { to }) {
            self.edit_me(|me| me.name = name.into());
        }
        true
    }

    pub fn set_my_role(&mut self, role: &str) {
        let role = role.trim();
        let is_other = self.member(self.me).is_some_and(|it| *it.role != *role);
        let to = ProfileField::Job { value: role.into() };
        if is_other && self.decides(|| Command::ChangeProfile { to }) {
            self.edit_me(|me| me.role = role.into());
        }
    }

    /// Changes how others reach the current member.
    pub fn set_my_contact(&mut self, edit: impl FnOnce(&mut Contact)) {
        let Some(known) = self.member(self.me).map(|me| me.contact.clone()) else {
            return;
        };
        let mut contact = known.clone();
        edit(&mut contact);
        if self.is_on_server() {
            let texts = [&mut contact.team, &mut contact.phone, &mut contact.email];
            for text in texts {
                *text = limits::clean_title(text).as_str().into();
                if !limits::fits(text, limits::CONTACT) {
                    return;
                }
            }
        }
        let value = wire_contact(&contact);
        if contact != known && self.tells(Capability::Contact, ProfileField::Contact { value }) {
            self.edit_me(|me| me.contact = contact);
        }
    }

    /// Tells others what the current member is doing. Without a text the status
    /// goes away.
    pub fn set_my_status(&mut self, text: &str, until: Option<Moment>) {
        let text = text.trim();
        let text = if self.is_on_server() {
            let text = limits::clean_title(text);
            text.chars().take(limits::STATUS).collect()
        } else {
            text.to_owned()
        };
        let status = (!text.is_empty()).then(|| Status {
            text: text.as_str().into(),
            until,
        });
        let is_other = self.member(self.me).is_some_and(|me| me.status != status);
        let value = status.as_ref().map(|status| wire::Status {
            text: status.text.to_string(),
            until: status.until.map(|until| until.real(self.utc_offset)),
        });
        if is_other && self.tells(Capability::Presence, ProfileField::Status { value }) {
            self.edit_me(|me| me.status = status);
        }
    }

    /// What someone says they are doing, unless its time has passed.
    pub fn status(&self, id: MemberId) -> Option<&Status> {
        let status = self.member(id)?.status.as_ref()?;
        (!status.is_over(self.now())).then_some(status)
    }
}
