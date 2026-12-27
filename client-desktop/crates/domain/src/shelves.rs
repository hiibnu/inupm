//! The order of the rows in the sidebar, and which of its parts are folded.

use crate::codec::stored;
use std::cmp::Reverse;

use crate::{Conversation, ConversationId, SectionId, Shelf, Workspace};

/// What the rows of one part of the sidebar are sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowOrder {
    /// The order the member gave them.
    #[default]
    Manual,
    /// Where someone wrote last comes first.
    Recent,
    Name,
}

impl RowOrder {
    pub const ALL: [Self; 3] = [Self::Manual, Self::Recent, Self::Name];
}

/// Where a row goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowSpot {
    Before(ConversationId),
    After(ConversationId),
    /// Wherever its new part puts it: at the end, or where its order says.
    Anywhere,
}

/// How the current member arranged the sidebar.
#[derive(Clone, Debug, Default)]
pub(crate) struct Arrangement {
    /// Every conversation once. Only the order within one part matters.
    pub rows: Vec<ConversationId>,
    pub folded: Vec<Shelf>,
    /// Parts with another order than their own.
    pub orders: Vec<(Shelf, RowOrder)>,
    is_unread_only: bool,
}

impl Arrangement {
    pub fn of(conversations: &[Conversation]) -> Self {
        Self {
            rows: conversations.iter().map(|chat| chat.id).collect(),
            ..Self::default()
        }
    }

    /// A new channel comes below the others, and a new chat above them.
    pub fn add(&mut self, id: ConversationId, is_channel: bool) {
        let ix = if is_channel { self.rows.len() } else { 0 };
        self.rows.insert(ix, id);
    }

    pub fn remove(&mut self, id: ConversationId) {
        self.rows.retain(|row| *row != id);
    }

    /// The row stays where it is.
    pub fn rename(&mut self, from: ConversationId, to: ConversationId) {
        for row in self.rows.iter_mut().filter(|row| **row == from) {
            *row = to;
        }
    }

    fn place_of(&self, id: ConversationId) -> usize {
        let place = self.rows.iter().position(|row| *row == id);
        place.unwrap_or(self.rows.len())
    }
}

impl Workspace {
    /// Whether the sidebar shows only what has something unread.
    pub fn is_unread_only(&self) -> bool {
        self.arrangement.is_unread_only
    }

    pub fn set_unread_only(&mut self, is_unread_only: bool) -> bool {
        let known = &mut self.arrangement.is_unread_only;
        std::mem::replace(known, is_unread_only) != is_unread_only
    }

    pub fn is_folded(&self, group: Shelf) -> bool {
        self.arrangement.folded.contains(&group)
    }

    pub fn set_folded(&mut self, group: Shelf, is_folded: bool) -> bool {
        if self.is_folded(group) == is_folded {
            return false;
        }
        let folded = &mut self.arrangement.folded;
        if is_folded {
            folded.push(group);
        } else {
            folded.retain(|other| *other != group);
        }
        true
    }

    pub fn row_order(&self, group: Shelf) -> RowOrder {
        let mut orders = self.arrangement.orders.iter();
        let order = orders.find(|(other, _)| *other == group);
        order.map_or_default(|(_, order)| *order)
    }

    pub fn set_row_order(&mut self, group: Shelf, order: RowOrder) -> bool {
        if self.row_order(group) == order {
            return false;
        }
        let orders = &mut self.arrangement.orders;
        orders.retain(|(other, _)| *other != group);
        orders.push((group, order));
        true
    }

    /// Puts the rows of one part into its order.
    pub fn sort_rows(&self, group: Shelf, rows: &mut [&Conversation]) {
        match self.row_order(group) {
            RowOrder::Manual => rows.sort_by_key(|chat| self.arrangement.place_of(chat.id)),
            RowOrder::Recent => {
                rows.sort_by_key(|chat| Reverse(chat.messages.last().map(|it| (it.at, it.id))));
            }
            RowOrder::Name => rows.sort_by_cached_key(|chat| chat.name.to_lowercase()),
        }
    }

    /// Moves a conversation to a part of the sidebar and gives it a place
    /// there. Giving one a place among others that are sorted turns what they
    /// show into an order of their own. A channel never stands among the chats.
    pub fn place_row(&mut self, id: ConversationId, group: Shelf, spot: RowSpot) -> bool {
        let Some(chat) = self.conversation(id).filter(|it| self.can_arrange(it)) else {
            return false;
        };
        let was_there = self.shelf(chat) == group;
        let is_known = match group {
            Shelf::Starred => true,
            Shelf::Section(section) => self.section_ix(section).is_some(),
            Shelf::Channels => chat.is_channel(),
            Shelf::Projects => false,
            Shelf::Chats => !chat.is_channel(),
        };
        if !is_known {
            return false;
        }
        if !was_there {
            match group {
                Shelf::Starred => self.set_starred(id, true),
                Shelf::Section(section) => self.move_to_section(id, Some(section)),
                _ => self.move_to_section(id, None),
            };
        }
        let is_moved = match spot {
            RowSpot::Before(other) | RowSpot::After(other) if other == id => false,
            RowSpot::Anywhere => false,
            // It just came, so its new part says where.
            _ if !was_there && self.row_order(group) != RowOrder::Manual => false,
            RowSpot::Before(other) => self.move_row(id, group, other, 0),
            RowSpot::After(other) => self.move_row(id, group, other, 1),
        };
        is_moved || !was_there
    }

    fn move_row(
        &mut self,
        id: ConversationId,
        group: Shelf,
        other: ConversationId,
        after: usize,
    ) -> bool {
        let before = self.rows_of(group);
        let mut rows = before.clone();
        rows.retain(|row| *row != id);
        let Some(ix) = rows.iter().position(|row| *row == other) else {
            return false;
        };
        rows.insert(ix + after, id);
        if rows == before {
            return false;
        }
        self.set_row_order(group, RowOrder::Manual);
        self.arrangement.rows.retain(|row| !rows.contains(row));
        self.arrangement.rows.extend(rows);
        true
    }

    /// Every conversation in one part, in its order.
    fn rows_of(&self, group: Shelf) -> Vec<ConversationId> {
        let chats = self.conversations.iter();
        let mut chats: Vec<_> = chats.filter(|chat| self.shelf(chat) == group).collect();
        self.sort_rows(group, &mut chats);
        chats.into_iter().map(|chat| chat.id).collect()
    }

    /// Puts a section before another one, or below all of them.
    pub fn place_section(&mut self, id: SectionId, before: Option<SectionId>) -> bool {
        let Some(from) = self.section_ix(id).filter(|_| before != Some(id)) else {
            return false;
        };
        let mut ranks: Vec<_> = self.sections.iter().map(|section| section.rank).collect();
        ranks.sort_unstable();
        let section = self.sections.remove(from);
        let to = before.and_then(|before| self.section_ix(before));
        let to = to.unwrap_or(self.sections.len());
        self.sections.insert(to, section);
        for (section, rank) in self.sections.iter_mut().zip(ranks) {
            section.rank = rank;
        }
        from != to
    }
}

stored! {
    struct Arrangement { rows, folded, orders, is_unread_only }
}

stored! {
    enum RowOrder { Manual, Recent, Name }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChannelDraft, MemberId, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const OPERATIONS: ConversationId = ConversationId(2);
    const DESIGN: ConversationId = ConversationId(3);
    const FINANCE: ConversationId = ConversationId(4);
    const RANI: ConversationId = ConversationId(102);

    fn first(data: &Workspace, group: Shelf, count: usize) -> Vec<ConversationId> {
        let mut rows = data.rows_of(group);
        rows.truncate(count);
        rows
    }

    #[test]
    fn a_row_moves_within_its_part() {
        let mut data = mock::workspace();
        let channels = Shelf::Channels;
        assert_eq!(first(&data, channels, 3), [LAUNCH, OPERATIONS, DESIGN]);
        assert!(data.place_row(DESIGN, channels, RowSpot::Before(LAUNCH)));
        assert_eq!(first(&data, channels, 3), [DESIGN, LAUNCH, OPERATIONS]);
        assert!(!data.place_row(DESIGN, channels, RowSpot::Before(LAUNCH)));
        assert!(data.place_row(DESIGN, channels, RowSpot::After(OPERATIONS)));
        assert_eq!(first(&data, channels, 3), [LAUNCH, OPERATIONS, DESIGN]);
        assert!(!data.place_row(DESIGN, channels, RowSpot::After(DESIGN)));
        assert!(!data.place_row(DESIGN, Shelf::Chats, RowSpot::Anywhere));
    }

    #[test]
    fn a_row_moves_into_a_section_and_back() {
        let mut data = mock::workspace();
        let group = Shelf::Section(data.create_section("Penting").expect("free"));
        assert!(data.place_row(LAUNCH, group, RowSpot::Anywhere));
        assert!(data.place_row(RANI, group, RowSpot::Before(LAUNCH)));
        assert_eq!(first(&data, group, 9), [RANI, LAUNCH]);
        assert!(data.place_row(LAUNCH, Shelf::Starred, RowSpot::Anywhere));
        assert_eq!(first(&data, group, 9), [RANI]);
        assert!(data.place_row(LAUNCH, Shelf::Channels, RowSpot::After(OPERATIONS)));
        assert_eq!(first(&data, Shelf::Channels, 2), [OPERATIONS, LAUNCH]);
    }

    #[test]
    fn sorted_rows_become_an_own_order_once_someone_moves_one() {
        let mut data = mock::workspace();
        let channels = Shelf::Channels;
        assert!(data.set_row_order(channels, RowOrder::Name));
        let by_name = data.rows_of(channels);
        let names = by_name.iter().filter_map(|id| data.conversation(*id));
        assert!(names.map(|chat| &chat.name).is_sorted());
        let is_mine = |id: &&ConversationId| {
            let chat = data.conversation(**id);
            chat.is_some_and(|chat| data.can_arrange(chat))
        };
        let last = *by_name.iter().rfind(is_mine).expect("channels");
        assert!(data.place_row(last, channels, RowSpot::Before(by_name[0])));
        assert_eq!(data.row_order(channels), RowOrder::Manual);
        let rows = data.rows_of(channels);
        assert_eq!((rows[0], &rows[1..3]), (last, &by_name[..2]));
    }

    #[test]
    fn the_latest_message_leads_where_time_decides() {
        let mut data = mock::workspace();
        data.set_row_order(Shelf::Channels, RowOrder::Recent);
        data.post(FINANCE, "Halo").expect("sent");
        assert_eq!(first(&data, Shelf::Channels, 1), [FINANCE]);
        // Whoever comes in is sorted, too.
        data.place_row(DESIGN, Shelf::Starred, RowSpot::Anywhere);
        data.place_row(DESIGN, Shelf::Channels, RowSpot::Before(FINANCE));
        assert_eq!(data.row_order(Shelf::Channels), RowOrder::Recent);
        assert_eq!(first(&data, Shelf::Channels, 1), [FINANCE]);
    }

    #[test]
    fn new_conversations_find_their_place() {
        let mut data = mock::workspace();
        let draft = ChannelDraft {
            name: "baru".into(),
            ..ChannelDraft::default()
        };
        let channel = data.create_channel(&draft).expect("free");
        let chat = data.start_chat(&[MemberId(9)]).expect("a chat");
        assert_eq!(data.rows_of(Shelf::Channels).last(), Some(&channel));
        assert_eq!(first(&data, Shelf::Chats, 1), [chat]);
    }

    #[test]
    fn sections_move_anywhere_and_return_there() {
        let mut data = mock::workspace();
        let ids = ["a", "b", "c"].map(|name| data.create_section(name).expect("free"));
        let order = |data: &Workspace| -> Vec<_> {
            data.sections().iter().map(|section| section.id).collect()
        };
        assert!(data.place_section(ids[2], Some(ids[0])));
        assert_eq!(order(&data), [ids[2], ids[0], ids[1]]);
        assert!(!data.place_section(ids[2], Some(ids[0])));
        let deleted = data.delete_section(ids[0]).expect("it exists");
        data.restore_section(deleted);
        assert_eq!(order(&data), [ids[2], ids[0], ids[1]]);
        assert!(data.place_section(ids[2], None));
        assert_eq!(order(&data), ids);
    }

    #[test]
    fn folds_are_remembered() {
        let mut data = mock::workspace();
        assert!(data.set_folded(Shelf::Chats, true));
        assert!(!data.set_folded(Shelf::Chats, true));
        assert!(data.is_folded(Shelf::Chats) && !data.is_folded(Shelf::Channels));
        assert!(data.set_folded(Shelf::Chats, false));
        assert!(!data.is_folded(Shelf::Chats));
    }
}
