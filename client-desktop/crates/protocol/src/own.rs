//! What one member sets up for themselves. It is the same on all of their
//! devices, and nobody else is ever sent any of it. The rules are in
//! `backend/docs/ARCHITECTURE.md`, sections 57 to 61.

use serde::{Deserialize, Serialize};

use crate::{
    ConversationId, MessageId, MinuteOfDay, ProjectId, Rank, SectionId, Seq, TaskId, Timestamp,
    ViewId,
};

/// What a conversation may say aloud.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    Mentions,
    Nothing,
    /// Also stands for one that is not known.
    #[default]
    #[serde(other)]
    All,
}

/// What the reader set about one conversation. Missing if that is nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatChoice {
    pub conversation: ConversationId,
    /// Wins over the section, which stays for later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_starred: bool,
    /// Left out while that one is deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<SectionId>,
    #[serde(default)]
    pub attention: Attention,
    /// Until then only mentions are said aloud, if `attention` allows more. One
    /// that has passed means nothing. Nothing is sent when it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted_until: Option<Timestamp>,
}

/// A part of the sidebar with a name of the member. A deleted one is no record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub id: SectionId,
    pub name: String,
    /// Given by the server.
    pub rank: Rank,
}

/// A part of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "shelf", rename_all = "snake_case")]
pub enum Shelf {
    Starred,
    Section {
        id: SectionId,
    },
    Channels,
    Projects,
    Chats,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowOrder {
    Recent,
    Name,
    /// The order the member gave them. Also stands for one that is not known.
    #[default]
    #[serde(other)]
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfOrder {
    #[serde(flatten)]
    pub shelf: Shelf,
    pub order: RowOrder,
}

/// When someone does not want to be disturbed, by the clock of the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietHours {
    /// The days on which it begins. Bit 0 is Monday. From 1 to 127.
    pub days: u8,
    pub from: MinuteOfDay,
    /// On the next day if it is not after `from`.
    pub to: MinuteOfDay,
}

impl QuietHours {
    pub fn is_possible(self) -> bool {
        (1..=127).contains(&self.days)
    }
}

/// One for each reader. Missing means that everything is as in the beginning.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// In the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    /// Chosen by hand. Others hear [`Profile::is_quiet`](crate::Profile) of this
    /// one and nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_until: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<QuietHours>,
    /// The weekly hours that end by then were ended by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_until: Option<Timestamp>,
    /// Conversations in one order, of which only that within one shelf means
    /// something. Those that are missing stand after them if they are channels,
    /// and otherwise before them. Can name some that are out of sight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<ConversationId>,
    /// Shelves with another order than [`RowOrder::Manual`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<ShelfOrder>,
}

/// The order of the sidebar after someone arranged the rows of one shelf. Both
/// sides do exactly this with [`Command::OrderRows`](crate::Command::OrderRows).
pub fn arrange_rows(rows: &mut Vec<ConversationId>, shelf: &[ConversationId]) {
    let moved: std::collections::HashSet<_> = shelf.iter().collect();
    rows.retain(|row| !moved.contains(row));
    rows.extend(shelf);
}

/// Where a saved view belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum ViewPlace {
    /// The page with one's own tasks.
    Mine,
    Project {
        id: ProjectId,
    },
    Channel {
        id: ConversationId,
    },
    /// The application leaves out the view.
    #[serde(other)]
    Unknown,
}

/// A deleted one is no record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedView {
    pub id: ViewId,
    /// Can be out of sight. Then the application does not show it.
    pub place: ViewPlace,
    /// Unique in its place: the server puts a number after one that is taken.
    pub name: String,
    /// What `ViewSetup::to_line` in the domain writes. The server never reads
    /// it, and it can name things that are gone.
    pub setup: String,
}

/// Where words stand that are not sent yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum DraftPlace {
    Conversation {
        id: ConversationId,
    },
    /// A reply to this message.
    Thread {
        id: MessageId,
    },
    /// A comment on this task.
    Task {
        id: TaskId,
    },
    /// The application leaves out the draft.
    #[serde(other)]
    Unknown,
}

/// Words that are not sent yet. The files are not here: they stay on the device
/// until the message is sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub place: DraftPlace,
    /// Of a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<ConversationId>,
    /// The number of the batch that wrote it last.
    pub version: Seq,
    /// Empty only if `others` is not.
    pub text: String,
    /// By the clock of the device, but never after the server got it.
    pub written_at: Timestamp,
    /// What was written elsewhere at the same time and lost. The oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<OtherWords>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherWords {
    /// Names them in [`Command::DropWords`](crate::Command::DropWords).
    pub version: Seq,
    pub text: String,
}

/// What a device kept for itself while the server had no place for it. The
/// server adds only what the member does not have yet, so any number of devices
/// can send theirs in any order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// In their order. One with a name that is there already joins that one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<KeptSection>,
    /// Counts only for conversations without one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<ChatChoice>,
    /// One that is there with the same place, name, and setup is left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<SavedView>,
    /// The keywords are added. Each of the others counts only if nothing is set
    /// there. `quiet_until` never counts.
    #[serde(default)]
    pub settings: Settings,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptSection {
    pub id: SectionId,
    pub name: String,
}
