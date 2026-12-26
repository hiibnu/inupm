//! What a member asks the server to change, and what it answers.

use serde::{Deserialize, Serialize};

use crate::{
    Access, CommandId, ConversationId, Dates, Epoch, MemberId, MessageId, Position, Priority,
    ProjectId, Seq, StageId, TaskId,
};

/// What one action of a person changes. The server accepts all of it or
/// nothing.
///
/// The member and the ID name a batch for good: the server answers a repeated
/// one with its first answer, whatever it holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub id: CommandId,
    /// At least one, and at most [`limits::BATCH_COMMANDS`](crate::limits::BATCH_COMMANDS).
    pub commands: Vec<Command>,
}

/// Who did it, when, and everything derived from it is never said here: the
/// server knows it from the session, its clock, and its own data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    SendMessage {
        id: MessageId,
        conversation: ConversationId,
        body: String,
    },
    EditMessage {
        message: MessageId,
        body: String,
    },
    DeleteMessage {
        message: MessageId,
    },
    RestoreMessage {
        message: MessageId,
    },
    /// Never moves a mark back, so a second device that was offline does no
    /// harm.
    MarkRead {
        conversation: ConversationId,
        seen: Position,
    },
    CreateTask(NewTask),
    /// Exactly one field, so that two people who change different ones never
    /// overwrite each other.
    ChangeTask {
        task: TaskId,
        to: TaskField,
        /// Set to take a change back: without effect, but still accepted, if
        /// the same field holds anything else by now.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<TaskField>,
    },
    /// Puts a task right after another one in the order of the whole
    /// workspace, or first.
    PlaceTask {
        task: TaskId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<TaskId>,
    },
    DeleteTask {
        task: TaskId,
    },
    RestoreTask {
        task: TaskId,
    },
    /// Whoever is in already is passed over. Only the member themselves means
    /// that they join.
    AddToChannel {
        conversation: ConversationId,
        members: Vec<MemberId>,
    },
    /// The member themselves means that they leave.
    RemoveFromChannel {
        conversation: ConversationId,
        member: MemberId,
    },
    /// Of the workspace.
    RenameWorkspace {
        name: String,
    },
    /// Exactly one field of the member themselves.
    ChangeProfile {
        to: ProfileField,
    },
    SetAccess {
        member: MemberId,
        to: Access,
        /// As in [`Command::ChangeTask`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_if: Option<Access>,
    },
    /// Ends someone's work here. The member themselves means that they leave.
    DeactivateMember {
        member: MemberId,
    },
    /// Lets someone work here again. They return to no channel.
    RestoreMember {
        member: MemberId,
    },
    #[serde(other)]
    Unknown,
}

/// One field of a member that they decide about themselves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum ProfileField {
    Name {
        value: String,
    },
    /// May be empty.
    Job {
        value: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTask {
    pub id: TaskId,
    pub project: ProjectId,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub stage: StageId,
    #[serde(default)]
    pub priority: Priority,
    pub owner: MemberId,
    #[serde(default)]
    pub dates: Dates,
    /// As in [`Command::PlaceTask`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<TaskId>,
}

/// One field of a task with its whole value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum TaskField {
    Title {
        value: String,
    },
    Description {
        value: String,
    },
    Stage {
        value: StageId,
    },
    Priority {
        value: Priority,
    },
    Owner {
        value: MemberId,
    },
    Dates {
        value: Dates,
    },
    #[serde(other)]
    Unknown,
}

impl TaskField {
    /// Whether both are about the same field, whatever they hold.
    pub fn is_same_field(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub id: CommandId,
    /// `seq` means nothing in another one.
    pub epoch: Epoch,
    /// Once the cursor of the reader is here, their copy holds the outcome. For
    /// a refusal, and for a batch that changed nothing, the last number at that
    /// time.
    pub seq: Seq,
    pub outcome: Outcome,
}

/// Closed on purpose: a third outcome would need another
/// [`PROTOCOL`](crate::PROTOCOL).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Outcome {
    Accepted,
    Refused(Refusal),
}

/// The first command that could not be, which ended the whole batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// Its place in the batch, from 0 on.
    pub command: u32,
    pub reason: RefusalReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    /// Something the command names is missing, deleted, taken, or out of
    /// bounds for this member. Which one it was is never told, because the
    /// difference would tell about what others hide.
    Unavailable,
    /// The command makes no sense whatever the workspace holds: a blank title,
    /// a text that is too long, a start after the due date.
    Invalid,
    /// The server does not know this command or one of its values.
    Unsupported,
    #[serde(other)]
    Unknown,
}
