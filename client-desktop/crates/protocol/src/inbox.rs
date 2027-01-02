//! What waits for one person, and what they do with it. The rules are in
//! `backend/docs/ARCHITECTURE.md`, sections 49 to 53.

use serde::{Deserialize, Serialize};

use crate::{
    ApprovalId, ByRule, CheckInId, CommentId, ConversationId, DocCommentId, DocHome, DocId, GoalId,
    InboxItemId, MemberId, MessageId, ProjectId, RuleId, RunId, RunSubject, Scope, Seq, TaskId,
    Timestamp,
};

/// Why something is in the inbox. For the words of one message or one comment
/// there is one item, with the first of these that fits: a mention, a reply, a
/// comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxReason {
    /// By name, with a team, with everyone, or with a keyword.
    Mention,
    Reply,
    Comment,
    Reaction,
    /// The reader owns the task because someone else decided so.
    Assigned,
    Due,
    Overdue,
    /// Someone waits for the yes or no of the reader.
    Approval,
    /// Someone answered a request of the reader.
    Answered,
    /// Someone commented on a document that the reader began.
    DocComment,
    /// Someone said how a goal goes that the reader has a part in.
    CheckIn,
    /// A rule has something to tell the reader.
    Rule,
    /// Someone called the reader, and nobody answered.
    MissedCall,
    /// The application leaves out the item.
    #[serde(other)]
    Unknown,
}

/// What an item is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub enum InboxSource {
    Message {
        conversation: ConversationId,
        message: MessageId,
        /// Set for a reply.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<MessageId>,
    },
    Task {
        task: TaskId,
        /// Where the task is. An item follows its task as a comment does.
        project: ProjectId,
    },
    Comment {
        task: TaskId,
        project: ProjectId,
        comment: CommentId,
    },
    Approval {
        approval: ApprovalId,
    },
    /// A comment on a document, or its last answer.
    DocComment {
        doc: DocId,
        #[serde(flatten)]
        home: DocHome,
        comment: DocCommentId,
    },
    CheckIn {
        goal: GoalId,
        check_in: CheckInId,
    },
    /// What a rule told the reader, whether they see the rule or not.
    Rule {
        rule: RuleId,
        run: RunId,
        /// What set it off.
        subject: RunSubject,
    },
    /// The application leaves out the item.
    #[serde(other)]
    Unknown,
}

impl InboxSource {
    pub fn scope(self) -> Scope {
        match self {
            Self::Message { conversation, .. } => Scope::Conversation { id: conversation },
            Self::Task { project, .. } | Self::Comment { project, .. } => {
                Scope::Project { id: project }
            }
            Self::Approval { .. } | Self::Rule { .. } => Scope::Own,
            Self::DocComment { home, .. } => home.scope(),
            Self::CheckIn { .. } => Scope::Goals,
            Self::Unknown => Scope::Unknown,
        }
    }
}

/// Personal. Never part of a snapshot or of a gained scope: the reader asks for
/// pages, and hears of every later one. It is no record while its source is
/// deleted or out of sight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxItem {
    pub id: InboxItemId,
    pub reason: InboxReason,
    pub source: InboxSource,
    /// Who caused it, for a reaction the last one, and for a date the reader.
    pub from: MemberId,
    /// Set if a rule did it, which ran as `from`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<ByRule>,
    /// What a rule tells, only for [`InboxReason::Rule`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// When it happened.
    pub at: Timestamp,
    /// The number of the batch that made it, or that brought it up again as
    /// something new. A device tells about each number once.
    pub raised: Seq,
    /// Its place in the list, the highest first: `at`, or when it came back.
    pub shown_at: Timestamp,
    /// Put off until then. Missing once it came back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub later: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_read: bool,
    /// Taken out of the inbox. It can come back until it is removed for good.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_cleared: bool,
}

/// Everything about one of these is one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "subject", rename_all = "snake_case")]
pub enum InboxSubject {
    /// A message with everything that was replied to it. Also one without
    /// replies.
    Thread {
        message: MessageId,
    },
    /// A task with its comments.
    Task {
        task: TaskId,
    },
    Approval {
        approval: ApprovalId,
    },
    /// A document with all that is said about it.
    Doc {
        doc: DocId,
    },
    /// A goal with its check-ins.
    Goal {
        goal: GoalId,
    },
    /// Everything that one rule told.
    Rule {
        rule: RuleId,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxFilter {
    #[default]
    All,
    Mentions,
    /// About a task or a comment.
    Tasks,
    /// Only what was put off, which is in none of the others.
    Later,
    /// An empty page.
    #[serde(other)]
    Unknown,
}

/// Where a row stands in a list. For [`InboxFilter::Later`] the lowest `at`
/// comes first, otherwise the highest, and then the higher ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InboxPlace {
    /// [`InboxItem::later`] or [`InboxItem::shown_at`] of its first item.
    pub at: Timestamp,
    pub item: InboxItemId,
}

/// Says that every row of a list from the beginning, or from the `before` of
/// the request, down to `next` is there with all of its items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxStretch {
    pub filter: InboxFilter,
    /// The last row of this page, if there are more after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<InboxPlace>,
}

/// How many rows there are. [`limits::COUNTED`](crate::limits::COUNTED) means
/// that many or more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxCount {
    pub rows: u32,
    /// Those with anything that is not read.
    pub unread: u32,
}

/// Personal: one for each reader. Only what they see now counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxCounts {
    #[serde(default)]
    pub all: InboxCount,
    #[serde(default)]
    pub mentions: InboxCount,
    #[serde(default)]
    pub tasks: InboxCount,
    #[serde(default)]
    pub later: InboxCount,
}
