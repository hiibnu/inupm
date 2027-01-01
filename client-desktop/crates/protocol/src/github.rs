//! Repositories at GitHub whose pushes show in a channel. Connecting one is a
//! request and no command, because only managers may know of it. What was
//! pushed is a line of the conversation, [`ChatLine::Push`](crate::ChatLine).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{ConversationId, HookId, MemberId, Timestamp, WorkspaceId, limits};

/// `GET`, answered with [`GithubHooks`], and `POST` with [`NewGithubHook`],
/// answered with [`GithubConnected`].
pub fn hooks(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/hooks")
}

/// Another secret, and the old one ends in the same moment. `POST` with an
/// empty body, answered with [`GithubHooks`].
pub fn hook_renew(workspace: WorkspaceId, id: HookId) -> String {
    format!("/v1/workspaces/{workspace}/hooks/{id}/renew")
}

/// `POST` with an empty body, answered with [`GithubHooks`].
pub fn hook_remove(workspace: WorkspaceId, id: HookId) -> String {
    format!("/v1/workspaces/{workspace}/hooks/{id}/remove")
}

/// Everything that managers see, and nobody else.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubHooks {
    /// The newest first.
    pub hooks: Vec<GithubHook>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubHook {
    pub id: HookId,
    pub by: MemberId,
    pub at: Timestamp,
    /// Missing if the reader does not see that channel. Then the two below are
    /// missing too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<ConversationId>,
    /// The one that was heard of last, as `owner/name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<HookSetup>,
    /// When GitHub was heard last. Missing until the first time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard_at: Option<Timestamp>,
}

/// What somebody has to enter at GitHub.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookSetup {
    pub url: String,
    pub secret: String,
}

/// Whoever has both can write into the channel.
impl fmt::Debug for HookSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HookSetup").finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewGithubHook {
    pub channel: ConversationId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum GithubConnected {
    Made {
        /// The new one among them.
        id: HookId,
        hooks: Vec<GithubHook>,
    },
    /// The channel is missing, archived, or not one the reader writes in.
    NoChannel,
    /// There are [`limits::HOOKS`] already.
    Full,
    #[serde(other)]
    Unknown,
}

/// New commits on a branch. Whoever may push chose all of these words, so they
/// are shown as they are and never read as more than that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Push {
    /// As `owner/name`.
    pub repository: String,
    pub branch: String,
    /// At least 1.
    pub commits: u32,
    /// The whole hash of the last one.
    pub head: String,
    /// The first line of what the last one says. Empty if it says nothing.
    pub title: String,
    /// What whoever pushed is called at GitHub. Nobody knows which member that is.
    pub by: String,
}

/// Where a commit can be read. Nothing unless both parts are what they should
/// be, because people click on it.
pub fn commit_page(repository: &str, head: &str) -> Option<String> {
    let is_whole = is_repository(repository) && is_commit(head);
    is_whole.then(|| format!("https://github.com/{repository}/commit/{head}"))
}

/// Whether this is `owner/name` as GitHub allows it.
pub fn is_repository(name: &str) -> bool {
    let is_part = |part: &str| {
        let is_plain = |it: u8| it.is_ascii_alphanumeric() || matches!(it, b'-' | b'_' | b'.');
        part.bytes().any(|it| it != b'.') && part.bytes().all(is_plain)
    };
    name.len() <= limits::REPOSITORY
        && name
            .split_once('/')
            .is_some_and(|(owner, name)| is_part(owner) && is_part(name))
}

/// Whether this is the whole hash of a commit, of either kind.
pub fn is_commit(hash: &str) -> bool {
    matches!(hash.len(), 40 | 64) && hash.bytes().all(|it| it.is_ascii_hexdigit())
}
