//! The requests besides the open connection. All of them carry the session in
//! `Authorization: Bearer`, never in the address, and [`PROTOCOL_HEADER`].

use serde::{Deserialize, Serialize};

use crate::{Capability, Epoch, MemberId, ScopeContent, Seq, WorkspaceId};

/// Holds [`PROTOCOL`](crate::PROTOCOL) as a decimal number.
pub const PROTOCOL_HEADER: &str = "inupm-protocol";

/// `GET`, answered with [`SessionInfo`].
pub const SESSION: &str = "/v1/session";

/// `GET`, answered with [`Snapshot`].
pub fn snapshot(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/snapshot")
}

/// `POST` with a [`Batch`](crate::Batch), answered with an
/// [`Answer`](crate::Answer), also when it is refused.
pub fn commands(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/commands")
}

/// `GET`, upgraded to a WebSocket.
pub fn live(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/live")
}

/// The workspaces that a session opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// Sorted by workspace.
    pub memberships: Vec<Membership>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    pub workspace: WorkspaceId,
    pub member: MemberId,
    pub name: String,
}

/// Everything one reader sees, exactly as it was at `seq`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub epoch: Epoch,
    pub seq: Seq,
    pub me: MemberId,
    pub capabilities: Vec<Capability>,
    /// Always holds [`Scope::Workspace`](crate::Scope::Workspace).
    pub scopes: Vec<ScopeContent>,
}

/// The body of every answer that is not 200.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: ErrorCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// 400 and 413: the request can never succeed.
    Malformed,
    /// 401: no session, or one that ended.
    SignedOut,
    /// 404: there is no such workspace, or the member is not in it.
    Unavailable,
    /// 426: the application is too old.
    Outdated,
    /// 500 and 503: try again later.
    Failed,
    #[serde(other)]
    Unknown,
}
