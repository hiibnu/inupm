//! What a server says about the past. It names things as they were called
//! then, because they can be gone or renamed by now, and it leaves out what is
//! out of sight. And the lists that only a server can put together.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use crate::{
    ChangeKind, ConversationId, DocId, DocVersion, FieldValue, KeyIn, MemberId, Message, MessageId,
    MessagePath, Moment, ProjectId, Repeat, RuleId, Run, TaskId, TaskStatus, Workspace,
};

/// One entry in the history of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastChange {
    pub task: TaskId,
    /// Its place in the history of the task.
    pub number: u32,
    pub by: MemberId,
    pub at: Moment,
    pub what: Past,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Past {
    /// Says everything by itself.
    Plain(ChangeKind),
    Copied(Option<Arc<str>>),
    Repeated(Option<Arc<str>>),
    Stage {
        from: PastStage,
        to: PastStage,
    },
    Tagged(Arc<str>),
    Untagged(Arc<str>),
    /// A part came or went.
    Part {
        is_new: bool,
        key: Option<Arc<str>>,
    },
    /// Nothing means that the project of that task is out of sight.
    Whole {
        was_part: bool,
        is_part: bool,
        from: Option<Arc<str>>,
        to: Option<Arc<str>>,
    },
    Project {
        from: Option<KeyIn>,
        to: Option<KeyIn>,
    },
    Field {
        name: Arc<str>,
        from: Option<PastValue>,
        to: Option<PastValue>,
    },
    /// It comes back in a rhythm that this version does not know.
    Repeats,
    /// From a newer version.
    Unknown,
}

/// A status without a name of its own is called after its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastStage {
    pub kind: TaskStatus,
    pub name: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PastValue {
    /// What a choice was called.
    Option(Arc<str>),
    Value(FieldValue),
}

impl Past {
    pub(crate) fn repeats(to: Option<Repeat>, is_known: bool) -> Self {
        if is_known {
            Self::Plain(ChangeKind::Repeat { from: None, to })
        } else {
            Self::Repeats
        }
    }
}

/// The part of a list that is here, from its beginning on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paged<T> {
    pub items: Vec<T>,
    /// How many there are, also those that are not here.
    pub count: usize,
    pub is_whole: bool,
    /// More was asked for and is not here yet.
    pub is_loading: bool,
}

impl<T> Default for Paged<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            count: 0,
            is_whole: false,
            is_loading: false,
        }
    }
}

/// Belongs to what is on screen, so it is never stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sheets {
    /// The newest entry first.
    pub histories: HashMap<TaskId, Paged<PastChange>>,
    pub latest: HashMap<ProjectId, Vec<PastChange>>,
    /// The versions of documents before the one of now, the newest first.
    pub doc_versions: HashMap<DocId, Paged<DocVersion>>,
    /// The messages about a task, the newest first.
    pub talks: HashMap<TaskId, Paged<MessageId>>,
    pub tasks_in: HashMap<ConversationId, HashSet<TaskId>>,
    /// What rules did, the newest first.
    pub runs: HashMap<RuleId, Vec<Run>>,
    /// Whether something that is missing will come by itself soon.
    pub is_online: bool,
}

impl Workspace {
    /// The history of a task on a server, as far as it is here. Nothing before
    /// the first part came, or without a server.
    pub fn past_of(&self, id: TaskId) -> Option<&Paged<PastChange>> {
        self.windows.sheets.histories.get(&id)
    }

    /// How far the older versions of a document on a server are here, for
    /// [`Doc::versions`](crate::Doc::versions). Nothing before the first part
    /// came, or without a server.
    pub fn past_versions(&self, id: DocId) -> Option<&Paged<DocVersion>> {
        self.windows.sheets.doc_versions.get(&id)
    }

    /// Whether the text of a document is only on this device so far. Without a
    /// server it never is.
    pub fn is_doc_waiting(&self, id: DocId) -> bool {
        self.doc(id).is_some_and(|doc| doc.loaded.is_waiting)
    }

    /// The latest changes in a project on a server.
    pub fn latest_past(&self, id: ProjectId) -> Option<&[PastChange]> {
        self.windows.sheets.latest.get(&id).map(Vec::as_slice)
    }

    /// Whether what a server still has to say can come now.
    pub fn can_load(&self) -> bool {
        self.is_on_server() && self.windows.sheets.is_online
    }

    /// How far the messages about a task are here. Nothing without a server.
    pub fn talk_about(&self, id: TaskId) -> Option<&Paged<MessageId>> {
        self.windows.sheets.talks.get(&id)
    }

    /// The same as [`Self::messages_about`] where only a part is here, which
    /// can stand outside its row.
    pub(crate) fn far_messages_about(&self, id: TaskId) -> Vec<(MessagePath, &Message)> {
        let chats = self.visible_conversations();
        let all = chats.flat_map(|chat| {
            let rows = chat.messages.iter().chain(&chat.apart);
            rows.flat_map(move |message| {
                let itself = match message.said_in {
                    Some(said) => (said, message),
                    None => (MessagePath::in_chat(chat.id, message.id), message),
                };
                let replies = message.replies.iter().map(move |reply| {
                    let path = MessagePath {
                        chat: chat.id,
                        parent: Some(message.id),
                        id: reply.id,
                    };
                    (path, reply)
                });
                std::iter::once(itself).chain(replies)
            })
        });
        // A reply can stand in the conversation too.
        let mut seen = HashSet::new();
        let about = all.filter(|(_, message)| message.task == Some(id) && message.is_said());
        about.filter(|(path, _)| seen.insert(path.id)).collect()
    }
}
