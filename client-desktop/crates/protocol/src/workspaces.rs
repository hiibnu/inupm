//! Making a workspace, and asking people into one. All of these need the
//! session and a network: they are requests, not commands, because they are
//! about someone who is no member yet, or about what only managers may see.

use serde::{Deserialize, Serialize};

use crate::{
    Access, CommandId, ConversationId, InviteId, MemberId, Secret, Timestamp, WorkspaceId,
};

/// `POST` with [`NewWorkspace`], answered with [`Membership`](crate::Membership).
pub const WORKSPACES: &str = "/v1/workspaces";
/// `POST` with [`LookAt`], answered with [`Invitation`].
pub const LOOK: &str = "/v1/invitations/look";
/// `POST` with [`Join`], answered with [`Membership`](crate::Membership).
pub const JOIN: &str = "/v1/invitations/join";
/// `POST` with [`Decline`], answered with [`Done`].
pub const DECLINE: &str = "/v1/invitations/decline";

/// What a link and the mail of an invitation lead to, below the address of the
/// server. A person pastes it into the application.
pub const INVITATION_PAGE: &str = "/i/";

/// `GET`, and `POST` with [`Invite`]. Answered with [`Invited`] for the latter
/// and otherwise with [`Invitations`].
pub fn invitations(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/invitations")
}

/// `POST` with an empty body, answered with [`Invitations`].
pub fn invitation_resend(workspace: WorkspaceId, id: InviteId) -> String {
    format!("/v1/workspaces/{workspace}/invitations/{id}/resend")
}

/// `POST` with an empty body, answered with [`Invitations`].
pub fn invitation_withdraw(workspace: WorkspaceId, id: InviteId) -> String {
    format!("/v1/workspaces/{workspace}/invitations/{id}/withdraw")
}

/// `POST` with [`LinkRequest`], answered with [`Invitations`].
pub fn invitation_link(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/invitations/link")
}

/// The token in what someone pasted: a whole link, whatever its server, or only
/// its end. The caller must check the server before it asks about the token.
pub fn read_invitation(pasted: &str) -> Option<Secret> {
    let pasted = pasted.trim();
    let end = pasted.rsplit_once(INVITATION_PAGE);
    let token = end.map_or(pasted, |(_, token)| token.trim_end_matches('/'));
    token.to_owned().try_into().ok()
}

/// There is nothing to tell. Later versions may add fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWorkspace {
    /// The same one again gets the same workspace again.
    pub key: CommandId,
    pub name: String,
    /// The first channel, open to everyone, already in the form of a name.
    pub channel: String,
    pub project: String,
    /// What the founder is called there.
    pub person: String,
}

/// An invitation as the person who got it sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    /// Missing for one that everyone with the link has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<InviteId>,
    /// The name of the workspace.
    pub workspace: String,
    /// How many people are active there.
    pub people: u32,
    /// The name of whoever sent it, or who made the link.
    pub by: String,
    pub access: Access,
    /// The name of the one channel that a guest will see.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

/// Which invitation someone means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum InvitationKey {
    /// One that [`SessionInfo`](crate::SessionInfo) listed.
    Id { id: InviteId },
    /// The end of a link, or of the address in a mail.
    Token { token: Secret },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookAt {
    pub token: Secret,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Join {
    pub invitation: InvitationKey,
    /// What the new member is called there.
    pub person: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decline {
    pub id: InviteId,
}

/// Everything about invitations that managers see, and nobody else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitations {
    /// Those without an answer, the newest first.
    pub waiting: Vec<WaitingInvitation>,
    /// Missing while there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<InviteLink>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingInvitation {
    pub id: InviteId,
    pub email: String,
    pub access: Access,
    /// Of a guest. Missing if the reader does not see that channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<ConversationId>,
    pub by: MemberId,
    /// The last time.
    pub sent_at: Timestamp,
    /// Whether the mail went out. The invitation counts without it too.
    pub is_mailed: bool,
    /// From then on it counts only after it was sent again.
    pub expires_at: Timestamp,
}

/// Lets everyone in who has it, as an ordinary member.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteLink {
    pub url: String,
    pub expires_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    /// At most [`limits::INVITED_AT_ONCE`](crate::limits::INVITED_AT_ONCE).
    pub emails: Vec<String>,
    /// Never an owner.
    pub access: Access,
    /// Needed for a guest, and only possible for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<ConversationId>,
    pub language: crate::Language,
}

/// All of them or none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Invited {
    Sent(Invitations),
    /// Someone with this address works here, or did.
    Member {
        email: String,
    },
    /// This address has an invitation that still counts.
    Waiting {
        email: String,
    },
    /// The channel is missing, archived, or not one the inviter writes in.
    NoChannel,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRequest {
    pub to: LinkChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkChange {
    /// Leaves one that still counts as it is.
    On,
    Off,
    /// Makes another one. The old one ends in the same moment.
    Renew,
    #[serde(other)]
    Unknown,
}

/// The address is as good as a key.
impl std::fmt::Debug for InviteLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InviteLink").finish_non_exhaustive()
    }
}
