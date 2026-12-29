//! Documents of a channel or a project. The rules are in
//! `backend/docs/ARCHITECTURE.md`, sections 89 to 94.

use serde::{Deserialize, Serialize};

use crate::{ConversationId, DocCommentId, DocId, MemberId, ProjectId, Scope, TaskId, Timestamp};

/// What a document belongs to, for good. Whoever sees that sees the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "home", rename_all = "snake_case")]
pub enum DocHome {
    /// Only ever a channel.
    Channel {
        conversation: ConversationId,
    },
    Project {
        project: ProjectId,
    },
    /// The application leaves out the document.
    #[serde(other)]
    Unknown,
}

impl DocHome {
    pub fn scope(self) -> Scope {
        match self {
            Self::Channel { conversation } => Scope::Conversation { id: conversation },
            Self::Project { project } => Scope::Project { id: project },
            Self::Unknown => Scope::Unknown,
        }
    }
}

/// With all of its text, so it can be read without a connection. What it said
/// before is loaded when someone asks, see
/// [`Load::DocVersions`](crate::Load::DocVersions).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doc {
    pub id: DocId,
    #[serde(flatten)]
    pub home: DocHome,
    /// Who began it.
    pub author: MemberId,
    pub now: DocVersion,
    /// Which lines have comments. So a comment is no news when its line moves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<DocPlace>,
}

/// Where the line of a comment is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocPlace {
    pub comment: DocCommentId,
    /// Among the parts of the text, from 0.
    pub part: u32,
}

/// What one person left after one sitting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocVersion {
    /// From 1. Numbers in between can be missing.
    pub number: u32,
    /// One line. Empty while someone is writing the first words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    pub by: MemberId,
    /// When the sitting began, and when it changed something last.
    pub from: Timestamp,
    pub at: Timestamp,
    /// When the version was made that this one brought back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored: Option<Timestamp>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocText {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
}

/// A key in a text that the application had to guess, because the server gives
/// the numbers of tasks. The server writes the right one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuessedKey {
    pub task: TaskId,
    pub key: String,
}

/// The line that someone comments on, as they saw it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passage {
    /// Without its marks. At most [`limits::PASSAGE`](crate::limits::PASSAGE),
    /// the rest is cut off.
    pub text: String,
    /// Among the parts of the text, from 0.
    pub part: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocAnswer {
    pub author: MemberId,
    pub at: Timestamp,
    pub body: String,
}

/// Comes with its document, wherever that comes. The application drops it with
/// its document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocComment {
    pub id: DocCommentId,
    pub doc: DocId,
    /// Where the document is.
    #[serde(flatten)]
    pub home: DocHome,
    pub author: MemberId,
    pub at: Timestamp,
    pub body: String,
    /// What its line said when it was last there. As long as [`Doc::places`] has
    /// the line, that one says it. Missing if it is about the whole document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passage: Option<String>,
    /// In the order they came.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<DocAnswer>,
    /// Who said that it is dealt with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<MemberId>,
}

/// A document, as a message shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocLink {
    pub doc: DocId,
    #[serde(flatten)]
    pub home: DocHome,
    /// What it was called when it was shared, for when it is deleted.
    pub was: String,
}
