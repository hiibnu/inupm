//! Sections 56 and 58 to 61: teams, messages that wait, and what a member sets
//! up for themselves. Written from the contract alone.

use inupm_protocol::{
    ChatChoice, Draft, DraftPlace, OtherWords, ReplacedSection, ReplyPlace, SavedView, Scheduled,
    Section, SectionId, SendProblem, Settings, ShelfOrder, Team, TeamId, ViewId, ViewPlace,
};

use super::{
    work::{TAKEN, goes},
    *,
};
use crate::numbered_name;

const FULL: RefusalReason = RefusalReason::Full;

#[derive(Clone, Debug)]
pub(super) struct Owned<T> {
    pub of: MemberId,
    pub it: T,
    pub is_deleted: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Own {
    pub is_on: bool,
    teams: BTreeMap<TeamId, Kept<Team>>,
    /// A deleted section stays in them, and is left out of the record.
    pub choices: BTreeMap<(MemberId, ConversationId), ChatChoice>,
    pub settings: BTreeMap<MemberId, Settings>,
    sections: BTreeMap<SectionId, Owned<Section>>,
    pub views: BTreeMap<ViewId, Owned<SavedView>>,
    drafts: BTreeMap<(MemberId, DraftPlace), Draft>,
    scheduled: BTreeMap<MessageId, Owned<Scheduled>>,
    replaced: Vec<(CommandId, ReplacedSection)>,
}

impl Own {
    pub fn replaced_in(&self, batch: CommandId) -> Vec<ReplacedSection> {
        let all = self.replaced.iter().filter(|it| it.0 == batch);
        all.map(|it| it.1).collect()
    }
}

impl Server {
    /// One that knows everything of step 5 that this application does so far.
    pub fn with_own() -> Self {
        let mut server = Self::with_talk();
        server.capabilities.extend(OFFERED);
        server.data.own.is_on = true;
        server
    }

    /// The server gets a new version while everyone goes on.
    pub fn learn_own(&mut self) {
        self.capabilities.extend(OFFERED);
        self.data.own.is_on = true;
        self.epoch = Epoch::from_bytes([2; 16]);
    }

    /// What the worker does with everything that is due.
    pub fn work_off(&mut self) {
        let now = real_time();
        let waiting = self.data.own.scheduled.values();
        let due = waiting.filter(|it| !it.is_deleted && it.it.problem.is_none());
        let due = due.filter(|it| it.it.at <= now);
        let mut due: Vec<_> = due.map(|it| (it.it.at, it.it.message, it.of)).collect();
        due.sort_unstable();
        if due.is_empty() {
            return;
        }
        self.data.seq += 1;
        for (_, id, author) in due {
            let mut data = self.data.clone();
            if data.send_waiting(author, id).is_ok() {
                self.data = data;
                continue;
            }
            let chat = self.data.own.scheduled[&id].it.conversation;
            let is_seen = self.data.sees(author, Scope::Conversation { id: chat });
            let waiting = self.data.own.scheduled.get_mut(&id).expect("it");
            let is_there = waiting.it.thread.is_none_or(|root| {
                let root = self.data.messages.get(&root);
                root.is_some_and(|it| !it.is_deleted)
            });
            waiting.it.problem = Some(if is_seen && is_there {
                SendProblem::Closed
            } else {
                SendProblem::Gone
            });
            self.data.note_scheduled(author, id);
        }
    }

    pub fn drafts(&self, of: u64) -> Vec<&Draft> {
        let of = member(of);
        let all = self.data.own.drafts.iter().filter(|it| it.0.0 == of);
        all.map(|it| it.1).collect()
    }
}

const OFFERED: [Capability; 6] = [
    // Taking over waits for it.
    Capability::Quiet,
    Capability::ScheduledMessages,
    Capability::Teams,
    Capability::OwnSidebar,
    Capability::SavedViews,
    Capability::SharedDrafts,
];

pub(super) fn is_nothing(choice: &ChatChoice) -> bool {
    !choice.is_starred
        && choice.section.is_none()
        && choice.attention == wire::Attention::All
        && choice.muted_until.is_none()
}

impl Data {
    // Reading

    pub(super) fn own_record(&self, me: MemberId, key: RecordKey) -> Option<Record> {
        let own = &self.own;
        Some(match key {
            RecordKey::Team { id } => {
                let team = own.teams.get(&id).filter(|it| !it.is_deleted)?;
                Record::Team(team.it.clone())
            }
            RecordKey::ChatChoice { conversation } => {
                let mut choice = *own.choices.get(&(me, conversation))?;
                let is_living = |id: &SectionId| !own.sections[id].is_deleted;
                choice.section = choice.section.filter(is_living);
                Record::ChatChoice(Some(choice).filter(|it| !is_nothing(it))?)
            }
            RecordKey::Settings => Record::Settings(own.settings.get(&me)?.clone()),
            RecordKey::Section { id } => {
                let row = own.sections.get(&id)?;
                Record::Section((row.of == me && !row.is_deleted).then(|| row.it.clone())?)
            }
            RecordKey::SavedView { id } => {
                let row = own.views.get(&id)?;
                Record::SavedView((row.of == me && !row.is_deleted).then(|| row.it.clone())?)
            }
            RecordKey::Draft { place } => Record::Draft(own.drafts.get(&(me, place))?.clone()),
            RecordKey::Scheduled { message } => {
                let row = own.scheduled.get(&message)?;
                Record::Scheduled((row.of == me && !row.is_deleted).then(|| row.it.clone())?)
            }
            _ => return None,
        })
    }

    pub(super) fn own_keys(&self, me: MemberId, scope: Scope) -> Vec<RecordKey> {
        let own = &self.own;
        match scope {
            Scope::Workspace => {
                let teams = own.teams.keys();
                teams.map(|id| RecordKey::Team { id: *id }).collect()
            }
            Scope::Conversation { id } => vec![RecordKey::ChatChoice { conversation: id }],
            Scope::Own => {
                let mut keys = vec![RecordKey::Settings];
                keys.extend(own.sections.keys().map(|id| RecordKey::Section { id: *id }));
                keys.extend(own.views.keys().map(|id| RecordKey::SavedView { id: *id }));
                let drafts = own.drafts.keys().filter(|it| it.0 == me);
                keys.extend(drafts.map(|it| RecordKey::Draft { place: it.1 }));
                let waiting = own.scheduled.keys();
                keys.extend(waiting.map(|id| RecordKey::Scheduled { message: *id }));
                keys
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn note_own(&mut self, by: MemberId, key: RecordKey) {
        let scope = Some(Scope::Own);
        self.note_for(Some(by), What::Record(key), scope, scope);
    }

    fn note_choice(&mut self, by: MemberId, conversation: ConversationId) {
        let scope = Some(Scope::Conversation { id: conversation });
        let key = RecordKey::ChatChoice { conversation };
        self.note_for(Some(by), What::Record(key), scope, scope);
    }

    fn note_team(&mut self, id: TeamId) {
        let scope = Some(Scope::Workspace);
        self.note(RecordKey::Team { id }, scope, scope);
    }

    fn note_scheduled(&mut self, by: MemberId, id: MessageId) {
        self.note_own(by, RecordKey::Scheduled { message: id });
    }

    /// Whether a message that waits has this ID already.
    pub(super) fn is_waiting(&self, id: MessageId) -> bool {
        let mut all = self.own.scheduled.values();
        all.any(|it| it.it.message == id || it.it.echo == Some(id))
    }

    // Writing

    pub(super) fn own(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::Schedule(new) => self.schedule(by, new),
            Command::EditScheduled { message, body } => {
                let row = self.waiting(by, *message)?;
                let body = limits::clean_text(body);
                if body.is_empty() && row.it.files.is_empty() && row.it.shares.is_none()
                    || !limits::fits(body, limits::MESSAGE)
                {
                    return Err(Invalid);
                }
                if row.it.body != body {
                    row.it.body = body.to_owned();
                    self.note_scheduled(by, *message);
                }
                Ok(())
            }
            Command::MoveScheduled { message, at } => {
                let row = self.waiting(by, *message)?;
                if (row.it.at, row.it.problem) != (*at, None) {
                    (row.it.at, row.it.problem) = (*at, None);
                    self.note_scheduled(by, *message);
                }
                Ok(())
            }
            Command::SendScheduled { message } => {
                let sent = self.messages.get(message);
                if sent.is_some_and(|it| it.it.author == by) {
                    return Ok(());
                }
                self.waiting(by, *message)?;
                self.send_waiting(by, *message)
            }
            Command::DeleteScheduled { message } => self.set_waiting(by, *message, true),
            Command::RestoreScheduled { message } => self.set_waiting(by, *message, false),
            command => self.own_teams(by, command),
        }
    }

    fn own_waiting(&mut self, by: MemberId, id: MessageId) -> Outcomes<&mut Owned<Scheduled>> {
        let row = self.own.scheduled.get_mut(&id);
        row.filter(|it| it.of == by).ok_or(Unavailable)
    }

    fn waiting(&mut self, by: MemberId, id: MessageId) -> Outcomes<&mut Owned<Scheduled>> {
        let row = self.own_waiting(by, id)?;
        (!row.is_deleted).then_some(row).ok_or(Unavailable)
    }

    fn set_waiting(&mut self, by: MemberId, id: MessageId, is_deleted: bool) -> Outcomes {
        let row = self.own_waiting(by, id)?;
        if row.is_deleted != is_deleted {
            row.is_deleted = is_deleted;
            self.note_scheduled(by, id);
        }
        Ok(())
    }

    fn may_say(&self, by: MemberId, chat: ConversationId, root: Option<MessageId>) -> Outcomes {
        let chat = self.can_write(by, chat)?;
        let may_post = chat.posting == Posting::Everyone || chat.managers.contains(&by);
        let is_there = root.is_none_or(|root| {
            let root = self.messages.get(&root);
            root.is_some_and(|it| !it.is_deleted && it.it.conversation == chat.id)
        });
        (may_post && is_there).then_some(()).ok_or(Unavailable)
    }

    fn schedule(&mut self, by: MemberId, new: &wire::NewScheduled) -> Outcomes {
        let message = &new.message;
        let last = real_time().unix_millis() + limits::LATER_DAYS * 86_400_000;
        if message.forwards.is_some() || new.at.unix_millis() > last {
            return Err(Invalid);
        }
        let body = limits::clean_text(&message.body);
        if body.is_empty() && message.files.is_empty() && message.shares.is_none()
            || !limits::fits(body, limits::MESSAGE)
        {
            return Err(Invalid);
        }
        self.may_say(by, message.conversation, message.thread)?;
        let ids = [Some(message.id), message.echo];
        let mut ids = ids.into_iter().flatten();
        if ids.any(|id| self.messages.contains_key(&id) || self.is_waiting(id)) {
            return Err(Unavailable);
        }
        let own = self.own.scheduled.values();
        if own.filter(|it| it.of == by && !it.is_deleted).count() >= limits::SCHEDULED {
            return Err(FULL);
        }
        let files = self.take_uploads(by, &message.files)?;
        let it = Scheduled {
            message: message.id,
            conversation: message.conversation,
            thread: message.thread,
            echo: message.echo,
            body: body.to_owned(),
            files,
            shares: message.shares,
            at: new.at,
            problem: None,
        };
        let is_deleted = false;
        let row = Owned {
            of: by,
            it,
            is_deleted,
        };
        self.own.scheduled.insert(message.id, row);
        self.note_scheduled(by, message.id);
        Ok(())
    }

    fn send_waiting(&mut self, by: MemberId, id: MessageId) -> Outcomes {
        let row = self.own.scheduled.remove(&id).expect("it was checked");
        let it = row.it;
        self.may_say(by, it.conversation, it.thread)?;
        self.note_scheduled(by, id);
        let content = MessageContent::Text {
            body: it.body,
            is_edited: false,
        };
        self.say(by, id, it.conversation, content);
        let message = &mut self.messages.get_mut(&id).expect("it").it;
        message.files = it.files;
        message.reply = it.thread.map(|thread| ReplyPlace {
            thread,
            echo: it.echo,
        });
        if self.post.is_on {
            if let Some(thread) = it.thread {
                self.put_in_thread(by, id, thread, it.echo)?;
            }
            self.tell_message(by, id, false);
        }
        Ok(())
    }

    // Teams

    fn team_name(&self, name: &str, but: Option<TeamId>) -> Outcomes {
        let clean = crate::channel_name(name);
        let is_special = ["kanal", "channel", "sini", "here"].contains(&name);
        if name.is_empty() || clean != name || is_special {
            return Err(Invalid);
        }
        let mut teams = self.own.teams.values().filter(|it| !it.is_deleted);
        let mut people = self.members.values().filter(|it| it.is_active);
        let is_taken = teams.any(|it| Some(it.it.id) != but && it.it.name == name)
            || people.any(|it| {
                let first = it.name.split_whitespace().next().unwrap_or("");
                first.to_lowercase() == name
            });
        if is_taken { Err(TAKEN) } else { Ok(()) }
    }

    pub(super) fn living_teams(&self) -> Vec<&Team> {
        let teams = self.own.teams.values().filter(|it| !it.is_deleted);
        teams.map(|it| &it.it).collect()
    }

    fn living_team(&mut self, id: TeamId) -> Outcomes<&mut Team> {
        let team = self.own.teams.get_mut(&id).filter(|it| !it.is_deleted);
        Ok(&mut team.ok_or(Unavailable)?.it)
    }

    fn own_teams(&mut self, by: MemberId, command: &Command) -> Outcomes {
        let is_guest = self.is_guest(by);
        match command {
            Command::CreateTeam(_)
            | Command::RenameTeam { .. }
            | Command::SetTeamMember { .. }
            | Command::DeleteTeam { .. }
            | Command::RestoreTeam { .. }
                if is_guest =>
            {
                Err(Unavailable)
            }
            Command::CreateTeam(new) => {
                self.team_name(&new.name, None)?;
                let mut people = new.members.iter();
                let are_active = people.all(|id| self.members[id].is_active);
                if self.own.teams.contains_key(&new.id) || !are_active {
                    return Err(Unavailable);
                }
                let it = Team {
                    id: new.id,
                    name: new.name.clone(),
                    members: new.members.clone(),
                };
                let is_deleted = false;
                self.own.teams.insert(new.id, Kept { it, is_deleted });
                self.note_team(new.id);
                Ok(())
            }
            Command::RenameTeam {
                team,
                name,
                only_if,
            } => {
                let now = self.living_team(*team)?.name.clone();
                self.team_name(name, Some(*team))?;
                if goes(&now, name, only_if.as_ref()) {
                    self.living_team(*team)?.name.clone_from(name);
                    self.note_team(*team);
                }
                Ok(())
            }
            Command::SetTeamMember {
                team,
                member,
                is_in,
            } => {
                let is_active = self.members[member].is_active;
                let known = self.living_team(*team)?;
                if known.members.contains(member) == *is_in {
                    return Ok(());
                }
                if *is_in {
                    is_active.then_some(()).ok_or(Unavailable)?;
                    known.members.push(*member);
                } else {
                    known.members.retain(|it| it != member);
                }
                self.note_team(*team);
                Ok(())
            }
            Command::DeleteTeam { team } => {
                let row = self.own.teams.get_mut(team).ok_or(Unavailable)?;
                if !std::mem::replace(&mut row.is_deleted, true) {
                    self.note_team(*team);
                }
                Ok(())
            }
            Command::RestoreTeam { team } => {
                let row = self.own.teams.get(team).ok_or(Unavailable)?;
                if row.is_deleted {
                    self.team_name(&row.it.name.clone(), Some(*team))?;
                    self.own.teams.get_mut(team).expect("it").is_deleted = false;
                    self.note_team(*team);
                }
                Ok(())
            }
            command => self.own_sidebar(by, command),
        }
    }

    // The sidebar

    fn meant_section(&self, id: SectionId) -> SectionId {
        let mut all = self.own.replaced.iter();
        let known = all.find(|it| Some(it.0) == self.work.batch && it.1.from == id);
        known.map_or(id, |it| it.1.to)
    }

    fn section(&self, by: MemberId, id: SectionId) -> Outcomes<SectionId> {
        let id = self.meant_section(id);
        let row = self.own.sections.get(&id).filter(|it| it.of == by);
        row.is_some().then_some(id).ok_or(Unavailable)
    }

    pub(super) fn living_section(&self, by: MemberId, id: SectionId) -> Outcomes<SectionId> {
        let id = self.section(by, id)?;
        let is_there = !self.own.sections[&id].is_deleted;
        is_there.then_some(id).ok_or(Unavailable)
    }

    fn section_called(&self, by: MemberId, name: &str) -> Option<SectionId> {
        let mut own = self.own.sections.values();
        let same = own.find(|it| {
            it.of == by && !it.is_deleted && it.it.name.to_lowercase() == name.to_lowercase()
        });
        same.map(|it| it.it.id)
    }

    fn note_chats_in(&mut self, by: MemberId, section: SectionId) {
        let all = self.own.choices.iter();
        let own = all.filter(|(key, it)| key.0 == by && it.section == Some(section));
        let own: Vec<_> = own.map(|(key, _)| key.1).collect();
        for chat in own {
            self.note_choice(by, chat);
        }
    }

    pub(super) fn choose(
        &mut self,
        by: MemberId,
        chat: ConversationId,
        change: impl FnOnce(&mut ChatChoice),
    ) -> Outcomes {
        let is_there = self.chats.contains_key(&chat);
        if !is_there || !self.sees(by, Scope::Conversation { id: chat }) {
            return Err(Unavailable);
        }
        let choice = self.own.choices.entry((by, chat)).or_insert(ChatChoice {
            conversation: chat,
            is_starred: false,
            section: None,
            attention: wire::Attention::All,
            muted_until: None,
        });
        let old = *choice;
        change(choice);
        if *choice != old {
            self.note_choice(by, chat);
        }
        Ok(())
    }

    /// Behind `after`, with new numbers for all.
    fn arrange_sections(&mut self, by: MemberId, id: SectionId, after: Option<SectionId>) {
        let own = self.own.sections.values().filter(|it| it.of == by);
        let mut order: Vec<_> = own.map(|it| (it.it.rank, it.it.id)).collect();
        order.sort_unstable();
        let mut order: Vec<_> = order.into_iter().map(|it| it.1).collect();
        order.retain(|it| *it != id);
        let after = after.map(|after| order.iter().position(|it| *it == after).expect("own"));
        order.insert(after.map_or(0, |ix| ix + 1), id);
        for (ix, id) in (1..).zip(order) {
            let row = self.own.sections.get_mut(&id).expect("own");
            let rank = Rank(ix * Rank::GAP);
            if row.it.rank != rank {
                row.it.rank = rank;
                self.note_own(by, RecordKey::Section { id });
            }
        }
    }

    pub(super) fn make_section(&mut self, by: MemberId, id: SectionId, typed: &str) -> Outcomes {
        let name = limits::clean_title(typed);
        if name.is_empty() || !limits::fits(&name, limits::SECTION_NAME) {
            return Err(Invalid);
        }
        if let Some(there) = self.section_called(by, &name) {
            if there != id {
                let batch = self.work.batch.expect("one runs");
                let replaced = ReplacedSection {
                    from: id,
                    to: there,
                };
                self.own.replaced.push((batch, replaced));
            }
            return Ok(());
        }
        if self.own.sections.contains_key(&id) {
            return Err(Unavailable);
        }
        let own = self.own.sections.values().filter(|it| it.of == by);
        let last = own.map(|it| it.it.rank.0).max().unwrap_or(0);
        let rank = Rank(last + Rank::GAP);
        let it = Section { id, name, rank };
        let is_deleted = false;
        let row = Owned {
            of: by,
            it,
            is_deleted,
        };
        self.own.sections.insert(id, row);
        self.note_own(by, RecordKey::Section { id });
        Ok(())
    }

    fn own_sidebar(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::SetStar {
                conversation,
                is_starred,
            } => self.choose(by, *conversation, |it| it.is_starred = *is_starred),
            Command::PutInSection {
                conversation,
                section,
            } => {
                let section = section.map(|it| self.living_section(by, it)).transpose()?;
                self.choose(by, *conversation, |it| it.section = section)
            }
            Command::CreateSection { id, name } => self.make_section(by, *id, name),
            Command::RenameSection { section, name } => {
                let id = self.living_section(by, *section)?;
                if self.section_called(by, name).is_some_and(|it| it != id) {
                    return Err(TAKEN);
                }
                let row = self.own.sections.get_mut(&id).expect("it");
                if row.it.name != *name {
                    row.it.name.clone_from(name);
                    self.note_own(by, RecordKey::Section { id });
                }
                Ok(())
            }
            Command::PlaceSection { section, after } => {
                let id = self.living_section(by, *section)?;
                let after = after.map(|it| self.section(by, it)).transpose()?;
                if after == Some(id) {
                    return Err(Invalid);
                }
                self.arrange_sections(by, id, after);
                Ok(())
            }
            Command::DeleteSection { section } => {
                let id = self.section(by, *section)?;
                let row = self.own.sections.get_mut(&id).expect("it");
                if !std::mem::replace(&mut row.is_deleted, true) {
                    self.note_own(by, RecordKey::Section { id });
                    self.note_chats_in(by, id);
                }
                Ok(())
            }
            Command::RestoreSection { section } => self.bring_section(by, *section),
            Command::OrderRows { rows } => {
                let mut seen = BTreeSet::new();
                let is_fitting = (1..=limits::ROWS).contains(&rows.len());
                if !is_fitting || !rows.iter().all(|it| seen.insert(*it)) {
                    return Err(Invalid);
                }
                let seen = rows.iter().copied().filter(|id| {
                    self.chats.contains_key(id) && self.sees(by, Scope::Conversation { id: *id })
                });
                let seen: Vec<_> = seen.collect();
                let settings = self.own.settings.entry(by).or_default();
                wire::arrange_rows(&mut settings.rows, &seen);
                self.note_own(by, RecordKey::Settings);
                Ok(())
            }
            Command::SortShelf { shelf, order } => {
                let on = match shelf {
                    wire::Shelf::Section { id } => wire::Shelf::Section {
                        id: self.living_section(by, *id)?,
                    },
                    wire::Shelf::Unknown => return Err(Unsupported),
                    other => *other,
                };
                let settings = self.own.settings.entry(by).or_default();
                settings.orders.retain(|it| it.shelf != on);
                if *order != wire::RowOrder::Manual {
                    settings.orders.push(ShelfOrder {
                        shelf: on,
                        order: *order,
                    });
                }
                self.note_own(by, RecordKey::Settings);
                Ok(())
            }
            Command::TakeOver(kept) => {
                self.take_over(by, kept);
                Ok(())
            }
            command => self.own_views(by, command),
        }
    }

    fn bring_section(&mut self, by: MemberId, id: SectionId) -> Outcomes {
        let id = self.section(by, id)?;
        if !self.own.sections[&id].is_deleted {
            return Ok(());
        }
        let name = self.own.sections[&id].it.name.clone();
        if let Some(there) = self.section_called(by, &name) {
            self.note_chats_in(by, id);
            for ((of, _), choice) in &mut self.own.choices {
                if *of == by && choice.section == Some(id) {
                    choice.section = Some(there);
                }
            }
            return Ok(());
        }
        self.own.sections.get_mut(&id).expect("it").is_deleted = false;
        self.note_own(by, RecordKey::Section { id });
        self.note_chats_in(by, id);
        Ok(())
    }

    // Views

    fn view(&mut self, by: MemberId, id: ViewId, is_living: bool) -> Outcomes<&mut SavedView> {
        let row = self.own.views.get_mut(&id).filter(|it| it.of == by);
        let row = row.filter(|it| !is_living || !it.is_deleted);
        Ok(&mut row.ok_or(Unavailable)?.it)
    }

    fn view_name(&self, by: MemberId, view: &SavedView) -> String {
        let others = self.own.views.values().filter(|it| {
            it.of == by && !it.is_deleted && it.it.id != view.id && it.it.place == view.place
        });
        let others: Vec<_> = others.map(|it| it.it.name.clone()).collect();
        let name = numbered_name(&view.name, limits::VIEW_NAME, &others);
        name.map_or_else(|| view.name.clone(), |it| it.to_string())
    }

    pub(super) fn save_view(&mut self, by: MemberId, new: &SavedView) -> Outcomes {
        let is_seen = match new.place {
            ViewPlace::Mine => true,
            ViewPlace::Project { id } => {
                self.projects.contains_key(&id) && self.sees(by, Scope::Project { id })
            }
            ViewPlace::Channel { id } => {
                self.chats.contains_key(&id) && self.sees(by, Scope::Conversation { id })
            }
            ViewPlace::Unknown => return Err(Unsupported),
        };
        if !is_seen || self.own.views.contains_key(&new.id) {
            return Err(Unavailable);
        }
        let mut it = new.clone();
        it.name = self.view_name(by, new);
        let is_deleted = false;
        let row = Owned {
            of: by,
            it,
            is_deleted,
        };
        self.own.views.insert(new.id, row);
        self.note_own(by, RecordKey::SavedView { id: new.id });
        Ok(())
    }

    fn own_views(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::SaveView(new) => self.save_view(by, new),
            Command::RenameView { view, name } => {
                let mut new = self.view(by, *view, true)?.clone();
                new.name.clone_from(name);
                new.name = self.view_name(by, &new);
                *self.view(by, *view, true)? = new;
                self.note_own(by, RecordKey::SavedView { id: *view });
                Ok(())
            }
            Command::ChangeView { view, setup } => {
                self.view(by, *view, true)?.setup.clone_from(setup);
                self.note_own(by, RecordKey::SavedView { id: *view });
                Ok(())
            }
            Command::DeleteView { view } => {
                self.view(by, *view, false)?;
                self.own.views.get_mut(view).expect("it").is_deleted = true;
                self.note_own(by, RecordKey::SavedView { id: *view });
                Ok(())
            }
            Command::RestoreView { view } => {
                let known = self.view(by, *view, false)?.clone();
                if self.own.views[view].is_deleted {
                    let name = self.view_name(by, &known);
                    let row = self.own.views.get_mut(view).expect("it");
                    (row.is_deleted, row.it.name) = (false, name);
                    self.note_own(by, RecordKey::SavedView { id: *view });
                }
                Ok(())
            }
            command => self.own_drafts(by, command),
        }
    }

    // Drafts

    fn can_draft(&self, by: MemberId, place: DraftPlace) -> bool {
        let sees_chat =
            |id| self.chats.contains_key(&id) && self.sees(by, Scope::Conversation { id });
        match place {
            DraftPlace::Conversation { id } => sees_chat(id),
            DraftPlace::Thread { id } => self.messages.get(&id).is_some_and(|it| {
                !it.is_deleted && it.it.reply.is_none() && sees_chat(it.it.conversation)
            }),
            DraftPlace::Task { id } => self.living_task(by, id).is_ok(),
            DraftPlace::Unknown => false,
        }
    }

    fn own_drafts(&mut self, by: MemberId, command: &Command) -> Outcomes {
        match command {
            Command::SetDraft {
                place,
                text,
                written_at,
                over,
            } => {
                if !limits::fits(text, limits::MESSAGE) {
                    return Err(Invalid);
                }
                if !text.is_empty() && !self.can_draft(by, *place) {
                    return Err(Unavailable);
                }
                let written_at = (*written_at).min(real_time());
                self.set_draft(by, *place, text, written_at, *over)
            }
            Command::DropWords { place, version } => {
                if let Some(row) = self.own.drafts.get_mut(&(by, *place)) {
                    let count = row.others.len();
                    row.others.retain(|it| it.version != *version);
                    if row.others.len() != count {
                        self.clear_empty(by, *place);
                        self.note_own(by, RecordKey::Draft { place: *place });
                    }
                }
                Ok(())
            }
            _ => Err(Unsupported),
        }
    }

    fn clear_empty(&mut self, by: MemberId, place: DraftPlace) {
        let key = (by, place);
        let row = &self.own.drafts[&key];
        if row.text.is_empty() && row.others.is_empty() {
            self.own.drafts.remove(&key);
        }
    }

    /// The table of section 61, line by line.
    fn set_draft(
        &mut self,
        by: MemberId,
        place: DraftPlace,
        text: &str,
        written_at: wire::Timestamp,
        over: Option<Seq>,
    ) -> Outcomes {
        let version = Seq(self.seq);
        let conversation = match place {
            DraftPlace::Thread { id } => self.messages.get(&id).map(|it| it.it.conversation),
            _ => None,
        };
        let Some(row) = self.own.drafts.get_mut(&(by, place)) else {
            if !text.is_empty() {
                let draft = Draft {
                    place,
                    conversation,
                    version,
                    text: text.to_owned(),
                    written_at,
                    others: Vec::new(),
                };
                self.own.drafts.insert((by, place), draft);
                self.note_own(by, RecordKey::Draft { place });
            }
            return Ok(());
        };
        let other = row.others.iter().position(|it| Some(it.version) == over);
        if over == Some(row.version) {
            text.clone_into(&mut row.text);
            (row.version, row.written_at) = (version, written_at);
        } else if let Some(ix) = other {
            if text.is_empty() {
                row.others.remove(ix);
            } else {
                row.others[ix] = OtherWords {
                    version,
                    text: text.to_owned(),
                };
            }
        } else if text.is_empty() || row.text == text {
            return Ok(());
        } else {
            let mut lost = OtherWords {
                version,
                text: text.to_owned(),
            };
            if written_at > row.written_at {
                std::mem::swap(&mut lost.text, &mut row.text);
                std::mem::swap(&mut lost.version, &mut row.version);
                row.written_at = written_at;
            }
            // Empty words are none that anybody could miss.
            if !lost.text.is_empty() {
                if row.others.len() >= limits::DRAFT_OTHERS {
                    return Err(FULL);
                }
                row.others.push(lost);
            }
        }
        self.clear_empty(by, place);
        self.note_own(by, RecordKey::Draft { place });
        Ok(())
    }
}
