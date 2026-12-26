//! What a reader holds of a workspace. Every record is complete, and it is how
//! one reader may see it: the server leaves out what that person has no right
//! to. Records never hold the state of another person.

use serde::{Deserialize, Serialize};

use crate::{
    ConversationId, Dates, MemberId, MessageId, Position, ProjectId, Rank, StageId, TaskId,
    Timestamp, WorkspaceId,
};

/// A part of the workspace that someone sees as a whole or not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Scope {
    /// The workspace itself and its members. Everyone in it sees this.
    Workspace,
    /// A conversation, its messages, and the read mark of the reader.
    Conversation { id: ConversationId },
    /// A project with its stages, and its tasks.
    Project { id: ProjectId },
    #[serde(other)]
    Unknown,
}

/// Everything in one scope, in no particular order. It replaces whatever the
/// reader held of that scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeContent {
    #[serde(flatten)]
    pub scope: Scope,
    pub records: Vec<Record>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum Record {
    Workspace(Workspace),
    Member(Member),
    Conversation(Conversation),
    Message(Message),
    Project(Project),
    Task(Task),
    /// Personal: only its owner ever gets it.
    ReadMark(ReadMark),
    #[serde(other)]
    Unknown,
}

/// Which record something is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum RecordKey {
    Workspace,
    Member {
        id: MemberId,
    },
    Conversation {
        id: ConversationId,
    },
    Message {
        id: MessageId,
    },
    Project {
        id: ProjectId,
    },
    Task {
        id: TaskId,
    },
    ReadMark {
        conversation: ConversationId,
    },
    #[serde(other)]
    Unknown,
}

impl Record {
    pub fn key(&self) -> RecordKey {
        match self {
            Self::Workspace(_) => RecordKey::Workspace,
            Self::Member(it) => RecordKey::Member { id: it.id },
            Self::Conversation(it) => RecordKey::Conversation { id: it.id },
            Self::Message(it) => RecordKey::Message { id: it.id },
            Self::Project(it) => RecordKey::Project { id: it.id },
            Self::Task(it) => RecordKey::Task { id: it.id },
            Self::ReadMark(it) => RecordKey::ReadMark {
                conversation: it.conversation,
            },
            Self::Unknown => RecordKey::Unknown,
        }
    }

    /// The scope whose loss takes this record away.
    pub fn scope(&self) -> Scope {
        match self {
            Self::Workspace(_) | Self::Member(_) => Scope::Workspace,
            Self::Conversation(it) => Scope::Conversation { id: it.id },
            Self::Message(it) => Scope::Conversation {
                id: it.conversation,
            },
            Self::ReadMark(it) => Scope::Conversation {
                id: it.conversation,
            },
            Self::Project(it) => Scope::Project { id: it.id },
            Self::Task(it) => Scope::Project { id: it.project },
            Self::Unknown => Scope::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    /// What the clock on the wall shows more than UTC. 420 is WIB.
    pub utc_offset_minutes: i16,
}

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKind {
    Channel,
    /// The application leaves out the whole conversation.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Posting {
    Everyone,
    Managers,
    /// Counts as managers only.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: ConversationId,
    pub kind: ConversationKind,
    pub name: String,
    pub description: String,
    /// In the order they came.
    pub members: Vec<MemberId>,
    /// In the order they came to the channel. All of them are members. Derived
    /// from joining and leaving in step 1.
    pub managers: Vec<MemberId>,
    pub posting: Posting,
    /// Left out if the reader does not see the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    pub is_private: bool,
    pub is_archived: bool,
}

/// How far one person read a conversation they are in. Unread is derived: the
/// texts after `seen` that others wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadMark {
    pub conversation: ConversationId,
    pub seen: Position,
}

/// A deleted message is no record. It is removed, and comes back whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    pub conversation: ConversationId,
    /// Given by the server.
    pub position: Position,
    /// Taken from the session, never from the command.
    pub author: MemberId,
    /// When the server accepted it.
    pub at: Timestamp,
    pub content: MessageContent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MessageContent {
    Text {
        body: String,
        /// Derived: whether the server ever changed the body.
        is_edited: bool,
    },
    /// Derived: the server writes these when a command changed the
    /// conversation. The author is whoever did it.
    Line { line: ChatLine },
    /// The application shows nothing in this place.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "line", rename_all = "snake_case")]
pub enum ChatLine {
    Joined,
    Left,
    Added {
        members: Vec<MemberId>,
    },
    Removed {
        member: MemberId,
    },
    /// Whether someone is a manager from now on.
    Manager {
        member: MemberId,
        is_manager: bool,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    /// Starts the key of every task, as in "PG-12".
    pub prefix: String,
    /// Only the reader sees it.
    pub is_private: bool,
    pub is_archived: bool,
    /// The living ones, in the order people gave them.
    pub stages: Vec<Stage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageKind {
    NotStarted,
    InProgress,
    InReview,
    Blocked,
    Done,
    /// Counts as in progress.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub id: StageId,
    pub kind: StageKind,
    /// Without one it is called what its kind is called in every language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    #[default]
    Normal,
    High,
    Urgent,
    /// Counts as normal.
    #[serde(other)]
    Unknown,
}

/// A deleted task is no record. It is removed, and comes back whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub project: ProjectId,
    /// Given by the server, and never used twice in a project. The key is
    /// derived: the prefix of the project, a dash, and this.
    pub number: u32,
    pub title: String,
    /// May be empty.
    pub description: String,
    /// The status is derived: the kind of this stage.
    pub stage: StageId,
    pub priority: Priority,
    pub owner: MemberId,
    pub dates: Dates,
    /// Given by the server.
    pub rank: Rank,
    /// Taken from the session.
    pub created_by: MemberId,
    pub created_at: Timestamp,
}
