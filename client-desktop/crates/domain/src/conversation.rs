use crate::codec::stored;
use std::sync::Arc;

use crate::{
    AskedFor, Attachment, Attention, ChatLine, ChatTab, ConversationId, Emoji, MemberId, MessageId,
    MessagePath, Moment, Pin, ProjectId, Quote, SectionId, SharedDoc, SharedTask, TaskId, Thread,
    Window,
};

const GROUP_WINDOW_MINUTES: u32 = 5;

/// How far a message of the current member got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// On its way, or waiting for a connection.
    Sending,
    Sent,
    Failed,
}

/// Who may write in a channel itself. Everyone in it can answer in threads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Posting {
    #[default]
    Everyone,
    Managers,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReactionKind {
    Agree,
    Love,
    Done,
    Seen,
    Celebrate,
    Funny,
    /// Anything else that someone picked.
    Emoji(Emoji),
}

impl ReactionKind {
    /// The ones that are drawn, always at hand.
    pub const ALL: [Self; 6] = [
        Self::Agree,
        Self::Love,
        Self::Done,
        Self::Seen,
        Self::Celebrate,
        Self::Funny,
    ];
}

/// One kind of reaction and everyone who gave it, never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub kind: ReactionKind,
    pub by: Vec<MemberId>,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub id: MessageId,
    pub author: MemberId,
    pub at: Moment,
    /// Its place in the conversation, once a server gave it one.
    pub(crate) position: Option<u64>,
    /// The own words. May be empty if the message brings something else along.
    pub body: Arc<str>,
    pub files: Vec<Attachment>,
    /// The message this one passes on.
    pub quote: Option<Arc<Quote>>,
    /// Set if the message was sent to show `task` to others.
    pub shared: Option<Arc<SharedTask>>,
    /// Set if the message was sent to show a document to others.
    pub doc: Option<Arc<SharedDoc>>,
    /// Set if the message asks for an approval.
    pub asked: Option<Arc<AskedFor>>,
    /// Set if this is no message, but a line that tells what the author changed
    /// about the conversation.
    pub event: Option<Arc<ChatLine>>,
    /// Set if this is a reply from a thread, shown here as well.
    pub said_in: Option<MessagePath>,
    pub delivery: Delivery,
    pub task: Option<TaskId>,
    /// Those that are here. See [`Self::reply_count`].
    pub replies: Vec<Message>,
    /// What a server says about the replies. Missing without any, and where
    /// this computer alone counts.
    pub(crate) thread: Option<Box<Thread>>,
    pub reactions: Vec<Reaction>,
    pub is_edited: bool,
    /// Only its place is left, because other people replied to it.
    pub is_deleted: bool,
}

impl Message {
    pub fn new(id: MessageId, author: MemberId, at: Moment, body: impl Into<Arc<str>>) -> Self {
        Self {
            id,
            author,
            at,
            position: None,
            body: body.into(),
            files: Vec::new(),
            quote: None,
            shared: None,
            doc: None,
            asked: None,
            event: None,
            said_in: None,
            delivery: Delivery::Sent,
            task: None,
            replies: Vec::new(),
            thread: None,
            reactions: Vec::new(),
            is_edited: false,
            is_deleted: false,
        }
    }

    /// Whether someone said it and it is still there.
    pub fn is_said(&self) -> bool {
        self.event.is_none() && !self.is_deleted
    }

    /// Whether this message continues the group started by `previous`.
    pub fn continues(&self, previous: &Self) -> bool {
        self.author == previous.author
            && self.event.is_none()
            && previous.event.is_none()
            && self.at.day() == previous.at.day()
            && self.at.minutes_since(previous.at) < GROUP_WINDOW_MINUTES
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversationKind {
    Channel,
    Direct(MemberId),
    /// Three people or more without a channel.
    Group,
}

/// What the current member did with a conversation for themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mine {
    pub is_starred: bool,
    /// The section it stands in, unless it has a star.
    pub section: Option<SectionId>,
    /// Marked as unread by hand, so leaving it does not count as reading.
    pub is_kept_unread: bool,
    /// The side of it that was open last.
    pub tab: ChatTab,
}

#[derive(Clone, Debug)]
pub struct Conversation {
    pub id: ConversationId,
    pub kind: ConversationKind,
    pub name: Arc<str>,
    /// What a channel is for. May be empty.
    pub description: Arc<str>,
    /// Everyone in it, in the order they came.
    pub members: Vec<MemberId>,
    /// Who looks after a channel. Ask [`crate::Workspace::is_manager`], because
    /// some may have left.
    pub(crate) managers: Vec<MemberId>,
    pub posting: Posting,
    /// Ask [`crate::Workspace::channel_project`], because it may be out of
    /// sight.
    pub(crate) project: Option<ProjectId>,
    /// Only its members know about it.
    pub is_private: bool,
    /// Readable, but closed for new messages.
    pub is_archived: bool,
    /// What it may tell about. Ask [`Conversation::attention`], because it may
    /// be muted for a while.
    pub(crate) attention: Attention,
    pub(crate) muted_until: Option<Moment>,
    /// Where the news begin, if that is here.
    pub first_unread: Option<MessageId>,
    /// How many unread messages a server knows of, also of those that are not
    /// here.
    pub unread: usize,
    pub mine: Mine,
    /// The oldest first. Also holds pins of messages that are gone for now.
    pub(crate) pins: Vec<Pin>,
    pub messages: Vec<Message>,
    /// Which part of them that is, on a server.
    pub(crate) window: Option<Window>,
    /// Single messages that are not in that part, but needed for something
    /// else.
    pub(crate) apart: Vec<Message>,
}

impl Conversation {
    pub fn new(
        id: ConversationId,
        kind: ConversationKind,
        name: impl Into<Arc<str>>,
        members: Vec<MemberId>,
    ) -> Self {
        Self {
            id,
            kind,
            name: name.into(),
            description: "".into(),
            members,
            managers: Vec::new(),
            posting: Posting::default(),
            project: None,
            is_private: kind != ConversationKind::Channel,
            is_archived: false,
            attention: Attention::default(),
            muted_until: None,
            first_unread: None,
            unread: 0,
            mine: Mine::default(),
            pins: Vec::new(),
            messages: Vec::new(),
            window: None,
            apart: Vec::new(),
        }
    }

    pub fn is_channel(&self) -> bool {
        self.kind == ConversationKind::Channel
    }

    /// Whether it deserves a place in a list. A chat does once someone wrote,
    /// called, or planned a meeting.
    pub fn is_started(&self) -> bool {
        let counts = |message: &Message| match message.event.as_deref() {
            None => true,
            Some(event) => matches!(event, ChatLine::Call(_) | ChatLine::Meeting(_)),
        };
        let is_later = |window: Window| !window.is_start;
        self.is_channel() || self.messages.iter().any(counts) || self.window.is_some_and(is_later)
    }

    /// The name as people write it in a sentence.
    pub fn title(&self) -> String {
        if self.is_channel() {
            format!("#{}", self.name)
        } else {
            self.name.to_string()
        }
    }

    /// Whoever wrote last, without repeats. Looks back a limited distance, so
    /// it stays cheap in a long conversation.
    pub fn recent_authors(&self, limit: usize) -> Vec<MemberId> {
        const LOOK_BACK: usize = 60;
        let mut authors = Vec::with_capacity(limit);
        for message in self.messages.iter().rev().take(LOOK_BACK) {
            if authors.len() == limit {
                break;
            }
            if message.event.is_none() && !authors.contains(&message.author) {
                authors.push(message.author);
            }
        }
        authors
    }

    pub fn is_unread(&self) -> bool {
        self.first_unread.is_some() || self.unread > 0
    }

    /// Whether unread messages deserve attention. Muting silences what others
    /// write, not a mark made by hand.
    pub fn has_news(&self) -> bool {
        self.is_unread() && (self.mine.is_kept_unread || !self.is_muted())
    }

    pub fn starts_group(&self, ix: usize) -> bool {
        let Some(message) = self.messages.get(ix) else {
            return false;
        };
        let previous = ix.checked_sub(1).and_then(|ix| self.messages.get(ix));
        previous.is_none_or(|previous| {
            !message.continues(previous) || self.first_unread == Some(message.id)
        })
    }

    pub fn starts_day(&self, ix: usize) -> bool {
        let Some(message) = self.messages.get(ix) else {
            return false;
        };
        ix.checked_sub(1)
            .and_then(|ix| self.messages.get(ix))
            .is_none_or(|previous| previous.at.day() != message.at.day())
    }
}

stored! {
    struct Conversation {
        id, kind, name, description, members, managers, posting, project, is_private, is_archived,
        attention, muted_until, first_unread, mine, pins, messages,
    } except { unread = 0, window = None, apart = Vec::new() }
    struct Mine { is_starred, section, is_kept_unread, tab }
    struct Message {
        id, author, at, position, body, files, quote, shared, doc, asked, event, said_in, delivery, task,
        replies, reactions, is_edited, is_deleted,
    } except { thread = None }
    struct Reaction { kind, by }
}

stored! {
    enum ConversationKind { Channel, Direct(it), Group }
    enum Posting { Everyone, Managers }
    enum Delivery { Sending, Sent, Failed }
    enum ReactionKind { Agree, Love, Done, Seen, Celebrate, Funny, Emoji(it) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conversation(messages: Vec<Message>) -> Conversation {
        Conversation {
            messages,
            ..Conversation::new(
                ConversationId(1),
                ConversationKind::Channel,
                "test",
                vec![MemberId(1), MemberId(2)],
            )
        }
    }

    fn message(id: u64, author: u64, minute: u32) -> Message {
        Message::new(
            MessageId(id),
            MemberId(author),
            Moment::new(0, 9, minute),
            "x",
        )
    }

    #[test]
    fn groups_messages_from_one_author_within_five_minutes() {
        let chat = conversation(vec![
            message(1, 1, 0),
            message(2, 1, 4),
            message(3, 1, 9),
            message(4, 2, 9),
        ]);

        let starts: Vec<bool> = (0..4).map(|ix| chat.starts_group(ix)).collect();

        assert_eq!(starts, [true, false, true, true]);
    }

    #[test]
    fn recent_authors_are_newest_first_without_repeats() {
        let chat = conversation(vec![
            message(1, 3, 0),
            message(2, 1, 1),
            message(3, 2, 2),
            message(4, 1, 3),
        ]);

        assert_eq!(chat.recent_authors(2), [MemberId(1), MemberId(2)]);
        assert_eq!(chat.recent_authors(9).len(), 3);
    }

    #[test]
    fn unread_divider_starts_a_new_group() {
        let mut chat = conversation(vec![message(1, 1, 0), message(2, 1, 1)]);
        chat.first_unread = Some(MessageId(2));

        assert!(chat.starts_group(1));
    }

    #[test]
    fn a_new_day_is_marked_once() {
        let mut next_day = message(2, 1, 0);
        next_day.at = Moment::new(1, 9, 0);
        let mut later = message(3, 1, 0);
        later.at = Moment::new(1, 9, 30);
        let chat = conversation(vec![message(1, 1, 0), next_day, later]);

        assert_eq!(
            (0..3).map(|ix| chat.starts_day(ix)).collect::<Vec<_>>(),
            [true, true, false]
        );
    }
}
