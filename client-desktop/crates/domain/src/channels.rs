//! Which conversations the current member can read and write in, and how new
//! ones start.

use crate::{
    Capability, Conversation, ConversationId, ConversationKind, Member, MemberId, Permission,
    Posting, Workspace,
};

/// A name longer than this no longer fits where people read it.
const LONGEST_NAME: usize = 60;

/// What someone filled in for a new channel.
#[derive(Clone, Debug, Default)]
pub struct ChannelDraft {
    pub name: String,
    pub description: String,
    pub is_private: bool,
    /// Whoever joins besides the person who makes it.
    pub members: Vec<MemberId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameProblem {
    Missing,
    Taken,
    TooLong,
    /// The role of the current member does not go that far.
    NotAllowed,
}

/// Turns what was typed into the name of a channel: lower case, with hyphens
/// between the words.
pub fn channel_name(typed: &str) -> String {
    let mut name = String::new();
    let mut length = 0;
    let mut is_gap = false;
    for letter in typed.chars().flat_map(char::to_lowercase) {
        if is_dropped(letter) {
            continue;
        }
        if !(letter.is_alphanumeric() || letter == '_' || is_mark(letter) && !is_gap && length > 0)
        {
            is_gap = true;
            continue;
        }
        let needed = if is_gap && length > 0 { 2 } else { 1 };
        if length + needed > LONGEST_NAME {
            break;
        }
        if needed == 2 {
            name.push('-');
        }
        name.push(letter);
        length += needed;
        is_gap = false;
    }
    name
}

/// Apostrophes, and characters that draw nothing. They never split a word.
fn is_dropped(letter: char) -> bool {
    matches!(
        letter,
        '\'' | '\u{2018}' | '\u{2019}' | '\u{02bc}' | '\u{ad}' | '\u{200b}'
            ..='\u{200d}' | '\u{2060}' | '\u{feff}'
    )
}

/// Accents and vowel signs that are written after their letter. Between these
/// limits hardly anything else is neither a letter nor a digit.
fn is_mark(letter: char) -> bool {
    matches!(letter, '\u{0300}'..='\u{1fff}') && !letter.is_alphanumeric()
}

impl Workspace {
    /// Whether the current member is in a conversation.
    pub fn is_in(&self, chat: &Conversation) -> bool {
        chat.members.contains(&self.me)
    }

    /// Nobody outside a private channel may know that it is there, and guests
    /// know only their own.
    pub fn can_see(&self, chat: &Conversation) -> bool {
        self.is_in(chat) || !chat.is_private && self.may(Permission::SeeOpenPlaces)
    }

    /// [`Self::can_see`] for a conversation that may not exist.
    pub fn is_visible(&self, id: ConversationId) -> bool {
        self.conversation(id).is_some_and(|chat| self.can_see(chat))
    }

    /// Whether the current member may write, react, and change messages.
    pub fn can_write(&self, id: ConversationId) -> bool {
        self.conversation(id).is_some_and(|chat| {
            let is_answered = match chat.kind {
                ConversationKind::Direct(other) => self.is_active(other),
                _ => true,
            };
            self.is_in(chat) && !chat.is_archived && is_answered
        })
    }

    /// Whether the current member may write in the conversation itself. In
    /// threads [`Self::can_write`] is enough.
    pub fn can_post(&self, id: ConversationId) -> bool {
        self.can_write(id)
            && self.conversation(id).is_some_and(|chat| {
                chat.posting == Posting::Everyone || self.is_manager(chat, self.me)
            })
    }

    /// Every conversation the current member may read, joined or not.
    pub fn visible_conversations(&self) -> impl Iterator<Item = &Conversation> {
        self.conversations.iter().filter(|chat| self.can_see(chat))
    }

    /// The current member's own conversations, without archived ones. Channels
    /// come first.
    pub fn joined_conversations(&self) -> impl Iterator<Item = &Conversation> {
        self.conversations
            .iter()
            .filter(|chat| self.is_in(chat) && !chat.is_archived)
    }

    /// The name a channel would get. `renamed` may keep its own.
    pub fn check_channel_name(
        &self,
        typed: &str,
        renamed: Option<ConversationId>,
    ) -> Result<String, NameProblem> {
        let name = channel_name(typed);
        if name.is_empty() {
            return Err(NameProblem::Missing);
        }
        // Two private ones that nobody is in at once may share a name, and only
        // their server knows of both.
        let is_known = |chat: &&Conversation| {
            let counts = !self.is_on_server() || !chat.is_private || self.is_in(chat);
            chat.is_channel() && counts
        };
        let mut channels = self.conversations.iter().filter(is_known);
        if channels.any(|chat| *chat.name == *name && Some(chat.id) != renamed) {
            return Err(NameProblem::Taken);
        }
        Ok(name)
    }

    /// Makes a channel at the end of the others, with the current member in it.
    pub fn create_channel(&mut self, draft: &ChannelDraft) -> Result<ConversationId, NameProblem> {
        if !self.may(Permission::CreateChannels) {
            return Err(NameProblem::NotAllowed);
        }
        let name = self.check_channel_name(&draft.name, None)?;
        let mut members = vec![self.me];
        members.extend(self.others(&draft.members));
        let id = self.next_conversation();
        Ok(self.start(Conversation {
            description: draft.description.trim().into(),
            is_private: draft.is_private,
            managers: vec![self.me],
            ..Conversation::new(id, ConversationKind::Channel, name, members)
        }))
    }

    /// Opens a chat with these people: the one that already exists, or a new
    /// one before the other chats. Without anyone else there is nobody to
    /// write to.
    pub fn start_chat(&mut self, people: &[MemberId]) -> Option<ConversationId> {
        let mut others = self.others(people);
        let (kind, known) = match others[..] {
            [] => return None,
            [other] => (ConversationKind::Direct(other), self.direct_with(other)),
            _ => (ConversationKind::Group, self.group_with(&others)),
        };
        if known.is_some() || !self.offers(Capability::DirectMessages) {
            return known;
        }
        let name = match others[..] {
            [other] => self.member(other).map_or_default(|it| it.name.to_string()),
            _ => self.group_name(&others),
        };
        others.insert(0, self.me);
        let id = self.next_conversation();
        Some(self.start(Conversation::new(id, kind, name, others)))
    }

    /// A group is called after the others in it.
    pub(crate) fn group_name(&self, members: &[MemberId]) -> String {
        let others = members.iter().filter(|id| **id != self.me);
        let others = others.filter_map(|id| self.member(*id));
        others
            .map(Member::first_name)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The group chat with exactly these people and the current member.
    fn group_with(&self, others: &[MemberId]) -> Option<ConversationId> {
        let mut chats = self.conversations.iter();
        let chat = chats.find(|chat| {
            chat.kind == ConversationKind::Group
                && self.is_in(chat)
                && chat.members.len() == others.len() + 1
                && others.iter().all(|other| chat.members.contains(other))
        });
        chat.map(|chat| chat.id)
    }

    /// Known people without repeats and without the current member.
    pub(crate) fn others(&self, people: &[MemberId]) -> Vec<MemberId> {
        let mut others = Vec::with_capacity(people.len());
        for id in people {
            if *id != self.me && self.is_active(*id) && !others.contains(id) {
                others.push(*id);
            }
        }
        others
    }

    pub(crate) fn next_conversation(&mut self) -> ConversationId {
        if let Some(id) = self.mint_id() {
            return ConversationId(id);
        }
        let ids = self.conversations.iter().map(|chat| chat.id.0);
        ConversationId(ids.max().unwrap_or(self.id.first()) + 1)
    }

    /// Puts a conversation where channels end and chats begin.
    pub(crate) fn start(&mut self, chat: Conversation) -> ConversationId {
        let id = chat.id;
        self.arrangement.add(id, chat.is_channel());
        let ix = self
            .conversations
            .iter()
            .position(|chat| !chat.is_channel());
        let ix = ix.unwrap_or(self.conversations.len());
        self.conversations.insert(ix, chat);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MessagePath, Query, ReactionKind, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const FINANCE: ConversationId = ConversationId(4);

    fn draft(name: &str) -> ChannelDraft {
        ChannelDraft {
            name: name.into(),
            ..ChannelDraft::default()
        }
    }

    fn joined(workspace: &Workspace) -> Vec<ConversationId> {
        let chats = workspace.joined_conversations();
        chats.map(|chat| chat.id).collect()
    }

    #[test]
    fn a_name_is_lower_case_with_hyphens() {
        for (typed, name) in [
            ("Tim Gudang", "tim-gudang"),
            ("  #Rapat   Mingguan! ", "rapat-mingguan"),
            ("a - b", "a-b"),
            ("Q1/Q2", "q1-q2"),
            ("Jum'at_ceria", "jumat_ceria"),
            ("Überblick", "überblick"),
            ("Q1\u{2013}Q2", "q1-q2"),
            ("proyek:alfa", "proyek-alfa"),
            ("gu\u{ad}dang\u{200b}", "gudang"),
            ("Jum\u{2019}at", "jumat"),
            ("cafe\u{301} 2", "cafe\u{301}-2"),
            ("हिन्दी", "हिन्दी"),
            ("--", ""),
            ("!?", ""),
        ] {
            assert_eq!(channel_name(typed), name, "{typed}");
        }
        assert_eq!(channel_name(&"a".repeat(90)).chars().count(), LONGEST_NAME);
        let long = channel_name(&"abcd ".repeat(40));
        assert!(long.chars().count() <= LONGEST_NAME && !long.ends_with('-'));
        // The name of a channel is a name already.
        assert_eq!(channel_name(&long), long);
    }

    #[test]
    fn a_new_channel_comes_after_the_other_channels() {
        let mut workspace = mock::workspace();
        let id = workspace
            .create_channel(&ChannelDraft {
                description: " Untuk sif malam \n".into(),
                members: vec![MemberId(2), workspace.me(), MemberId(2), MemberId(999)],
                ..draft("Sif Malam")
            })
            .expect("a free name");

        let chat = workspace.conversation(id).expect("the channel");
        assert_eq!(&*chat.name, "sif-malam");
        assert_eq!(&*chat.description, "Untuk sif malam");
        assert_eq!(chat.members, [workspace.me(), MemberId(2)]);
        let kinds = workspace
            .conversations()
            .iter()
            .map(Conversation::is_channel);
        assert!(kinds.is_sorted_by(|a, b| a >= b));
        let mut channels = workspace.conversations().iter();
        let last = channels.rfind(|chat| chat.is_channel());
        assert_eq!(last.map(|chat| chat.id), Some(id));

        assert_eq!(
            workspace.create_channel(&draft("sif malam")),
            Err(NameProblem::Taken)
        );
        assert_eq!(
            workspace.create_channel(&draft(" # ")),
            Err(NameProblem::Missing)
        );
    }

    #[test]
    fn a_chat_with_the_same_people_is_opened_again() {
        let mut workspace = mock::workspace();
        let me = workspace.me();
        let count = workspace.conversations().len();
        assert_eq!(workspace.start_chat(&[]), None);
        assert_eq!(workspace.start_chat(&[me, MemberId(999)]), None);
        assert_eq!(
            workspace.start_chat(&[MemberId(2)]),
            workspace.direct_with(MemberId(2))
        );
        assert_eq!(workspace.conversations().len(), count);

        let new = workspace.start_chat(&[MemberId(9)]).expect("a chat");
        assert_eq!(workspace.direct_with(MemberId(9)), Some(new));
        let chat = workspace.conversation(new).expect("the chat");
        assert_eq!(&*chat.name, "Lestari Putri");

        let group = workspace.start_chat(&[MemberId(9), MemberId(11)]);
        let chat = workspace.conversation(group.expect("a chat"));
        let chat = chat.expect("the chat");
        assert_eq!(chat.kind, ConversationKind::Group);
        assert_eq!(&*chat.name, "Lestari, Nadia");
        assert_eq!(chat.members, [me, MemberId(9), MemberId(11)]);
        assert_eq!(
            workspace.start_chat(&[MemberId(11), me, MemberId(9)]),
            group
        );
        assert_ne!(
            workspace.start_chat(&[MemberId(9), MemberId(11), MemberId(12)]),
            group
        );
    }

    #[test]
    fn only_members_of_an_open_channel_can_write() {
        let mut workspace = mock::workspace();
        let chat = workspace.conversation(LAUNCH).expect("the channel");
        let of = |mine: bool| {
            let mut messages = chat.messages.iter();
            let message = messages.find(|item| workspace.is_mine(item) == mine);
            MessagePath {
                chat: LAUNCH,
                parent: None,
                id: message.expect("a message").id,
            }
        };
        let (mine, other) = (of(true), of(false));
        let deleted = workspace.delete_message(mine).expect("deleted");
        assert!(workspace.restore_message(&deleted));

        let left = workspace.leave_chat(LAUNCH).expect("a member leaves");
        assert!(workspace.leave_chat(LAUNCH).is_none());
        assert!(!joined(&workspace).contains(&LAUNCH));
        for _ in 0..2 {
            assert!(!workspace.can_write(LAUNCH));
            assert!(workspace.post(LAUNCH, "Halo").is_none());
            assert!(workspace.reply(LAUNCH, other.id, "Halo").is_none());
            assert!(!workspace.edit_message(mine, "Lain"));
            assert!(workspace.delete_message(mine).is_none());
            assert!(!workspace.toggle_reaction(other, &ReactionKind::Love));
            assert!(workspace.last_of_mine(LAUNCH, None).is_none());
            assert!(workspace.add_people(LAUNCH, &[MemberId(5)]).is_none());
            // The second time the channel is archived instead.
            workspace.undo_chat_change(&left);
            workspace.set_archived(LAUNCH, true);
        }
        assert!(workspace.join_channel(LAUNCH).is_none());
        assert!(workspace.set_archived(LAUNCH, false).is_some());
        assert!(workspace.can_write(LAUNCH));
        assert!(workspace.post(LAUNCH, "Halo").is_some());
    }

    #[test]
    fn leaving_and_returning_keeps_the_order_of_people() {
        let mut workspace = mock::workspace();
        let members = |workspace: &Workspace, id| {
            let chat = workspace.conversation(id).expect("the channel");
            chat.members.clone()
        };
        let before = members(&workspace, FINANCE);
        let left = workspace.leave_chat(FINANCE).expect("a member leaves");
        assert_ne!(members(&workspace, FINANCE), before);
        assert!(workspace.undo_chat_change(&left));
        assert!(!workspace.undo_chat_change(&left));
        assert_eq!(members(&workspace, FINANCE), before);
    }

    #[test]
    fn the_last_member_keeps_a_private_channel() {
        let mut workspace = mock::workspace();
        let id = workspace.create_channel(&ChannelDraft {
            is_private: true,
            ..draft("rahasia")
        });
        let id = id.expect("a free name");
        assert!(workspace.leave_chat(id).is_none());
        assert!(workspace.add_people(id, &[MemberId(2)]).is_some());
        assert!(workspace.leave_chat(id).is_some());

        let open = workspace.create_channel(&draft("terbuka"));
        assert!(workspace.leave_chat(open.expect("a free name")).is_some());
    }

    #[test]
    fn a_private_channel_is_invisible_from_outside() {
        let mut workspace = mock::workspace();
        let query = Query::new("invoice vendor");
        let found = |workspace: &Workspace| {
            let is_listed = workspace
                .search(&Query::new("keuangan"), 9)
                .iter()
                .any(|(hit, _)| *hit == crate::Hit::Channel(FINANCE));
            let messages = workspace.find_messages(&query, crate::MessageFilter::default());
            (is_listed, messages.iter().any(|path| path.chat == FINANCE))
        };
        assert_eq!(found(&workspace), (true, true));

        let left = workspace.leave_chat(FINANCE).expect("a member leaves");
        assert_eq!(found(&workspace), (false, false));
        assert!(workspace.join_channel(FINANCE).is_none());
        assert!(
            workspace
                .visible_conversations()
                .all(|chat| chat.id != FINANCE)
        );

        assert!(workspace.undo_chat_change(&left));
        assert_eq!(found(&workspace), (true, true));
    }

    #[test]
    fn people_are_added_once() {
        let mut workspace = mock::workspace();
        let count = |workspace: &Workspace| {
            let chat = workspace.conversation(FINANCE).expect("the channel");
            chat.members.len()
        };
        let before = count(&workspace);
        assert!(
            workspace
                .add_people(FINANCE, &[MemberId(2), MemberId(2)])
                .is_some()
        );
        assert!(workspace.add_people(FINANCE, &[MemberId(2)]).is_none());
        assert_eq!(count(&workspace), before + 1);

        let chat = workspace.start_chat(&[MemberId(2)]).expect("a chat");
        assert!(workspace.add_people(chat, &[MemberId(3)]).is_none());
        assert!(workspace.leave_chat(chat).is_none());
        assert!(workspace.set_archived(chat, true).is_none());
    }
}
