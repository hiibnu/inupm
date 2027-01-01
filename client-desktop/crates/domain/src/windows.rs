//! Parts of a history. A workspace on a server holds only what somebody looked
//! at, and asks for more. One of this computer alone holds everything, so
//! nothing in here ever happens there.

use crate::{
    Conversation, ConversationId, DocId, InboxList, MemberId, Message, MessageId, MessagePath,
    Moment, ProjectId, RuleId, TaskId, Workspace,
    audit::AuditSheet,
    inbox_window::{InboxWindow, Telling},
    past::Sheets,
};

/// Which part of a row of messages is here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Nothing is before it.
    pub is_start: bool,
    /// Nothing is after it, and whatever comes will be here at once.
    pub is_end: bool,
    /// More was asked for and is not here yet.
    pub is_loading: bool,
}

impl Window {
    pub const WHOLE: Self = Self {
        is_start: true,
        is_end: true,
        is_loading: false,
    };
}

/// What a server says about the replies to a message, of which only a part may
/// be here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub count: usize,
    pub last_at: Moment,
    /// Whoever wrote last, without repeats.
    pub authors: Vec<MemberId>,
    pub window: Window,
}

/// What a person has on screen. Nothing of it is let go, and what is missing
/// there is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OnScreen {
    Chat(ConversationId),
    Thread(ConversationId, MessageId),
    /// Every thread that the person follows.
    Threads,
    Pins(ConversationId),
    Saved,
    /// Its comments, and the messages about it.
    Task(TaskId),
    History(TaskId),
    /// The older versions of a document.
    DocHistory(DocId),
    /// What a rule did.
    Rule(RuleId),
    Overview(ProjectId),
    /// The tasks that a conversation is about.
    TasksIn(ConversationId),
    Inbox(InboxList),
}

/// One row of messages: a conversation, or the replies to a message in it.
pub type Row = (ConversationId, Option<MessageId>);

/// What a person asks for besides what they look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    Earlier(Row),
    Later(Row),
    Newest(Row),
    Around(MessagePath),
    MoreThreads,
    EarlierComments(TaskId),
    MoreHistory(TaskId),
    MoreDocVersions(DocId),
    MoreTalk(TaskId),
    MoreInbox(InboxList),
}

/// Where someone went who wants to see a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Going {
    /// It is here.
    Here,
    /// It was asked for.
    Coming,
    /// It is not there any more.
    Nowhere,
}

/// Belongs to the screen of this run, so it is never stored.
#[derive(Clone, Debug, Default)]
pub(crate) struct Windows {
    pub looks: Vec<OnScreen>,
    pub wants: Vec<Want>,
    /// The list of all threads.
    pub threads: Window,
    pub sheets: Sheets,
    /// Only where a server keeps the inbox.
    pub inbox: Option<InboxWindow>,
    /// How to tell about what arrived there.
    pub telling: Telling,
    pub audit: AuditSheet,
}

impl Message {
    /// How many replies there are, also if they are not here.
    pub fn reply_count(&self) -> usize {
        let count = self.thread.as_ref().map_or(0, |thread| thread.count);
        count.max(self.replies.len())
    }

    pub fn last_reply_at(&self) -> Option<Moment> {
        let here = self.replies.last().map(|reply| reply.at);
        here.max(self.thread.as_ref().map(|thread| thread.last_at))
    }

    /// Some of those who replied, without repeats.
    pub fn repliers(&self, most: usize) -> Vec<MemberId> {
        let known = self.thread.as_ref().map(|it| it.authors.iter().copied());
        let here = self.replies.iter().map(|reply| reply.author);
        let mut found = Vec::with_capacity(most);
        let mut add = |id| {
            if found.len() < most && !found.contains(&id) {
                found.push(id);
            }
        };
        match known {
            Some(known) => known.for_each(&mut add),
            None => here.for_each(&mut add),
        }
        found
    }

    /// Which replies are here.
    pub fn reply_window(&self) -> Window {
        let thread = self.thread.as_ref();
        thread.map_or(Window::WHOLE, |thread| thread.window)
    }

    /// Whether it is a reply that is held for something else than its thread.
    pub(crate) fn is_stray(&self) -> bool {
        self.said_in.is_some_and(|said| said.id == self.id)
    }
}

impl Conversation {
    /// Which of its messages are here.
    pub fn messages_here(&self) -> Window {
        self.window.unwrap_or(Window::WHOLE)
    }

    /// Single messages that are here for something else than the timeline, such
    /// as a pin or an open thread.
    pub(crate) fn root(&self, id: MessageId) -> Option<&Message> {
        // Most lookups are for something recent.
        let mut messages = self.messages.iter().rev().chain(&self.apart);
        messages.find(|it| it.id == id && !it.is_stray())
    }

    pub(crate) fn root_mut(&mut self, id: MessageId) -> Option<&mut Message> {
        let mut messages = self.messages.iter_mut().rev().chain(&mut self.apart);
        messages.find(|it| it.id == id && !it.is_stray())
    }

    pub(crate) fn stray(&self, id: MessageId) -> Option<&Message> {
        self.apart.iter().find(|it| it.id == id && it.is_stray())
    }
}

impl Workspace {
    pub(crate) fn want(&mut self, want: Want) -> bool {
        let is_new = self.is_on_server() && !self.windows.wants.contains(&want);
        if is_new {
            self.windows.wants.push(want);
        }
        is_new
    }

    /// Says what is on screen now. Tells whether that is something else than
    /// before, and then whoever keeps the copy has to hear of it.
    pub fn look_at(&mut self, looks: Vec<OnScreen>) -> bool {
        let is_other = self.is_on_server() && self.windows.looks != looks;
        if is_other {
            self.windows.looks = looks;
        }
        is_other
    }

    fn window_of(&self, (chat, thread): Row) -> Option<Window> {
        match thread {
            Some(root) => Some(self.message(chat, root)?.reply_window()),
            None => Some(self.conversation(chat)?.messages_here()),
        }
    }

    /// Asks for what is right before the part that is here. False if there is
    /// nothing, or if it is on its way.
    pub fn load_earlier(&mut self, row: Row) -> bool {
        let window = self.window_of(row);
        window.is_some_and(|it| !it.is_start && !it.is_loading) && self.want(Want::Earlier(row))
    }

    /// The same for what is right after it.
    pub fn load_later(&mut self, row: Row) -> bool {
        let window = self.window_of(row);
        window.is_some_and(|it| !it.is_end && !it.is_loading) && self.want(Want::Later(row))
    }

    /// Goes back to where new messages come. False if that is on screen.
    pub fn go_to_newest(&mut self, row: Row) -> bool {
        self.window_of(row).is_some_and(|it| !it.is_end) && self.want(Want::Newest(row))
    }

    /// Whether it makes sense to go to a message: it is here, or a server can
    /// tell whether it is still there.
    pub fn can_visit(&self, path: MessagePath) -> bool {
        if self.message_at(path).is_some() || !self.is_on_server() {
            return self.readable(path).is_some();
        }
        let is_whole = self.window_of((path.chat, path.parent)) == Some(Window::WHOLE);
        self.is_visible(path.chat) && !is_whole
    }

    /// Wants to see a message in its row, with what is around it.
    pub fn go_to(&mut self, path: MessagePath) -> Going {
        let row = if let Some(root) = path.parent {
            self.message(path.chat, root).map(|root| &root.replies)
        } else {
            self.conversation(path.chat).map(|chat| &chat.messages)
        };
        let is_here = row.is_some_and(|row| row.iter().any(|it| it.id == path.id));
        if is_here {
            return Going::Here;
        }
        if self.is_visible(path.chat) && self.is_on_server() {
            self.want(Want::Around(path));
            return Going::Coming;
        }
        Going::Nowhere
    }

    /// How far the list of all threads is here.
    pub fn threads_here(&self) -> Window {
        if self.is_on_server() {
            self.windows.threads
        } else {
            Window::WHOLE
        }
    }

    pub fn load_threads(&mut self) -> bool {
        let window = self.threads_here();
        !window.is_end && !window.is_loading && self.want(Want::MoreThreads)
    }

    /// Asks for the comments before those that are here.
    pub fn load_earlier_comments(&mut self, task: TaskId) -> bool {
        let window = self.task(task).and_then(crate::Task::comment_window);
        window.is_some_and(|it| !it.is_start && !it.is_loading)
            && self.want(Want::EarlierComments(task))
    }

    pub fn load_more_history(&mut self, task: TaskId) -> bool {
        let past = self.past_of(task);
        past.is_some_and(|it| !it.is_whole && !it.is_loading) && self.want(Want::MoreHistory(task))
    }

    pub fn load_more_versions(&mut self, doc: DocId) -> bool {
        let past = self.past_versions(doc);
        past.is_some_and(|it| !it.is_whole && !it.is_loading)
            && self.want(Want::MoreDocVersions(doc))
    }

    pub fn load_more_talk(&mut self, task: TaskId) -> bool {
        let about = self.talk_about(task);
        about.is_some_and(|it| !it.is_whole && !it.is_loading) && self.want(Want::MoreTalk(task))
    }
}
