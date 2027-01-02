//! What people did to run the workspace. Only managers may ask for it, and no
//! delivery ever tells of it. `backend/docs/ARCHITECTURE.md`, section 106.

use serde::{Deserialize, Serialize};

use crate::{Access, AuditId, ConversationId, MemberId, RuleId, Timestamp, WorkspaceId};

/// `GET`, answered with [`AuditPage`]. Without `before` the newest entries, and
/// with it those right before that one.
pub fn audit(workspace: WorkspaceId, before: Option<AuditId>) -> String {
    let path = format!("/v1/workspaces/{workspace}/audit");
    before.map_or(path.clone(), |id| format!("{path}?before={id}"))
}

/// At most [`limits::AUDIT_PAGE`](crate::limits::AUDIT_PAGE), the newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    /// Whether there are older ones.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_older: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: AuditId,
    pub by: MemberId,
    pub at: Timestamp,
    pub what: Audited,
}

/// The name of a rule is that of the moment. It is left out if the reader does
/// not see where the rule is, and so is a channel out of sight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Audited {
    /// The workspace.
    Created,
    Access {
        member: MemberId,
        from: Access,
        to: Access,
    },
    Deactivated {
        member: MemberId,
    },
    Restored {
        member: MemberId,
    },
    Invited {
        email: String,
        access: Access,
    },
    InviteWithdrawn {
        email: String,
    },
    /// By whoever was asked. `by` is who invited them.
    InviteDeclined {
        email: String,
    },
    /// Someone came by an invitation or the link.
    Joined {
        access: Access,
    },
    /// Whether the link for new members works from now on.
    Link {
        is_on: bool,
    },
    LinkRenewed,
    RuleMade {
        rule: RuleId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    RuleChanged {
        rule: RuleId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    RuleSwitched {
        rule: RuleId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        is_on: bool,
    },
    RuleDeleted {
        rule: RuleId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// The pushes of a repository at GitHub show in this channel from now on.
    GithubConnected {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<ConversationId>,
    },
    /// With another secret.
    GithubRenewed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<ConversationId>,
    },
    GithubRemoved {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<ConversationId>,
    },
    /// Whether someone sees the deals from now on.
    SalesAccess {
        member: MemberId,
        is_on: bool,
    },
    /// The application leaves out the entry.
    #[serde(other)]
    Unknown,
}
