//! What a device says aloud about what a server told, each thing once. The
//! rules are in `backend/docs/ARCHITECTURE.md`, section 55.

use inupm_protocol as wire;
use wire::{
    Attention, Capability, Command, Delivery, InboxFilter, InboxItem, InboxReason, InboxSource,
    Message, MessageContent, Record, Seq,
};

use super::{
    Replica, convert, convert_own,
    inbox::{is_unread, waits},
};
use crate::{Arrival, MemberId, Workspace, clock::real_time};

/// Something that happened, without a reason if only a conversation tells of
/// it.
#[derive(Clone, Copy, Debug)]
struct News {
    reason: Option<InboxReason>,
    source: InboxSource,
    /// The rule if one did it, and not the person it ran as.
    from: MemberId,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Telling {
    /// Everything up to here was told, or never will be.
    pub told_to: Seq,
    /// A snapshot jumped over this. Whether it holds anything to tell shows
    /// with the first page of the inbox.
    pub jumped: Option<(Seq, Seq)>,

    // Not in the file
    /// They wait until the disk has the number above.
    news: Vec<News>,
    is_missed: bool,
    is_late: bool,
    /// The connection is new, so the next delivery brings what was missed.
    pub is_fresh: bool,
    /// The revision of the copy that knows all of this as told.
    since: u64,
}

impl Telling {
    pub fn sources(&self) -> impl Iterator<Item = InboxSource> {
        self.news.iter().map(|it| it.source)
    }

    fn has_any(&self) -> bool {
        self.is_missed || !self.news.is_empty()
    }

    /// Whether something waits for the disk.
    pub fn is_urgent(&self, saved: u64) -> bool {
        self.has_any() && self.since > saved
    }
}

impl Replica {
    /// What a delivery may be told about. Ask before the copy takes it in, and
    /// go on with [`Self::hear_news`].
    pub(super) fn candidates(&self, news: &Delivery) -> Vec<Message> {
        let messages = news.records.iter().filter_map(|record| match record {
            Record::Message(message) => Some(message),
            _ => None,
        });
        let is_new = |it: &&Message| {
            (it.author != self.me || it.rule.is_some())
                && it.is_in_timeline()
                && matches!(it.content, MessageContent::Text { .. })
                && self.base.message(it.id).is_none()
        };
        messages.filter(is_new).cloned().collect()
    }

    /// Notes what a delivery brought that nobody read yet.
    pub(super) fn hear_news(&mut self, items: &[InboxItem], messages: Vec<Message>) {
        let told_to = std::mem::replace(&mut self.telling.told_to, self.cursor);
        let is_fresh = std::mem::take(&mut self.telling.is_fresh);
        if !self.capabilities.contains(&Capability::Inbox) {
            return;
        }
        let is_loud = |it: &&InboxItem| {
            it.raised > told_to && is_unread(it) && !waits(it, None) && !self.is_own_doing(it)
        };
        let items = items.iter().filter(is_loud);
        let mut found: Vec<_> = items
            .map(|it| News {
                reason: Some(it.reason),
                source: it.source,
                from: convert::actor(it.from, it.rule.as_ref()),
            })
            .collect();
        // The message that shows a request says less than the request does.
        let cards = found.iter().filter_map(|it| match (it.reason, it.source) {
            (Some(InboxReason::Approval), InboxSource::Approval { approval }) => {
                self.base.personal.approvals.get(&approval)?.card
            }
            _ => None,
        });
        let cards: Vec<_> = cards.collect();
        found.retain(|it| match it.source {
            InboxSource::Message { message, .. } => !cards.contains(&message),
            _ => true,
        });
        for message in messages {
            if cards.contains(&message.id) {
                continue;
            }
            let source = InboxSource::Message {
                conversation: message.conversation,
                message: message.id,
                thread: message.reply.map(|it| it.thread),
            };
            let chat = self.base.chats.get(&message.conversation);
            let seen = chat.and_then(|chat| chat.seen);
            let mut items = self.base.inbox.items.values();
            let has_item =
                items.any(|it| it.source == source && it.reason != InboxReason::Reaction);
            if seen.is_some_and(|it| it.seen < message.position) && !has_item {
                found.push(News {
                    reason: None,
                    source,
                    from: convert::actor(message.author, message.rule.as_ref()),
                });
            }
        }
        if !found.is_empty() {
            self.telling.news.extend(found);
            self.telling.is_late |= is_fresh;
            self.telling.since = self.revision;
        }
    }

    /// A date that someone sets here is no news to them.
    fn is_own_doing(&self, item: &InboxItem) -> bool {
        let InboxSource::Task { task: about, .. } = item.source else {
            return false;
        };
        let mut commands = self.queue.iter().flat_map(|it| &it.batch.commands);
        item.from == self.me
            && item.rule.is_none()
            && commands.any(|command| match command {
                Command::ChangeTask { task, .. }
                | Command::RestoreTask { task }
                | Command::MoveTask { task, .. } => *task == about,
                Command::CreateTask(new) => new.id == about,
                Command::CreateTasks { tasks } => tasks.iter().any(|it| it.id == about),
                _ => false,
            })
    }

    /// Nothing that a snapshot jumped over is told one by one.
    pub(super) fn jump(&mut self, to: Seq, is_same_history: bool) {
        let telling = &mut self.telling;
        let from = telling.jumped.map_or(telling.told_to, |it| it.0);
        *telling = Telling {
            told_to: to,
            jumped: is_same_history.then_some((from, to)),
            ..Telling::default()
        };
    }

    /// Whether something came meanwhile, which is told as a number.
    pub(super) fn hear_first_page(&mut self, list: InboxFilter) {
        if list != InboxFilter::All {
            return;
        }
        let Some((from, to)) = self.telling.jumped.take() else {
            return;
        };
        let mut items = self.base.inbox.items.values();
        let is_news = |it: &InboxItem| {
            it.raised > from
                && it.raised <= to
                && is_unread(it)
                && !waits(it, None)
                && !self.is_silent(it)
        };
        if items.any(is_news) {
            self.telling.is_missed = true;
            // The step that this belongs to counts up once more.
            self.telling.since = self.revision + 1;
        }
    }

    fn is_silent(&self, item: &InboxItem) -> bool {
        let chat = match item.source {
            InboxSource::Message { conversation, .. } => Some(conversation),
            _ => None,
        };
        let choice = chat.and_then(|id| self.base.personal.choices.get(&id));
        let level = choice.map_or_default(|it| it.attention);
        let until = choice.and_then(|it| it.muted_until);
        let is_muted = level == Attention::Mentions || until.is_some_and(|it| it > real_time());
        item.reason == InboxReason::Reaction
            || level == Attention::Nothing
            || is_muted && item.reason != InboxReason::Mention
    }

    /// Hands what there is to tell to the screen, once the disk knows that it
    /// was told: whoever stops in between loses a notice and hears none twice.
    /// Call after [`Self::saved`] and after every step. Returns whether there is
    /// anything.
    pub fn tell(&mut self, root: &mut Workspace) -> bool {
        let telling = &self.telling;
        if !telling.has_any() || telling.since > self.saved || self.waits_for_words() {
            return false;
        }
        let telling = &mut self.telling;
        let news = std::mem::take(&mut telling.news);
        let is_late = std::mem::take(&mut telling.is_late);
        let is_missed = std::mem::take(&mut telling.is_missed);
        let Some(screen) = self.screen(root) else {
            return false;
        };
        let news = news.into_iter().filter_map(|it| {
            Some(Arrival {
                reason: match it.reason {
                    Some(reason) => Some(convert_own::inbox_reason(reason)?),
                    None => None,
                },
                source: convert_own::inbox_source(it.source)?,
                from: it.from,
            })
        });
        screen.hear_news(news.collect(), is_late, is_missed);
        true
    }
}
