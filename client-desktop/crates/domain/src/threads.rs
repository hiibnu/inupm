//! The threads that the current member follows.

use crate::codec::stored;
use crate::{ConversationId, Message, MessageId, MessagePath, Moment, Workspace};

/// What the current member did with a thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThreadMark {
    pub chat: ConversationId,
    pub parent: MessageId,
    /// Their own choice, whatever else speaks for or against it.
    pub is_followed: Option<bool>,
    /// The last reply they saw. Without it they saw all of them.
    pub seen: Option<MessageId>,
    /// What a server says, and nothing where this computer alone counts.
    pub told: Option<Told>,
}

/// What a server knows about a thread and one person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Told {
    /// They wrote in it, or were called there by name.
    pub is_involved: bool,
    pub unread: usize,
    pub last_at: Option<Moment>,
}

/// A followed thread that has replies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Followed {
    pub chat: ConversationId,
    pub parent: MessageId,
    /// Replies from others that the current member has not seen.
    pub unread: usize,
    /// When someone replied last.
    pub at: Moment,
}

impl ThreadMark {
    fn is_followed_there(&self) -> bool {
        let is_involved = self.told.is_some_and(|told| told.is_involved);
        self.is_followed.unwrap_or(is_involved)
    }
}

impl Workspace {
    fn thread_mark(&self, chat: ConversationId, parent: MessageId) -> Option<&ThreadMark> {
        let mut marks = self.thread_marks.iter();
        marks.find(|mark| (mark.chat, mark.parent) == (chat, parent))
    }

    pub(crate) fn thread_mark_mut(
        &mut self,
        chat: ConversationId,
        parent: MessageId,
    ) -> &mut ThreadMark {
        let mut known = self.thread_marks.iter();
        let ix = known
            .position(|mark| (mark.chat, mark.parent) == (chat, parent))
            .unwrap_or_else(|| {
                self.thread_marks.push(ThreadMark {
                    chat,
                    parent,
                    is_followed: None,
                    seen: None,
                    told: None,
                });
                self.thread_marks.len() - 1
            });
        &mut self.thread_marks[ix]
    }

    /// Whether the current member follows a thread. Whoever started it, wrote
    /// in it, or was called there does, until they choose otherwise.
    pub fn follows(&self, chat: ConversationId, parent: MessageId) -> bool {
        let mark = self.thread_mark(chat, parent);
        if self.is_on_server() {
            return mark.is_some_and(ThreadMark::is_followed_there);
        }
        let choice = mark.and_then(|it| it.is_followed);
        choice.unwrap_or_else(|| {
            self.message(chat, parent)
                .is_some_and(|message| self.is_involved(message))
        })
    }

    fn is_involved(&self, parent: &Message) -> bool {
        let mut said = std::iter::once(parent).chain(&parent.replies);
        said.any(|message| message.author == self.me || self.calls_me(&message.body))
    }

    pub fn set_followed(
        &mut self,
        chat: ConversationId,
        parent: MessageId,
        is_followed: bool,
    ) -> bool {
        if self.message(chat, parent).is_none() || self.follows(chat, parent) == is_followed {
            return false;
        }
        self.thread_mark_mut(chat, parent).is_followed = Some(is_followed);
        true
    }

    /// Replies from others since the last one that the current member saw.
    pub fn unread_replies(&self, chat: ConversationId, parent: MessageId) -> usize {
        let mark = self.thread_mark(chat, parent);
        if let Some(told) = mark.and_then(|mark| mark.told) {
            return told.unread;
        }
        let seen = mark.and_then(|mark| mark.seen);
        let (Some(seen), Some(message)) = (seen, self.message(chat, parent)) else {
            return 0;
        };
        let news = message.replies.iter().filter(|reply| reply.id > seen);
        news.filter(|reply| reply.author != self.me).count()
    }

    /// Every followed thread that someone replied in, those with something new
    /// first, then by the last reply.
    pub fn followed_threads(&self) -> Vec<Followed> {
        let mut found = Vec::new();
        if self.is_on_server() {
            let marks = self.thread_marks.iter();
            found.extend(marks.filter_map(|mark| self.followed_there(mark)));
        }
        let here = self.joined_conversations();
        for chat in here.filter(|_| !self.is_on_server()) {
            for message in &chat.messages {
                let Some(last) = message.replies.last() else {
                    continue;
                };
                if self.follows(chat.id, message.id) {
                    found.push(Followed {
                        chat: chat.id,
                        parent: message.id,
                        unread: self.unread_replies(chat.id, message.id),
                        at: last.at,
                    });
                }
            }
        }
        found.sort_by_key(|thread| {
            let order = (thread.unread > 0, thread.at, thread.parent);
            std::cmp::Reverse(order)
        });
        found
    }

    fn followed_there(&self, mark: &ThreadMark) -> Option<Followed> {
        let told = mark.told?;
        let chat = self.conversation(mark.chat)?;
        let is_open = self.is_in(chat) && !chat.is_archived;
        (is_open && mark.is_followed_there()).then_some(Followed {
            chat: mark.chat,
            parent: mark.parent,
            unread: told.unread,
            at: told.last_at?,
        })
    }

    /// Remembers that the current member saw every reply.
    pub(crate) fn see_replies(&mut self, chat: ConversationId, parent: MessageId) -> bool {
        let had_news = self.unread_replies(chat, parent) > 0;
        if self.is_on_server() {
            let mut marks = self.thread_marks.iter_mut();
            let mark = marks.find(|it| (it.chat, it.parent) == (chat, parent));
            if let Some(told) = mark.and_then(|mark| mark.told.as_mut()) {
                told.unread = 0;
            }
            return had_news;
        }
        let last = self.message(chat, parent).and_then(|it| it.replies.last());
        let last = last.map(|reply| reply.id);
        if last.is_some() {
            self.thread_mark_mut(chat, parent).seen = last;
        }
        had_news
    }

    /// Starts to count what others reply from here on.
    pub(crate) fn seen_until(&mut self, path: MessagePath) {
        // Its server does that, and tells how it is then.
        if let Some(parent) = path.parent.filter(|_| !self.is_on_server()) {
            self.thread_mark_mut(path.chat, parent).seen = Some(path.id);
        }
    }
}

stored! {
    struct ThreadMark { chat, parent, is_followed, seen } except { told = None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemberId, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const RANI: MemberId = MemberId(2);

    /// A message with a reply, both by someone else.
    fn strangers(data: &mut Workspace) -> MessageId {
        let now = data.now();
        let parent = data.post(LAUNCH, "Induk").expect("a message");
        let reply = data.reply(LAUNCH, parent, "Balasan").expect("a reply");
        let path = MessagePath::in_chat(LAUNCH, parent);
        data.thread_marks.retain(|mark| mark.parent != parent);
        let message = data.message_mut(path).expect("it");
        message.author = RANI;
        message.replies = vec![Message::new(reply, RANI, now, "Balasan")];
        parent
    }

    #[test]
    fn whoever_takes_part_follows_until_they_choose_otherwise() {
        let mut data = mock::workspace();
        let parent = strangers(&mut data);
        assert!(!data.follows(LAUNCH, parent));
        assert!(data.set_followed(LAUNCH, parent, true));
        assert!(!data.set_followed(LAUNCH, parent, true));
        assert!(data.set_followed(LAUNCH, parent, false));
        // Not even a reply brings back what someone left on purpose.
        data.reply(LAUNCH, parent, "Hanya sekali");
        assert!(!data.follows(LAUNCH, parent));

        let other = strangers(&mut data);
        data.reply(LAUNCH, other, "Saya ikut");
        assert!(data.follows(LAUNCH, other));
        let unknown = MessageId(u64::MAX);
        assert!(!data.set_followed(LAUNCH, unknown, true));
    }

    #[test]
    fn threads_with_news_come_first_until_they_are_read() {
        let mut data = mock::workspace();
        let first = data.followed_threads().first().copied().expect("a thread");
        assert!(first.unread > 0);
        assert!(data.read_thread(first.chat, first.parent));
        assert_eq!(data.unread_replies(first.chat, first.parent), 0);
        assert!(!data.read_thread(first.chat, first.parent));
        let threads = data.followed_threads();
        assert!(threads.is_sorted_by_key(|it| std::cmp::Reverse((it.unread > 0, it.at))));
        assert!(threads.iter().any(|it| it.parent == first.parent));
    }

    #[test]
    fn an_own_reply_means_that_the_others_were_seen() {
        let mut data = mock::workspace();
        let thread = data.followed_threads()[0];
        data.reply(thread.chat, thread.parent, "Siap");
        assert_eq!(data.unread_replies(thread.chat, thread.parent), 0);
    }
}
