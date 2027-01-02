//! What commands say about projects, tags, tasks, and what hangs on them. Who
//! may do it and what it does is in `backend/docs/ARCHITECTURE.md`, sections 31
//! to 42.

use serde::{Deserialize, Serialize};

use crate::{
    CommentId, Dates, Day, Due, FieldId, FieldKind, FieldValue, FileId, GoalStatus, MemberId,
    OptionId, Priority, ProjectId, RelationKind, Repeat, StageId, StageKind, StepId, TagId, TaskId,
    TaskPlan, TemplateId, ValueIn,
};

/// Begins with the five standard stages, whose IDs follow from its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewProject {
    pub id: ProjectId,
    pub name: String,
    pub prefix: String,
}

/// One thing about a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum ProjectField {
    Name {
        value: String,
    },
    Archived {
        is_archived: bool,
    },
    /// Who it is for. Empty takes it away.
    Client {
        value: String,
    },
    /// The kind of work that it is. Empty takes it away.
    Category {
        value: String,
    },
    /// The day on which it should be done.
    Deadline {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        day: Option<Day>,
    },
    /// How people say it goes.
    Health {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<GoalStatus>,
    },
    /// Whether only its members see it, with owners and admins.
    Restricted {
        is_restricted: bool,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewStage {
    pub id: StageId,
    pub project: ProjectId,
    pub kind: StageKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u64>,
    /// A living stage of the same project, or none to stand first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<StageId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum StageField {
    /// Without one it is called what its kind is called.
    Name {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Color {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<u64>,
    },
    #[serde(other)]
    Unknown,
}

/// Stands after the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewField {
    pub id: FieldId,
    pub project: ProjectId,
    pub name: String,
    pub kind: FieldKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_shown: bool,
    /// Only for a choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<NewOption>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewOption {
    pub id: OptionId,
    pub name: String,
    pub color: u64,
}

/// One thing that a project says about one of its fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum FieldTrait {
    Name {
        value: String,
    },
    Shown {
        is_shown: bool,
    },
    #[serde(other)]
    Unknown,
}

/// One thing about a value that people can choose, or about a tag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum LabelField {
    Name {
        value: String,
    },
    Color {
        value: u64,
    },
    #[serde(other)]
    Unknown,
}

macro_rules! same_field {
    ($($name:ident),* $(,)?) => {$(
        impl $name {
            /// Whether both are about the same field, whatever they hold.
            pub fn is_same_field(&self, other: &Self) -> bool {
                std::mem::discriminant(self) == std::mem::discriminant(other)
            }
        }
    )*};
}

same_field!(ProjectField, StageField, FieldTrait, LabelField, StepField);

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
    /// As in [`Command::PlaceTask`](crate::Command::PlaceTask).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<TaskId>,
    #[serde(default, skip_serializing_if = "NewDetails::is_empty")]
    pub details: NewDetails,
}

/// What a new task has from the start. As in [`TaskDetails`](crate::TaskDetails).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<MemberId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<NewStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ValueIn>,
    /// Either uploaded for a task by the member and in use nowhere yet, or on
    /// a task that they see, which keeps it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// For the first entry of its history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

impl NewDetails {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Where a new task comes from. One that is not there, or that the member does
/// not see, is the same as none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Origin {
    Task {
        task: TaskId,
    },
    Template {
        template: TemplateId,
    },
    #[serde(other)]
    Unknown,
}

/// A step of a task that is made with it, without a tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewStep {
    pub id: StepId,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Due>,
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
    /// The task that it is a part of, in the same project.
    Whole {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<TaskId>,
    },
    /// What it says in one field of its project.
    Value {
        #[serde(rename = "in")]
        field: FieldId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<FieldValue>,
    },
    Repeat {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Repeat>,
    },
    #[serde(other)]
    Unknown,
}

impl TaskField {
    /// Whether both are about the same field, whatever they hold.
    pub fn is_same_field(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Value { field, .. }, Self::Value { field: other, .. }) => field == other,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum StepField {
    Text {
        value: String,
    },
    Done {
        is_done: bool,
    },
    Owner {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<MemberId>,
    },
    Due {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Due>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewComment {
    pub id: CommentId,
    pub task: TaskId,
    /// Empty only with files.
    #[serde(default)]
    pub body: String,
    /// A living comment on the same task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<CommentId>,
    /// All of them must be on the server, for a task, from the same member, and
    /// in use nowhere yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTemplate {
    pub id: TemplateId,
    pub project: ProjectId,
    pub name: String,
    pub plans: Vec<TaskPlan>,
}

/// For `only_if` where the value itself can be missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationIs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<RelationKind>,
}

/// For `only_if` where the value itself can be missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkIs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
}
