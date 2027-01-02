//! Messages, and what one reader keeps about them for themselves.

use serde::{Deserialize, Serialize};

use crate::{
    ByRule, Call, ConversationId, DocLink, Emoji, EmojiId, File, Meeting, MemberId, MessageId,
    Position, Posting, ProjectId, Push, TaskId, Timestamp,
};

/// A deleted message is no record: it is removed, and comes back whole. Only
/// one with living replies stays, as [`MessageContent::Deleted`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    pub conversation: ConversationId,
    /// Given by the server. Replies take theirs from the same counter, so gaps
    /// between the messages of one [`Lane`](crate::Lane) mean nothing.
    pub position: Position,
    /// Taken from the session, never from the command.
    pub author: MemberId,
    /// Set if a rule said it, which ran as the author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<ByRule>,
    /// When the server accepted it.
    pub at: Timestamp,
    pub content: MessageContent,
    /// Set for a reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<ReplyPlace>,
    /// What was replied to this one. Missing if nothing was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replies: Option<Replies>,
    /// In the order the author gave them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    /// The message this one passes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Quote>,
    /// The task it is about. Left out if the reader does not see the project of
    /// that one. It can be deleted, and then counts as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskLink>,
    /// It was sent to show a task, whether the reader sees that one or not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shares_task: bool,
    /// It was sent to ask for approval, and has no words of its own unless its
    /// author added some. What it asks for is only in the
    /// [`Approval`](crate::Approval) that names it as its card.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks_approval: bool,
    /// The document it shows. Left out if the reader does not see where that one
    /// is. It can be deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<DocLink>,
    /// It was sent to show a document, whether the reader sees that one or not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shares_doc: bool,
    /// In the order in which someone first gave each of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
}

impl Message {
    /// One that brings nothing along.
    pub fn new(
        id: MessageId,
        conversation: ConversationId,
        position: Position,
        author: MemberId,
        at: Timestamp,
        content: MessageContent,
    ) -> Self {
        Self {
            id,
            conversation,
            position,
            author,
            rule: None,
            at,
            content,
            reply: None,
            replies: None,
            files: Vec::new(),
            quote: None,
            task: None,
            shares_task: false,
            asks_approval: false,
            doc: None,
            shares_doc: false,
            reactions: Vec::new(),
        }
    }

    /// Whether it stands in the conversation itself, alone or besides its
    /// thread.
    pub fn is_in_timeline(&self) -> bool {
        self.reply.is_none_or(|it| it.echo.is_some())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MessageContent {
    Text {
        /// Empty only if the message brings a file, a quote, a task, a
        /// document, or a request for approval.
        body: String,
        /// Derived: whether the server ever changed the body.
        is_edited: bool,
    },
    /// Derived: the server writes these when a command changed the
    /// conversation. The author is whoever did it.
    Line { line: ChatLine },
    /// Only the place is left, because of the replies. Says nothing about what
    /// was there.
    Deleted,
    /// The application shows nothing in this place.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "line", rename_all = "snake_case")]
pub enum ChatLine {
    Joined,
    Left,
    Added {
        members: Vec<MemberId>,
    },
    Removed {
        member: MemberId,
    },
    /// Whether someone is a manager from now on.
    Manager {
        member: MemberId,
        is_manager: bool,
    },
    Renamed {
        from: String,
        to: String,
    },
    /// The purpose changed.
    Described,
    Privacy {
        is_private: bool,
    },
    Posting {
        posting: Posting,
    },
    Project {
        /// False if the channel belongs to no project any more.
        is_linked: bool,
        /// Left out if the reader does not see the project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
    },
    Archived {
        is_archived: bool,
    },
    /// The only line that can be replied to. It changes with the call, whose ID is
    /// that of the message.
    Call {
        call: Call,
    },
    /// Changes with the meeting, whose ID is that of the message.
    Meeting {
        meeting: Meeting,
    },
    /// From GitHub. The author is whoever connected the repository, and must not
    /// be shown: they did nothing here.
    Push {
        push: Push,
    },
    #[serde(other)]
    Unknown,
}

/// Where a reply stands. Never changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReplyPlace {
    /// The message that was replied to, which is no reply itself.
    pub thread: MessageId,
    /// Set if the reply also stands in the conversation. It is one message with
    /// one position. This is only the name of its second place on a screen, and
    /// no command and no request ever takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo: Option<MessageId>,
}

/// The living replies to one message, which are the same for every reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replies {
    /// At least 1.
    pub count: u32,
    /// Of the last one.
    pub last: Position,
    pub last_at: Timestamp,
    /// Whoever wrote last, without repeats, at most
    /// [`limits::REPLY_AUTHORS`](crate::limits::REPLY_AUTHORS).
    pub authors: Vec<MemberId>,
}

/// A message as it was when someone passed it on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    pub author: MemberId,
    /// Set if a rule said it, which ran as the author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<ByRule>,
    pub at: Timestamp,
    /// May be empty if there are files.
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    /// Left out if the reader does not see that conversation. Whether the
    /// message is still there is only known after going to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<MessagePlace>,
}

/// Where a message was said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MessagePlace {
    pub conversation: ConversationId,
    pub message: MessageId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<MessageId>,
}

/// A task, as a message names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLink {
    pub task: TaskId,
    /// Where it is.
    pub project: ProjectId,
    /// Only in a message that shares it: what it was called then, for when it
    /// is deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<TaskName>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskName {
    pub key: String,
    pub title: String,
}

/// One kind of reaction to one message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: Emoji,
    /// In the order they reacted. Never empty.
    pub by: Vec<MemberId>,
}

/// What others wrote and one person did not see yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unread {
    /// At least 1. [`limits::COUNTED`](crate::limits::COUNTED) means that many
    /// or more.
    pub count: u32,
    /// Where the first of them stands.
    pub first: Position,
}

/// How far one person read a conversation they are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadMark {
    pub conversation: ConversationId,
    pub seen: Position,
    /// Derived: the texts in the timeline after `seen` that others wrote.
    /// Missing if there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<Unread>,
    /// Derived: the mentions and missed calls in the timeline that wait unread in the inbox,
    /// whether the conversation is muted or not. At most
    /// [`limits::COUNTED`](crate::limits::COUNTED).
    #[serde(default)]
    pub mentions: u32,
}

/// What one person has to do with one thread. Missing for a thread that they
/// have nothing to do with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadMark {
    pub conversation: ConversationId,
    pub thread: MessageId,
    /// What they chose with the bell. It wins over `is_involved`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<bool>,
    /// They wrote in it, or were called there by name.
    pub is_involved: bool,
    pub seen: Position,
    /// Derived: the replies after `seen` that others wrote, whether the thread
    /// is followed or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<Unread>,
    /// When the last living reply came. Missing without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<Timestamp>,
}

impl ThreadMark {
    pub fn is_followed(&self) -> bool {
        self.choice.unwrap_or(self.is_involved)
    }
}

/// Kept at hand for everyone in the conversation. Hidden while its message is
/// deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub conversation: ConversationId,
    pub message: MessageId,
    pub by: MemberId,
    pub at: Timestamp,
}

/// Kept by one person for themselves. Hidden while its message is deleted, and
/// while they do not see the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub conversation: ConversationId,
    pub message: MessageId,
    pub at: Timestamp,
}

/// An emoji of the workspace. A deleted one stays, because old messages name
/// it, and gives its name free.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomEmoji {
    pub id: EmojiId,
    pub name: String,
    pub file: crate::FileId,
    pub by: MemberId,
    pub is_deleted: bool,
}
