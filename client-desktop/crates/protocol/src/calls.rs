//! Calls. The server decides who is in one. Sound and picture, and who is muted
//! or shares a screen, go through LiveKit and never through here.
//!
//! All requests are `POST` and never wait in a queue: nothing about a call is
//! sent late.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

use crate::{ContentId, ConversationId, MemberId, MessageId, Timestamp, WorkspaceId};

/// With a [`StartCall`], answered with a [`CallAnswer`].
pub fn start(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/calls/start")
}

/// With a [`JoinCall`], answered with a [`CallAnswer`].
pub fn join(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/calls/join")
}

/// With a [`LeaveCall`], answered with [`Done`](crate::Done).
pub fn leave(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/calls/leave")
}

/// With a [`DeclineCall`], answered with [`Done`](crate::Done).
pub fn decline(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/calls/decline")
}

/// A call has no ID of its own: the line about it in the conversation names it.
/// It is a [`Record`](crate::Record) only while it lives, and removed when it is
/// over. Its line holds the same and stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    /// The replies to it are the chat of the call.
    pub id: MessageId,
    pub conversation: ConversationId,
    /// Who began it, also the author of the line.
    pub by: MemberId,
    /// The planned meeting that it is, which names it. A conversation can have one
    /// such call for each meeting beside the one of its own. Never rings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<MessageId>,
    pub state: CallState,
    /// Since when people can talk, or since when it rang if they never could.
    pub started: Timestamp,
    /// Set as soon as it is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Timestamp>,
    /// Who is in it now, in the order they came. While it rings only `by`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<MemberId>,
    /// Everyone who was ever in it, in the order they first came.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guests: Vec<MemberId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    /// Only in a direct conversation, for the other one.
    Ringing,
    Running,
    /// Over, like all that follow.
    Talked,
    /// Nobody picked up in time, or the caller gave up.
    Unanswered,
    Declined,
    /// Counts as over, so nobody is asked to come.
    #[serde(other)]
    Unknown,
}

impl CallState {
    pub fn is_over(self) -> bool {
        !matches!(self, Self::Ringing | Self::Running)
    }
}

/// Calls in a conversation. If a call lives there already this joins it, so two
/// people who call each other at once get one call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartCall {
    pub conversation: ConversationId,
    /// Goes to this meeting of the conversation: into its call, which begins with
    /// the first person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<MessageId>,
}

/// Joins a call that runs, or answers one that rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinCall {
    pub call: MessageId,
}

/// Leaves, or gives up calling. Does nothing if that seat is not taken any more,
/// so a device never ends what another one began.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaveCall {
    pub call: MessageId,
    pub seat: CallSeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclineCall {
    pub call: MessageId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum CallAnswer {
    In(CallPass),
    /// [`limits::CALL_PEOPLE`](crate::limits::CALL_PEOPLE) are in it.
    Full,
    #[serde(other)]
    Unknown,
}

/// What it takes to talk, for one device and one stay.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallPass {
    /// As it is with this member in it. The record can come before or after.
    pub call: Call,
    pub seat: CallSeat,
    /// Of LiveKit, `wss://` or on this computer `ws://`.
    pub url: String,
    /// Opens only this room, only for this seat, and only for minutes. The name
    /// of the room is in it. Never in a log or a file.
    pub token: String,
}

/// Never shows the token.
impl fmt::Debug for CallPass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallPass")
            .field("call", &self.call.id)
            .field("seat", &self.seat)
            .finish_non_exhaustive()
    }
}

/// One stay of one member in a call. Its text, `member-stay`, is the identity at
/// LiveKit, which learns nothing else about anyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CallSeat {
    pub member: MemberId,
    /// Another one for each time that somebody joins.
    pub stay: ContentId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a seat in a call")]
pub struct NotASeat;

impl fmt::Display for CallSeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.member, self.stay)
    }
}

impl FromStr for CallSeat {
    type Err = NotASeat;

    fn from_str(text: &str) -> Result<Self, NotASeat> {
        let (member, stay) = text.split_once('-').ok_or(NotASeat)?;
        let number = |it: &str| it.parse::<u64>().map_err(|_| NotASeat);
        let seat = Self {
            member: MemberId::new(number(member)?).ok_or(NotASeat)?,
            stay: ContentId::new(number(stay)?).ok_or(NotASeat)?,
        };
        // One seat has one name: not `+1-2` or `01-2`.
        if seat.to_string() == text {
            Ok(seat)
        } else {
            Err(NotASeat)
        }
    }
}

impl TryFrom<String> for CallSeat {
    type Error = NotASeat;

    fn try_from(text: String) -> Result<Self, NotASeat> {
        text.parse()
    }
}

impl From<CallSeat> for String {
    fn from(seat: CallSeat) -> Self {
        seat.to_string()
    }
}
