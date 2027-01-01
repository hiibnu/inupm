//! The part of a diff that is about teams, about messages that wait, and about
//! what a member sets up for themselves. Drafts are in `drafts.rs`, because
//! they go by the clock.

use std::collections::HashSet;

use inupm_protocol as wire;
use wire::{Capability, Command, RecordKey, SectionId, files::FilePurpose, limits};

use super::{convert, convert_own, diff::Diff, facts::Fact, order, uploads::Upload, write_own};
use crate::{ConversationId, MemberId, SavedView, Scheduled, Shelf, Team, ViewSetup, Workspace};

impl Diff<'_> {
    /// Only what the screen showed with its last step can be missing there.
    pub(super) fn own_things(&mut self, screen: &Workspace) {
        if screen.offers(Capability::Teams) {
            self.teams(screen);
        }
        if screen.offers(Capability::ScheduledMessages) {
            self.scheduled(screen);
        }
        if !screen.link.is_some_and(|it| it.has_own) {
            return;
        }
        if screen.offers(Capability::OwnSidebar) {
            let restored = self.new_sections(screen);
            self.choices(screen);
            self.placed_sections(screen, &restored);
            self.deleted_sections(screen);
            self.rows(screen);
        }
        if screen.offers(Capability::SavedViews) {
            self.saved_views(screen);
        }
        if screen.offers(Capability::Quiet) {
            self.levels(screen);
            self.keywords(screen);
            self.quiet(screen);
        }
    }

    // Teams

    fn teams(&mut self, screen: &Workspace) {
        for team in &screen.teams {
            let Some(id) = team.id.on_wire() else {
                continue;
            };
            let is_known = self.view.personal.teams.contains_key(&id);
            if team.is_deleted {
                if is_known {
                    self.push(Command::DeleteTeam { team: id });
                }
                continue;
            }
            if !is_known {
                self.new_team(team, id);
            }
            self.set_fact(Fact::Team {
                team: id,
                name: team.name.to_string(),
            });
            self.team_members(screen, team, id);
        }
    }

    fn new_team(&mut self, team: &Team, id: wire::TeamId) {
        let members = team.members.iter().filter_map(|it| it.on_wire());
        self.push(if self.bin.holds(RecordKey::Team { id }) {
            Command::RestoreTeam { team: id }
        } else {
            Command::CreateTeam(wire::NewTeam {
                id,
                name: team.name.to_string(),
                members: members.take(limits::TEAM).collect(),
            })
        });
    }

    /// Whoever left the workspace is not on the screen, but stays in the team.
    fn team_members(&mut self, screen: &Workspace, team: &Team, id: wire::TeamId) {
        let Some(known) = self.view.personal.teams.get(&id) else {
            return;
        };
        let known = known.members.clone();
        let came = team.members.iter().filter_map(|it| it.on_wire());
        let came: Vec<_> = came.filter(|it| !known.contains(it)).collect();
        let is_gone = |it: &wire::MemberId| {
            let it = MemberId::from(*it);
            screen.is_active(it) && !team.members.contains(&it)
        };
        let gone: Vec<_> = known.into_iter().filter(is_gone).collect();
        let came = came.into_iter().map(|it| (it, true));
        // First, because a team has only so much room.
        for (member, is_in) in gone.into_iter().map(|it| (it, false)).chain(came) {
            self.push(Command::SetTeamMember {
                team: id,
                member,
                is_in,
            });
        }
    }

    /// Before the meetings that take them.
    pub(super) fn rooms(&mut self, screen: &Workspace) {
        for room in &screen.rooms {
            let Some(id) = room.id.on_wire() else {
                continue;
            };
            let is_known = self.view.personal.rooms.contains_key(&id);
            if room.is_deleted {
                if is_known {
                    self.push(Command::DeleteRoom { room: id });
                }
                continue;
            }
            let name = room.name.to_string();
            if !is_known {
                self.push(if self.bin.holds(RecordKey::MeetingRoom { id }) {
                    Command::RestoreRoom { room: id }
                } else {
                    Command::CreateRoom {
                        id,
                        name: name.clone(),
                    }
                });
            }
            let known = self.view.personal.rooms.get(&id);
            if known.is_some_and(|it| it.name != name) {
                self.push(Command::RenameRoom { room: id, name });
            }
        }
    }

    // Messages that wait

    fn scheduled(&mut self, screen: &Workspace) {
        for shown in &screen.scheduled {
            let Some(message) = shown.id.on_wire() else {
                continue;
            };
            if !self.view.personal.scheduled.contains_key(&message) {
                if self.bin.holds(RecordKey::Scheduled { message }) {
                    self.push(Command::RestoreScheduled { message });
                } else {
                    self.schedule(shown, message, screen.utc_offset);
                }
            }
            let Some(known) = self.view.personal.scheduled.get(&message) else {
                continue;
            };
            let at = convert_own::other_time(known.at, shown.at, screen.utc_offset);
            // Trying again at the same time clears the problem as well.
            let at = at.or_else(|| {
                let is_cleared = known.problem.is_some() && shown.problem.is_none();
                is_cleared.then_some(known.at)
            });
            let is_same = *known.body == *shown.text;
            if !is_same {
                let body = shown.text.to_string();
                self.push(Command::EditScheduled { message, body });
            }
            if let Some(at) = at {
                self.push(Command::MoveScheduled { message, at });
            }
        }
        let there = screen.scheduled.iter().filter_map(|it| it.id.on_wire());
        let there: HashSet<_> = there.collect();
        let known = self.view.personal.scheduled.keys();
        let gone: Vec<_> = known.filter(|it| !there.contains(it)).copied().collect();
        for message in gone {
            self.push(Command::DeleteScheduled { message });
        }
    }

    fn schedule(&mut self, new: &Scheduled, id: wire::MessageId, utc_offset: i64) {
        let Some(conversation) = new.place.chat.on_wire() else {
            return;
        };
        let mut files = Vec::with_capacity(new.files.len());
        for file in &new.files {
            let Some(id) = file.id.on_wire() else {
                continue;
            };
            files.push(id);
            self.bin.put_file(convert::wire_file(file, id));
            if let Some(upload) = Upload::of(file, FilePurpose::Message) {
                self.files.insert(id, upload);
            }
        }
        let message = wire::NewMessage {
            thread: new.place.parent.and_then(crate::MessageId::on_wire),
            echo: new.echo.and_then(crate::MessageId::on_wire),
            files,
            ..wire::NewMessage::text(id, conversation, &*new.text)
        };
        let at = new.at.real(utc_offset);
        self.push(Command::Schedule(wire::NewScheduled { message, at }));
    }

    // The sidebar

    /// Also what returned, and other names. Tells which ones returned.
    fn new_sections(&mut self, screen: &Workspace) -> Vec<SectionId> {
        let mut returned = Vec::new();
        for shown in &screen.sections {
            let Some(id) = shown.id.on_wire() else {
                continue;
            };
            let own = self.view.section_id(id);
            if self.view.section(own).is_none() {
                if self.bin.holds(RecordKey::Section { id: own }) {
                    self.push(Command::RestoreSection { section: own });
                    returned.push(own);
                } else {
                    let name = shown.name.to_string();
                    self.push(Command::CreateSection { id, name });
                }
            }
            let own = self.view.section_id(id);
            let known = self.view.section(own);
            // One that joined another keeps the name of that one.
            if own == id && known.is_some_and(|it| *it.name != *shown.name) {
                let name = shown.name.to_string();
                self.push(Command::RenameSection { section: id, name });
            }
        }
        returned
    }

    fn choices(&mut self, screen: &Workspace) {
        for chat in &screen.conversations {
            let Some(id) = chat.id.on_wire() else {
                continue;
            };
            if !self.view.chats.contains_key(&chat.id) {
                continue;
            }
            let choice = self.view.personal.choices.get(&id);
            let (was_starred, before) = choice.map_or((false, None), |it| {
                (it.is_starred, self.known_section(it.section))
            });
            let section = chat.mine.section.and_then(crate::SectionId::on_wire);
            let section = self.known_section(section.map(|it| self.view.section_id(it)));
            // Taken off its section first, a star that goes would show it there.
            let is_gone = |id: SectionId| screen.section_ix(id.into()).is_none();
            let is_deleted = section.is_none() && before.is_some_and(is_gone);
            if section != before && !is_deleted {
                self.push(Command::PutInSection {
                    conversation: id,
                    section,
                });
            }
            if chat.mine.is_starred != was_starred {
                self.push(Command::SetStar {
                    conversation: id,
                    is_starred: chat.mine.is_starred,
                });
            }
        }
    }

    fn known_section(&self, id: Option<SectionId>) -> Option<SectionId> {
        id.filter(|it| self.view.section(*it).is_some())
    }

    /// What returned goes to where the server kept its place.
    fn placed_sections(&mut self, screen: &Workspace, returned: &[SectionId]) {
        let shown = screen.sections.iter().filter_map(|it| it.id.on_wire());
        let mut wanted: Vec<_> = shown.map(|it| self.view.section_id(it)).collect();
        let mut seen = HashSet::new();
        wanted.retain(|it| !returned.contains(it) && seen.insert(*it));
        let now = self.view.personal.sections.iter().map(|it| it.id);
        let now: Vec<_> = now.filter(|it| wanted.contains(it)).collect();
        wanted.retain(|it| now.contains(it));
        for ix in order::moves(&now, &wanted, |_| false) {
            self.push(Command::PlaceSection {
                section: wanted[ix],
                after: ix.checked_sub(1).map(|ix| wanted[ix]),
            });
        }
    }

    fn deleted_sections(&mut self, screen: &Workspace) {
        let shown = screen.sections.iter().filter_map(|it| it.id.on_wire());
        let shown: HashSet<_> = shown.map(|it| self.view.section_id(it)).collect();
        let known = self.view.personal.sections.iter().map(|it| it.id);
        let gone: Vec<_> = known.filter(|it| !shown.contains(it)).collect();
        for section in gone {
            self.push(Command::DeleteSection { section });
        }
    }

    /// Someone arranges one part of the sidebar at a time. The order between
    /// parts means nothing.
    fn rows(&mut self, screen: &Workspace) {
        let sections = screen.sections.iter().map(|it| Shelf::Section(it.id));
        let shelves = [Shelf::Starred, Shelf::Channels, Shelf::Chats];
        let shelves: Vec<_> = shelves.into_iter().chain(sections).collect();
        for shelf in &shelves {
            let shown = &screen.arrangement.rows;
            let known = write_own::rows_of(self.view, screen);
            if *shown == known {
                break;
            }
            let is_here = |id: &ConversationId| {
                let chat = screen.conversation(*id);
                self.view.chats.contains_key(id)
                    && chat.is_some_and(|chat| screen.shelf(chat) == *shelf)
            };
            let shown = shown.iter().filter(|it| is_here(it));
            let shown: Vec<_> = shown.copied().collect();
            if known.into_iter().filter(is_here).eq(shown.iter().copied()) {
                continue;
            }
            let rows = shown.iter().filter_map(|it| it.on_wire());
            let rows = rows.take(limits::ROWS).collect();
            self.push(Command::OrderRows { rows });
        }
        for shelf in shelves.into_iter().chain([Shelf::Projects]) {
            let Some(on_wire) = convert_own::wire_shelf(shelf) else {
                continue;
            };
            let on_wire = self.view.shelf_id(on_wire);
            let order = convert_own::wire_row_order(screen.row_order(shelf));
            let known = self.view.shelf_orders().find(|it| it.0 == on_wire);
            if known.map_or_default(|it| it.1) != order {
                self.push(Command::SortShelf {
                    shelf: on_wire,
                    order,
                });
            }
        }
    }

    // Being left alone

    fn levels(&mut self, screen: &Workspace) {
        for chat in &screen.conversations {
            let Some(id) = chat.id.on_wire() else {
                continue;
            };
            if !self.view.chats.contains_key(&chat.id) {
                continue;
            }
            let choice = self.view.personal.choices.get(&id);
            let to = convert_own::wire_attention(chat.attention);
            let until = chat.muted_until.filter(|it| *it > screen.now());
            let known = choice.map_or_default(|it| it.attention);
            let known_until = write_own::ahead(choice.and_then(|it| it.muted_until), screen);
            if (to, until) != (known, known_until) {
                self.push(Command::SetAttention {
                    conversation: id,
                    to,
                    muted_until: until.map(|it| it.real(screen.utc_offset)),
                });
            }
        }
    }

    /// Taken out first, because there is only so much room.
    fn keywords(&mut self, screen: &Workspace) {
        let shown = &screen.quiet.keywords;
        let settings = self.view.personal.settings.as_ref();
        let known = settings.map_or(&[][..], |it| &it.keywords);
        let is_same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let gone = known
            .iter()
            .filter(|it| !shown.iter().any(|word| is_same(word, it)));
        let gone: Vec<_> = gone.cloned().collect();
        let new = shown.iter().zip(0..);
        let new = new.filter(|(word, _)| !known.iter().any(|it| is_same(word, it)));
        let new: Vec<_> = new
            .map(|(word, place)| (word.to_string(), Some(place)))
            .collect();
        for word in gone {
            self.push(Command::RemoveKeyword { word });
        }
        for (word, place) in new {
            self.push(Command::AddKeyword { word, place });
        }
    }

    fn quiet(&mut self, screen: &Workspace) {
        let known = self.view.personal.settings.clone().unwrap_or_default();
        let hours = screen.quiet.hours;
        if hours != known.quiet_hours.and_then(convert_own::quiet_hours) {
            let hours = hours.and_then(convert_own::wire_quiet_hours);
            self.push(Command::SetQuietHours { hours });
        }
        let now = screen.now();
        let me = screen.member(screen.me);
        let until = me
            .and_then(|it| it.quiet_until)
            .filter(|until| *until > now);
        let skipped = screen.quiet.skipped.filter(|until| *until > now);
        let is_skipped =
            skipped.is_some() && skipped != write_own::ahead(known.skipped_until, screen);
        if until != write_own::ahead(known.quiet_until, screen) || is_skipped {
            let real = |at: crate::Moment| at.real(screen.utc_offset);
            self.push(Command::SetQuiet {
                until: until.map(real),
                skipped_until: skipped.filter(|_| is_skipped).map(real),
            });
        }
    }

    // Views

    fn saved_views(&mut self, screen: &Workspace) {
        for shown in &screen.setup.views.items {
            let Some(id) = shown.id.on_wire() else {
                continue;
            };
            let is_known = self.view.personal.views.contains_key(&id);
            if shown.is_gone {
                if is_known {
                    self.push(Command::DeleteView { view: id });
                }
                continue;
            }
            if !is_known {
                if self.bin.holds(RecordKey::SavedView { id }) {
                    self.push(Command::RestoreView { view: id });
                } else {
                    self.new_view(shown, id);
                }
            }
            let Some(known) = self.view.personal.views.get(&id) else {
                continue;
            };
            let is_same_name = *known.name == *shown.name;
            let is_same = same_setup(shown, &known.setup);
            // One that returned may have got a number by now.
            if !is_same_name && is_known {
                let name = shown.name.to_string();
                self.push(Command::RenameView { view: id, name });
            }
            if !is_same {
                let setup = shown.setup.to_line();
                self.push(Command::ChangeView { view: id, setup });
            }
        }
    }

    fn new_view(&mut self, shown: &SavedView, id: wire::ViewId) {
        if let Some(place) = convert_own::wire_view_place(shown.scope) {
            self.push(Command::SaveView(wire::SavedView {
                id,
                place,
                name: shown.name.to_string(),
                setup: shown.setup.to_line(),
            }));
        }
    }
}

/// One that a newer application wrote is shown in the standard way, which does
/// not mean that somebody wants it like that.
fn same_setup(shown: &SavedView, known: &str) -> bool {
    let known = ViewSetup::from_line(known);
    shown.setup == known.unwrap_or_else(|| ViewSetup::first(shown.scope))
}
