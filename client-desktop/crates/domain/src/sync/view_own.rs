//! What commands do in a view that are about teams, about rooms for meetings,
//! about messages that wait, and about what a member sets up for themselves. The rules are in
//! `backend/docs/ARCHITECTURE.md`, sections 56 and 58 to 61.

use std::{collections::HashMap, sync::Arc};

use inupm_protocol as wire;
use wire::{
    ChatChoice, Command, ConversationId, DraftPlace, Record, RecordKey, SectionId, Seq, Timestamp,
    limits,
};

use super::{bin::Bin, view::View};
use crate::setup::numbered_name;

/// Sections whose name was there already under another ID.
pub(super) type SectionAliases = HashMap<SectionId, SectionId>;

/// Whether a choice says nothing at all.
fn is_nothing(choice: &ChatChoice) -> bool {
    *choice == nothing(choice.conversation)
}

fn nothing(conversation: ConversationId) -> ChatChoice {
    ChatChoice {
        conversation,
        is_starred: false,
        section: None,
        attention: wire::Attention::All,
        muted_until: None,
    }
}

impl View {
    /// Tells whether the command is about any of this.
    pub(super) fn apply_own(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        self.apply_teams(command, bin)
            || self.apply_rooms(command, bin)
            || self.apply_later(command, made, bin)
            || self.apply_sidebar(command, bin)
            || self.apply_quiet(command)
            || self.apply_views(command, bin)
            || self.apply_drafts(command, made)
    }

    fn apply_teams(&mut self, command: &Command, bin: &Bin) -> bool {
        let teams = &mut self.personal.teams;
        match command {
            Command::CreateTeam(new) => {
                teams.entry(new.id).or_insert_with(|| wire::Team {
                    id: new.id,
                    name: new.name.clone(),
                    members: new.members.clone(),
                });
            }
            Command::RenameTeam {
                team,
                name,
                only_if,
            } => {
                let is_meant =
                    |it: &&mut wire::Team| only_if.as_ref().is_none_or(|is| *is == it.name);
                if let Some(team) = teams.get_mut(team).filter(is_meant) {
                    team.name.clone_from(name);
                }
            }
            Command::SetTeamMember {
                team,
                member,
                is_in,
            } => {
                if let Some(team) = teams.get_mut(team) {
                    let is_there = team.members.contains(member);
                    if *is_in && !is_there {
                        team.members.push(*member);
                    } else if !is_in {
                        team.members.retain(|it| it != member);
                    }
                }
            }
            Command::DeleteTeam { team } => _ = teams.remove(team),
            Command::RestoreTeam { team } => {
                if let Some(Record::Team(it)) = bin.get(RecordKey::Team { id: *team }) {
                    teams.entry(*team).or_insert_with(|| it.clone());
                }
            }
            _ => return false,
        }
        true
    }

    fn apply_rooms(&mut self, command: &Command, bin: &Bin) -> bool {
        let rooms = &mut self.personal.rooms;
        match command {
            Command::CreateRoom { id, name } => {
                rooms.entry(*id).or_insert_with(|| wire::MeetingRoom {
                    id: *id,
                    name: name.clone(),
                    taken: Vec::new(),
                });
            }
            Command::RenameRoom { room, name } => {
                if let Some(room) = rooms.get_mut(room) {
                    room.name.clone_from(name);
                }
            }
            Command::DeleteRoom { room } => _ = rooms.remove(room),
            Command::RestoreRoom { room } => {
                let key = RecordKey::MeetingRoom { id: *room };
                if let Some(Record::MeetingRoom(it)) = bin.get(key) {
                    rooms.entry(*room).or_insert_with(|| it.clone());
                }
            }
            _ => return false,
        }
        true
    }

    // Messages that wait

    fn apply_later(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        match command {
            Command::Schedule(new) => self.schedule(new, bin),
            Command::EditScheduled { message, body } => {
                if let Some(waiting) = self.personal.scheduled.get_mut(message) {
                    waiting.body.clone_from(body);
                }
            }
            Command::MoveScheduled { message, at } => {
                if let Some(waiting) = self.personal.scheduled.get_mut(message) {
                    (waiting.at, waiting.problem) = (*at, None);
                }
            }
            Command::SendScheduled { message } => self.send_scheduled(*message, made, bin),
            Command::DeleteScheduled { message } => _ = self.personal.scheduled.remove(message),
            Command::RestoreScheduled { message } => {
                let is_sent = self.line((*message).into()).is_some();
                let key = RecordKey::Scheduled { message: *message };
                if let Some(Record::Scheduled(it)) = bin.get(key).filter(|_| !is_sent) {
                    let waiting = self.personal.scheduled.entry(*message);
                    waiting.or_insert_with(|| it.clone());
                }
            }
            _ => return false,
        }
        true
    }

    fn schedule(&mut self, new: &wire::NewScheduled, bin: &Bin) {
        let message = &new.message;
        // It may have been sent before the answer came.
        if self.line(message.id.into()).is_some() {
            return;
        }
        let files = message.files.iter().filter_map(|id| bin.file(*id));
        let waiting = wire::Scheduled {
            message: message.id,
            conversation: self.chat_id(message.conversation),
            thread: message.thread,
            echo: message.echo,
            body: message.body.clone(),
            files: files.cloned().collect(),
            shares: message.shares,
            at: new.at,
            problem: None,
        };
        let scheduled = &mut self.personal.scheduled;
        scheduled.entry(message.id).or_insert(waiting);
    }

    /// Shows it like any other message that is on its way.
    fn send_scheduled(&mut self, id: wire::MessageId, made: Timestamp, bin: &Bin) {
        let Some(waiting) = self.personal.scheduled.remove(&id) else {
            return;
        };
        let message = wire::NewMessage {
            thread: waiting.thread,
            echo: waiting.echo,
            shares: waiting.shares,
            ..wire::NewMessage::text(id, waiting.conversation, waiting.body)
        };
        self.apply_talk(&Command::SendMessage(message), made, bin);
        // They are on the server already.
        if let Some(line) = self.line_mut(id) {
            Arc::make_mut(&mut line.record).files = waiting.files;
        }
    }

    /// The conversation that a name means by now.
    pub(super) fn chat_id(&self, id: ConversationId) -> ConversationId {
        self.aliases.get(&id).copied().unwrap_or(id)
    }

    // The sidebar

    fn apply_sidebar(&mut self, command: &Command, bin: &Bin) -> bool {
        match command {
            Command::SetStar {
                conversation,
                is_starred,
            } => self.choose(*conversation, |it| it.is_starred = *is_starred),
            Command::PutInSection {
                conversation,
                section,
            } => {
                let section = section.map(|it| self.section_id(it));
                if section.is_none_or(|it| self.section(it).is_some()) {
                    self.choose(*conversation, |it| it.section = section);
                }
            }
            Command::SetAttention {
                conversation,
                to,
                muted_until,
            } => self.choose(*conversation, |it| {
                (it.attention, it.muted_until) = (*to, *muted_until);
            }),
            Command::CreateSection { id, name } => self.create_section(*id, name),
            Command::RenameSection { section, name } => {
                let id = self.section_id(*section);
                let mut sections = self.personal.sections.iter_mut();
                if let Some(section) = sections.find(|it| it.id == id) {
                    section.name.clone_from(name);
                }
            }
            Command::PlaceSection { section, after } => {
                self.place_section(*section, *after);
            }
            Command::DeleteSection { section } => {
                let id = self.section_id(*section);
                self.personal.sections.retain(|it| it.id != id);
                for choice in self.personal.choices.values_mut() {
                    choice.section.take_if(|it| *it == id);
                }
                self.personal.choices.retain(|_, it| !is_nothing(it));
            }
            Command::RestoreSection { section } => self.restore_section(*section, bin),
            Command::OrderRows { rows } => {
                let rows: Vec<_> = rows.iter().map(|it| self.chat_id(*it)).collect();
                let settings = self.personal.settings.get_or_insert_default();
                wire::arrange_rows(&mut settings.rows, &rows);
                let extra = settings.rows.len().saturating_sub(limits::ROWS);
                settings.rows.drain(..extra);
            }
            Command::SortShelf { shelf, order } => {
                let on = self.shelf_id(*shelf);
                let orders = self.shelf_orders().filter(|it| it.0 != on);
                let orders = orders.map(|(shelf, order)| wire::ShelfOrder { shelf, order });
                let orders = orders.collect();
                let settings = self.personal.settings.get_or_insert_default();
                settings.orders = orders;
                if *order != wire::RowOrder::Manual {
                    let order = *order;
                    settings.orders.push(wire::ShelfOrder { shelf: on, order });
                }
            }
            Command::TakeOver(kept) => self.take_over(kept),
            _ => return false,
        }
        true
    }

    /// One that says nothing any more is no choice.
    fn choose(&mut self, id: ConversationId, change: impl FnOnce(&mut ChatChoice)) {
        let id = self.chat_id(id);
        if !self.chats.contains_key(&id.into()) {
            return;
        }
        let choices = &mut self.personal.choices;
        let choice = choices.entry(id).or_insert_with(|| nothing(id));
        change(choice);
        if is_nothing(choice) {
            choices.remove(&id);
        }
    }

    /// The ID that a section has on the server.
    pub(super) fn section_id(&self, id: SectionId) -> SectionId {
        let mut id = id;
        for _ in 0..=self.section_aliases.len() {
            match self.section_aliases.get(&id) {
                Some(other) if *other != id => id = *other,
                _ => break,
            }
        }
        id
    }

    pub(super) fn shelf_id(&self, id: wire::Shelf) -> wire::Shelf {
        match id {
            wire::Shelf::Section { id } => wire::Shelf::Section {
                id: self.section_id(id),
            },
            other => other,
        }
    }

    /// The parts of the sidebar with an order of their own.
    pub(super) fn shelf_orders(&self) -> impl Iterator<Item = (wire::Shelf, wire::RowOrder)> {
        let orders = self.personal.settings.iter().flat_map(|it| &it.orders);
        orders.map(|it| (self.shelf_id(it.shelf), it.order))
    }

    pub(super) fn section(&self, id: SectionId) -> Option<&wire::Section> {
        self.personal.sections.iter().find(|it| it.id == id)
    }

    fn section_called(&self, name: &str) -> Option<SectionId> {
        let name = name.to_lowercase();
        let mut sections = self.personal.sections.iter();
        let same = sections.find(|it| it.name.to_lowercase() == name)?;
        Some(same.id)
    }

    fn create_section(&mut self, id: SectionId, name: &str) {
        let own = self.section_id(id);
        let known = self.section(own).map(|it| it.id);
        if let Some(there) = known.or_else(|| self.section_called(name)) {
            if there != id {
                self.section_aliases.insert(id, there);
            }
            return;
        }
        // What it became before is gone, so it stands for itself from now on.
        self.section_aliases.remove(&id);
        let last = self.personal.sections.last();
        // Only for its place next to one that returns. The server gives another.
        let rank = wire::Rank(last.map_or(0, |it| it.rank.0));
        self.personal.sections.push(wire::Section {
            id,
            name: name.to_owned(),
            rank,
        });
    }

    fn place_section(&mut self, id: SectionId, after: Option<SectionId>) {
        let (id, after) = (self.section_id(id), after.map(|it| self.section_id(it)));
        let sections = &mut self.personal.sections;
        let place = |all: &[wire::Section], id| all.iter().position(|it| it.id == id);
        let is_known = after.is_none_or(|it| place(sections, it).is_some());
        let Some(from) = place(sections, id).filter(|_| is_known && after != Some(id)) else {
            return;
        };
        let section = sections.remove(from);
        let to = after
            .and_then(|it| place(sections, it))
            .map_or(0, |ix| ix + 1);
        sections.insert(to, section);
    }

    fn restore_section(&mut self, id: SectionId, bin: &Bin) {
        let own = self.section_id(id);
        let Some(Record::Section(gone)) = bin.get(RecordKey::Section { id: own }) else {
            return;
        };
        if self.section(own).is_some() {
            return;
        }
        if let Some(there) = self.section_called(&gone.name) {
            self.section_aliases.insert(own, there);
            return;
        }
        let sections = &mut self.personal.sections;
        let ix = sections.iter().position(|it| it.rank > gone.rank);
        sections.insert(ix.unwrap_or(sections.len()), gone.clone());
    }

    // Being left alone

    fn apply_quiet(&mut self, command: &Command) -> bool {
        let settings = &mut self.personal.settings;
        match command {
            Command::AddKeyword { word, place } => {
                let words = &mut settings.get_or_insert_default().keywords;
                let is_same = |it: &String| it.to_lowercase() == word.to_lowercase();
                if !words.iter().any(is_same) && words.len() < limits::KEYWORDS {
                    let place = place.and_then(|it| usize::try_from(it).ok());
                    let ix = place.unwrap_or(words.len()).min(words.len());
                    words.insert(ix, word.clone());
                }
            }
            Command::RemoveKeyword { word } => {
                if let Some(settings) = settings {
                    let is_same = |it: &String| it.to_lowercase() == word.to_lowercase();
                    settings.keywords.retain(|it| !is_same(it));
                }
            }
            Command::SetQuiet {
                until,
                skipped_until,
            } => {
                let settings = settings.get_or_insert_default();
                settings.quiet_until = *until;
                settings.skipped_until = skipped_until.or(settings.skipped_until);
            }
            Command::SetQuietHours { hours } => {
                let settings = settings.get_or_insert_default();
                (settings.quiet_hours, settings.skipped_until) = (*hours, None);
            }
            _ => return false,
        }
        true
    }

    // Views

    fn apply_views(&mut self, command: &Command, bin: &Bin) -> bool {
        match command {
            Command::SaveView(new) => {
                if !self.personal.views.contains_key(&new.id) {
                    self.put_view(new.clone());
                }
            }
            Command::RenameView { view, name } => {
                if let Some(mut view) = self.personal.views.remove(view) {
                    view.name.clone_from(name);
                    self.put_view(view);
                }
            }
            Command::ChangeView { view, setup } => {
                if let Some(view) = self.personal.views.get_mut(view) {
                    view.setup.clone_from(setup);
                }
            }
            Command::DeleteView { view } => _ = self.personal.views.remove(view),
            Command::RestoreView { view } => {
                let gone = bin.get(RecordKey::SavedView { id: *view });
                if let Some(Record::SavedView(gone)) = gone
                    && !self.personal.views.contains_key(view)
                {
                    self.put_view(gone.clone());
                }
            }
            _ => return false,
        }
        true
    }

    /// Its name gets a number if another view of the page has it.
    fn put_view(&mut self, mut view: wire::SavedView) {
        if let wire::ViewPlace::Channel { id } = &mut view.place {
            *id = self.chat_id(*id);
        }
        let others = self.personal.views.values();
        let others = others.filter(|it| it.place == view.place);
        let others: Vec<_> = others.map(|it| it.name.clone()).collect();
        if let Some(name) = numbered_name(&view.name, limits::VIEW_NAME, &others) {
            view.name = name.to_string();
        }
        self.personal.views.insert(view.id, view);
    }

    /// Adds only what is missing.
    fn take_over(&mut self, kept: &wire::Kept) {
        for section in &kept.sections {
            self.create_section(section.id, &section.name);
        }
        for choice in &kept.choices {
            let id = self.chat_id(choice.conversation);
            let is_there = self.personal.choices.contains_key(&id);
            let section = choice.section.map(|it| self.section_id(it));
            let section = section.filter(|it| self.section(*it).is_some());
            if !is_there {
                self.choose(id, |it| {
                    *it = ChatChoice {
                        conversation: id,
                        section,
                        ..*choice
                    };
                });
            }
        }
        for view in &kept.views {
            let mut known = self.personal.views.values();
            let is_same = known.any(|it| {
                it.id == view.id
                    || (&it.place, &it.name, &it.setup) == (&view.place, &view.name, &view.setup)
            });
            if !is_same {
                self.put_view(view.clone());
            }
        }
        if kept.settings == wire::Settings::default() {
            return;
        }
        let rows = kept.settings.rows.iter().map(|it| self.chat_id(*it));
        let rows: Vec<_> = rows.collect();
        let orders = kept.settings.orders.iter().map(|it| wire::ShelfOrder {
            shelf: self.shelf_id(it.shelf),
            order: it.order,
        });
        let orders: Vec<_> = orders.collect();
        let settings = self.personal.settings.get_or_insert_default();
        if settings.rows.is_empty() {
            settings.rows = rows;
        }
        if settings.orders.is_empty() {
            settings.orders = orders;
        }
        for word in &kept.settings.keywords {
            let is_same = |it: &String| it.to_lowercase() == word.to_lowercase();
            if settings.keywords.len() < limits::KEYWORDS && !settings.keywords.iter().any(is_same)
            {
                settings.keywords.push(word.clone());
            }
        }
        if settings.quiet_hours.is_none() {
            settings.quiet_hours = kept.settings.quiet_hours;
            settings.skipped_until = settings.skipped_until.or(kept.settings.skipped_until);
        }
    }

    // Drafts

    /// The words of this device stand there until the server says which ones
    /// won.
    fn apply_drafts(&mut self, command: &Command, made: Timestamp) -> bool {
        match command {
            Command::SetDraft {
                place,
                text,
                written_at,
                over,
            } => self.set_draft(*place, text, (*written_at).min(made), *over),
            Command::DropWords { place, version } => {
                if let Some(draft) = self.personal.drafts.get_mut(place) {
                    draft.others.retain(|it| it.version != *version);
                }
                self.drop_empty(*place);
            }
            _ => return false,
        }
        true
    }

    fn set_draft(&mut self, place: DraftPlace, text: &str, at: Timestamp, over: Option<Seq>) {
        let conversation = match place {
            DraftPlace::Thread { id } => self.line(id.into()).map(|it| it.record.conversation),
            _ => None,
        };
        let drafts = &mut self.personal.drafts;
        if let Some(draft) = drafts.get_mut(&place) {
            // They lost before, so clearing them leaves the ones that won.
            let is_other = |it: &wire::OtherWords| Some(it.version) == over;
            let was_other = draft.others.iter().any(is_other);
            draft.others.retain(|it| !is_other(it));
            if !text.is_empty() || !was_other {
                text.clone_into(&mut draft.text);
                draft.written_at = at;
            }
        } else if !text.is_empty() {
            let draft = wire::Draft {
                place,
                conversation,
                version: Seq(0),
                text: text.to_owned(),
                written_at: at,
                others: Vec::new(),
            };
            drafts.insert(place, draft);
        }
        self.drop_empty(place);
    }

    fn drop_empty(&mut self, place: DraftPlace) {
        let drafts = &mut self.personal.drafts;
        let is_empty = |it: &wire::Draft| it.text.is_empty() && it.others.is_empty();
        if drafts.get(&place).is_some_and(is_empty) {
            drafts.remove(&place);
        }
    }
}
