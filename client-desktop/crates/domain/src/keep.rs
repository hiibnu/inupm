//! Messages that must not get lost: pinned for everyone in a conversation, or
//! saved by the current member for later.

use inupm_protocol::Capability;

use crate::codec::stored;
use crate::{ConversationId, MemberId, Message, MessageId, MessagePath, Workspace};

/// A message that a conversation keeps at hand for everyone in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pin {
    pub path: MessagePath,
    pub by: MemberId,
    pub(crate) order: u64,
}

/// A message the current member wants to come back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    pub path: MessagePath,
    pub(crate) order: u64,
}

/// Lists are in the order things were added, so what returns finds its place
/// whatever else changed.
pub(crate) fn put_back<T>(list: &mut Vec<T>, item: T, order: impl Fn(&T) -> u64) -> bool {
    let ix = list.partition_point(|other| order(other) < order(&item));
    if list
        .get(ix)
        .is_some_and(|other| order(other) == order(&item))
    {
        return false;
    }
    list.insert(ix, item);
    true
}

impl Workspace {
    pub(crate) fn next_keep(&mut self) -> u64 {
        self.next_keep += 1;
        self.next_keep
    }

    /// A message that is still there, was sent, and may be read.
    pub fn readable(&self, path: MessagePath) -> Option<&Message> {
        self.message_at(path)
            .filter(|message| message.is_posted() && self.is_visible(path.chat))
    }

    // Pins

    /// Whether the current member may pin a message or take its pin away.
    pub fn can_pin(&self, path: MessagePath) -> bool {
        let is_offered = self.offers(Capability::Pins);
        is_offered && self.can_write(path.chat) && self.readable(path).is_some()
    }

    /// The name of a message that its server knows. A reply that is also in the
    /// conversation is one message there.
    pub(crate) fn said_at(&self, path: MessagePath) -> MessagePath {
        let message = self.message_at(path).filter(|_| self.is_on_server());
        message.and_then(|it| it.said_in).unwrap_or(path)
    }

    /// How many pinned messages are not here yet.
    pub fn missing_pins(&self, chat: ConversationId) -> usize {
        let pins = self.conversation(chat).into_iter().flat_map(|it| &it.pins);
        self.missing(pins.map(|pin| pin.path))
    }

    /// The same for what the current member saved.
    pub fn missing_saved(&self) -> usize {
        self.missing(self.saved.iter().map(|saved| saved.path))
    }

    fn missing(&self, paths: impl Iterator<Item = MessagePath>) -> usize {
        let is_missing = |path: &MessagePath| self.message_at(*path).is_none();
        let paths = paths.filter(|_| self.is_on_server());
        paths.filter(is_missing).count()
    }

    pub fn pin_of(&self, path: MessagePath) -> Option<Pin> {
        let path = self.said_at(path);
        let mut pins = self.conversation(path.chat)?.pins.iter();
        pins.find(|pin| pin.path == path).copied()
    }

    /// The pinned messages of a conversation, the latest pin first.
    pub fn pins(&self, chat: ConversationId) -> impl Iterator<Item = (Pin, &Message)> {
        let pins = self.conversation(chat).into_iter();
        pins.flat_map(|chat| chat.pins.iter().rev())
            .filter_map(|pin| Some((*pin, self.readable(pin.path)?)))
    }

    pub fn pin(&mut self, path: MessagePath) -> bool {
        self.pin_by(path, self.me)
    }

    pub(crate) fn pin_by(&mut self, path: MessagePath, by: MemberId) -> bool {
        if !self.can_pin(path) || self.pin_of(path).is_some() {
            return false;
        }
        let pin = Pin {
            path: self.said_at(path),
            by,
            order: self.next_keep(),
        };
        self.restore_pin(pin)
    }

    pub fn unpin(&mut self, path: MessagePath) -> Option<Pin> {
        if !self.can_write(path.chat) {
            return None;
        }
        let path = self.said_at(path);
        let pins = &mut self.conversation_mut(path.chat)?.pins;
        let ix = pins.iter().position(|pin| pin.path == path)?;
        Some(pins.remove(ix))
    }

    /// Takes back [`Self::unpin`], unless the message was pinned again.
    pub fn restore_pin(&mut self, mut pin: Pin) -> bool {
        if self.is_on_server() {
            // There it comes back as the newest one.
            pin.order = self.next_keep();
        }
        if !self.can_write(pin.path.chat) || self.pin_of(pin.path).is_some() {
            return false;
        }
        self.conversation_mut(pin.path.chat)
            .is_some_and(|chat| put_back(&mut chat.pins, pin, |pin| pin.order))
    }

    // Saved

    pub fn is_saved(&self, path: MessagePath) -> bool {
        let path = self.said_at(path);
        self.saved.iter().any(|saved| saved.path == path)
    }

    /// What the current member saved and may still read, the latest first.
    pub fn saved(&self) -> impl Iterator<Item = (Saved, &Message)> {
        let saved = self.saved.iter().rev();
        saved.filter_map(|saved| Some((*saved, self.readable(saved.path)?)))
    }

    pub fn save(&mut self, path: MessagePath) -> bool {
        if self.readable(path).is_none() || self.is_saved(path) {
            return false;
        }
        let (path, order) = (self.said_at(path), self.next_keep());
        self.restore_saved(Saved { path, order })
    }

    pub fn unsave(&mut self, path: MessagePath) -> Option<Saved> {
        let path = self.said_at(path);
        let ix = self.saved.iter().position(|saved| saved.path == path)?;
        Some(self.saved.remove(ix))
    }

    /// Takes back [`Self::unsave`], unless the message was saved again.
    pub fn restore_saved(&mut self, mut saved: Saved) -> bool {
        if self.is_on_server() {
            saved.order = self.next_keep();
        }
        !self.is_saved(saved.path) && put_back(&mut self.saved, saved, |saved| saved.order)
    }
}

impl MessagePath {
    pub const fn in_chat(chat: ConversationId, id: MessageId) -> Self {
        Self {
            chat,
            parent: None,
            id,
        }
    }
}

stored! {
    struct Pin { path, by, order }
    struct Saved { path, order }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const LAUNCH: ConversationId = ConversationId(1);
    /// Private, and the current member is in it.
    const FINANCE: ConversationId = ConversationId(4);
    /// Open, and the current member has not joined it.
    const SPORT: ConversationId = ConversationId(6);

    /// A workspace where nothing is pinned or saved yet.
    fn workspace() -> Workspace {
        let mut workspace = mock::workspace();
        for chat in &mut workspace.conversations {
            chat.pins.clear();
        }
        workspace.saved.clear();
        workspace
    }

    fn sent(workspace: &Workspace, chat: ConversationId) -> Vec<MessagePath> {
        let messages = &workspace.conversation(chat).expect("it exists").messages;
        let messages = messages.iter().filter(|message| message.is_posted());
        messages
            .map(|message| MessagePath::in_chat(chat, message.id))
            .collect()
    }

    fn pinned(workspace: &Workspace, chat: ConversationId) -> Vec<MessagePath> {
        workspace.pins(chat).map(|(pin, _)| pin.path).collect()
    }

    fn saved(workspace: &Workspace) -> Vec<MessagePath> {
        workspace.saved().map(|(saved, _)| saved.path).collect()
    }

    #[test]
    fn a_pin_belongs_to_everyone_who_can_write() {
        let mut workspace = workspace();
        let [a, b, ..] = sent(&workspace, LAUNCH)[..] else {
            panic!("two messages");
        };
        assert!(workspace.pin(a));
        assert!(!workspace.pin(a));
        assert!(workspace.pin(b));
        assert_eq!(pinned(&workspace, LAUNCH), [b, a]);
        assert_eq!(workspace.pin_of(a).map(|pin| pin.by), Some(workspace.me()));

        let elsewhere = sent(&workspace, SPORT)[0];
        assert!(!workspace.pin(elsewhere));
        workspace.set_archived(LAUNCH, true);
        assert!(workspace.unpin(a).is_none());
        assert_eq!(pinned(&workspace, LAUNCH), [b, a]);
    }

    #[test]
    fn what_was_taken_away_returns_to_its_place_in_any_order() {
        for first in [0, 1] {
            let mut workspace = workspace();
            let paths = sent(&workspace, LAUNCH)[..3].to_vec();
            for path in &paths {
                workspace.pin(*path);
                workspace.save(*path);
            }
            let before = (pinned(&workspace, LAUNCH), saved(&workspace));
            let pins: Vec<_> = paths[..2]
                .iter()
                .filter_map(|path| workspace.unpin(*path))
                .collect();
            let gone: Vec<_> = paths[..2]
                .iter()
                .filter_map(|path| workspace.unsave(*path))
                .collect();
            for ix in [first, 1 - first] {
                assert!(workspace.restore_pin(pins[ix]));
                assert!(!workspace.restore_pin(pins[ix]));
                assert!(workspace.restore_saved(gone[ix]));
                assert!(!workspace.restore_saved(gone[ix]));
            }
            assert_eq!((pinned(&workspace, LAUNCH), saved(&workspace)), before);
        }
    }

    #[test]
    fn saving_again_moves_to_the_front_and_undo_changes_nothing() {
        let mut workspace = workspace();
        let paths = sent(&workspace, LAUNCH)[..2].to_vec();
        workspace.save(paths[0]);
        workspace.save(paths[1]);
        let gone = workspace.unsave(paths[0]).expect("it was saved");
        workspace.save(paths[0]);
        assert_eq!(saved(&workspace), [paths[0], paths[1]]);
        assert!(!workspace.restore_saved(gone));
        assert_eq!(saved(&workspace).len(), 2);
    }

    #[test]
    fn a_deleted_message_comes_back_with_its_marks() {
        let mut workspace = workspace();
        let id = workspace.post(LAUNCH, "Catatan").expect("it was sent");
        let path = MessagePath::in_chat(LAUNCH, id);
        workspace.pin(path);
        workspace.save(path);
        let deleted = workspace.delete_message(path).expect("an own message");
        assert_eq!(pinned(&workspace, LAUNCH), []);
        assert_eq!(saved(&workspace), []);
        workspace.restore_message(&deleted);
        assert_eq!(pinned(&workspace, LAUNCH), [path]);
        assert_eq!(saved(&workspace), [path]);
    }

    #[test]
    fn what_was_saved_in_a_private_channel_stays_there() {
        let mut workspace = workspace();
        let path = sent(&workspace, FINANCE)[0];
        assert!(workspace.save(path));
        let left = workspace.leave_chat(FINANCE).expect("it can be left");
        assert_eq!(saved(&workspace), []);
        workspace.undo_chat_change(&left);
        assert_eq!(saved(&workspace), [path]);
    }

    #[test]
    fn a_message_that_was_not_sent_cannot_be_kept() {
        let mut workspace = workspace();
        let messages = &workspace.conversation(LAUNCH).expect("it exists").messages;
        let failed = messages.iter().find(|message| !message.is_posted());
        let path = MessagePath::in_chat(LAUNCH, failed.expect("one failed").id);
        assert!(!workspace.pin(path) && !workspace.save(path));
    }
}
