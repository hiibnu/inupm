use crate::codec::stored;
use std::sync::Arc;

use crate::{Access, MemberId, Moment, Picture};

/// What a person has chosen to tell others. Always set by the person, never
/// derived from activity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Presence {
    Open,
    Focusing,
    InConversation,
    Away,
    Offline,
}

impl Presence {
    /// What people can say about themselves. Offline follows from quitting.
    pub const OWN: [Self; 4] = [Self::Open, Self::Focusing, Self::InConversation, Self::Away];
}

/// A short note next to someone's presence, such as "Cuti sampai Senin".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub text: Arc<str>,
    /// `None` stays until the person removes it.
    pub until: Option<Moment>,
}

impl Status {
    pub fn is_over(&self, now: Moment) -> bool {
        self.until.is_some_and(|until| until <= now)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hair {
    Short,
    Swept,
    Curly,
    Bob,
    Long,
    Bun,
    Headscarf,
}

impl Hair {
    pub const ALL: [Self; 7] = [
        Self::Short,
        Self::Swept,
        Self::Curly,
        Self::Bob,
        Self::Long,
        Self::Bun,
        Self::Headscarf,
    ];
}

/// How a person's character is drawn. The numbers pick from fixed palettes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub skin: u8,
    pub hair: Hair,
    pub hair_color: u8,
    pub outfit: u8,
    pub glasses: bool,
}

/// The part of Indonesia whose time someone lives by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    /// WIB, which is also the time of the company.
    #[default]
    Western,
    /// WITA
    Central,
    /// WIT
    Eastern,
}

impl Zone {
    pub const ALL: [Self; 3] = [Self::Western, Self::Central, Self::Eastern];

    /// What the clock shows there at a moment of the company.
    pub fn local(self, at: Moment) -> Moment {
        let hours = match self {
            Self::Western => 0,
            Self::Central => 1,
            Self::Eastern => 2,
        };
        at.plus_minutes(hours * 60)
    }
}

/// How to reach someone outside a conversation. Any of it may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    /// The part of the company they work in.
    pub team: Arc<str>,
    pub phone: Arc<str>,
    pub email: Arc<str>,
    pub zone: Zone,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub id: MemberId,
    pub name: Arc<str>,
    /// Their job.
    pub role: Arc<str>,
    /// What they may do here. See [`crate::Workspace::set_access`].
    pub access: Access,
    pub presence: Presence,
    /// Read it through [`crate::Workspace::status`], which knows the time.
    pub(crate) status: Option<Status>,
    /// Read it through [`crate::Workspace::quiet_until`], which knows the time.
    pub(crate) quiet_until: Option<Moment>,
    /// A server says only this of others, and never until when.
    pub(crate) is_quiet: bool,
    /// The first and the last day of each leave, as a server says it. Read it
    /// through [`crate::Workspace::away`].
    pub(crate) away: Vec<(u32, u32)>,
    /// A server says it only of the current member. Ask
    /// [`crate::Workspace::sees_sales`].
    pub(crate) sees_sales: bool,
    /// A server says it only of the current member, and to managers. Ask
    /// [`crate::Workspace::leave_quota`].
    pub(crate) leave_quota: Option<u32>,
    pub look: Look,
    /// Shown instead of the character wherever there is no figure. A small
    /// square; see [`crate::Workspace::set_my_photo`].
    pub photo: Option<Picture>,
    pub contact: Contact,
}

impl Member {
    pub fn initials(&self) -> String {
        self.name
            .split_whitespace()
            .filter_map(|word| word.chars().next())
            .take(2)
            .flat_map(char::to_uppercase)
            .collect()
    }

    pub fn first_name(&self) -> &str {
        crate::mentions::first_name(&self.name)
    }
}

stored! {
    struct Member { id, name, role, access, presence, status, quiet_until, look, photo, contact } except { is_quiet = false, away = Vec::new(), sees_sales = false, leave_quota = None }
    struct Status { text, until }
    struct Look { skin, hair, hair_color, outfit, glasses }
    struct Contact { team, phone, email, zone }
}

stored! {
    enum Presence { Open, Focusing, InConversation, Away, Offline }
    enum Hair { Short, Swept, Curly, Bob, Long, Bun, Headscarf }
    enum Zone { Western, Central, Eastern }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_zone_can_be_on_the_next_day() {
        let late = Moment::new(5, 22, 30);
        assert_eq!(Zone::Western.local(late), late);
        assert_eq!(Zone::Eastern.local(late), Moment::new(6, 0, 30));
    }
}
