//! Projects, what is set up in them, and tags. The rules are in
//! `backend/docs/ARCHITECTURE.md`, sections 31 to 34 and 41.

use serde::{Deserialize, Serialize};

use crate::{
    Day, FieldId, GoalStatus, MemberId, MinuteOfDay, OptionId, Priority, ProjectId, Repeat,
    StageId, TagId, TemplateId, work::ProjectField,
};

/// Shared ones stand in the order of their IDs, the private one after them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    /// Starts the key of every task, as in "PG-12". Never changes.
    pub prefix: String,
    /// Only the reader sees it.
    pub is_private: bool,
    pub is_archived: bool,
    /// Only its members see it, with owners and admins.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_restricted: bool,
    /// Who works on it, in the order they came, also those who left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<MemberId>,
    /// The living ones, in the order people gave them.
    pub stages: Vec<Stage>,
    /// The living ones, in the order people gave them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// Empty for a guest, who may be the client.
    #[serde(default, skip_serializing_if = "ProjectFacts::is_empty")]
    pub facts: ProjectFacts,
}

/// Who a project is for, what kind of work it is, when it should be done, and how
/// people say it goes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFacts {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// In the words of whoever wrote it. Two that differ only in their capitals
    /// mean the same.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline: Option<Day>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<GoalStatus>,
}

impl ProjectFacts {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// What is said here about the same thing as `like`, if it is one of these.
    pub fn now(&self, like: &ProjectField) -> Option<ProjectField> {
        Some(match like {
            ProjectField::Client { .. } => ProjectField::Client {
                value: self.client.clone(),
            },
            ProjectField::Category { .. } => ProjectField::Category {
                value: self.category.clone(),
            },
            ProjectField::Deadline { .. } => ProjectField::Deadline { day: self.deadline },
            ProjectField::Health { .. } => ProjectField::Health {
                status: self.health,
            },
            ProjectField::Name { .. }
            | ProjectField::Archived { .. }
            | ProjectField::Restricted { .. }
            | ProjectField::Unknown => return None,
        })
    }

    /// Takes over one of these. Anything else changes nothing.
    pub fn take(&mut self, to: &ProjectField) {
        match to {
            ProjectField::Client { value } => self.client.clone_from(value),
            ProjectField::Category { value } => self.category.clone_from(value),
            ProjectField::Deadline { day } => self.deadline = *day,
            ProjectField::Health { status } => self.health = *status,
            ProjectField::Name { .. }
            | ProjectField::Archived { .. }
            | ProjectField::Restricted { .. }
            | ProjectField::Unknown => {}
        }
    }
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
    /// Never changes.
    pub kind: StageKind,
    /// Without one it is called what its kind is called in every language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Number,
    Choice,
    Date,
    Person,
    Checkbox,
    /// The application leaves out the whole field.
    #[serde(other)]
    Unknown,
}

/// Something that a project asks about each of its tasks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub id: FieldId,
    pub name: String,
    /// Never changes.
    pub kind: FieldKind,
    /// Whether the list and the cards show it.
    pub is_shown: bool,
    /// The living ones, in the order they were added. Empty unless the kind is
    /// a choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<FieldOption>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldOption {
    pub id: OptionId,
    pub name: String,
    pub color: u64,
}

/// What a task says in a field. A checkbox without a tick has no value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FieldValue {
    /// One line, never blank.
    Text {
        value: String,
    },
    /// In thousandths.
    Number {
        value: i64,
    },
    Choice {
        option: OptionId,
    },
    Date {
        day: Day,
    },
    Person {
        member: MemberId,
    },
    Checked,
    /// The application shows nothing.
    #[serde(other)]
    Unknown,
}

impl FieldValue {
    /// The only kind of field that can hold it.
    pub const fn kind(&self) -> FieldKind {
        match self {
            Self::Text { .. } => FieldKind::Text,
            Self::Number { .. } => FieldKind::Number,
            Self::Choice { .. } => FieldKind::Choice,
            Self::Date { .. } => FieldKind::Date,
            Self::Person { .. } => FieldKind::Person,
            Self::Checked => FieldKind::Checkbox,
            Self::Unknown => FieldKind::Unknown,
        }
    }
}

/// Tasks keep the tag that was put on them, and `fate` says what it means now.
/// So deleting, merging, and taking that back changes one record, however many
/// tasks have it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub id: TagId,
    pub name: String,
    pub color: u64,
    /// The private project of the reader, while no shared task ever had this
    /// tag. Nobody else knows of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_in: Option<ProjectId>,
    /// Missing while it lives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fate: Option<TagFate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "fate", rename_all = "snake_case")]
pub enum TagFate {
    /// Means nothing on a task.
    Deleted,
    /// Means the other one, which can have a fate itself.
    MergedInto { tag: TagId },
    /// Counts as deleted.
    #[serde(other)]
    Unknown,
}

/// Work that people plan the same way again and again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub id: TemplateId,
    pub project: ProjectId,
    pub name: String,
    /// At least one. Every whole comes before its parts.
    pub plans: Vec<TaskPlan>,
}

/// A task that does not exist yet. Its days count from the day it is made. What
/// it names can be gone by now, and is then left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPlan {
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub priority: Priority,
    pub owner: MemberId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<PlannedDue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ValueIn>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<PlannedStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// The place of its whole among the plans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedDue {
    /// Days after the first one.
    pub after: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minute: Option<MinuteOfDay>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedStep {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<PlannedDue>,
}

/// The value of one field of a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueIn {
    pub field: FieldId,
    pub value: FieldValue,
}
