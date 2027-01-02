//! Who makes which ID, and how large it may be.
//!
//! | ID | Made by | Below |
//! | --- | --- | --- |
//! | message, task | the application, with [`IdMint`] | 2^55 |
//! | project | the application, with [`IdMint`] | 2^52 |
//! | stage | `project * 10 + kind` for the standard five, the others with [`IdMint`] | 2^56 |
//! | conversation, file, emoji | the application, with [`IdMint`] | 2^55 |
//! | tag, field, option, step, comment, template | the application, with [`IdMint`] | 2^55 |
//! | team, section, view, approval, document, comment on one | the application, with [`IdMint`] | 2^55 |
//! | goal, result, check-in, rule, deal, contact, update of a project | the application, with [`IdMint`] | 2^55 |
//! | item in an inbox, run of a rule, entry of the audit | the server | 2^55 |
//! | member, invitation | the server | 2^40 |
//! | workspace | the server, from 2^31 on | 2^32 |
//!
//! The limits come from the application: a saved ID stays below 2^56, a member
//! from 2^40 on is a rule or an app, and a project times ten is a stage.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::Timestamp;

/// A number outside of the range of its kind of ID, or a text that is no ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a valid {0}")]
pub struct NotAnId(&'static str);

macro_rules! id {
    ($($(#[$note:meta])* $name:ident below $bits:literal),* $(,)?) => {$(
        $(#[$note])*
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[serde(try_from = "u64", into = "u64")]
        pub struct $name(u64);

        impl $name {
            /// The first number that is too large.
            pub const LIMIT: u64 = 1 << $bits;

            /// Nothing has the ID 0.
            pub const fn new(id: u64) -> Option<Self> {
                if id > 0 && id < Self::LIMIT { Some(Self(id)) } else { None }
            }

            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl TryFrom<u64> for $name {
            type Error = NotAnId;

            fn try_from(id: u64) -> Result<Self, NotAnId> {
                Self::new(id).ok_or(NotAnId(stringify!($name)))
            }
        }

        /// For a database, which has no unsigned numbers.
        impl TryFrom<i64> for $name {
            type Error = NotAnId;

            fn try_from(id: i64) -> Result<Self, NotAnId> {
                u64::try_from(id)
                    .ok()
                    .and_then(Self::new)
                    .ok_or(NotAnId(stringify!($name)))
            }
        }

        impl From<$name> for u64 {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl From<$name> for i64 {
            fn from(id: $name) -> Self {
                // Every limit is far below the largest number.
                id.0.cast_signed()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    )*};
}

id!(
    WorkspaceId below 32,
    MemberId below 40,
    InviteId below 40,
    /// Of a repository at GitHub that is connected to a channel.
    HookId below 40,
    ProjectId below 52,
    ConversationId below 55,
    MessageId below 55,
    /// Of a room that meetings take.
    RoomId below 55,
    TaskId below 55,
    StageId below 56,
    FileId below 55,
    EmojiId below 55,
    TagId below 55,
    /// Of something that a project asks about its tasks.
    FieldId below 55,
    /// Of a value that people can choose in a field.
    OptionId below 55,
    StepId below 55,
    CommentId below 55,
    TemplateId below 55,
    TeamId below 55,
    /// Of a part of the sidebar that a member made.
    SectionId below 55,
    ViewId below 55,
    ApprovalId below 55,
    DocId below 55,
    DocCommentId below 55,
    GoalId below 55,
    /// Of a result of a goal.
    ResultId below 55,
    CheckInId below 55,
    /// Of a rule that acts when something happens.
    RuleId below 55,
    /// One time that a rule was set off.
    RunId below 55,
    AuditId below 55,
    /// Of something that a company wants to sell.
    DealId below 55,
    /// Of somebody whom a company sells to.
    ContactId below 55,
    /// Of what somebody said about how a project goes.
    ProjectUpdateId below 55,
    InboxItemId below 55,
    /// What [`IdMint`] makes. It becomes the ID of anything that the
    /// application makes, but not of a project, which has its own.
    ContentId below 55,
);

macro_rules! minted {
    ($($name:ident),* $(,)?) => {$(
        impl From<ContentId> for $name {
            fn from(id: ContentId) -> Self {
                Self(id.0)
            }
        }
    )*};
}

minted!(
    MessageId,
    RoomId,
    TaskId,
    ConversationId,
    FileId,
    EmojiId,
    TagId,
    FieldId,
    OptionId,
    StepId,
    CommentId,
    TemplateId,
    TeamId,
    SectionId,
    ViewId,
    ApprovalId,
    DocId,
    DocCommentId,
    GoalId,
    ResultId,
    CheckInId,
    RuleId,
    DealId,
    ContactId,
    ProjectUpdateId,
    StageId,
);

/// 1 January 2026, 00:00 UTC.
const FIRST_MILLISECOND: i64 = 1_767_225_600_000;
const RANDOM_BITS: u32 = 14;
/// How far a content ID is above that of a project made at the same time.
const PROJECT_SHIFT: u32 = 3;
/// In the year 2095. Leaves room for IDs that only count on from the last one.
const LAST_MILLISECOND: u64 = (1 << 41) - (1 << 10);

/// Makes the IDs of one device: 41 bits of milliseconds since 2026, then 14
/// random bits. Every ID is above the one before, also if the clock goes back,
/// because the application takes a higher ID for something newer.
///
/// The last ID is saved together with the queue, before anything that carries
/// it leaves the device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdMint {
    last: u64,
}

impl IdMint {
    /// `random` needs 14 good bits. The others are ignored.
    pub fn next(&mut self, now: Timestamp, random: u64) -> ContentId {
        self.last = Self::wanted(now, random).max(self.last + 1);
        ContentId(self.last)
    }

    /// An ID for a project, which has three bits less.
    pub fn next_project(&mut self, now: Timestamp, random: u64) -> ProjectId {
        let after = ((self.last >> PROJECT_SHIFT) + 1) << PROJECT_SHIFT;
        self.last = Self::wanted(now, random).max(after);
        ProjectId(self.last >> PROJECT_SHIFT)
    }

    /// Makes every later ID come after one that is known already.
    pub fn pass(&mut self, id: ContentId) {
        self.last = self.last.max(id.0);
    }

    fn wanted(now: Timestamp, random: u64) -> u64 {
        let passed = now.unix_millis().saturating_sub(FIRST_MILLISECOND);
        let passed = u64::try_from(passed).unwrap_or(0).min(LAST_MILLISECOND);
        passed << RANDOM_BITS | random & ((1 << RANDOM_BITS) - 1)
    }
}

macro_rules! random_id {
    ($($(#[$note:meta])* $name:ident),* $(,)?) => {$(
        $(#[$note])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name([u8; 16]);

        impl $name {
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = NotAnId;

            fn try_from(text: String) -> Result<Self, NotAnId> {
                let is_plain = text.len() == 32
                    && text.bytes().all(|it| matches!(it, b'0'..=b'9' | b'a'..=b'f'));
                let number = u128::from_str_radix(&text, 16).ok().filter(|_| is_plain);
                let number = number.ok_or(NotAnId(stringify!($name)))?;
                Ok(Self(number.to_be_bytes()))
            }
        }

        /// For a database, which returns bytes of any length.
        impl TryFrom<&[u8]> for $name {
            type Error = NotAnId;

            fn try_from(bytes: &[u8]) -> Result<Self, NotAnId> {
                bytes.try_into().map(Self).map_err(|_| NotAnId(stringify!($name)))
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.to_string()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{:032x}", u128::from_be_bytes(self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self)
            }
        }
    )*};
}

random_id!(
    /// Names one batch of commands for good, so that sending it again changes
    /// nothing. 16 random bytes from the operating system, because two devices
    /// of one member must never choose the same.
    CommandId,
    /// Names one history of the database. It changes when a backup is restored,
    /// because the numbers after the backup are then given out a second time.
    Epoch,
    /// Part of the path on which the application waits for the browser, so that
    /// it takes no answer that some other page invents. Made by the application.
    ReturnTag,
);

/// 32 random bytes from the operating system that open something: a session, an
/// attempt to sign in, or an invitation. On the wire 64 lowercase hex digits.
/// Whoever writes one down must mean it, so `Debug` shows nothing and there is
/// no `Display`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Secret([u8; 32]);

impl Secret {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn reveal(&self) -> String {
        let digit = |it: u8| char::from(b"0123456789abcdef"[usize::from(it)]);
        let digits = self.0.iter();
        digits
            .flat_map(|it| [digit(it >> 4), digit(it & 15)])
            .collect()
    }
}

impl TryFrom<String> for Secret {
    type Error = NotAnId;

    fn try_from(text: String) -> Result<Self, NotAnId> {
        let digit = |it: u8| match it {
            b'0'..=b'9' => Ok(it - b'0'),
            b'a'..=b'f' => Ok(it - b'a' + 10),
            _ => Err(NotAnId("Secret")),
        };
        let mut secret = [0; 32];
        if text.len() != 2 * secret.len() {
            return Err(NotAnId("Secret"));
        }
        for (byte, pair) in secret.iter_mut().zip(text.as_bytes().as_chunks().0) {
            let [high, low] = *pair;
            *byte = digit(high)? << 4 | digit(low)?;
        }
        Ok(Self(secret))
    }
}

impl From<Secret> for String {
    fn from(secret: Secret) -> Self {
        secret.reveal()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}
