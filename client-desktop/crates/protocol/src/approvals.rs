//! Requests for approval. The rules are in `backend/docs/ARCHITECTURE.md`,
//! sections 85 to 88.

use serde::{Deserialize, Serialize};

use crate::{
    ApprovalId, ByRule, ConversationId, Day, File, FileId, LeaveType, MemberId, MessageId, TaskId,
    Timestamp,
};

/// Personal: only whoever asked and the approvers ever get it, each the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub id: ApprovalId,
    pub by: MemberId,
    /// Set if a rule asked, which ran as whoever asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<ByRule>,
    pub at: Timestamp,
    pub what: ApprovalKind,
    /// One line, never empty.
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// In the order they were chosen. They never change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    /// In the order they were named. Never empty.
    pub approvers: Vec<Approver>,
    /// Whether they answer one after the other.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_in_order: bool,
    /// What it was asked for. Only the number, also for someone who does not see
    /// that task, and while it is deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// The message that shows it. Only the number, as with the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<MessageId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_withdrawn: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ApprovalKind {
    /// The first and the last day. The type is not there if an application
    /// asked that knows none.
    Leave {
        from: Day,
        to: Day,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leave: Option<LeaveType>,
    },
    /// In thousandths of a rupiah, above 0.
    Purchase {
        amount: i64,
    },
    Document,
    Other,
    /// Counts as [`Self::Other`].
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approver {
    pub member: MemberId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<ApprovalAnswer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalAnswer {
    pub is_yes: bool,
    /// Never empty for a no.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    pub at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewApproval {
    /// Made by the application.
    pub id: ApprovalId,
    pub what: ApprovalKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// At most [`limits::FILES`](crate::limits::FILES), each once and uploaded
    /// for this alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileId>,
    /// At most [`limits::APPROVERS`](crate::limits::APPROVERS), each once, and
    /// never whoever asks.
    pub approvers: Vec<MemberId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_in_order: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<ApprovalCard>,
}

/// A message without words that says only that somebody asks for approval, see
/// [`Message::asks_approval`](crate::Message::asks_approval).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalCard {
    /// Made by the application.
    pub id: MessageId,
    pub conversation: ConversationId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<MessageId>,
}
