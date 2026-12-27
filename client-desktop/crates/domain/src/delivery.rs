//! How messages of the current member reach the others. Without a server the
//! connection is only a choice in the settings.

use crate::codec::stored;
use crate::{ConversationId, Delivery, MessageId, MessagePath, Workspace};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Online,
    /// Messages wait until it is back.
    Offline,
    /// The server refuses every message.
    Failing,
    /// The server takes nothing more from here, also with a connection.
    Ended,
}

impl Connection {
    /// What the simulation can choose from.
    pub const ALL: [Self; 3] = [Self::Online, Self::Offline, Self::Failing];
}

impl Workspace {
    pub fn connection(&self) -> Connection {
        self.connection
    }

    /// Without a connection nobody talks on this computer alone, so the call of
    /// the current member ends, and so does one that rings.
    pub fn set_connection(&mut self, connection: Connection) -> bool {
        let is_changed = std::mem::replace(&mut self.connection, connection) != connection;
        // That of a server goes another way, and may outlast this one.
        let ends_calls = match connection {
            Connection::Offline => !self.is_on_server(),
            Connection::Ended => true,
            _ => false,
        };
        if is_changed && ends_calls {
            self.has_lost_call |= self.hang_up();
        }
        is_changed
    }

    /// Hands over, once, that a call ended with the connection.
    pub fn take_lost_call(&mut self) -> bool {
        std::mem::take(&mut self.has_lost_call)
    }

    /// What a message is right after it was written.
    pub(crate) fn first_delivery(&self) -> Delivery {
        match self.connection {
            // Its copy knows how far it got, see `sync`.
            _ if self.is_on_server() => Delivery::Sending,
            Connection::Online => Delivery::Sent,
            _ => Delivery::Sending,
        }
    }

    /// Notes a message that is still on its way.
    pub(crate) fn queue(&mut self, path: MessagePath) {
        let is_waiting = !self.is_on_server() && self.is_sending(path);
        if is_waiting && !self.outbox.contains(&path) {
            self.outbox.push(path);
        }
    }

    fn is_sending(&self, path: MessagePath) -> bool {
        self.message_at(path)
            .is_some_and(|message| message.delivery == Delivery::Sending)
    }

    /// Messages on their way, the oldest first.
    pub fn queued(&self) -> impl Iterator<Item = MessagePath> {
        let outbox = self.outbox.iter().copied();
        outbox.filter(|path| self.is_sending(*path))
    }

    /// How many messages did not reach the server yet.
    pub fn waiting(&self) -> usize {
        if !self.is_on_server() {
            return self.queued().count();
        }
        // A reply that is also in its conversation is one message.
        let chats = self.conversations.iter();
        let messages = chats.flat_map(|chat| chat.messages.iter().chain(&chat.apart));
        let messages = messages.flat_map(|it| std::iter::once(it).chain(&it.replies));
        messages
            .filter(|it| {
                it.delivery == Delivery::Sending && (it.said_in.is_none() || it.is_stray())
            })
            .count()
    }

    /// Lets the server answer everything on its way, in the order it was
    /// written. Without a connection all of it goes on waiting.
    pub fn deliver(&mut self) -> bool {
        let answer = match self.connection {
            Connection::Offline | Connection::Ended => return false,
            Connection::Online => Delivery::Sent,
            Connection::Failing => Delivery::Failed,
        };
        let mut waiting: Vec<_> = self.queued().collect();
        waiting.sort_by_key(|path| path.id);
        for path in &waiting {
            if let Some(message) = self.message_mut(*path) {
                message.delivery = answer;
            }
        }
        self.outbox.retain(|path| !waiting.contains(path));
        !waiting.is_empty()
    }

    /// Sends a failed message once more, in both places if it has two.
    pub fn resend(&mut self, chat: ConversationId, id: MessageId) -> bool {
        let Some(path) = self.locate(chat, id).filter(|_| self.can_write(chat)) else {
            return false;
        };
        let twin = self.twin(path);
        let is_sent = self.resend_place(path);
        if let Some(twin) = twin.filter(|_| is_sent) {
            self.resend_place(twin);
        }
        is_sent
    }

    fn resend_place(&mut self, path: MessagePath) -> bool {
        let message = self.message_mut(path);
        let Some(message) = message.filter(|it| it.delivery == Delivery::Failed) else {
            return false;
        };
        message.delivery = Delivery::Sending;
        self.queue(path);
        true
    }
}

stored! {
    enum Connection { Online, Offline, Failing, Ended }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReactionKind, mock};

    const LAUNCH: ConversationId = ConversationId(1);

    fn delivery(data: &Workspace, path: MessagePath) -> Delivery {
        data.message_at(path).expect("it is there").delivery
    }

    #[test]
    fn messages_wait_for_the_connection_and_go_out_in_order() {
        let mut data = mock::workspace();
        assert!(data.set_connection(Connection::Offline));
        let paths = ["satu", "dua"].map(|body| {
            let id = data.post(LAUNCH, body).expect("written");
            MessagePath::in_chat(LAUNCH, id)
        });
        let reply = data.reply(LAUNCH, paths[0].id, "tiga").expect("written");
        assert!(!data.deliver());
        assert!(!data.toggle_reaction(paths[0], &ReactionKind::Agree));
        let waiting: Vec<_> = data.queued().map(|path| path.id).collect();
        assert_eq!(waiting, [paths[0].id, paths[1].id, reply]);

        data.set_connection(Connection::Online);
        assert!(data.deliver());
        assert!(!data.deliver());
        assert!(
            paths
                .iter()
                .all(|it| delivery(&data, *it) == Delivery::Sent)
        );
        assert_eq!(data.queued().count(), 0);
    }

    #[test]
    fn a_refused_message_is_sent_again() {
        let mut data = mock::workspace();
        data.set_connection(Connection::Failing);
        let parent = data.post(LAUNCH, "Induk").expect("written");
        data.deliver();
        let path = MessagePath::in_chat(LAUNCH, parent);
        assert_eq!(delivery(&data, path), Delivery::Failed);
        assert!(data.resend(LAUNCH, parent));
        assert!(!data.resend(LAUNCH, parent));
        data.deliver();
        assert_eq!(delivery(&data, path), Delivery::Failed);
        data.set_connection(Connection::Online);
        assert!(data.resend(LAUNCH, parent) && data.deliver());
        assert_eq!(delivery(&data, path), Delivery::Sent);
    }

    #[test]
    fn a_reply_in_two_places_goes_out_in_both() {
        let mut data = mock::workspace();
        let parent = data.post(LAUNCH, "Induk").expect("written");
        data.set_connection(Connection::Failing);
        let id = data.reply_also_in_chat(LAUNCH, parent, "Dua tempat");
        let reply = data.locate(LAUNCH, id.expect("written")).expect("it");
        let echo = data.twin(reply).expect("the other place");
        data.deliver();
        assert_eq!(delivery(&data, echo), Delivery::Failed);
        data.set_connection(Connection::Online);
        assert!(data.resend(LAUNCH, echo.id) && data.deliver());
        for path in [reply, echo] {
            assert_eq!(delivery(&data, path), Delivery::Sent);
        }
    }

    #[test]
    fn a_deleted_message_waits_until_it_returns() {
        let mut data = mock::workspace();
        data.set_connection(Connection::Offline);
        let id = data.post(LAUNCH, "satu").expect("written");
        let path = MessagePath::in_chat(LAUNCH, id);
        let deleted = data.delete_message(path).expect("its own");
        assert_eq!(data.queued().count(), 0);
        data.set_connection(Connection::Online);
        assert!(!data.deliver());
        assert!(data.restore_message(&deleted));
        assert!(data.deliver());
        assert_eq!(delivery(&data, path), Delivery::Sent);
    }
}
