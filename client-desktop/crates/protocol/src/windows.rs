//! The parts of a history that a reader holds, and how they ask for more. The
//! rules are in `backend/docs/ARCHITECTURE.md`, section 20.

use serde::{Deserialize, Serialize};

use crate::{
    CommentId, CommentStretch, ConversationId, DocId, DocVersion, InboxFilter, InboxPlace,
    InboxStretch, MessageId, Position, ProjectId, Record, RuleId, RuleRun, Seq, TaskChange, TaskId,
    Timestamp,
};

/// One row of messages: the timeline of a conversation, or the replies in a
/// thread. A reply that also stands in the conversation is in both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Lane {
    pub conversation: ConversationId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<MessageId>,
}

/// Says that every living message of a lane with a position from `from` to `to`
/// is there. Without `to` it reaches the end, whatever comes there later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stretch {
    pub lane: Lane,
    /// 1 means that nothing is before it.
    pub from: Position,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Position>,
}

/// Where a thread stands in the list of all: the last one replied to first,
/// then the higher ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ThreadPlace {
    pub at: Timestamp,
    pub thread: MessageId,
}

/// What a reader asks for over the open connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "load", rename_all = "snake_case")]
pub enum Load {
    /// The end of a lane.
    Latest { lane: Lane },
    /// What is right before a position.
    Earlier { lane: Lane, before: Position },
    /// What is right after a position.
    Later { lane: Lane, after: Position },
    /// A message with what is around it.
    Around { lane: Lane, message: MessageId },
    /// Single messages, wherever they are, at most
    /// [`limits::PIECES`](crate::limits::PIECES).
    Messages { messages: Vec<MessageId> },
    /// Threads that the reader follows, with the end of each.
    Threads {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<ThreadPlace>,
    },
    /// The end of the comments on a task, or what is right before a position.
    Comments {
        task: TaskId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<Position>,
    },
    /// Single comments, at most [`limits::PIECES`](crate::limits::PIECES).
    CommentPieces { comments: Vec<CommentId> },
    /// The history of a task, the newest entry first.
    History {
        task: TaskId,
        /// The [`TaskChange::number`] of the last entry of the page before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<u32>,
    },
    /// The latest changes of the tasks in a project, the newest first, at most
    /// [`limits::LATEST_CHANGES`](crate::limits::LATEST_CHANGES).
    LatestChanges { project: ProjectId },
    /// The messages about a task that the reader sees, the newest first.
    Talk {
        task: TaskId,
        /// The last message of the page before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<MessageId>,
    },
    /// Which tasks the messages of a conversation are about.
    TasksIn { conversation: ConversationId },
    /// What a document said, the newest version first, with the one of now. At
    /// most [`limits::DOC_VERSIONS_PAGE`](crate::limits::DOC_VERSIONS_PAGE).
    DocVersions {
        doc: DocId,
        /// The number of the last version of the page before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<u32>,
    },
    /// What a rule did, the newest run first: all that are kept, at most
    /// [`limits::RULE_RUNS`](crate::limits::RULE_RUNS).
    RuleRuns { rule: RuleId },
    /// Rows of the inbox, at most [`limits::INBOX_ROWS`](crate::limits::INBOX_ROWS).
    Inbox {
        filter: InboxFilter,
        /// [`InboxStretch::next`] of the page before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<InboxPlace>,
    },
    #[serde(other)]
    Unknown,
}

/// The answer to one [`Load`]. It comes between two deliveries, and holds
/// everything exactly as the reader's copy must be at that moment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// The number that the reader gave the request.
    pub request: u32,
    /// The cursor of the reader. Anything else is a mistake of the server.
    pub at: Seq,
    /// What `records` prove about lanes. Empty if the place is out of sight or
    /// not there, and for [`Load::Messages`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stretches: Vec<Stretch>,
    /// Also holds the message at the head of every thread that a reply in here
    /// belongs to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<Record>,
    /// For [`Load::Threads`]: where the next page begins, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<ThreadPlace>,
    /// What `records` prove about the comments of a task, for
    /// [`Load::Comments`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comments: Option<CommentStretch>,
    /// For [`Load::History`] and [`Load::LatestChanges`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<TaskChange>,
    /// For [`Load::TasksIn`]: every living one that the reader sees.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<TaskId>,
    /// For [`Load::Talk`]: the messages of this page, in their order. They are
    /// among `records`, which also hold the heads of their threads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<MessageId>,
    /// For the first page of [`Load::History`] and [`Load::Talk`]: how many
    /// there are for this reader. [`limits::COUNTED`](crate::limits::COUNTED)
    /// means that many or more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// For [`Load::DocVersions`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<DocVersion>,
    /// Whether there are older ones than those in `versions`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_older: bool,
    /// For [`Load::RuleRuns`]. Empty also if the rule is out of sight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<RuleRun>,
    /// For [`Load::Inbox`]. `records` hold the items, and what the first of each
    /// row is about: the message with the head of its thread, or the comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox: Option<InboxStretch>,
}
