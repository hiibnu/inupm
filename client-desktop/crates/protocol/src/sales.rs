//! Deals that a company wants to win. Requests and no commands: they are only
//! for a few people, and no delivery ever tells of them.
//! `backend/docs/ARCHITECTURE.md`, section 115.

use serde::{Deserialize, Serialize};

use crate::{DealId, MemberId, ProjectId, Timestamp, WorkspaceId};

/// `GET`, answered with [`Sales`], as is every request here.
pub fn sales(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/sales")
}

/// `POST` with [`SaveDeal`].
pub fn deal(workspace: WorkspaceId, id: DealId) -> String {
    format!("{}/deals/{id}", sales(workspace))
}

/// `POST` with [`DeleteDeal`].
pub fn deal_delete(workspace: WorkspaceId, id: DealId) -> String {
    format!("{}/delete", deal(workspace, id))
}

/// `POST` with [`SetSalesPerson`]. Only for managers.
pub fn sales_people(workspace: WorkspaceId) -> String {
    format!("{}/people", sales(workspace))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DealStage {
    Lead,
    Proposal,
    Negotiation,
    Won,
    Lost,
    #[serde(other)]
    Unknown,
}

impl DealStage {
    /// In the order that a deal goes through them.
    pub const ALL: [Self; 5] = [
        Self::Lead,
        Self::Proposal,
        Self::Negotiation,
        Self::Won,
        Self::Lost,
    ];

    /// Whether it can still be won.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Lead | Self::Proposal | Self::Negotiation)
    }
}

/// What people say about a deal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DealFacts {
    pub client: String,
    /// What the work is.
    pub title: String,
    /// In whole rupiah, at most [`limits::DEAL_VALUE`](crate::limits::DEAL_VALUE).
    pub value: i64,
    pub stage: DealStage,
    /// Who takes care of it.
    pub owner: MemberId,
    /// Whom to speak to there and how, in one line. May be empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub contact: String,
    /// Where the work is done. Not everyone who sees the deal may see it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deal {
    pub id: DealId,
    #[serde(flatten)]
    pub facts: DealFacts,
    /// Since when it is in this stage.
    pub since: Timestamp,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sales {
    /// The one that changed its stage last comes first.
    pub deals: Vec<Deal>,
    /// Who takes part because a manager chose them. Managers always do.
    pub people: Vec<MemberId>,
}

/// Writes a deal down, or changes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveDeal {
    pub to: DealFacts,
    /// What it was when somebody began to change it. Without it the deal is
    /// new, or was deleted and comes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<DealFacts>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteDeal {
    /// What it was when somebody decided that.
    pub from: DealFacts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetSalesPerson {
    pub member: MemberId,
    pub is_in: bool,
}

/// Won deals in percent of all that were decided. `None` before the first one.
pub fn win_rate(won: u64, lost: u64) -> Option<u64> {
    let decided = won + lost;
    (won * 200 + decided).checked_div(decided * 2)
}
