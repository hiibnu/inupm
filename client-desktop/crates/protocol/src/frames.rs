//! What goes over the open connection. Every frame is one text message with
//! one JSON object.

use serde::{Deserialize, Serialize};

use crate::{Epoch, MemberId, Record, RecordKey, Scope, ScopeContent, Seq};

/// Typing and presence come later as further variants.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum ServerFrame {
    /// The answer to [`ClientFrame::Start`], and always the first frame.
    Hello(Hello),
    Delivery(Delivery),
    /// The last frame before the server closes the connection.
    Goodbye {
        reason: GoodbyeReason,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum ClientFrame {
    /// The first frame, and the only one in step 1. Both values come from the
    /// same saved copy.
    Start {
        protocol: u32,
        epoch: Epoch,
        cursor: Seq,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub epoch: Epoch,
    /// The last number of the workspace.
    pub seq: Seq,
    pub me: MemberId,
    pub capabilities: Vec<Capability>,
    pub resume: Resume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resume {
    /// Deliveries follow, from the cursor of the reader on.
    Continue,
    /// The copy of the reader is of no use. The server closes the connection,
    /// and the reader loads a snapshot. Anything unknown means this too.
    #[serde(other)]
    Reload,
}

/// Everything that changed for one reader after `from`, up to and including
/// `to`. It is complete even if it holds nothing, because then nothing in
/// between was for them.
///
/// Apply in the order of the fields, all or nothing, and only if `from` is the
/// cursor. Then `to` is the cursor. Every record is as it was at `to`, so no
/// record is in here twice.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub from: Seq,
    pub to: Seq,
    /// Out of sight from now on. Drop all of their records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<Scope>,
    /// In sight from now on, with everything in them. Any older records of the
    /// same scope are replaced.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gained: Vec<ScopeContent>,
    /// Gone. May name records that the reader never had.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<RecordKey>,
    /// New or changed, each one whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<Record>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoodbyeReason {
    /// The session ended. Ask the person to sign in.
    SignedOut,
    /// The person is no longer in this workspace.
    Removed,
    /// The application is too old for this server.
    Outdated,
    /// Come back soon: the server restarts, or the reader was too slow.
    ComeBack,
    /// Treated like [`Self::ComeBack`].
    #[serde(other)]
    Unknown,
}

/// What a server can do. The application hides everything in a server
/// workspace whose capability is not in the list. Never sent back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Writing, editing, deleting, restoring, and reading in channels.
    Messages,
    /// Adding and removing people in a channel, joining, and leaving.
    ChannelMembers,
    /// Tasks with their title, description, status, owner, priority, dates, and
    /// order.
    Tasks,
    // From here to `Office` nothing has a server yet.
    /// Making channels, and changing what is set about them.
    Channels,
    /// Direct messages and groups.
    DirectMessages,
    Threads,
    Reactions,
    Files,
    /// Pinned and saved messages.
    Pins,
    /// Passing a message on to another place.
    Forwarding,
    ScheduledMessages,
    /// Making projects, and changing them and their stages.
    Projects,
    /// Steps, comments, tags, helpers, subtasks, relations, fields, templates,
    /// repeating, and moving between projects.
    TaskDetails,
    TaskHistory,
    /// Tasks made from messages, and shared in them.
    TaskLinks,
    /// Invitations, roles, and one's own profile and presence: all of it. The
    /// parts of it that a server has are named one by one further below.
    People,
    TeamsAndEmoji,
    Inbox,
    Documents,
    Goals,
    Approvals,
    Meetings,
    Calls,
    Automation,
    Apps,
    Office,
    // Parts of `People`, which the server has from step 2 on.
    /// The page of members, changing access, deactivating, and bringing back.
    Members,
    /// Inviting by address and by link.
    Invitations,
    /// One's own name and job. Not the photo, the look, how to be reached, the
    /// status, or the presence.
    Profile,
    /// Changing the name of the workspace.
    WorkspaceName,
    #[serde(other)]
    Unknown,
}

impl Capability {
    /// What the server of step 1 announces.
    pub const STEP_1: [Self; 3] = [Self::Messages, Self::ChannelMembers, Self::Tasks];
    /// What the server of step 2 announces.
    pub const STEP_2: [Self; 7] = [
        Self::Messages,
        Self::ChannelMembers,
        Self::Tasks,
        Self::Members,
        Self::Invitations,
        Self::Profile,
        Self::WorkspaceName,
    ];
}
