//! The people of a workspace, and what they say about themselves.

use serde::{Deserialize, Serialize};

use crate::{Away, FileId, MemberId, Timestamp};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Owner,
    Admin,
    Member,
    Guest,
    /// Counts as a guest.
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: MemberId,
    pub name: String,
    /// Their job. May be empty.
    pub job: String,
    pub access: Access,
    /// Someone who left stays, because their work does.
    pub is_active: bool,
    #[serde(flatten)]
    pub profile: Profile,
}

/// Everything here is chosen by the member, never derived from what they do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Without one the application derives a look from the ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<FileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
    #[serde(default)]
    pub availability: Availability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    /// Does not want to be disturbed now, because they said so. Neither until
    /// when, nor the hours that they set for every week.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_quiet: bool,
    /// The next days on which they have leave that was approved. Empty for a
    /// guest, who is not told of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<Away>,
    /// A manager chose them to see the deals. Only they themselves hear of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sees_sales: bool,
    /// Work days of annual leave in a year, where a manager chose others than
    /// [`limits::ANNUAL_LEAVE`](crate::limits::ANNUAL_LEAVE). Only they
    /// themselves and the managers hear of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leave_quota: Option<u32>,
}

/// How a character is drawn. The numbers pick from palettes of the application,
/// see [`Look::is_known`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Look {
    pub skin: u8,
    pub hair: Hair,
    pub hair_color: u8,
    pub outfit: u8,
    pub glasses: bool,
}

impl Look {
    /// Whether every number has a colour.
    pub fn is_known(&self) -> bool {
        self.skin < 4 && self.hair_color < 6 && self.outfit < 8 && self.hair != Hair::Unknown
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hair {
    Short,
    Swept,
    Curly,
    Bob,
    Long,
    Bun,
    Headscarf,
    /// Drawn as short.
    #[serde(other)]
    Unknown,
}

/// How to be reached. Typed by the member: the application never fills in the
/// address they sign in with. Every text may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    /// The part of the company they work in.
    #[serde(default)]
    pub team: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub zone: Zone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Central,
    Eastern,
    /// WIB. Also stands for one that is not known.
    #[default]
    #[serde(other)]
    Western,
}

/// Whether someone wants to be reached. Whether they are there at all is told
/// by [`ServerFrame::Presence`](crate::ServerFrame::Presence) and never stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Focusing,
    InConversation,
    Away,
    /// Also stands for one that is not known.
    #[default]
    #[serde(other)]
    Open,
}

/// What someone says they are doing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub text: String,
    /// The application stops showing it then. Nothing is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
}
