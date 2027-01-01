//! Goals of a quarter, and what people say about them. The rules are in
//! `backend/docs/ARCHITECTURE.md`, sections 95 to 99.

use serde::{Deserialize, Serialize};

use crate::{CheckInId, GoalId, MemberId, ProjectId, ResultId, TaskId, Timestamp};

/// Everybody but guests sees all of them. How far one is follows from its
/// check-ins and from the tasks that the reader holds, so it is never in here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub id: GoalId,
    /// One line, never empty.
    pub title: String,
    pub owner: MemberId,
    pub quarter: Quarter,
    /// The lowest ID first. Never empty.
    pub results: Vec<KeyResult>,
    /// Whose tasks count, the lowest ID first. Never a private one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<ProjectId>,
    /// Those that count by themselves, the lowest ID first. Only the numbers,
    /// also of one that is deleted or went into a private project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<TaskId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Quarter {
    /// From [`Self::FIRST_YEAR`] to [`Self::LAST_YEAR`].
    pub year: u16,
    /// From 1 to 4.
    pub number: u8,
}

impl Quarter {
    pub const FIRST_YEAR: u16 = 2000;
    pub const LAST_YEAR: u16 = 2999;

    pub fn is_valid(self) -> bool {
        (Self::FIRST_YEAR..=Self::LAST_YEAR).contains(&self.year) && (1..=4).contains(&self.number)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyResult {
    /// Made by the application.
    pub id: ResultId,
    /// One line, never empty.
    pub title: String,
    #[serde(flatten)]
    pub measure: Measure,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "measure", rename_all = "snake_case")]
pub enum Measure {
    /// In thousandths, and never the same twice.
    Number {
        from: i64,
        to: i64,
        /// What is counted.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        unit: String,
    },
    /// The share of the linked tasks that are finished.
    Tasks,
    /// Shown as [`Self::Tasks`].
    #[serde(other)]
    Unknown,
}

/// What someone said about a goal on a day. Never changed, only taken back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckIn {
    pub id: CheckInId,
    pub goal: GoalId,
    pub by: MemberId,
    /// When the server took it. The later one counts, and then the higher ID.
    pub at: Timestamp,
    pub status: GoalStatus,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The results that moved. One can be gone since, and come back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ResultValue>,
}

/// Where a result stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultValue {
    pub result: ResultId,
    /// In thousandths.
    pub value: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalStatus {
    OnTrack,
    AtRisk,
    Behind,
    /// Shown as [`Self::AtRisk`].
    #[serde(other)]
    Unknown,
}

/// What one person changed about a goal at once. What is not in here stays as
/// others made it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quarter: Option<Quarter>,
    /// New ones, those that say something else now, and those that come back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<KeyResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without_results: Vec<ResultId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<ProjectId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without_projects: Vec<ProjectId>,
}
