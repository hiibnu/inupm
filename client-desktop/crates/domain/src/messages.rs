//! What the current member can do to a message that already exists.

use crate::codec::stored;
use crate::{
    Attachment, ConversationId, Delivery, FileId, FileSource, MemberId, Message, MessageId, Moment,
    Permission, Reaction, ReactionKind, Robot, Workspace,
};

/// Where a message is. A reply sits in the thread of `parent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MessagePath {
    pub chat: ConversationId,
    pub parent: Option<MessageId>,
    pub id: MessageId,
}

/// Everything needed to put a message back.
#[derive(Clone, Debug)]
pub struct DeletedMessage {
    path: MessagePath,
    message: Message,
    /// Author and time of the first message of the thread. Its place may be
    /// gone by the time a reply returns.
    thread: Option<(MemberId, Moment)>,
    was_first_unread: bool,
    /// The same message in its other place.
    twin: Option<Box<DeletedMessage>>,
}

impl Workspace {
    pub fn message_at(&self, path: MessagePath) -> Option<&Message> {
        match path.parent {
            Some(parent) => {
                let mut replies = self.message(path.chat, parent)?.replies.iter();
                let reply = replies.find(|reply| reply.id == path.id);
                reply.or_else(|| self.conversation(path.chat)?.stray(path.id))
            }
            None => self.message(path.chat, path.id),
        }
    }

    /// The other place of a reply that is also in the conversation.
    pub fn twin(&self, path: MessagePath) -> Option<MessagePath> {
        if path.parent.is_none() {
            let said = self.message(path.chat, path.id)?.said_in?;
            return self.message_at(said).map(|_| said);
        }
        let mut messages = self.conversation(path.chat)?.messages.iter().rev();
        let echo = messages.find(|message| message.said_in == Some(path))?;
        Some(MessagePath::in_chat(path.chat, echo.id))
    }

    /// Finds a message in a conversation, also one inside a thread.
    pub fn locate(&self, chat: ConversationId, id: MessageId) -> Option<MessagePath> {
        if self.message(chat, id).is_some() {
            return Some(MessagePath::in_chat(chat, id));
        }
        let place = self.conversation(chat)?;
        if let Some(stray) = place.stray(id) {
            return stray.said_in;
        }
        let mut messages = place.messages.iter().rev().chain(&place.apart);
        let parent = messages.find(|it| it.replies.iter().any(|reply| reply.id == id))?;
        Some(MessagePath {
            chat,
            parent: Some(parent.id),
            id,
        })
    }

    /// Whether the current member wrote a message that is still there.
    pub fn is_mine(&self, message: &Message) -> bool {
        message.author == self.me && message.is_said()
    }

    /// Whether the current member may delete a message in a conversation: their
    /// own, what an app said that they may manage, or what a rule said where they
    /// may post too.
    pub fn can_delete(&self, chat: ConversationId, message: &Message) -> bool {
        match message.author.robot() {
            Some(Robot::Rule(_)) => {
                message.is_said() && self.may(Permission::MakeRules) && self.can_post(chat)
            }
            Some(Robot::App(_)) => message.is_said() && self.may(Permission::ConnectApps),
            None => self.is_mine(message),
        }
    }

    /// The newest message of the current member in a conversation or a thread,
    /// not counting the first message of the thread.
    pub fn last_of_mine(
        &self,
        chat: ConversationId,
        parent: Option<MessageId>,
    ) -> Option<MessagePath> {
        if !self.can_write(chat) {
            return None;
        }
        let messages = match parent {
            Some(parent) => &self.message(chat, parent)?.replies,
            None => &self.conversation(chat)?.messages,
        };
        let mut messages = messages.iter().rev();
        let id = messages.find(|message| self.is_mine(message))?.id;
        Some(MessagePath { chat, parent, id })
    }

    /// Changes the text of one's own message. Blank text is ignored, unless the
    /// message brings something along, which needs no words. An
    /// unsent message is not marked, because nobody read the earlier text.
    pub fn edit_message(&mut self, path: MessagePath, body: &str) -> bool {
        let twin = self.twin(path);
        let is_changed = self.edit_place(path, body);
        if let Some(twin) = twin.filter(|_| is_changed) {
            self.edit_place(twin, body);
        }
        is_changed
    }

    fn edit_place(&mut self, path: MessagePath, body: &str) -> bool {
        if !self.can_write(path.chat) {
            return false;
        }
        let me = self.me;
        let body = body.trim();
        let message = self.message_mut(path).filter(|message| {
            message.author == me
                && message.is_said()
                && (!body.is_empty() || message.brings_something())
                && &*message.body != body
        });
        let Some(message) = message else {
            return false;
        };
        message.body = body.into();
        message.is_edited |= message.delivery == Delivery::Sent;
        true
    }

    /// Deletes a message, if [`Self::can_delete`] allows it. A message with replies leaves an empty place
    /// behind, so the thread of other people stays. A reply that is also in the
    /// conversation leaves both places.
    pub fn delete_message(&mut self, path: MessagePath) -> Option<DeletedMessage> {
        let twin = self.twin(path);
        let mut deleted = self.delete_place(path)?;
        let twin = twin.and_then(|twin| self.delete_place(twin));
        deleted.twin = twin.map(Box::new);
        Some(deleted)
    }

    fn delete_place(&mut self, path: MessagePath) -> Option<DeletedMessage> {
        if !self.can_write(path.chat) {
            return None;
        }
        let can_delete = self
            .message_at(path)
            .is_some_and(|it| self.can_delete(path.chat, it));
        let thread = path.parent.and_then(|parent| {
            let parent = self.message(path.chat, parent)?;
            Some((parent.author, parent.at))
        });
        let messages = self.siblings_mut(path)?;
        let ix = messages.iter().position(|item| item.id == path.id)?;
        let author = messages[ix].author;
        if !can_delete || !messages[ix].is_said() {
            return None;
        }
        self.note_task(path.chat, path.id);
        let messages = self.siblings_mut(path)?;
        messages[ix].task = None;
        if messages[ix].reply_count() > 0 {
            let empty = Message::empty_place(path.id, author, messages[ix].at);
            let mut message = std::mem::replace(&mut messages[ix], empty);
            // The replies belong to the place, which may gain more of them.
            messages[ix].replies = std::mem::take(&mut message.replies);
            messages[ix].thread = message.thread.take();
            return Some(DeletedMessage {
                path,
                message,
                thread,
                was_first_unread: false,
                twin: None,
            });
        }
        let message = messages.remove(ix);
        let was_first_unread = match path.parent {
            None => self.move_first_unread(path.chat, path.id, ix),
            // The place only stood for the replies.
            Some(parent) => self.remove_empty_place(path.chat, parent),
        };
        Some(DeletedMessage {
            path,
            message,
            thread,
            was_first_unread,
            twin: None,
        })
    }

    /// Removes the place of a deleted message once nobody's reply is left.
    /// Returns whether the unread messages started there.
    fn remove_empty_place(&mut self, chat: ConversationId, id: MessageId) -> bool {
        let Some(conversation) = self.conversation_mut(chat) else {
            return false;
        };
        let messages = &mut conversation.messages;
        let place = messages
            .iter()
            .position(|item| item.id == id && item.is_deleted && item.reply_count() == 0);
        let Some(ix) = place else {
            return false;
        };
        messages.remove(ix);
        self.move_first_unread(chat, id, ix)
    }

    /// Lets the unread messages start at the next one if they started at the
    /// one just removed from `ix`.
    fn move_first_unread(&mut self, chat: ConversationId, removed: MessageId, ix: usize) -> bool {
        match self.conversation_mut(chat) {
            Some(chat) if chat.first_unread == Some(removed) => {
                chat.first_unread = chat.messages.get(ix).map(|message| message.id);
                true
            }
            _ => false,
        }
    }

    /// Puts a deleted message back where it was. Fails if it is already back.
    /// A reply brings back the place of its thread.
    pub fn restore_message(&mut self, deleted: &DeletedMessage) -> bool {
        let is_back = self.restore_place(deleted);
        if let Some(twin) = deleted.twin.as_deref().filter(|_| is_back) {
            self.restore_place(twin);
        }
        is_back
    }

    fn restore_place(&mut self, deleted: &DeletedMessage) -> bool {
        let path = deleted.path;
        let mut message = deleted.message.clone();
        self.renew_files(&mut message);
        if let (Some(parent), Some((author, at))) = (path.parent, deleted.thread)
            && self.message(path.chat, parent).is_none()
            && let Some(chat) = self.conversation_mut(path.chat)
        {
            insert_by_time(&mut chat.messages, Message::empty_place(parent, author, at));
        }
        let Some(messages) = self.siblings_mut(path) else {
            return false;
        };
        match messages.iter_mut().find(|item| item.id == path.id) {
            Some(place) if place.is_deleted => {
                message.replies = std::mem::take(&mut place.replies);
                message.thread = place.thread.take();
                *place = message;
            }
            Some(_) => return false,
            None => insert_by_time(messages, message),
        }
        if deleted.was_first_unread
            && let Some(chat) = self.conversation_mut(path.chat)
        {
            let place = |id| chat.messages.iter().position(|message| message.id == id);
            let restored = path.parent.unwrap_or(path.id);
            let is_first = match chat.first_unread {
                Some(first) => place(restored) < place(first),
                // Without a mark by hand, all of it was read in the meantime.
                None => chat.mine.is_kept_unread,
            };
            if is_first {
                chat.first_unread = Some(restored);
            }
        }
        self.settle(path.chat, path.id);
        true
    }

    /// Files that never got to the server go there under new names, because it
    /// was told to forget the old ones.
    fn renew_files(&mut self, message: &mut Message) {
        let is_here = |file: &&mut Attachment| !matches!(file.source, FileSource::Server { .. });
        for file in message.files.iter_mut().filter(is_here) {
            if let Some(id) = self.mint_id() {
                file.id = FileId(id);
            }
        }
    }

    /// Takes a line about the conversation away together with its change.
    pub(crate) fn remove_line(&mut self, chat: ConversationId, id: MessageId) {
        let Some(conversation) = self.conversation_mut(chat) else {
            return;
        };
        let mut messages = conversation.messages.iter();
        if let Some(ix) = messages.rposition(|it| it.id == id && it.event.is_some()) {
            conversation.messages.remove(ix);
            self.move_first_unread(chat, id, ix);
        }
    }

    fn siblings_mut(&mut self, path: MessagePath) -> Option<&mut Vec<Message>> {
        let chat = self.conversation_mut(path.chat)?;
        let is_apart = if path.parent.is_some() {
            chat.stray(path.id).is_some()
        } else {
            let is_it = |it: &Message| it.id == path.id && !it.is_stray();
            chat.apart.iter().any(is_it) && !chat.messages.iter().any(is_it)
        };
        match path.parent {
            _ if is_apart => Some(&mut chat.apart),
            Some(parent) => Some(&mut chat.root_mut(parent)?.replies),
            None => Some(&mut chat.messages),
        }
    }

    pub(crate) fn message_mut(&mut self, path: MessagePath) -> Option<&mut Message> {
        let mut messages = self.siblings_mut(path)?.iter_mut().rev();
        messages.find(|message| message.id == path.id)
    }
}

fn insert_by_time(messages: &mut Vec<Message>, message: Message) {
    let ix = match message.position {
        // On a server the time says nothing about the order.
        Some(position) => {
            messages.partition_point(|item| item.position.is_some_and(|it| it < position))
        }
        None => messages.partition_point(|it| (it.at, it.id) < (message.at, message.id)),
    };
    messages.insert(ix, message);
}

impl Message {
    /// What a deleted message leaves behind for its replies.
    fn empty_place(id: MessageId, author: MemberId, at: Moment) -> Self {
        Self {
            is_deleted: true,
            ..Self::new(id, author, at, "")
        }
    }

    /// Nobody else can see an unsent message, and an empty place or a line about
    /// the conversation is none.
    pub fn is_posted(&self) -> bool {
        self.delivery == Delivery::Sent && self.is_said()
    }
}

/// Adds or takes back a reaction. Kinds stay in the order people first used
/// them, so they do not jump around under the pointer.
pub(crate) fn react(reactions: &mut Vec<Reaction>, kind: ReactionKind, member: MemberId) {
    let known = reactions.iter().position(|item| item.kind == kind);
    let Some(ix) = known else {
        let by = vec![member];
        reactions.push(Reaction { kind, by });
        return;
    };
    let by = &mut reactions[ix].by;
    match by.iter().position(|other| *other == member) {
        Some(member) => {
            by.remove(member);
            if by.is_empty() {
                reactions.remove(ix);
            }
        }
        None => by.push(member),
    }
}

stored! {
    struct MessagePath { chat, parent, id }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TaskDraft, mock};

    const LAUNCH: ConversationId = ConversationId(1);

    fn paths(workspace: &Workspace) -> Vec<MessagePath> {
        let chat = workspace.conversation(LAUNCH).expect("a conversation");
        let messages = chat.messages.iter();
        messages
            .map(|message| MessagePath {
                chat: LAUNCH,
                parent: None,
                id: message.id,
            })
            .collect()
    }

    fn find(workspace: &Workspace, fits: impl Fn(&Message) -> bool) -> MessagePath {
        let chat = workspace.conversation(LAUNCH).expect("a conversation");
        let message = chat.messages.iter().find(|message| fits(message));
        MessagePath {
            chat: LAUNCH,
            parent: None,
            id: message.expect("a message that fits").id,
        }
    }

    fn mine(workspace: &Workspace, has_replies: bool) -> MessagePath {
        find(workspace, |message| {
            workspace.is_mine(message)
                && message.delivery == Delivery::Sent
                && message.replies.is_empty() != has_replies
        })
    }

    #[test]
    fn only_ones_own_message_can_be_changed() {
        let mut workspace = mock::workspace();
        let other = find(&workspace, |message| message.author != workspace.me());
        let own = mine(&workspace, false);

        assert!(!workspace.edit_message(other, "Bukan punya saya"));
        assert!(workspace.delete_message(other).is_none());
        assert!(!workspace.edit_message(own, "  \n "));
        assert!(workspace.edit_message(own, " Baru \n"));
        assert!(!workspace.edit_message(own, "Baru"));

        let message = workspace.message_at(own).expect("the message");
        assert_eq!(&*message.body, "Baru");
        assert!(message.is_edited);
    }

    #[test]
    fn an_unsent_message_changes_without_a_mark() {
        let mut workspace = mock::workspace();
        let failed = find(&workspace, |message| message.delivery == Delivery::Failed);

        assert!(workspace.edit_message(failed, "Lain"));
        assert!(!workspace.message_at(failed).expect("the message").is_edited);
        assert!(!workspace.toggle_reaction(failed, &ReactionKind::Love));
    }

    #[test]
    fn deleted_messages_return_to_their_places_in_any_order() {
        let mut workspace = mock::workspace();
        let first = workspace.post(LAUNCH, "satu").expect("a message");
        let second = workspace.post(LAUNCH, "dua").expect("a message");
        workspace.post(LAUNCH, "tiga").expect("a message");
        let before = paths(&workspace);
        let path = |id| MessagePath {
            chat: LAUNCH,
            parent: None,
            id,
        };

        let one = workspace.delete_message(path(first)).expect("deleted");
        let two = workspace.delete_message(path(second)).expect("deleted");
        assert_eq!(paths(&workspace).len(), before.len() - 2);

        assert!(workspace.restore_message(&one));
        assert!(workspace.restore_message(&two));
        assert!(!workspace.restore_message(&two));
        assert_eq!(paths(&workspace), before);
    }

    #[test]
    fn a_message_with_replies_leaves_its_place() {
        let mut workspace = mock::workspace();
        let path = mine(&workspace, true);
        let body = workspace
            .message_at(path)
            .expect("the message")
            .body
            .clone();

        let deleted = workspace.delete_message(path).expect("deleted");
        let place = workspace.message_at(path).expect("the place");
        assert!(place.is_deleted && place.body.is_empty());
        let replies = place.replies.len();
        assert!(replies > 0);
        assert!(workspace.delete_message(path).is_none());
        assert!(!workspace.edit_message(path, "Lagi"));
        assert!(!workspace.toggle_reaction(path, &ReactionKind::Love));

        workspace.reply(LAUNCH, path.id, "Susulan");
        assert!(workspace.restore_message(&deleted));
        let message = workspace.message_at(path).expect("the message");
        assert_eq!(message.body, body);
        assert_eq!(message.replies.len(), replies + 1);
    }

    /// A message of one's own with one reply of one's own.
    fn thread(workspace: &mut Workspace) -> (MessagePath, MessagePath) {
        let parent = workspace.post(LAUNCH, "Induk").expect("a message");
        let id = workspace.reply(LAUNCH, parent, "Balasan").expect("a reply");
        let path = |parent, id| MessagePath {
            chat: LAUNCH,
            parent,
            id,
        };
        (path(None, parent), path(Some(parent), id))
    }

    #[test]
    fn an_empty_place_leaves_with_its_last_reply() {
        let mut workspace = mock::workspace();
        let (parent, reply) = thread(&mut workspace);
        let later = workspace.post(LAUNCH, "Lanjut").expect("a message");
        let chat = workspace.conversation_mut(LAUNCH).expect("a conversation");
        chat.first_unread = Some(parent.id);
        let before = paths(&workspace);

        let first = workspace.delete_message(parent).expect("deleted");
        assert!(workspace.message_at(parent).is_some());
        let second = workspace.delete_message(reply).expect("deleted");
        assert!(workspace.message_at(parent).is_none());
        let unread = |workspace: &Workspace| {
            let chat = workspace.conversation(LAUNCH).expect("a conversation");
            chat.first_unread
        };
        assert_eq!(unread(&workspace), Some(later));

        assert!(workspace.restore_message(&second));
        assert_eq!(unread(&workspace), Some(parent.id));
        assert!(workspace.restore_message(&first));
        assert_eq!(paths(&workspace), before);
    }

    #[test]
    fn a_thread_returns_whole_in_either_order() {
        for reply_first in [true, false] {
            let mut workspace = mock::workspace();
            let (parent, reply) = thread(&mut workspace);
            let before = paths(&workspace);
            let deleted_reply = workspace.delete_message(reply).expect("deleted");
            let deleted_parent = workspace.delete_message(parent).expect("deleted");
            assert!(workspace.message_at(parent).is_none());

            let mut order = [&deleted_reply, &deleted_parent];
            if !reply_first {
                order.reverse();
            }
            for deleted in order {
                assert!(workspace.restore_message(deleted));
            }
            assert_eq!(paths(&workspace), before);
            let message = workspace.message_at(parent).expect("the message");
            assert_eq!(&*message.body, "Induk");
            assert_eq!(message.replies.len(), 1);
        }
    }

    #[test]
    fn a_reply_in_two_places_changes_leaves_and_returns_in_both() {
        let mut workspace = mock::workspace();
        let parent = workspace.post(LAUNCH, "Induk").expect("a message");
        let id = workspace.reply_also_in_chat(LAUNCH, parent, "Dua tempat");
        let reply = MessagePath {
            chat: LAUNCH,
            parent: Some(parent),
            id: id.expect("a reply"),
        };
        let echo = workspace.twin(reply).expect("the other place");
        assert_eq!(workspace.twin(echo), Some(reply));
        assert_eq!(workspace.locate(LAUNCH, reply.id), Some(reply));
        assert_eq!(workspace.locate(LAUNCH, echo.id), Some(echo));

        assert!(workspace.edit_message(echo, "Diubah"));
        let before = paths(&workspace);
        for path in [reply, echo] {
            let message = workspace.message_at(path).expect("it");
            assert_eq!(&*message.body, "Diubah");
            let deleted = workspace.delete_message(path).expect("deleted");
            assert!(workspace.message_at(reply).is_none());
            assert!(workspace.message_at(echo).is_none());
            assert!(workspace.restore_message(&deleted));
            assert_eq!(workspace.twin(reply), Some(echo));
            assert_eq!(paths(&workspace), before);
        }

        // Whoever answers in the conversation answers in the thread.
        workspace.reply(LAUNCH, echo.id, "Siap").expect("a reply");
        let replies = &workspace.message(LAUNCH, parent).expect("it").replies;
        assert_eq!(replies.len(), 2);
    }

    #[test]
    fn a_reply_is_changed_and_deleted_inside_its_thread() {
        let mut workspace = mock::workspace();
        let parent = mine(&workspace, true).id;
        let id = workspace.reply(LAUNCH, parent, "Balasan").expect("a reply");
        let path = workspace.last_of_mine(LAUNCH, Some(parent));
        let path = path.expect("the reply just sent");
        assert_eq!(path.id, id);

        assert!(workspace.edit_message(path, "Balasan baru"));
        assert!(workspace.toggle_reaction(path, &ReactionKind::Agree));
        let deleted = workspace.delete_message(path).expect("deleted");
        assert!(workspace.message_at(path).is_none());
        assert!(workspace.restore_message(&deleted));
        let reply = workspace.message_at(path).expect("the reply");
        assert_eq!(&*reply.body, "Balasan baru");
        assert_eq!(reply.reactions.len(), 1);
    }

    #[test]
    fn a_restored_message_does_not_link_to_a_removed_task() {
        let mut workspace = mock::workspace();
        let path = mine(&workspace, false);
        let draft = TaskDraft {
            title: "Uji".into(),
            ..TaskDraft::blank(workspace.projects()[0].id, workspace.me())
        };
        let task = workspace
            .create_task_from(path.chat, path.id, &draft)
            .expect("a task");

        let deleted = workspace.delete_message(path).expect("deleted");
        assert!(workspace.task(task).is_some());
        assert!(workspace.messages_about(task).is_empty());
        workspace.delete_task(task);
        assert!(workspace.restore_message(&deleted));
        assert_eq!(workspace.message_at(path).expect("back").task, None);
    }

    #[test]
    fn a_reaction_is_added_once_and_taken_back() {
        let mut workspace = mock::workspace();
        let path = find(&workspace, |message| message.reactions.is_empty());
        let kinds = |workspace: &Workspace| -> Vec<ReactionKind> {
            let message = workspace.message_at(path).expect("the message");
            message
                .reactions
                .iter()
                .map(|item| item.kind.clone())
                .collect()
        };

        workspace.toggle_reaction(path, &ReactionKind::Seen);
        workspace.toggle_reaction(path, &ReactionKind::Agree);
        assert_eq!(kinds(&workspace), [ReactionKind::Seen, ReactionKind::Agree]);
        workspace.toggle_reaction(path, &ReactionKind::Seen);
        assert_eq!(kinds(&workspace), [ReactionKind::Agree]);
    }

    #[test]
    fn deleting_the_first_unread_message_moves_the_divider() {
        let mut workspace = mock::workspace();
        let first = workspace.post(LAUNCH, "satu").expect("a message");
        let second = workspace.post(LAUNCH, "dua").expect("a message");
        let chat = workspace.conversation_mut(LAUNCH).expect("a conversation");
        chat.first_unread = Some(first);
        let unread = |workspace: &Workspace| {
            let chat = workspace.conversation(LAUNCH).expect("a conversation");
            chat.first_unread
        };

        let path = MessagePath {
            chat: LAUNCH,
            parent: None,
            id: first,
        };
        let deleted = workspace.delete_message(path).expect("deleted");
        assert_eq!(unread(&workspace), Some(second));
        workspace.restore_message(&deleted);
        assert_eq!(unread(&workspace), Some(first));
    }
}
