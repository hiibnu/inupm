//! What people say from time to time about how a project goes. Requests and no
//! commands: a log grows, and is read only now and then.
//! `backend/docs/ARCHITECTURE.md`, section 116.

use serde::{Deserialize, Serialize};

use crate::{GoalStatus, MemberId, ProjectId, ProjectUpdateId, Timestamp, WorkspaceId};

/// `GET`, answered with [`ProjectUpdates`], as is every request here. Without
/// `before` the newest ones, and with it those right before that one.
pub fn updates(
    workspace: WorkspaceId,
    project: ProjectId,
    before: Option<ProjectUpdateId>,
) -> String {
    let path = format!("/v1/workspaces/{workspace}/projects/{project}/updates");
    match before {
        Some(id) => format!("{path}?before={id}"),
        None => path,
    }
}

/// `POST` with [`SayUpdate`].
pub fn update(workspace: WorkspaceId, project: ProjectId, id: ProjectUpdateId) -> String {
    format!("{}/{id}", updates(workspace, project, None))
}

/// `POST` without anything.
pub fn update_delete(workspace: WorkspaceId, project: ProjectId, id: ProjectUpdateId) -> String {
    format!("{}/delete", update(workspace, project, id))
}

/// `POST` without anything.
pub fn update_restore(workspace: WorkspaceId, project: ProjectId, id: ProjectUpdateId) -> String {
    format!("{}/restore", update(workspace, project, id))
}

/// At most [`limits::UPDATES_PAGE`](crate::limits::UPDATES_PAGE), the newest
/// first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectUpdates {
    pub updates: Vec<ProjectUpdate>,
    /// Whether there are older ones.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_older: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectUpdate {
    pub id: ProjectUpdateId,
    pub by: MemberId,
    pub at: Timestamp,
    pub health: GoalStatus,
    pub note: String,
}

/// Says how a project goes, which is also what the project says from then on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SayUpdate {
    pub health: GoalStatus,
    pub note: String,
}
