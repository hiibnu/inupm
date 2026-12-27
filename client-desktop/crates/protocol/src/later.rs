//! Messages that wait for their time. The rules are in
//! `backend/docs/ARCHITECTURE.md`, section 56.

use serde::{Deserialize, Serialize};

use crate::{ConversationId, File, MessageId, NewMessage, TaskId, Timestamp};

/// Personal. Its key is the ID that the message will have, so it can be sent
/// only once. When it is sent it is removed, and the message is there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scheduled {
    pub message: MessageId,
    pub conversation: ConversationId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<MessageId>,
    /// As in [`NewMessage::echo`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo: Option<MessageId>,
    /// Empty only with files or a task.
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shares: Option<TaskId>,
    /// Those with the same time go in the order of their IDs.
    pub at: Timestamp,
    /// Why it was not sent. It waits for the author from then on, and not for a
    /// time. Moving it to a new time or sending it now tries again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<SendProblem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendProblem {
    /// The author still sees the conversation and may not write there: it is
    /// archived, they are not in it, or only managers write.
    Closed,
    /// The conversation, the message that it replies to, or the task that it
    /// shows is out of sight or deleted. Which one is not told.
    #[serde(other)]
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewScheduled {
    /// Passes nothing on.
    pub message: NewMessage,
    /// One that has passed means at once.
    pub at: Timestamp,
}
