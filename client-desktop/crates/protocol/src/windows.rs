//! The parts of a history that a reader holds, and how they ask for more. The
//! rules are in `backend/docs/ARCHITECTURE.md`, section 20.

use serde::{Deserialize, Serialize};

use crate::{ConversationId, MessageId, Position, Record, Seq, Timestamp};

/// One row of messages: the timeline of a conversation, or the replies in a
/// thread. A reply that also stands in the conversation is in both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Lane {
    pub conversation: ConversationId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<MessageId>,
}

/// Says that every living message of a lane with a position from `from` to `to`
/// is there. Without `to` it reaches the end, whatever comes there later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stretch {
    pub lane: Lane,
    /// 1 means that nothing is before it.
    pub from: Position,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Position>,
}

/// Where a thread stands in the list of all: the last one replied to first,
/// then the higher ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ThreadPlace {
    pub at: Timestamp,
    pub thread: MessageId,
}

/// What a reader asks for over the open connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "load", rename_all = "snake_case")]
pub enum Load {
    /// The end of a lane.
    Latest { lane: Lane },
    /// What is right before a position.
    Earlier { lane: Lane, before: Position },
    /// What is right after a position.
    Later { lane: Lane, after: Position },
    /// A message with what is around it.
    Around { lane: Lane, message: MessageId },
    /// Single messages, wherever they are, at most
    /// [`limits::PIECES`](crate::limits::PIECES).
    Messages { messages: Vec<MessageId> },
    /// Threads that the reader follows, with the end of each.
    Threads {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<ThreadPlace>,
    },
    #[serde(other)]
    Unknown,
}

/// The answer to one [`Load`]. It comes between two deliveries, and holds
/// everything exactly as the reader's copy must be at that moment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// The number that the reader gave the request.
    pub request: u32,
    /// The cursor of the reader. Anything else is a mistake of the server.
    pub at: Seq,
    /// What `records` prove about lanes. Empty if the place is out of sight or
    /// not there, and for [`Load::Messages`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stretches: Vec<Stretch>,
    /// Also holds the message at the head of every thread that a reply in here
    /// belongs to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<Record>,
    /// For [`Load::Threads`]: where the next page begins, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<ThreadPlace>,
}
