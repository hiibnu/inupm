//! The requests of someone who is in, besides the open connection. All of them
//! carry the session in `Authorization: Bearer`, never in the address, and
//! [`PROTOCOL_HEADER`]. Getting in is in [`sign_in`](crate::sign_in), and making
//! workspaces and inviting in [`workspaces`](crate::workspaces).

use serde::{Deserialize, Serialize};

use crate::{Access, Capability, Epoch, Invitation, MemberId, ScopeContent, Seq, WorkspaceId};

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

/// Who a session belongs to, and what it opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// Sorted by workspace.
    pub memberships: Vec<Membership>,
    /// Missing for an account without an address, which only an old server has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountInfo>,
    /// Those that wait for the address of the account, the newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invitations: Vec<Invitation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountInfo {
    /// As [`limits::clean_email`](crate::limits::clean_email) returns it. It
    /// names the account on the computer.
    pub email: String,
    /// What this person was called last, or by Google.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    pub workspace: WorkspaceId,
    pub member: MemberId,
    pub name: String,
    /// How many people are active there.
    #[serde(default)]
    pub people: u32,
    #[serde(default)]
    pub access: Access,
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
    /// Seconds until it makes sense to ask again, for [`ErrorCode::TooMany`].
    /// Missing if waiting does not help.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<u32>,
}

impl From<ErrorCode> for ErrorBody {
    fn from(error: ErrorCode) -> Self {
        Self { error, wait: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// 400 and 413: the request can never succeed.
    Malformed,
    /// 401: no session, or one that ended.
    SignedOut,
    /// 404: there is no such workspace or invitation, or it is not for this
    /// person.
    Unavailable,
    /// 426: the application is too old.
    Outdated,
    /// 429: a limit is reached. Which one is not told.
    TooMany,
    /// 507: the workspace has no room left for files.
    OverQuota,
    /// 507: the server takes no more files for now.
    NoRoom,
    /// 409: this part is there with other bytes, so the file is not the one that
    /// the upload began with.
    Changed,
    /// 500 and 503: try again later.
    Failed,
    #[serde(other)]
    Unknown,
}
