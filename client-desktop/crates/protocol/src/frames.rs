//! What goes over the open connection. Every frame is one text message with
//! one JSON object.

use serde::{Deserialize, Serialize};

use crate::{Epoch, Lane, Load, MemberId, Page, Record, RecordKey, Scope, ScopeContent, Seq};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum ServerFrame {
    /// The answer to [`ClientFrame::Start`], and always the first frame.
    Hello(Hello),
    Delivery(Delivery),
    /// The answer to [`ClientFrame::Load`].
    Page(Page),
    /// Someone else is writing there. It counts for
    /// [`limits::TYPING_COUNTS`](crate::limits::TYPING_COUNTS) seconds, or until
    /// their message is there. Has no number, and may be lost.
    Typing {
        lane: Lane,
        member: MemberId,
    },
    /// Who has the application open. Has no number and is stored nowhere, on
    /// both sides. Whoever is not named is not there.
    Presence {
        /// Forget what was told before. Always so for the first one after
        /// [`ServerFrame::Hello`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_whole: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        came: Vec<MemberId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        left: Vec<MemberId>,
    },
    /// The last frame before the server closes the connection.
    Goodbye {
        reason: GoodbyeReason,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum ClientFrame {
    /// The first frame, and only once. Both values come from the same saved
    /// copy.
    Start {
        protocol: u32,
        epoch: Epoch,
        cursor: Seq,
    },
    /// Asks for something that the copy does not hold.
    Load {
        /// Any number that tells the answers of one connection apart.
        request: u32,
        load: Load,
    },
    /// The member is writing there. Sent at most every
    /// [`limits::TYPING_EVERY`](crate::limits::TYPING_EVERY) seconds.
    Typing { lane: Lane },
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
    // An application of step 4 knows this one and `Inbox` under the names of
    // their variants, see below.
    /// Messages that wait on the server.
    #[serde(rename = "sending_later")]
    ScheduledMessages,
    // An application of step 3 knows these four under the names of their
    // variants. It would show the views and could send nothing of what someone
    // does in them, so they have other names on the wire.
    /// Making projects, and changing them, their stages, and their fields.
    #[serde(rename = "project_setup")]
    Projects,
    /// Steps, tags, helpers, subtasks, relations, values of fields, and moving
    /// between projects. The other parts are named one by one further below.
    #[serde(rename = "task_parts")]
    TaskDetails,
    #[serde(rename = "task_changes")]
    TaskHistory,
    /// Tasks made from messages, and shared in them.
    #[serde(rename = "task_talk")]
    TaskLinks,
    /// Invitations, roles, and one's own profile and presence: all of it. The
    /// parts of it that a server has are named one by one further below.
    People,
    TeamsAndEmoji,
    /// Items, reading, putting off, and due tasks.
    #[serde(rename = "inbox_items")]
    Inbox,
    // An application of step 7 has only the simulation behind `documents`.
    #[serde(rename = "shared_documents")]
    Documents,
    // An application of step 8 has only the simulation behind `goals`.
    #[serde(rename = "shared_goals")]
    Goals,
    // An application of step 6 has only the simulation behind `approvals`.
    #[serde(rename = "approval_requests")]
    Approvals,
    // An application of step 5 has only the simulation behind `meetings`.
    /// Planning meetings in a conversation. Joining one needs [`Self::Calls`].
    #[serde(rename = "planned_meetings")]
    Meetings,
    // An application of step 5 has only the simulation behind `calls`.
    /// Calls with sound and picture. Offered only if the server has LiveKit.
    #[serde(rename = "live_calls")]
    Calls,
    // An application of step 9 has only the simulation behind `automation`.
    #[serde(rename = "shared_automation")]
    Automation,
    /// What people did to run the workspace, for managers.
    #[serde(rename = "audit_log")]
    Audit,
    // An application of step 10 has only the simulation behind `apps`.
    /// Repositories at GitHub whose pushes show in a channel, for managers.
    #[serde(rename = "connected_apps")]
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
    // Parts of `People` and `TeamsAndEmoji`, from step 3 on.
    /// Who is writing.
    Typing,
    /// Who is there, whether they want to be reached, and what they say they
    /// are doing.
    Presence,
    /// How to be reached outside the application.
    Contact,
    Look,
    Photo,
    /// Adding, deleting, and showing emoji of the workspace.
    Emoji,
    /// Looking for messages and files on the server.
    Search,
    // Parts of what tasks can do, from step 4 on.
    /// With their reactions, their files, and looking for them.
    Comments,
    /// Files of a task itself.
    TaskFiles,
    Repeating,
    /// Templates, and duplicates of tasks.
    Templates,
    // From step 5 on.
    Teams,
    /// Keywords, do not disturb, and what each conversation may say aloud.
    Quiet,
    /// Stars, sections, and the order of the rows.
    OwnSidebar,
    SavedViews,
    /// The words of drafts, not their files.
    SharedDrafts,
    /// Setting up rooms, and taking them for meetings.
    MeetingRooms,
    /// The client, the deadline, and the health of a project.
    ProjectFacts,
    /// Types of leave, their rules, and who is away.
    LeaveTypes,
    /// Checking in and out.
    Attendance,
    /// Deals, and who sees them.
    Sales,
    /// The kind of work that a project is.
    ProjectCategories,
    /// A log of how a project goes.
    ProjectUpdates,
    /// Who works on a project, and keeping it to them.
    ProjectMembers,
    /// Reading one's own attendance of earlier months.
    AttendanceMonths,
    /// Holidays, and how much annual leave each person has.
    LeaveRules,
    /// Rules that wait for a new task.
    NewTaskRules,
    /// Files that go with a request for approval.
    ApprovalFiles,
    /// The contact and the project of a deal.
    DealDetails,
    /// Contacts as records of their own, and the day by which a deal should be won.
    SalesContacts,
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
    /// What the server of step 3 announces.
    pub const STEP_3: [Self; 21] = [
        Self::Messages,
        Self::ChannelMembers,
        Self::Tasks,
        Self::Members,
        Self::Invitations,
        Self::Profile,
        Self::WorkspaceName,
        Self::Channels,
        Self::DirectMessages,
        Self::Threads,
        Self::Reactions,
        Self::Pins,
        Self::Forwarding,
        Self::Typing,
        Self::Presence,
        Self::Contact,
        Self::Files,
        Self::Look,
        Self::Photo,
        Self::Emoji,
        Self::Search,
    ];
    /// What the server of step 4 announces.
    pub const STEP_4: [Self; 29] = [
        Self::Messages,
        Self::ChannelMembers,
        Self::Tasks,
        Self::Members,
        Self::Invitations,
        Self::Profile,
        Self::WorkspaceName,
        Self::Channels,
        Self::DirectMessages,
        Self::Threads,
        Self::Reactions,
        Self::Pins,
        Self::Forwarding,
        Self::Typing,
        Self::Presence,
        Self::Contact,
        Self::Files,
        Self::Look,
        Self::Photo,
        Self::Emoji,
        Self::Search,
        Self::Projects,
        Self::TaskDetails,
        Self::Comments,
        Self::TaskFiles,
        Self::Repeating,
        Self::Templates,
        Self::TaskHistory,
        Self::TaskLinks,
    ];
    /// What the server of step 5 announces.
    pub const STEP_5: [Self; 36] = [
        Self::Messages,
        Self::ChannelMembers,
        Self::Tasks,
        Self::Members,
        Self::Invitations,
        Self::Profile,
        Self::WorkspaceName,
        Self::Channels,
        Self::DirectMessages,
        Self::Threads,
        Self::Reactions,
        Self::Pins,
        Self::Forwarding,
        Self::Typing,
        Self::Presence,
        Self::Contact,
        Self::Files,
        Self::Look,
        Self::Photo,
        Self::Emoji,
        Self::Search,
        Self::Projects,
        Self::TaskDetails,
        Self::Comments,
        Self::TaskFiles,
        Self::Repeating,
        Self::Templates,
        Self::TaskHistory,
        Self::TaskLinks,
        Self::ScheduledMessages,
        Self::Inbox,
        Self::Teams,
        Self::Quiet,
        Self::OwnSidebar,
        Self::SavedViews,
        Self::SharedDrafts,
    ];
    /// What came after step 5. Calls are not in here, because they need LiveKit.
    pub const STEP_6: [Self; 1] = [Self::Meetings];
    pub const STEP_7: [Self; 1] = [Self::Approvals];
    pub const STEP_8: [Self; 1] = [Self::Documents];
    pub const STEP_9: [Self; 1] = [Self::Goals];
    pub const STEP_10: [Self; 2] = [Self::Automation, Self::Audit];
    pub const STEP_11: [Self; 1] = [Self::Apps];
    pub const STEP_12: [Self; 1] = [Self::MeetingRooms];
    pub const STEP_13: [Self; 1] = [Self::ProjectFacts];
    pub const STEP_14: [Self; 1] = [Self::LeaveTypes];
    pub const STEP_15: [Self; 1] = [Self::Attendance];
    pub const STEP_16: [Self; 1] = [Self::Sales];
    pub const STEP_17: [Self; 1] = [Self::ProjectCategories];
    pub const STEP_18: [Self; 1] = [Self::ProjectUpdates];
    pub const STEP_19: [Self; 1] = [Self::ProjectMembers];
    pub const STEP_20: [Self; 1] = [Self::AttendanceMonths];
    pub const STEP_21: [Self; 1] = [Self::LeaveRules];
    pub const STEP_22: [Self; 1] = [Self::NewTaskRules];
    pub const STEP_23: [Self; 1] = [Self::ApprovalFiles];
    pub const STEP_24: [Self; 1] = [Self::DealDetails];
    pub const STEP_25: [Self; 1] = [Self::SalesContacts];
}
