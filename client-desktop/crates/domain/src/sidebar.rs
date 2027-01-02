//! How the current member arranges the conversations in the sidebar.

use crate::codec::stored;
use std::sync::Arc;

use inupm_protocol::{Capability, Command, Position};

use crate::{Conversation, ConversationId, Message, MessageId, NameProblem, SectionId, Workspace};

const LONGEST_NAME: usize = 40;

/// A group of conversations the current member made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub id: SectionId,
    pub name: Arc<str>,
    /// Sections stand in this order. A deleted one keeps its rank, so that it
    /// can return to its place.
    pub(crate) rank: u64,
}

/// A part of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Starred,
    Section(SectionId),
    Channels,
    /// Never holds a conversation.
    Projects,
    Chats,
}

/// A deleted section with all it takes to bring it back.
#[derive(Clone, Debug)]
pub struct DeletedSection {
    section: Section,
    chats: Vec<ConversationId>,
}

impl Workspace {
    /// The current member's sections, in their order.
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// Whether a conversation has a lasting place in the sidebar.
    pub fn can_arrange(&self, chat: &Conversation) -> bool {
        self.is_in(chat) && !chat.is_archived
    }

    /// A star wins over a section, which the conversation returns to later.
    pub fn shelf(&self, chat: &Conversation) -> Shelf {
        match chat.mine.section {
            _ if !self.can_arrange(chat) => Self::home(chat),
            _ if chat.mine.is_starred => Shelf::Starred,
            Some(id) => Shelf::Section(id),
            None => Self::home(chat),
        }
    }

    fn home(chat: &Conversation) -> Shelf {
        if chat.is_channel() {
            Shelf::Channels
        } else {
            Shelf::Chats
        }
    }

    fn arrange(&mut self, id: ConversationId) -> Option<&mut Conversation> {
        if !self.can_arrange(self.conversation(id)?) {
            return None;
        }
        self.conversation_mut(id)
    }

    pub fn set_starred(&mut self, id: ConversationId, is_starred: bool) -> bool {
        self.arrange(id).is_some_and(|chat| {
            let is_changed = chat.mine.is_starred != is_starred;
            chat.mine.is_starred = is_starred;
            is_changed
        })
    }

    /// Moves a conversation to a section, or back to where it stands without
    /// one. Either way it loses its star, or it would not move.
    pub fn move_to_section(&mut self, id: ConversationId, section: Option<SectionId>) -> bool {
        if section.is_some_and(|section| self.section_ix(section).is_none()) {
            return false;
        }
        self.arrange(id).is_some_and(|chat| {
            let is_changed = chat.mine.is_starred || chat.mine.section != section;
            chat.mine.is_starred = false;
            chat.mine.section = section;
            is_changed
        })
    }

    pub(crate) fn section_ix(&self, id: SectionId) -> Option<usize> {
        self.sections.iter().position(|section| section.id == id)
    }

    /// The name a section would get. `renamed` may keep its own.
    pub fn check_section_name(
        &self,
        typed: &str,
        renamed: Option<SectionId>,
    ) -> Result<String, NameProblem> {
        let line = typed.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            return Err(NameProblem::Missing);
        }
        if line.chars().count() > LONGEST_NAME {
            return Err(NameProblem::TooLong);
        }
        let key = line.to_lowercase();
        let mut others = self.sections.iter().filter(|it| Some(it.id) != renamed);
        if others.any(|section| section.name.to_lowercase() == key) {
            return Err(NameProblem::Taken);
        }
        Ok(line)
    }

    /// Makes a section below the others.
    pub fn create_section(&mut self, name: &str) -> Result<SectionId, NameProblem> {
        let name = self.check_section_name(name, None)?;
        let id = SectionId(self.mint_id().unwrap_or_else(|| {
            self.next_section += 1;
            self.next_section - 1
        }));
        let last = self.sections.last().map(|it| it.rank + 1);
        self.sections.push(Section {
            id,
            name: name.into(),
            rank: last.unwrap_or(0).max(id.0),
        });
        Ok(id)
    }

    pub fn rename_section(&mut self, id: SectionId, name: &str) -> bool {
        let Ok(name) = self.check_section_name(name, Some(id)) else {
            return false;
        };
        let mut sections = self.sections.iter_mut();
        let section = sections.find(|section| section.id == id && *section.name != *name);
        section.map(|section| section.name = name.into()).is_some()
    }

    /// Swaps a section with the one above or below it.
    pub fn shift_section(&mut self, id: SectionId, down: bool) -> bool {
        let Some(ix) = self.section_ix(id) else {
            return false;
        };
        let other = if down {
            Some(ix + 1).filter(|ix| *ix < self.sections.len())
        } else {
            ix.checked_sub(1)
        };
        let Some(other) = other else {
            return false;
        };
        let rank = self.sections[ix].rank;
        self.sections[ix].rank = std::mem::replace(&mut self.sections[other].rank, rank);
        self.sections.swap(ix, other);
        true
    }

    /// Deletes a section. Its conversations return to where they stood.
    pub fn delete_section(&mut self, id: SectionId) -> Option<DeletedSection> {
        let ix = self.section_ix(id)?;
        let mut chats = Vec::new();
        for chat in &mut self.conversations {
            if chat.mine.section == Some(id) {
                chat.mine.section = None;
                chats.push(chat.id);
            }
        }
        Some(DeletedSection {
            section: self.sections.remove(ix),
            chats,
        })
    }

    /// Brings a section back. If its name was used again, its conversations
    /// join the new one. Those that got another section meanwhile stay there.
    pub fn restore_section(&mut self, deleted: DeletedSection) {
        let DeletedSection { section, chats } = deleted;
        let key = section.name.to_lowercase();
        let mut sections = self.sections.iter();
        let same = sections.find(|other| other.name.to_lowercase() == key);
        let target = same.map_or(section.id, |same| same.id);
        if same.is_none() {
            let ix = self
                .sections
                .partition_point(|other| other.rank < section.rank);
            self.sections.insert(ix, section);
        }
        for chat in &mut self.conversations {
            if chat.mine.section.is_none() && chats.contains(&chat.id) {
                chat.mine.section = Some(target);
            }
        }
    }

    pub fn can_mark_unread(&self, chat: &Conversation) -> bool {
        self.can_arrange(chat) && chat.messages.iter().any(Message::is_said)
    }

    /// Lets the news start at the last message again. This lasts until the
    /// member comes back to the conversation.
    pub fn mark_unread(&mut self, id: ConversationId) -> bool {
        let Some(chat) = self.arrange(id) else {
            return false;
        };
        let last = chat.messages.iter().rev().find(|it| it.is_said());
        let Some(last) = last.map(|message| message.id) else {
            return false;
        };
        let is_changed = chat.first_unread.is_none() || !chat.mine.is_kept_unread;
        chat.first_unread = chat.first_unread.or(Some(last));
        chat.mine.is_kept_unread = true;
        is_changed
    }

    /// Lets the news start at one message, which may be long read. This lasts as
    /// long as [`Self::mark_unread`].
    pub fn mark_unread_from(&mut self, id: ConversationId, message: MessageId) -> bool {
        if !self.message(id, message).is_some_and(Message::is_said) {
            return false;
        }
        if self.is_on_server() && !self.wish_unread(id, message) {
            return false;
        }
        let is_shared = self.is_on_server();
        self.arrange(id).is_some_and(|chat| {
            let is_changed = chat.first_unread != Some(message) || !chat.mine.is_kept_unread;
            chat.first_unread = Some(message);
            if is_shared {
                // The copy counts anew from here, which can also be nothing.
                chat.unread = 0;
            }
            chat.mine.is_kept_unread = true;
            is_changed
        })
    }

    /// Other devices of the member hear of it too. Something that is still on
    /// its way has no place yet.
    fn wish_unread(&mut self, id: ConversationId, message: MessageId) -> bool {
        if !self.offers(Capability::Threads) {
            // Its server is an older one and knows only how to go on.
            return true;
        }
        let position = self.message(id, message).and_then(|it| it.position);
        let Some((conversation, position)) = id.on_wire().zip(position) else {
            return false;
        };
        self.wish(Command::MarkUnread {
            conversation,
            from: Position(position),
        })
    }

    /// The member looks at a conversation. The line above the news stays until
    /// they leave it. Of a missed call they know from now on.
    pub fn enter(&mut self, id: ConversationId) {
        let missed: Vec<_> = self.missed_calls(id).map(|it| it.id).collect();
        for item in missed {
            self.set_inbox_read(item, true);
        }
        if let Some(chat) = self.conversation_mut(id) {
            chat.mine.is_kept_unread = false;
        }
        self.forget_fresh(id);
    }

    /// The member turns to something else, which counts as having read all of
    /// it, unless they marked it as unread in the meantime.
    pub fn leave(&mut self, id: ConversationId) {
        if self
            .conversation(id)
            .is_some_and(|chat| !chat.mine.is_kept_unread)
        {
            self.mark_read(id);
        }
    }
}

stored! {
    struct Section { id, name, rank }
}

stored! {
    enum Shelf { Starred, Section(it), Channels, Projects, Chats }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MessagePath, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const OPERATIONS: ConversationId = ConversationId(2);
    /// Open, and the current member has not joined it.
    const SPORT: ConversationId = ConversationId(6);

    fn shelf(workspace: &Workspace, id: ConversationId) -> Shelf {
        workspace.shelf(workspace.conversation(id).expect("it exists"))
    }

    fn is_unread(workspace: &Workspace, id: ConversationId) -> bool {
        workspace.conversation(id).expect("it exists").is_unread()
    }

    #[test]
    fn a_star_wins_and_the_section_waits() {
        let mut workspace = mock::workspace();
        let section = workspace.create_section("Penting").expect("a free name");
        assert!(workspace.move_to_section(LAUNCH, Some(section)));
        assert!(workspace.set_starred(LAUNCH, true));
        assert!(!workspace.set_starred(LAUNCH, true));
        assert_eq!(shelf(&workspace, LAUNCH), Shelf::Starred);
        assert!(workspace.set_starred(LAUNCH, false));
        assert_eq!(shelf(&workspace, LAUNCH), Shelf::Section(section));

        workspace.set_starred(LAUNCH, true);
        assert!(workspace.move_to_section(LAUNCH, None));
        assert_eq!(shelf(&workspace, LAUNCH), Shelf::Channels);
    }

    #[test]
    fn only_own_open_conversations_can_be_arranged() {
        let mut workspace = mock::workspace();
        assert!(!workspace.set_starred(SPORT, true));
        assert!(!workspace.mark_unread(SPORT));
        assert!(!workspace.move_to_section(LAUNCH, Some(SectionId(99))));

        workspace.set_starred(LAUNCH, true);
        workspace.set_archived(LAUNCH, true);
        assert_eq!(shelf(&workspace, LAUNCH), Shelf::Channels);
        workspace.set_archived(LAUNCH, false);
        assert_eq!(shelf(&workspace, LAUNCH), Shelf::Starred);
    }

    #[test]
    fn section_names_are_short_and_used_once() {
        let mut workspace = mock::workspace();
        let id = workspace.create_section("  Tim   gudang ").expect("free");
        assert_eq!(&*workspace.sections()[0].name, "Tim gudang");
        assert_eq!(workspace.create_section("  "), Err(NameProblem::Missing));
        assert_eq!(
            workspace.create_section("TIM GUDANG"),
            Err(NameProblem::Taken)
        );
        // Its own name in other letters is no conflict.
        assert!(workspace.rename_section(id, "Tim Gudang"));
        assert!(!workspace.rename_section(id, "Tim Gudang"));
        let check = |length| workspace.check_section_name(&"é".repeat(length), None);
        assert!(check(LONGEST_NAME).is_ok());
        assert_eq!(check(LONGEST_NAME + 1), Err(NameProblem::TooLong));
    }

    #[test]
    fn sections_move_within_the_list() {
        let mut workspace = mock::workspace();
        let [a, b] = ["a", "b"].map(|name| workspace.create_section(name).expect("free"));
        assert!(!workspace.shift_section(a, false));
        assert!(!workspace.shift_section(b, true));
        assert!(workspace.shift_section(a, true));
        let order: Vec<_> = workspace.sections().iter().map(|it| it.id).collect();
        assert_eq!(order, [b, a]);
    }

    #[test]
    fn a_deleted_section_comes_back_with_its_conversations() {
        let mut workspace = mock::workspace();
        let [a, b] = ["a", "b"].map(|name| workspace.create_section(name).expect("free"));
        workspace.move_to_section(LAUNCH, Some(a));
        workspace.move_to_section(OPERATIONS, Some(a));
        let deleted = workspace.delete_section(a).expect("it exists");
        assert_eq!(shelf(&workspace, LAUNCH), Shelf::Channels);
        workspace.move_to_section(OPERATIONS, Some(b));

        workspace.restore_section(deleted);
        assert_eq!(workspace.sections()[0].id, a);
        assert_eq!(shelf(&workspace, LAUNCH), Shelf::Section(a));
        assert_eq!(shelf(&workspace, OPERATIONS), Shelf::Section(b));
    }

    #[test]
    fn deleted_sections_return_to_their_places_in_any_order() {
        for first in [0, 1] {
            let mut workspace = mock::workspace();
            let ids =
                ["a", "b", "c"].map(|name| workspace.create_section(name).expect("a free name"));
            // The order is the one the member chose, not the one of creation.
            workspace.shift_section(ids[0], true);
            let order: Vec<_> = workspace.sections().iter().map(|it| it.id).collect();
            let mut deleted: Vec<_> = order[..2]
                .iter()
                .map(|id| workspace.delete_section(*id).expect("it exists"))
                .collect();
            workspace.restore_section(deleted.remove(first));
            workspace.restore_section(deleted.remove(0));
            let restored: Vec<_> = workspace.sections().iter().map(|it| it.id).collect();
            assert_eq!(restored, order);
        }
    }

    #[test]
    fn a_mark_by_hand_returns_with_its_message() {
        let mut workspace = mock::workspace();
        workspace.enter(LAUNCH);
        workspace.post(LAUNCH, "Sudah saya baca");
        workspace.mark_unread(LAUNCH);
        let chat = workspace.conversation(LAUNCH).expect("it exists");
        let path = MessagePath {
            chat: LAUNCH,
            parent: None,
            id: chat.first_unread.expect("a mark"),
        };
        let deleted = workspace.delete_message(path).expect("an own message");
        assert!(!is_unread(&workspace, LAUNCH));
        assert!(workspace.restore_message(&deleted));
        workspace.leave(LAUNCH);
        assert!(is_unread(&workspace, LAUNCH));
    }

    #[test]
    fn the_mark_returns_to_the_first_message_in_any_order() {
        for oldest_first in [true, false] {
            let mut workspace = mock::workspace();
            workspace.enter(LAUNCH);
            let paths = ["Satu", "Dua"].map(|body| {
                workspace.post(LAUNCH, body);
                workspace.mark_unread(LAUNCH);
                let chat = workspace.conversation(LAUNCH).expect("it exists");
                MessagePath {
                    chat: LAUNCH,
                    parent: None,
                    id: chat.messages.last().expect("the new one").id,
                }
            });
            let first = paths[0].id;
            // Writing the second one ended the mark, so set it on the first.
            workspace
                .conversation_mut(LAUNCH)
                .expect("it exists")
                .first_unread = Some(first);
            let mut deleted = paths.map(|path| workspace.delete_message(path).expect("its own"));
            if !oldest_first {
                deleted.reverse();
            }
            for message in &deleted {
                assert!(workspace.restore_message(message));
            }
            let chat = workspace.conversation(LAUNCH).expect("it exists");
            assert_eq!(chat.first_unread, Some(first));
        }
    }

    #[test]
    fn a_section_whose_name_was_used_again_joins_the_new_one() {
        let mut workspace = mock::workspace();
        let old = workspace.create_section("Gudang").expect("free");
        workspace.move_to_section(LAUNCH, Some(old));
        let deleted = workspace.delete_section(old).expect("it exists");
        let new = workspace.create_section("gudang").expect("free again");
        workspace.restore_section(deleted);
        assert_eq!(workspace.sections().len(), 1);
        assert_eq!(shelf(&workspace, LAUNCH), Shelf::Section(new));
    }

    #[test]
    fn a_mark_by_hand_survives_leaving_once() {
        let mut workspace = mock::workspace();
        workspace.enter(LAUNCH);
        assert!(workspace.mark_unread(LAUNCH));
        assert!(!workspace.mark_unread(LAUNCH));
        workspace.leave(LAUNCH);
        assert!(is_unread(&workspace, LAUNCH));

        workspace.enter(LAUNCH);
        assert!(is_unread(&workspace, LAUNCH));
        workspace.leave(LAUNCH);
        assert!(!is_unread(&workspace, LAUNCH));
    }

    #[test]
    fn writing_ends_a_mark_by_hand() {
        let mut workspace = mock::workspace();
        workspace.enter(LAUNCH);
        workspace.mark_unread(LAUNCH);
        workspace.post(LAUNCH, "Sudah saya baca");
        workspace.leave(LAUNCH);
        assert!(!is_unread(&workspace, LAUNCH));
    }

    #[test]
    fn a_marked_conversation_is_announced_even_when_muted() {
        let mut workspace = mock::workspace();
        workspace.leave(LAUNCH);
        workspace.set_muted(LAUNCH, true);
        workspace.mark_unread(LAUNCH);
        let chat = workspace.conversation(LAUNCH).expect("it exists");
        assert!(chat.has_news());

        // Without the message there is nothing left to read.
        let id = chat.first_unread.expect("a mark");
        workspace.delete_message(MessagePath {
            chat: LAUNCH,
            parent: None,
            id,
        });
        let chat = workspace.conversation(LAUNCH).expect("it exists");
        assert!(!chat.has_news());
    }
}
