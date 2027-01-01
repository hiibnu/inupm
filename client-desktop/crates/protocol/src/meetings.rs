//! Meetings that people plan in a conversation. The rules are in
//! `backend/docs/ARCHITECTURE.md`, sections 81 to 84 and 111.

use serde::{Deserialize, Serialize};

use crate::{ConversationId, MemberId, MessageId, RoomId, Timestamp};

/// A meeting has no ID of its own: the line about it in the conversation names
/// it, like a [`Call`](crate::Call). It is a [`Record`](crate::Record) while it
/// is not cancelled. Its line always holds the same as it is now, and stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meeting {
    pub id: MessageId,
    pub conversation: ConversationId,
    /// Who planned it, also the author of the line.
    pub by: MemberId,
    #[serde(flatten)]
    pub plan: MeetingPlan,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_cancelled: bool,
}

/// What someone decides about a meeting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingPlan {
    /// One line, never empty.
    pub title: String,
    pub at: Timestamp,
    pub minutes: u32,
    /// Who is asked to come, whoever planned it first. The server adds them if
    /// they are missing, and leaves out whoever is not in the conversation.
    pub people: Vec<MemberId>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The server leaves out one that is no more. A deleted one stays until the
    /// meeting changes, so that the room can return with its meetings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomId>,
}

/// A room that one meeting at a time can take. Everyone in the workspace sees all
/// of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingRoom {
    pub id: RoomId,
    /// One line, never empty.
    pub name: String,
    /// The next meetings in it, the first one first. Also those in conversations
    /// that the reader does not see, so nothing here tells what they are about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<Booking>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Booking {
    pub meeting: MessageId,
    pub at: Timestamp,
    pub minutes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewMeeting {
    /// Made by the application. The line gets it.
    pub id: MessageId,
    pub conversation: ConversationId,
    #[serde(flatten)]
    pub plan: MeetingPlan,
}
