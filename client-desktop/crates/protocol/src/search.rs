//! Looking for messages and files. Both are requests with a body, because words
//! in an address end up in logs. The rules are in
//! `backend/docs/ARCHITECTURE.md`, section 26.

use serde::{Deserialize, Serialize};

use crate::{
    Comment, CommentId, ConversationId, File, FileId, FileKind, MemberId, Message, MessageId,
    MessagePlace, ProjectId, TaskId, Timestamp, WorkspaceId,
};

/// `POST` with a [`MessageSearch`], answered with [`FoundMessages`].
pub fn search_messages(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/search/messages")
}

/// `POST` with a [`FileSearch`], answered with [`FoundFiles`].
pub fn search_files(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/search/files")
}

/// `POST` with a [`CommentSearch`], answered with [`FoundComments`].
pub fn search_comments(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/search/comments")
}

/// `POST` with a [`CommentFileSearch`], answered with [`FoundTaskFiles`]. Holds files of comments only: those of tasks are in the
/// tasks, which the application has.
pub fn search_comment_files(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/search/comment-files")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Has {
    File,
    Link,
    /// Refused as malformed.
    #[serde(other)]
    Unknown,
}

/// Everything given must fit. Words or at least one other field are needed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSearch {
    /// As typed. The server folds it as `Query` in the domain does.
    #[serde(default)]
    pub words: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<ConversationId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Timestamp>,
    /// Not included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has: Option<Has>,
    /// Leaves out replies that only stand in their thread.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_timeline_only: bool,
    /// Where the page before ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<FoundPlace>,
}

/// The order of what is found: the newest first, then the higher ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundPlace {
    pub at: Timestamp,
    pub message: MessageId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundMessages {
    /// As the reader may see them now. Never put into a copy: they follow no
    /// delivery.
    pub messages: Vec<Message>,
    /// Of all pages. [`limits::COUNTED`](crate::limits::COUNTED) means that
    /// many or more.
    pub count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<FoundPlace>,
}

/// Everything given must fit. Nothing at all lists every file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSearch {
    /// Each one in the name of the file or of whoever sent it.
    #[serde(default)]
    pub words: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<FileKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<MemberId>,
    /// With files in passed on messages, which are left out everywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<ConversationId>,
    /// In the channels of a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Timestamp>,
    /// Not included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<FoundFilePlace>,
}

/// The newest first, then the higher message, then the higher file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundFilePlace {
    pub at: Timestamp,
    pub message: MessageId,
    pub file: FileId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundFile {
    pub file: File,
    /// Where it was sent.
    pub place: MessagePlace,
    pub by: MemberId,
    pub at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundFiles {
    pub files: Vec<FoundFile>,
    /// As in [`FoundMessages`].
    pub count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<FoundFilePlace>,
}

/// Everything given must fit. Words or at least one other field are needed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentSearch {
    #[serde(default)]
    pub words: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Timestamp>,
    /// Not included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has: Option<Has>,
    /// Where the page before ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<FoundCommentPlace>,
}

/// The newest first, then the higher ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundCommentPlace {
    pub at: Timestamp,
    pub comment: CommentId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundComments {
    /// Never put into a copy, as [`FoundMessages::messages`].
    pub comments: Vec<Comment>,
    /// As [`FoundMessages::count`].
    pub count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<FoundCommentPlace>,
}

/// Everything given must fit. Nothing at all lists every file of a comment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentFileSearch {
    /// Each one in the name of the file or of whoever added it.
    #[serde(default)]
    pub words: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<FileKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Timestamp>,
    /// Not included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<FoundTaskFilePlace>,
}

/// The newest first, then the higher comment, then the higher file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundTaskFilePlace {
    pub at: Timestamp,
    pub comment: CommentId,
    pub file: FileId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundTaskFile {
    pub file: File,
    pub task: TaskId,
    pub comment: CommentId,
    pub by: MemberId,
    pub at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundTaskFiles {
    pub files: Vec<FoundTaskFile>,
    /// As [`FoundMessages::count`].
    pub count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<FoundTaskFilePlace>,
}
