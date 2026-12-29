//! Passing a message on to another conversation.

use crate::codec::stored;
use std::{borrow::Cow, sync::Arc};

use crate::{
    Attachment, Conversation, ConversationId, ConversationKind, Member, MemberId, Message,
    MessageId, MessagePath, Moment, Workspace, files::names,
};

/// A message as it was when someone passed it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quote {
    pub author: MemberId,
    pub at: Moment,
    pub body: Arc<str>,
    pub files: Vec<Attachment>,
    /// Ask [`Self::source`].
    pub(crate) source: MessagePath,
    /// The current member does not see where it was said.
    pub(crate) is_unseen: bool,
    /// The message that was passed on, which may have passed this one on
    /// itself. Only until it is sent.
    pub(crate) through: Option<MessagePath>,
}

/// Stands for a place that is out of sight.
pub(crate) const NOWHERE: MessagePath = MessagePath::in_chat(ConversationId(0), MessageId(0));

/// Who gets a forwarded message or a shared task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Conversation(ConversationId),
    /// Someone the current member has not written with yet.
    Member(MemberId),
}

impl Quote {
    /// Where it was said, unless that is out of sight. Whether it is still
    /// there is another question.
    pub fn source(&self) -> Option<MessagePath> {
        (!self.is_unseen).then_some(self.source)
    }

    /// Where it was said is out of sight by now.
    pub(crate) fn lose_source(&mut self) {
        (self.source, self.is_unseen) = (NOWHERE, true);
    }

    /// The words and the names of the files.
    pub fn text(&self) -> Cow<'_, str> {
        match (self.body.is_empty(), self.files.is_empty()) {
            (_, true) => Cow::Borrowed(&self.body),
            (true, false) => Cow::Owned(names(&self.files)),
            (false, false) => Cow::Owned(format!("{}\n{}", self.body, names(&self.files))),
        }
    }
}

impl Message {
    /// Whether it says something without any own words.
    pub fn brings_something(&self) -> bool {
        self.quote.is_some() || self.brings_card() || !self.files.is_empty()
    }

    /// Everything there is to read: the own words and what came with them.
    pub fn text(&self) -> Cow<'_, str> {
        let brought = match (&self.quote, &self.shared, &self.asked) {
            _ if !self.files.is_empty() => Cow::Owned(names(&self.files)),
            (Some(quote), ..) => quote.text(),
            (None, Some(task), _) if task.is_unseen() => return Cow::Borrowed(&self.body),
            (None, Some(task), _) => Cow::Owned(format!("{} {}", task.key, task.title)),
            (None, None, Some(asked)) if asked.is_unseen() => return Cow::Borrowed(&self.body),
            (None, None, Some(asked)) => Cow::Borrowed(&*asked.title),
            (None, None, None) => match &self.doc {
                Some(doc) if !doc.is_unseen() => Cow::Borrowed(&*doc.title),
                _ => return Cow::Borrowed(&self.body),
            },
        };
        if self.body.is_empty() {
            brought
        } else {
            Cow::Owned(format!("{}\n{brought}", self.body))
        }
    }
}

impl Workspace {
    /// What would be passed on. Of a message that was forwarded itself, that is
    /// the original, because the words with it were meant for others.
    pub fn quote_of(&self, path: MessagePath) -> Option<Quote> {
        let path = self.said_at(path);
        let message = self.readable(path)?;
        // What a request asks for is for the approvers alone. Nothing of it goes
        // on, only the own words of the message. A document is shared again if
        // this person sees it, and its name is never among the words.
        let doc = message.doc.as_ref();
        let is_card = self.is_on_server() && (message.asked.is_some() || doc.is_some());
        if is_card
            && doc.is_none_or(|it| it.is_unseen())
            && message.quote.is_none()
            && message.body.is_empty()
            && message.files.is_empty()
        {
            return None;
        }
        // Only a server is told which one it was.
        let through = self.is_on_server().then_some(path);
        Some(match &message.quote {
            Some(quote) => Quote {
                through,
                ..(**quote).clone()
            },
            None => Quote {
                author: message.author,
                at: message.at,
                body: if message.files.is_empty() && !is_card {
                    message.text().into()
                } else {
                    message.body.clone()
                },
                files: message.files.clone(),
                source: path,
                is_unseen: false,
                through,
            },
        })
    }

    /// Whether only some people could read the original.
    pub fn is_from_private(&self, quote: &Quote) -> bool {
        let chat = quote.source().and_then(|it| self.conversation(it.chat));
        chat.is_none_or(|chat| chat.is_private)
    }

    /// Everywhere the current member can write: conversations first, then
    /// people without one.
    pub fn destinations(&self) -> impl Iterator<Item = Destination> {
        let is_used = |chat: &Conversation| chat.is_started();
        let chats = self.joined_conversations();
        let chats = chats.filter(move |chat| is_used(chat) && self.can_post(chat.id));
        let people = self.members().iter().filter(move |member| {
            let chat = self.direct_with(member.id);
            let chat = chat.and_then(|chat| self.conversation(chat));
            member.id != self.me && !chat.is_some_and(is_used)
        });
        chats
            .map(|chat| Destination::Conversation(chat.id))
            .chain(people.map(|member| Destination::Member(member.id)))
    }

    /// Passes a message on, with a few own words if there are any.
    pub fn forward(&mut self, quote: Quote, to: Destination, note: &str) -> Option<MessagePath> {
        self.bring(to, note, |message| message.quote = Some(Arc::new(quote)))
    }

    /// Sends a message that brings something along, so it needs no words.
    pub(crate) fn bring(
        &mut self,
        to: Destination,
        note: &str,
        add: impl FnOnce(&mut Message),
    ) -> Option<MessagePath> {
        let chat = match to {
            Destination::Conversation(id) => id,
            Destination::Member(member) => self.start_chat(&[member])?,
        };
        let mut message = self.compose(chat, note, false)?;
        add(&mut message);
        self.send(chat, message)
            .map(|id| MessagePath::in_chat(chat, id))
    }

    /// The person at the other end of a conversation between two.
    pub fn other_person(&self, chat: &Conversation) -> Option<&Member> {
        match chat.kind {
            ConversationKind::Direct(member) => self.member(member),
            _ => None,
        }
    }
}

stored! {
    struct Quote { author, at, body, files, source, is_unseen } except { through = None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MessageFilter, Query, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const DESIGN: ConversationId = ConversationId(3);
    const FINANCE: ConversationId = ConversationId(4);
    const SPORT: ConversationId = ConversationId(6);

    fn first(workspace: &Workspace, chat: ConversationId) -> MessagePath {
        let chat = workspace.conversation(chat).expect("it exists");
        MessagePath::in_chat(chat.id, chat.messages[0].id)
    }

    fn pass_on(
        workspace: &mut Workspace,
        path: MessagePath,
        to: Destination,
        note: &str,
    ) -> Option<MessagePath> {
        let quote = workspace.quote_of(path)?;
        workspace.forward(quote, to, note)
    }

    fn message(workspace: &Workspace, path: MessagePath) -> &Message {
        workspace.message_at(path).expect("it is there")
    }

    #[test]
    fn a_forwarded_message_keeps_the_words_it_was_sent_with() {
        let mut workspace = mock::workspace();
        let id = workspace.post(LAUNCH, "Mulai jam 9").expect("it was sent");
        let source = MessagePath::in_chat(LAUNCH, id);
        let to = Destination::Conversation(DESIGN);
        let path = pass_on(&mut workspace, source, to, "  Untuk kalian ").expect("sent");
        workspace.edit_message(source, "Mulai jam 10");
        let sent = message(&workspace, path);
        assert_eq!(&*sent.body, "Untuk kalian");
        assert_eq!(sent.text(), "Untuk kalian\nMulai jam 9");
        assert_eq!(sent.quote.as_ref().map(|quote| quote.source), Some(source));
    }

    #[test]
    fn without_a_note_the_message_speaks_for_itself() {
        let mut workspace = mock::workspace();
        let id = workspace
            .post(LAUNCH, "Kata-kata zirkonium")
            .expect("it was sent");
        let source = MessagePath::in_chat(LAUNCH, id);
        let to = Destination::Conversation(DESIGN);
        let path = pass_on(&mut workspace, source, to, " ").expect("sent");
        assert_eq!(message(&workspace, path).text(), "Kata-kata zirkonium");
        let filter = MessageFilter {
            place: Some(DESIGN),
            ..MessageFilter::default()
        };
        let found = workspace.find_messages(&Query::new("zirkonium"), filter);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn forwarding_again_passes_the_original_on() {
        let mut workspace = mock::workspace();
        let source = first(&workspace, LAUNCH);
        let to = Destination::Conversation(DESIGN);
        let once = pass_on(&mut workspace, source, to, "Lihat").expect("sent");
        let to = Destination::Conversation(FINANCE);
        let twice = pass_on(&mut workspace, once, to, "").expect("sent");
        assert_eq!(
            message(&workspace, once).quote,
            message(&workspace, twice).quote
        );
        assert_eq!(message(&workspace, twice).body.len(), 0);
    }

    #[test]
    fn a_message_goes_only_where_the_member_can_write() {
        let mut workspace = mock::workspace();
        let source = first(&workspace, SPORT);
        let sport = Destination::Conversation(SPORT);
        assert!(workspace.destinations().all(|to| to != sport));
        assert!(pass_on(&mut workspace, source, sport, "").is_none());
        let design = Destination::Conversation(DESIGN);
        assert!(pass_on(&mut workspace, source, design, "").is_some());
    }

    #[test]
    fn everyone_can_be_reached_once() {
        let workspace = mock::workspace();
        let mut people: Vec<_> = workspace
            .destinations()
            .filter_map(|to| match to {
                Destination::Member(member) => Some(member),
                Destination::Conversation(id) => {
                    let chat = workspace.conversation(id)?;
                    workspace.other_person(chat).map(|member| member.id)
                }
            })
            .collect();
        people.sort_unstable();
        let mut all: Vec<_> = workspace.members().iter().map(|it| it.id).collect();
        all.retain(|id| *id != workspace.me());
        all.sort_unstable();
        assert_eq!(people, all);
    }

    #[test]
    fn a_note_can_be_taken_away_but_a_message_keeps_its_words() {
        let mut workspace = mock::workspace();
        let source = first(&workspace, FINANCE);
        let to = Destination::Conversation(DESIGN);
        let path = pass_on(&mut workspace, source, to, "Salah").expect("sent");
        assert!(workspace.edit_message(path, " "));
        assert!(message(&workspace, path).body.is_empty());
        let own = workspace.post(DESIGN, "Biasa").expect("sent");
        assert!(!workspace.edit_message(MessagePath::in_chat(DESIGN, own), " "));
    }

    #[test]
    fn forwarding_leaves_a_mark_made_by_hand() {
        let mut workspace = mock::workspace();
        workspace.set_muted(DESIGN, true);
        assert!(workspace.mark_unread(DESIGN));
        let source = first(&workspace, FINANCE);
        let to = Destination::Conversation(DESIGN);
        pass_on(&mut workspace, source, to, "").expect("sent");
        let is_marked = |workspace: &Workspace| {
            let chat = workspace.conversation(DESIGN);
            chat.is_some_and(|chat| chat.mine.is_kept_unread)
        };
        assert!(is_marked(&workspace));
        workspace.post(DESIGN, "Halo").expect("sent");
        assert!(!is_marked(&workspace));
    }

    #[test]
    fn a_group_is_found_by_a_family_name() {
        let workspace = mock::workspace();
        let chat = workspace.conversation(ConversationId(120));
        let chat = chat.expect("a group");
        assert!(workspace.score(chat, &Query::new("wijaya")).is_some());
        assert!(workspace.score(chat, &Query::new("zirkonium")).is_none());
    }

    #[test]
    fn forwarding_to_a_person_starts_the_chat() {
        let mut workspace = mock::workspace();
        let new = workspace.destinations().find_map(|to| match to {
            Destination::Member(member) => Some(member),
            Destination::Conversation(_) => None,
        });
        let member = new.expect("someone without a chat");
        let source = first(&workspace, FINANCE);
        let quote = workspace.quote_of(source).expect("it can be read");
        assert!(workspace.is_from_private(&quote));
        let path = pass_on(&mut workspace, source, Destination::Member(member), "").expect("sent");
        assert_eq!(workspace.direct_with(member), Some(path.chat));
    }
}
