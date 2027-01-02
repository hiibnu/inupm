use crate::codec::stored;
use crate::{
    ApprovalId, CheckInId, CommentId, ConversationId, DocCommentId, DocId, GoalId, InboxId,
    MemberId, MessageId, MessagePath, Moment, RuleId, RunId, TaskId,
};

/// Why something reached the current member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxReason {
    Mention,
    Reply,
    Assigned,
    /// Someone waits for a yes or no.
    Approval,
    /// Someone answered a request of the current member.
    Answered,
    /// Others reacted to a message of the current member. All of them are one
    /// item, which never asks for attention.
    Reaction,
    /// A task of the current member is due today.
    Due,
    /// A task of the current member should have been finished.
    Overdue,
    /// Someone wrote about a task that the current member has to do with.
    Comment,
    /// Someone said how a goal goes.
    CheckIn,
    /// Someone wrote about a document.
    DocComment,
    /// A rule was made to tell about this.
    Rule,
    /// Someone called the current member, and nobody answered.
    MissedCall,
}

impl InboxReason {
    /// Whether the calendar says it, not a person.
    pub fn is_date(self) -> bool {
        matches!(self, Self::Due | Self::Overdue)
    }
}

/// The record an item points at. The item never copies its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxSource {
    Message {
        chat: ConversationId,
        message: MessageId,
        /// The message whose thread holds this one, if it is a reply.
        parent: Option<MessageId>,
    },
    Task(TaskId),
    Comment(TaskId, CommentId),
    Approval(ApprovalId),
    CheckIn(GoalId, CheckInId),
    DocComment(DocId, DocCommentId),
    /// What a rule said when it was set off.
    Run(RuleId, RunId),
}

/// What an item belongs to. Everything about one of these is one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InboxSubject {
    /// A message together with its replies.
    Thread(ConversationId, MessageId),
    Task(TaskId),
    Approval(ApprovalId),
    Goal(GoalId),
    Doc(DocId),
    Rule(RuleId),
}

impl InboxSource {
    pub fn path(self) -> Option<MessagePath> {
        match self {
            Self::Message {
                chat,
                message,
                parent,
            } => Some(MessagePath {
                chat,
                parent,
                id: message,
            }),
            _ => None,
        }
    }

    /// The conversation and first message of the thread to show.
    pub fn thread(self) -> Option<(ConversationId, MessageId)> {
        match self {
            Self::Message {
                chat,
                message,
                parent,
            } => Some((chat, parent.unwrap_or(message))),
            _ => None,
        }
    }

    /// The task it is about, also through a comment.
    pub fn task(self) -> Option<TaskId> {
        match self {
            Self::Task(id) | Self::Comment(id, _) => Some(id),
            _ => None,
        }
    }

    pub fn subject(self) -> InboxSubject {
        match self {
            Self::Message {
                chat,
                message,
                parent,
            } => InboxSubject::Thread(chat, parent.unwrap_or(message)),
            Self::Task(id) | Self::Comment(id, _) => InboxSubject::Task(id),
            Self::Approval(id) => InboxSubject::Approval(id),
            Self::CheckIn(id, _) => InboxSubject::Goal(id),
            Self::DocComment(id, _) => InboxSubject::Doc(id),
            Self::Run(id, _) => InboxSubject::Rule(id),
        }
    }
}

/// Something that asks for the current member's attention. Read means they saw
/// it; cleared means they are done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InboxItem {
    pub id: InboxId,
    pub reason: InboxReason,
    pub source: InboxSource,
    /// Whoever caused it.
    pub from: MemberId,
    pub at: Moment,
    pub is_read: bool,
    pub is_cleared: bool,
    /// Out of sight until then. It stays afterwards, because it says that the
    /// item came back.
    pub later: Option<Moment>,
    /// Where it stands if a server put it somewhere else than at its time.
    pub(crate) shown: Option<Moment>,
}

impl InboxItem {
    pub fn is_unread(&self) -> bool {
        !self.is_read && !self.is_cleared
    }

    pub fn is_snoozed(&self, now: Moment) -> bool {
        !self.is_cleared && self.later.is_some_and(|later| later > now)
    }

    /// Where it stands among the others: it returns as if it were new.
    pub fn shown_at(&self) -> Moment {
        let own = self.shown.unwrap_or(self.at);
        self.later.map_or(own, |later| later.max(own))
    }
}

/// Everything that waits about one subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxGroup {
    /// The one that speaks for the others.
    pub lead: InboxItem,
    /// All of them, the newest first.
    pub items: Vec<InboxId>,
    pub is_unread: bool,
}

/// Something new from someone else that may deserve a notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    /// `None` for a message that only its conversation tells about.
    pub reason: Option<InboxReason>,
    pub source: InboxSource,
    pub from: MemberId,
}

stored! {
    struct InboxItem { id, reason, source, from, at, is_read, is_cleared, later } except { shown = None }
    struct Arrival { reason, source, from }
}

stored! {
    enum InboxReason {
        Mention, Reply, Assigned, Approval, Answered, Reaction, Due, Overdue, Comment, CheckIn,
        DocComment, Rule, MissedCall,
    }
    enum InboxSource {
        Message { chat, message, parent }, Task(it), Comment(one, two), Approval(it),
        CheckIn(one, two), DocComment(one, two), Run(one, two),
    }
}
