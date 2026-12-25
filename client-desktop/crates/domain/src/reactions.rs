//! Reactions from others, and what the inbox says about them.

use crate::{
    InboxReason, InboxSource, MemberId, MessagePath, Moment, ReactionKind, Workspace,
    messages::react,
};

impl Workspace {
    /// Adds a reaction of the current member, or takes it back.
    pub fn toggle_reaction(&mut self, path: MessagePath, kind: &ReactionKind) -> bool {
        self.can_write(path.chat) && self.react_by(path, kind, self.me)
    }

    /// The same for anyone. What others think of the current member's messages
    /// reaches the inbox.
    pub fn react_by(&mut self, path: MessagePath, kind: &ReactionKind, by: MemberId) -> bool {
        let message = self.message_mut(path).filter(|message| message.is_posted());
        let Some(message) = message else {
            return false;
        };
        react(&mut message.reactions, kind.clone(), by);
        let is_added = message
            .reactions
            .iter()
            .any(|it| it.kind == *kind && it.by.contains(&by));
        let (author, reactions) = (message.author, message.reactions.clone());
        // Both places show the same message.
        if let Some(twin) = self.twin(path)
            && let Some(message) = self.message_mut(twin)
        {
            message.reactions = reactions;
        }
        if author == self.me && by != self.me && is_added {
            self.note_reaction(path, by, self.now());
        }
        true
    }

    /// Whoever reacted to a message, without the current member and without
    /// repeats.
    pub fn reactors(&self, path: MessagePath) -> Vec<MemberId> {
        let mut found = Vec::new();
        let message = self.message_at(path);
        for by in message.into_iter().flat_map(|it| &it.reactions) {
            for member in &by.by {
                if *member != self.me && !found.contains(member) {
                    found.push(*member);
                }
            }
        }
        found
    }

    /// Everyone's reactions to one message are one item, which the newest of
    /// them brings to the top.
    pub(crate) fn note_reaction(&mut self, path: MessagePath, from: MemberId, at: Moment) {
        // A message in two places is one, and its thread is where it was said.
        let said = self.twin(path).filter(|it| it.parent.is_some());
        let path = said.unwrap_or(path);
        let source = InboxSource::Message {
            chat: path.chat,
            message: path.id,
            parent: path.parent,
        };
        self.note_news(InboxReason::Reaction, source, from, at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConversationId, Emoji, InboxItem, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const RANI: MemberId = MemberId(2);
    const DEWI: MemberId = MemberId(3);

    fn items(data: &Workspace, path: MessagePath) -> Vec<InboxItem> {
        let items = data.inbox().filter(|item| {
            item.reason == InboxReason::Reaction && item.source.path() == Some(path)
        });
        items.copied().collect()
    }

    #[test]
    fn reactions_from_others_are_one_quiet_item() {
        let mut data = mock::workspace();
        let id = data.post(LAUNCH, "Sudah rilis").expect("a message");
        let path = MessagePath::in_chat(LAUNCH, id);
        data.toggle_reaction(path, &ReactionKind::Love);
        assert_eq!(items(&data, path), []);

        let party = ReactionKind::Emoji(Emoji::Plain("🎉".into()));
        data.react_by(path, &ReactionKind::Agree, RANI);
        let first = items(&data, path);
        data.set_inbox_cleared(&[first[0].id], true);
        data.react_by(path, &party, DEWI);
        data.react_by(path, &party, RANI);
        let now = items(&data, path);
        assert_eq!(now.len(), 1);
        assert_eq!((now[0].id, now[0].from), (first[0].id, RANI));
        assert!(data.is_muted(&now[0]));
        assert_eq!(data.reactors(path), [RANI, DEWI]);

        // Without anyone's reaction there is nothing left to say.
        data.react_by(path, &ReactionKind::Agree, RANI);
        data.react_by(path, &party, RANI);
        assert_eq!(items(&data, path).len(), 1);
        data.react_by(path, &party, DEWI);
        assert_eq!(items(&data, path), []);
    }

    #[test]
    fn a_message_in_two_places_has_the_same_reactions() {
        let mut data = mock::workspace();
        let parent = data.post(LAUNCH, "Induk").expect("a message");
        let reply = data.reply_also_in_chat(LAUNCH, parent, "Untuk semua");
        let path = MessagePath {
            chat: LAUNCH,
            parent: Some(parent),
            id: reply.expect("a reply"),
        };
        let twin = data.twin(path).expect("the other place");
        data.react_by(twin, &ReactionKind::Agree, RANI);
        data.toggle_reaction(path, &ReactionKind::Agree);
        for path in [path, twin] {
            let message = data.message_at(path).expect("it");
            assert_eq!(message.reactions[0].by, [RANI, data.me()]);
        }
        assert_eq!(items(&data, path).len(), 1);
    }
}
