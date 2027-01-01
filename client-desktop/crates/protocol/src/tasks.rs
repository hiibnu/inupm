//! Tasks, and what hangs on them. The rules are in
//! `backend/docs/ARCHITECTURE.md`, sections 35 to 43.

use serde::{Deserialize, Serialize};

use crate::{
    ByRule, CommentId, Dates, Due, FieldId, FieldValue, File, MemberId, Position, ProjectId, Rank,
    Reaction, StageId, StageKind, StepId, TagId, TaskId, Timestamp, ValueIn,
};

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
    #[serde(default, skip_serializing_if = "TaskDetails::is_empty")]
    pub details: TaskDetails,
}

/// What most tasks have little of. Every list is whole: only comments and the
/// history are loaded later.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskDetails {
    /// What it was called in projects that the reader sees, the oldest first.
    /// Never holds the present one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<KeyIn>,
    /// The task that this one is a part of. It counts as none if that one is
    /// not there. Parts stand in the order of their ranks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<TaskId>,
    /// In the order they came. The owner can be among them, and counts as none
    /// while they own it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<MemberId>,
    /// In the order people gave them. [`Tag::fate`](crate::Tag::fate) says what
    /// each one means, and one that is no record means nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagId>,
    /// In the order people gave them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// Of living fields of its project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ValueIn>,
    /// Its own, in the order they came. Those of comments are in the comments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<TaskFile>,
    /// Two tasks have one if either of them says so and both are here. The
    /// other side says the opposite.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// The task that the server made when this one was finished, as long as it
    /// is there and in the same project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<TaskId>,
    /// Living comments.
    #[serde(default)]
    pub comments: u32,
    /// Since when it is done. Missing while it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Timestamp>,
    /// The last time it went from one owner to another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<Handoff>,
    /// The reader, if nobody else ever had to do with it: with its history,
    /// files, steps, comments, and reactions to those, and if no message is about
    /// it. Then they may move it to their private project, unless what they see
    /// themselves speaks against it: owner, helpers, relations, parts. Missing for
    /// everyone else, because it could tell of a message that they do not see.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<MemberId>,
}

impl TaskDetails {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A key that a task has or had: the prefix of the project, a dash, and the
/// number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KeyIn {
    pub project: ProjectId,
    pub number: u32,
}

/// One line of a checklist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: StepId,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_done: bool,
    /// Without one it is up to whoever owns the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Due>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskFile {
    pub file: File,
    pub by: MemberId,
    pub at: Timestamp,
}

/// What another task is to this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationKind {
    BlockedBy,
    Blocks,
    Related,
    /// The application shows nothing.
    #[serde(other)]
    Unknown,
}

impl RelationKind {
    /// The same relation, seen from the other task.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::BlockedBy => Self::Blocks,
            Self::Blocks => Self::BlockedBy,
            Self::Related => Self::Related,
            Self::Unknown => Self::Unknown,
        }
    }
}

/// Left out if the reader does not see the project of the other task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Relation {
    pub other: TaskId,
    /// Where the other one is.
    pub project: ProjectId,
    pub kind: RelationKind,
}

/// How often a task comes back. `Repeat::next_after` in the domain says when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "every", rename_all = "snake_case")]
pub enum Repeat {
    Day,
    /// From Monday to Friday.
    WorkDay,
    Week,
    TwoWeeks,
    /// From 1 to 31, or the last day of a shorter month.
    Month {
        day: u8,
    },
    /// Bit 0 is Monday. From 1 to 127.
    Weekdays {
        days: u8,
    },
    /// The application shows that it comes back, and not when.
    #[serde(other)]
    Unknown,
}

impl Repeat {
    pub fn is_possible(self) -> bool {
        match self {
            Self::Month { day } => (1..=31).contains(&day),
            Self::Weekdays { days } => (1..=127).contains(&days),
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    pub from: MemberId,
    pub to: MemberId,
    pub at: Timestamp,
}

/// A deleted comment is no record. It is removed, and comes back whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: CommentId,
    pub task: TaskId,
    /// Where the task is. A comment follows its task: if a record says that the
    /// task is somewhere else, so are its comments.
    pub project: ProjectId,
    /// Given by the server. The order of the comments of a task, with gaps.
    pub position: Position,
    pub author: MemberId,
    pub at: Timestamp,
    /// Empty only with files.
    pub body: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_edited: bool,
    /// The comment on the same task that this one answers. It may be deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<CommentId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
}

/// Says that every living comment of a task from a position on is there: up to
/// the end, whatever comes there later, or for [`Load::Comments`] with a
/// `before` up to that position.
///
/// [`Load::Comments`]: crate::Load::Comments
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentStretch {
    pub task: TaskId,
    /// 1 means that nothing is before it.
    pub from: Position,
}

/// One entry in the history of a task, as this reader may see it. No record: no
/// delivery ever brings one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskChange {
    pub task: TaskId,
    /// Its place in the history of the task, with gaps. The last entry can
    /// change or go for five minutes.
    pub number: u32,
    pub by: MemberId,
    /// Set if a rule did it, which ran as `by`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<ByRule>,
    pub at: Timestamp,
    pub what: Happened,
}

/// The first entry says where the task comes from, the others what changed. A
/// reader does not see what happened while the task was private to someone else,
/// so for them another entry can be the first.
///
/// Names are as they were at that moment, because what they belong to can be
/// gone. Another task is a key, which is left out if the reader does not see
/// that project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Happened {
    Created,
    Copied {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<KeyIn>,
    },
    /// It followed a finished one.
    Repeated {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<KeyIn>,
    },
    FromTemplate {
        name: String,
    },
    Title {
        from: String,
        to: String,
    },
    /// Without the words, which can be long.
    Description {
        had_some: bool,
        has_some: bool,
    },
    Stage {
        from: StageMark,
        to: StageMark,
    },
    Priority {
        from: Priority,
        to: Priority,
    },
    Owner {
        from: MemberId,
        to: MemberId,
    },
    Dates {
        from: Dates,
        to: Dates,
    },
    Tagged {
        tag: TagId,
        name: String,
    },
    Untagged {
        tag: TagId,
        name: String,
    },
    Helpers {
        from: Vec<MemberId>,
        to: Vec<MemberId>,
    },
    StepAdded {
        step: StepId,
        text: String,
    },
    StepRenamed {
        step: StepId,
        from: String,
        to: String,
    },
    StepDone {
        step: StepId,
        text: String,
    },
    StepReopened {
        step: StepId,
        text: String,
    },
    StepRemoved {
        step: StepId,
        text: String,
    },
    StepOwner {
        step: StepId,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<MemberId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<MemberId>,
    },
    StepDue {
        step: StepId,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Due>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Due>,
    },
    PartAdded {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<KeyIn>,
    },
    PartRemoved {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<KeyIn>,
    },
    /// The task that it was and is a part of.
    Whole {
        was_part: bool,
        is_part: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<KeyIn>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<KeyIn>,
    },
    Project {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<KeyIn>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<KeyIn>,
    },
    /// The whole entry is left out if the reader does not see the other task.
    Relation {
        other: KeyIn,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<RelationKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<RelationKind>,
    },
    Value {
        field: FieldId,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SaidIn>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<SaidIn>,
    },
    Repeat {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Repeat>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Repeat>,
    },
    /// The application says that something changed.
    #[serde(other)]
    Unknown,
}

/// A status as it was called at that moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageMark {
    pub id: StageId,
    pub kind: StageKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The value of a field at that moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidIn {
    pub value: FieldValue,
    /// What the option was called, if the value is a choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
}
