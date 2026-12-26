//! Files on their way to a server, as the screen shows them, and what the
//! person decides about them. The queue in `sync/` holds what is really sent.

use std::sync::Arc;

use inupm_protocol::{self as wire, files::FilePurpose, limits};
use serde::{Deserialize, Serialize};

use crate::{FileSource, Message, MessageId, MessagePath, Picture, Workspace};

/// Why a file does not get any further by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UploadProblem {
    /// Something wrote into the file after it was chosen.
    Changed,
    /// The file is gone, or may not be read.
    Missing,
    /// The server has no room for it.
    NoRoom,
    /// The server does not take it.
    #[serde(other)]
    Refused,
}

/// How far the files of one message are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uploading {
    pub(crate) message: MessageId,
    /// Bytes that arrived, and bytes in all.
    pub sent: u64,
    pub size: u64,
    /// The first file that cannot go on, and why.
    pub problem: Option<(Arc<str>, UploadProblem)>,
}

/// What someone decides about a message whose files are on their way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadChoice {
    /// Nothing of it is sent.
    Cancel,
    Again,
    /// The file as it is on the disk by now.
    AsItIs,
    /// The files with a problem stay behind.
    Without,
    /// Back to where it was written.
    ToDraft,
}

/// A file that a command needs, before the queue has either.
#[derive(Clone, Debug)]
pub(crate) struct Offered {
    pub id: wire::FileId,
    pub name: Arc<str>,
    pub size: u64,
    pub purpose: FilePurpose,
    pub source: FileSource,
}

/// None of it is stored: the queue is.
#[derive(Clone, Debug, Default)]
pub(crate) struct Uploads {
    pub shown: Vec<Uploading>,
    pub choices: Vec<(MessageId, UploadChoice)>,
    pub offered: Vec<Offered>,
}

impl Message {
    /// Itself, or for its second place in a conversation the reply.
    fn first_id(&self) -> MessageId {
        self.said_in.map_or(self.id, |said| said.id)
    }
}

impl Workspace {
    /// How far the files of a message are, while they are on their way.
    pub fn uploading(&self, message: &Message) -> Option<&Uploading> {
        let id = message.first_id();
        self.uploads.shown.iter().find(|it| it.message == id)
    }

    /// Returns whether there was anything to decide.
    pub fn choose_upload(&mut self, path: MessagePath, choice: UploadChoice) -> bool {
        let Some(message) = self.message_at(path) else {
            return false;
        };
        let id = message.first_id();
        let is_there = self.uploads.shown.iter().any(|it| it.message == id);
        if is_there {
            self.uploads.choices.push((id, choice));
        }
        is_there
    }

    /// The name of a file as a server takes it.
    pub(crate) fn file_name(&self, name: Arc<str>) -> Arc<str> {
        if !self.is_on_server() {
            return name;
        }
        let clean = limits::clean_file_name(&name);
        if clean.is_empty() {
            return "file".into();
        }
        if limits::fits(&clean, limits::FILE_NAME) {
            return if *clean == *name { name } else { clean.into() };
        }
        // The ending says what it is.
        let ending = clean.rsplit_once('.').map_or("", |(_, ending)| ending);
        let ending = Some(ending).filter(|it| (1..=16).contains(&it.chars().count()));
        let ending = ending.map_or_default(|it| format!(".{it}"));
        let room = limits::FILE_NAME - ending.chars().count();
        let stem: String = clean.chars().take(room).collect();
        format!("{}{ending}", stem.trim_end()).into()
    }

    /// Hands a picture to the server, for a command that names it. Nothing if
    /// nothing would carry it there.
    pub(crate) fn offer_picture(
        &mut self,
        picture: &Picture,
        purpose: FilePurpose,
    ) -> Option<wire::FileId> {
        let id = wire::FileId::new(self.mint_id()?)?;
        self.uploads.offered.push(Offered {
            id,
            name: picture.file_name().into(),
            size: picture.bytes.len() as u64,
            purpose,
            source: FileSource::Bytes(picture.bytes.clone()),
        });
        Some(id)
    }
}
