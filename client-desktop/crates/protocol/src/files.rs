//! Files: what a record says about one, and how it gets to the server and back.
//! The rules are in `backend/docs/ARCHITECTURE.md`, section 24.

use serde::{Deserialize, Serialize};

use crate::{FileId, WorkspaceId};

/// Every part but the last one has exactly this many bytes. Never changes,
/// because the server keeps the parts as they came.
pub const PART: u64 = 8 * 1024 * 1024;

/// A header with the SHA-256 of a part as 64 lowercase hex digits.
pub const PART_HASH: &str = "inupm-part-sha256";

/// `POST` with a [`NewFile`], answered with a [`FileState`].
pub fn files(workspace: WorkspaceId) -> String {
    format!("/v1/workspaces/{workspace}/files")
}

/// `GET`, answered with the bytes, or with a range of them.
pub fn file(workspace: WorkspaceId, id: FileId) -> String {
    format!("/v1/workspaces/{workspace}/files/{id}")
}

/// `GET`, answered with a [`FileState`], and `DELETE`, answered with
/// [`Done`](crate::Done). Only for whoever uploads it.
pub fn upload(workspace: WorkspaceId, id: FileId) -> String {
    format!("/v1/workspaces/{workspace}/files/{id}/upload")
}

/// `PUT` with the bytes and [`PART_HASH`], answered with a [`FileState`].
pub fn part(workspace: WorkspaceId, id: FileId, number: u32) -> String {
    format!("/v1/workspaces/{workspace}/files/{id}/parts/{number}")
}

/// How many parts a file has.
pub const fn parts(size: u64) -> u64 {
    size.div_ceil(PART)
}

/// How many bytes one part has, from 0 on. `None` if there is no such part.
pub fn part_size(size: u64, number: u32) -> Option<u64> {
    let before = u64::from(number) * PART;
    let left = size.checked_sub(before).filter(|left| *left > 0)?;
    Some(left.min(PART))
}

/// A file that is on the server as a whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub id: FileId,
    pub name: String,
    /// In bytes.
    pub size: u64,
    /// Set only if the server knows from the bytes that this is a PNG, JPEG,
    /// GIF, or WebP. Nothing else is ever shown as a picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureSize>,
}

/// In pixels, as the file says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureSize {
    pub width: u32,
    pub height: u32,
}

/// What a file is for. It fits nowhere else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilePurpose {
    Message,
    /// Of a member.
    Photo,
    /// Of the workspace.
    Emoji,
    /// On a task, in a comment on one, or with a request for approval.
    Task,
    #[serde(other)]
    Unknown,
}

/// Asks for room. The same again answers with how far the upload is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewFile {
    /// Made by the application.
    pub id: FileId,
    pub name: String,
    pub size: u64,
    pub purpose: FilePurpose,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileState {
    pub id: FileId,
    /// The parts that the server does not have yet, in order. Without any the
    /// file is ready.
    pub missing: Vec<u32>,
}

/// What people look for, by the end of the name. As `FileKind` in the domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Picture,
    Document,
    Sheet,
    Slides,
    Media,
    Archive,
    #[serde(other)]
    Other,
}
