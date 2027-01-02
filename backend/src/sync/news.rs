//! What several readers must hear of a workspace, read once at one moment.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    mem,
};

use inupm_protocol::{
    ChatLine, ConversationId, Delivery, MemberId, Message, MessageContent, MessageId, Position,
    ProjectFacts, ProjectId, Record, RecordKey, Scope, ScopeContent, Seq, WorkspaceId,
};
use sqlx::PgConnection;

use super::events::{self, Event, What};
use crate::{
    Result, calls,
    chat::{self, Of, Threads},
    docs, goals,
    inbox::{self, About, Items},
    meetings,
    own::{self, Asked},
    projects, rules, tasks, teams,
    workspaces::{self, Visible, visible},
};

/// What to read.
#[derive(Default)]
pub struct Wanted {
    /// Records by themselves.
    pub keys: BTreeSet<RecordKey>,
    /// Everything in them.
    pub scopes: BTreeSet<Scope>,
    /// Conversations of which each reader hears how far they read.
    pub read: BTreeSet<ConversationId>,
    /// Messages of which each reader hears what they have to do with the thread
    /// below.
    pub threads: BTreeSet<MessageId>,
    /// The same for the latest threads in these conversations.
    pub threads_in: BTreeSet<ConversationId>,
    pub saved: BTreeSet<MessageId>,
    /// What belongs to one person, of each reader who has it.
    pub own: BTreeSet<RecordKey>,
    /// Those who hear everything that belongs to them.
    pub own_of: BTreeSet<MemberId>,
    /// What items of the inbox can be about.
    pub about: About,
    /// Those whose numbers of the inbox can be different.
    pub counted: BTreeSet<MemberId>,
}

/// What a reader gets of a conversation besides what everyone gets.
struct Timeline {
    from: Position,
    /// Where it begins for someone who gets no messages.
    end: Position,
    messages: Vec<Record>,
}

/// Records at one moment, before anyone's rights are applied.
#[derive(Default)]
pub struct Records {
    /// Those that were asked for by themselves.
    single: HashMap<RecordKey, Record>,
    /// Those of whole scopes. One can be asked for by itself as well.
    scopes: HashMap<Scope, BTreeMap<RecordKey, Record>>,
    timelines: HashMap<ConversationId, Timeline>,
    /// Those of one person each.
    personal: BTreeMap<(MemberId, RecordKey), Record>,
    /// Those that are out of sight together with what they are about.
    ended: BTreeSet<(MemberId, RecordKey)>,
    items: Items,
}

fn ids<T: Copy + Into<i64>>(from: &BTreeSet<T>) -> Vec<i64> {
    from.iter().map(|it| (*it).into()).collect()
}

/// The conversations and the projects among these scopes.
fn places_in(scopes: &BTreeSet<Scope>) -> [Vec<i64>; 2] {
    let [mut conversations, mut projects] = [const { Vec::new() }; 2];
    for scope in scopes {
        match *scope {
            Scope::Conversation { id } => conversations.push(id.into()),
            Scope::Project { id } => projects.push(id.into()),
            Scope::Workspace | Scope::Goals | Scope::Own | Scope::Unknown => {}
        }
    }
    [conversations, projects]
}

impl Records {
    pub async fn load(
        conn: &mut PgConnection,
        workspace: WorkspaceId,
        readers: &[MemberId],
        wanted: &Wanted,
    ) -> Result<Self> {
        let Wanted { keys, scopes, .. } = wanted;
        let [mut people, mut conversations, mut messages, mut pins] = [const { Vec::new() }; 4];
        let [mut project_ids, mut single_tasks, mut tags, mut emoji] = [const { Vec::new() }; 4];
        let [mut comments, mut templates, mut teams, mut docs] = [const { Vec::new() }; 4];
        let [mut doc_comments, mut single_goals, mut check_ins] = [const { Vec::new() }; 3];
        let [mut single_rules, mut calls, mut meetings, mut rooms] = [const { Vec::new() }; 4];
        let mut with_workspace = scopes.contains(&Scope::Workspace);
        for key in keys {
            match *key {
                RecordKey::Workspace => with_workspace = true,
                RecordKey::Member { id } => people.push(id.into()),
                RecordKey::Conversation { id } => conversations.push(id.into()),
                RecordKey::Message { id } => messages.push(id.into()),
                RecordKey::Project { id } => project_ids.push(id.into()),
                RecordKey::Tag { id } => tags.push(id.into()),
                RecordKey::Task { id } => single_tasks.push(id.into()),
                RecordKey::Pin { message } => pins.push(message.into()),
                RecordKey::Emoji { id } => emoji.push(id.into()),
                RecordKey::Comment { id } => comments.push(id.into()),
                RecordKey::Template { id } => templates.push(id.into()),
                RecordKey::Team { id } => teams.push(id.into()),
                RecordKey::Call { id } => calls.push(id.into()),
                RecordKey::Meeting { id } => meetings.push(id.into()),
                RecordKey::MeetingRoom { id } => rooms.push(id.into()),
                RecordKey::Doc { id } => docs.push(id.into()),
                RecordKey::DocComment { id } => doc_comments.push(id.into()),
                RecordKey::Goal { id } => single_goals.push(id.into()),
                RecordKey::CheckIn { id } => check_ins.push(id.into()),
                RecordKey::Rule { id } => single_rules.push(id.into()),
                // Personal ones are asked for in another way.
                RecordKey::ReadMark { .. }
                | RecordKey::ThreadMark { .. }
                | RecordKey::Saved { .. }
                | RecordKey::ChatChoice { .. }
                | RecordKey::Settings
                | RecordKey::Section { .. }
                | RecordKey::SavedView { .. }
                | RecordKey::Draft { .. }
                | RecordKey::Scheduled { .. }
                | RecordKey::Approval { .. }
                | RecordKey::InboxCounts
                | RecordKey::InboxItem { .. }
                | RecordKey::Unknown => {}
            }
        }
        let [whole_conversations, whole_projects] = places_in(scopes);
        conversations.extend(&whole_conversations);
        project_ids.extend(&whole_projects);
        let is_single = !scopes.contains(&Scope::Workspace);
        let people = is_single.then_some(people);
        let emoji = is_single.then_some(emoji);
        let teams = is_single.then_some(teams);

        let mut found =
            workspaces::load(conn, workspace, with_workspace, people.as_deref()).await?;
        found.extend(workspaces::load_emoji(conn, workspace, emoji.as_deref()).await?);
        found.extend(teams::load(conn, workspace, teams.as_deref()).await?);
        found.extend(meetings::load_rooms(conn, workspace, is_single.then_some(&rooms)).await?);
        let whole = &whole_projects;
        found.extend(projects::load(conn, workspace, &project_ids).await?);
        found.extend(projects::load_tags(conn, workspace, &tags, !is_single, whole).await?);
        found.extend(projects::load_templates(conn, workspace, &templates, whole).await?);
        found.extend(tasks::load(conn, workspace, &single_tasks, whole).await?);
        let single = chat::load_messages(conn, workspace, &messages).await?;
        for pins in [Of::Messages(&pins), Of::Conversations(&whole_conversations)] {
            let pins = chat::load_pins(conn, workspace, pins).await?;
            found.extend(pins.into_iter().map(Record::Pin));
        }
        found.extend(calls::live(conn, workspace, &calls, &whole_conversations).await?);
        found.extend(meetings::load(conn, workspace, &meetings, &whole_conversations).await?);
        let whole = [&whole_conversations[..], &whole_projects[..]];
        found.extend(docs::load(conn, workspace, [&docs, &doc_comments], whole).await?);
        found.extend(rules::load(conn, workspace, &single_rules, whole).await?);
        let is_all = scopes.contains(&Scope::Goals);
        found.extend(goals::load(conn, workspace, [&single_goals, &check_ins], is_all).await?);
        let conversations = chat::load(conn, workspace, &conversations).await?;

        let mut records = Self::default();
        // Never part of a whole project: a reader asks for those of a task.
        let comments = tasks::load_comments(conn, workspace, &comments).await?;
        let comments = comments.into_iter().map(Record::Comment);
        let single = single.into_iter().map(Record::Message).chain(comments);
        records.single.extend(single.map(|it| (it.key(), it)));
        records
            .load_timelines(conn, workspace, readers, scopes, &conversations)
            .await?;
        records
            .load_personal(conn, workspace, readers, wanted, whole_conversations)
            .await?;
        let conversations = conversations.into_iter().map(|(it, _)| it);
        found.extend(conversations.map(Record::Conversation));
        for record in found {
            let scope = record.scope();
            if keys.contains(&record.key()) {
                records.single.insert(record.key(), record.clone());
            }
            if scopes.contains(&scope) {
                let scope = records.scopes.entry(scope).or_default();
                scope.insert(record.key(), record);
            }
        }
        Ok(records)
    }

    /// The end of each whole conversation, if any reader gets messages of it.
    async fn load_timelines(
        &mut self,
        conn: &mut PgConnection,
        workspace: WorkspaceId,
        readers: &[MemberId],
        scopes: &BTreeSet<Scope>,
        conversations: &[(inupm_protocol::Conversation, Position)],
    ) -> Result<()> {
        let whole = conversations.iter();
        let whole = whole.filter(|(it, _)| scopes.contains(&Scope::Conversation { id: it.id }));
        let mut read = Vec::new();
        for (conversation, last) in whole {
            let is_read = readers.iter().any(|it| conversation.members.contains(it));
            if is_read && !conversation.is_archived {
                read.push(conversation.id.into());
            }
            let end = Position(last.0 + 1);
            let timeline = Timeline {
                from: end,
                end,
                messages: Vec::new(),
            };
            self.timelines.insert(conversation.id, timeline);
        }
        let mut rows = chat::timelines(conn, workspace, &read).await?;
        let all: Vec<_> = rows.values().flat_map(|it| &it.ids).copied().collect();
        for message in chat::load_messages(conn, workspace, &all).await? {
            let timeline = self.timelines.get_mut(&message.conversation);
            if let Some(timeline) = timeline {
                timeline.messages.push(Record::Message(message));
            }
        }
        for (id, timeline) in &mut self.timelines {
            if let Some(rows) = rows.remove(id) {
                timeline.from = rows.stretch.from;
            }
        }
        Ok(())
    }

    async fn load_personal(
        &mut self,
        conn: &mut PgConnection,
        workspace: WorkspaceId,
        readers: &[MemberId],
        wanted: &Wanted,
        whole: Vec<i64>,
    ) -> Result<()> {
        let mut read = ids(&wanted.read);
        read.extend(&whole);
        for ((member, _), it) in chat::load_read_marks(conn, workspace, readers, &read).await? {
            self.keep(member, Record::ReadMark(it));
        }
        let mut within = ids(&wanted.threads_in);
        within.extend(&whole);
        let under = ids(&wanted.threads);
        for threads in [Threads::Under(&under), Threads::In(&within)] {
            let marks = chat::load_thread_marks(conn, workspace, readers, threads).await?;
            for (member, thread, mark) in marks {
                match mark {
                    Some(it) => self.keep(member, Record::ThreadMark(it)),
                    None => {
                        self.ended
                            .insert((member, RecordKey::ThreadMark { thread }));
                    }
                }
            }
        }
        let saved = ids(&wanted.saved);
        for of in [Of::Messages(&saved), Of::Conversations(&whole)] {
            for (member, it) in chat::load_saved(conn, workspace, readers, of).await? {
                self.keep(member, Record::Saved(it));
            }
        }
        let asked = Asked {
            keys: wanted.own.clone(),
            conversations: whole,
            whole: ids(&wanted.own_of),
        };
        for (member, it) in own::load(conn, workspace, readers, &asked).await? {
            self.keep(member, it);
        }
        self.items = Items::load(conn, workspace, readers, &wanted.about).await?;
        for (member, item) in mem::take(&mut self.items.records) {
            self.keep(member, Record::InboxItem(item));
        }
        let mut counted = self.items.readers();
        counted.extend(&wanted.counted);
        counted.extend(&wanted.own_of);
        let counted: Vec<_> = counted.into_iter().collect();
        for (member, counts) in inbox::load_counts(conn, workspace, &counted).await? {
            self.keep(member, Record::InboxCounts(counts));
        }
        Ok(())
    }

    fn keep(&mut self, member: MemberId, record: Record) {
        self.personal.insert((member, record.key()), record);
    }

    fn of(&self, reader: MemberId) -> impl Iterator<Item = &Record> {
        let first = (reader, RecordKey::Workspace);
        let theirs = self.personal.range(first..);
        theirs
            .take_while(move |((member, _), _)| *member == reader)
            .map(|(_, record)| record)
    }

    /// Every scope that something in here names besides its own. Whether a
    /// reader is told depends on whether they see it.
    pub fn named(&self) -> BTreeSet<Scope> {
        let timelines = self.timelines.values().flat_map(|it| &it.messages);
        let all = self.single.values().chain(timelines);
        let all = all.chain(self.scopes.values().flat_map(BTreeMap::values));
        let items = self.personal.values().filter(|it| is_item(it));
        let items = items.map(Record::scope);
        all.flat_map(named_in).chain(items).collect()
    }

    /// Everything in a scope that this reader sees.
    pub fn content(&self, reader: MemberId, scope: Scope, visible: &Visible) -> ScopeContent {
        let shared = self.scopes.get(&scope).into_iter();
        let shared = shared.flat_map(BTreeMap::values);
        let mut records: Vec<_> = shared.map(|it| for_reader(it, reader, visible)).collect();
        let mut from = None;
        if let Scope::Conversation { id } = scope
            && let Some(timeline) = self.timelines.get(&id)
        {
            let is_read = records.iter().any(|it| match it {
                Record::Conversation(it) => !it.is_archived && it.members.contains(&reader),
                _ => false,
            });
            if is_read {
                let messages = timeline.messages.iter();
                records.extend(messages.map(|it| for_reader(it, reader, visible)));
            }
            from = Some(if is_read { timeline.from } else { timeline.end });
        }
        if matches!(scope, Scope::Conversation { .. } | Scope::Own) {
            // Pages alone say which items there are.
            let personal = self.of(reader);
            let personal = personal.filter(|it| it.scope() == scope && !is_item(it));
            records.extend(personal.cloned());
        }
        ScopeContent {
            scope,
            from,
            records,
        }
    }
}

fn is_item(record: &Record) -> bool {
    matches!(record, Record::InboxItem(_))
}

/// The scopes that a record names besides its own.
pub fn named_in(record: &Record) -> Vec<Scope> {
    match record {
        Record::Conversation(it) => it.project.map(project).into_iter().collect(),
        Record::Message(it) => {
            let project = match it.content {
                MessageContent::Line {
                    line: ChatLine::Project { project: it, .. },
                } => it.map(project),
                _ => None,
            };
            let about = it.task.as_ref().map(|it| self::project(it.project));
            let doc = it.doc.as_ref().map(|it| it.home.scope());
            let named = project.into_iter().chain(source(it));
            named.chain(about).chain(doc).collect()
        }
        Record::Task(it) => {
            let former = it.details.former.iter().map(|it| it.project);
            let related = it.details.relations.iter().map(|it| it.project);
            former.chain(related).map(project).collect()
        }
        _ => Vec::new(),
    }
}

fn project(id: ProjectId) -> Scope {
    Scope::Project { id }
}

fn source(message: &Message) -> Option<Scope> {
    let source = message.quote.as_ref()?.source?;
    Some(Scope::Conversation {
        id: source.conversation,
    })
}

/// Leaves out what the reader does not see of the scopes in [`named_in`], which
/// `visible` must know about, and what is only for someone else.
pub fn for_reader(record: &Record, reader: MemberId, visible: &Visible) -> Record {
    let mut record = record.clone();
    let hidden = |id| !visible.sees(reader, Scope::Project { id });
    match &mut record {
        Record::Conversation(it) => {
            it.project.take_if(|id| hidden(*id));
        }
        Record::Message(it) => {
            if let MessageContent::Line {
                line: ChatLine::Project { project, .. },
            } = &mut it.content
            {
                project.take_if(|id| hidden(*id));
            }
            it.task.take_if(|it| hidden(it.project));
            it.doc.take_if(|it| !visible.sees(reader, it.home.scope()));
            if source(it).is_some_and(|scope| !visible.sees(reader, scope))
                && let Some(quote) = &mut it.quote
            {
                quote.source = None;
            }
        }
        Record::Task(it) => {
            it.details.former.retain(|it| !hidden(it.project));
            it.details.relations.retain(|it| !hidden(it.project));
            it.details.only.take_if(|it| *it != reader);
        }
        // A guest may be the client, and how it goes is for the company.
        Record::Project(it) if !visible.is_insider(reader) => it.facts = ProjectFacts::default(),
        Record::Member(it) => {
            // Nor is it for them who of the company is away.
            if !visible.is_insider(reader) {
                it.profile.away.clear();
            }
            it.profile.sees_sales &= it.id == reader;
            if it.id != reader && !visible.is_manager(reader) {
                it.profile.leave_quota = None;
            }
        }
        _ => {}
    }
    record
}

/// Everything after a number for a group of readers.
pub struct News {
    to: i64,
    events: Vec<Event>,
    visible: Visible,
    records: Records,
}

fn conversation(scope: Option<Scope>) -> Option<ConversationId> {
    match scope? {
        Scope::Conversation { id } => Some(id),
        _ => None,
    }
}

/// Someone came into the conversation of their read mark, so they hear again
/// what they had to do with its threads.
fn has_come(event: &Event) -> Option<ConversationId> {
    let is_new = event.before.is_none();
    conversation(event.after).filter(|_| is_new)
}

impl News {
    /// `conn` must show the workspace as it was at `to`.
    pub async fn load(
        conn: &mut PgConnection,
        workspace: WorkspaceId,
        readers: &[MemberId],
        after: i64,
        to: i64,
    ) -> Result<Self> {
        let events = events::load(conn, workspace, after).await?;
        let scopes = events.iter().flat_map(|it| [it.before, it.after]);
        let scopes = scopes.flatten().collect();
        let mut visible = visible(conn, workspace, readers, Some(&scopes)).await?;

        let mut wanted = Wanted::default();
        for event in &events {
            let place = conversation(event.after.or(event.before));
            match event.what {
                What::Record(key) => {
                    wanted.keys.insert(key);
                    // What was said changes what is unread. One event for it
                    // is enough, however many people read there.
                    if let RecordKey::Message { id } = key {
                        wanted.read.extend(place);
                        wanted.threads.insert(id);
                    }
                    wanted.about.add(key);
                }
                What::Personal(key, member) if readers.contains(&member) => match key {
                    RecordKey::ReadMark { conversation } => {
                        wanted.read.insert(conversation);
                        wanted.threads_in.extend(has_come(event));
                    }
                    RecordKey::ThreadMark { thread } => {
                        wanted.threads.insert(thread);
                    }
                    RecordKey::Saved { message } => {
                        wanted.saved.insert(message);
                    }
                    RecordKey::Task { .. } | RecordKey::Member { .. } => {
                        wanted.keys.insert(key);
                    }
                    RecordKey::InboxItem { .. } => {
                        wanted.about.add(key);
                        wanted.read.extend(place);
                        // Also for one that is gone for good.
                        wanted.counted.insert(member);
                    }
                    key => {
                        wanted.about.add(key);
                        wanted.own.insert(key);
                    }
                },
                What::Personal(..) => {}
                What::Access(member) => {
                    if readers.contains(&member) {
                        wanted.counted.insert(member);
                    }
                    let gained = event.after.filter(|scope| visible.sees(member, *scope));
                    if gained == Some(Scope::Own) {
                        wanted.own_of.insert(member);
                    }
                    wanted.scopes.extend(gained);
                }
            }
        }
        let records = Records::load(conn, workspace, readers, &wanted).await?;
        let named = records.named();
        visible.extend(self::visible(conn, workspace, readers, Some(&named)).await?);
        Ok(Self {
            to,
            events,
            visible,
            records,
        })
    }

    /// What one reader must hear, complete from `after` on.
    pub fn delivery(&self, reader: MemberId, after: i64) -> Result<Delivery> {
        let mut lost = BTreeSet::new();
        let mut gained = BTreeSet::new();
        // The scopes that the record was ever in and that the reader sees.
        let mut changed = BTreeMap::<RecordKey, BTreeSet<Scope>>::new();
        // Rows of the inbox that something is said about.
        let mut rows = HashSet::new();
        let mut is_counted = false;
        for event in self.events.iter().filter(|it| it.seq > after) {
            let key = match event.what {
                What::Access(member) if member == reader => {
                    if let Some(scope) = event.after {
                        let sees = self.visible.sees(reader, scope);
                        if sees { &mut gained } else { &mut lost }.insert(scope);
                        is_counted = true;
                    }
                    continue;
                }
                What::Personal(key, owner) if owner == reader => key,
                What::Access(_) | What::Personal(..) => continue,
                What::Record(key) => key,
            };
            let scopes = [event.before, event.after].into_iter().flatten();
            let seen = scopes.filter(|scope| self.visible.sees(reader, *scope));
            for key in self.told_along(reader, event).into_iter().chain([key]) {
                changed.entry(key).or_default().extend(seen.clone());
            }
            // Nobody learns that something happened where they see nothing.
            if seen.clone().next().is_none() {
                continue;
            }
            is_counted |= matches!(key, RecordKey::InboxItem { .. });
            for &(id, subject) in self.records.items.told(reader, key) {
                let item = RecordKey::InboxItem { id };
                changed.entry(item).or_default().extend(seen.clone());
                rows.insert(subject);
                is_counted = true;
            }
        }
        for subject in rows {
            for &id in self.records.items.beside(reader, subject) {
                changed.entry(RecordKey::InboxItem { id }).or_default();
            }
        }
        if is_counted && self.visible.is_active(reader) {
            let counts = changed.entry(RecordKey::InboxCounts).or_default();
            counts.insert(Scope::Own);
        }

        let mut records = Vec::new();
        let mut removed = Vec::new();
        for (key, seen) in changed {
            let record = self.find(reader, key);
            let record = record.filter(|it| self.visible.sees(reader, it.scope()));
            // No content of a scope has them, and a reader can hold those of a
            // task that came into what they gained from a place they saw.
            let is_apart = matches!(key, RecordKey::Comment { .. } | RecordKey::InboxItem { .. });
            match record {
                Some(it) if gained.contains(&it.scope()) && !is_apart => {}
                Some(it) => records.push(it),
                None if is_apart && !seen.is_empty() => removed.push(key),
                // What was gained replaces all that they had of it, and that
                // something was deleted before they came is not for them.
                None if !seen.is_subset(&gained) => removed.push(key),
                None => {}
            }
        }
        let content = |scope| self.records.content(reader, scope, &self.visible);
        Ok(Delivery {
            from: Seq(after.try_into()?),
            to: Seq(self.to.try_into()?),
            lost: lost.into_iter().collect(),
            gained: gained.into_iter().map(content).collect(),
            removed,
            records,
        })
    }

    /// The personal records of a reader that an event changed without naming
    /// them.
    fn told_along(&self, reader: MemberId, event: &Event) -> Vec<RecordKey> {
        match event.what {
            What::Record(RecordKey::Message { id }) => {
                let place = conversation(event.after.or(event.before));
                let read = place.map(|conversation| RecordKey::ReadMark { conversation });
                let keys = read
                    .into_iter()
                    .chain([RecordKey::ThreadMark { thread: id }]);
                let is_theirs = |key: &_| {
                    let theirs = (reader, *key);
                    self.records.personal.contains_key(&theirs)
                        || self.records.ended.contains(&theirs)
                };
                keys.filter(is_theirs).collect()
            }
            What::Personal(RecordKey::InboxItem { .. }, _) => {
                let place = conversation(event.after.or(event.before));
                let read = place.map(|conversation| RecordKey::ReadMark { conversation });
                let is_theirs = |key: &_| self.records.personal.contains_key(&(reader, *key));
                read.into_iter().filter(is_theirs).collect()
            }
            What::Personal(RecordKey::ReadMark { .. }, _) => {
                let Some(id) = has_come(event) else {
                    return Vec::new();
                };
                let scope = Scope::Conversation { id };
                let theirs = self.records.of(reader);
                let theirs = theirs.filter(|it| it.scope() == scope);
                let marks = theirs.filter(|it| matches!(it, Record::ThreadMark(_)));
                marks.map(Record::key).collect()
            }
            _ => Vec::new(),
        }
    }

    fn find(&self, reader: MemberId, key: RecordKey) -> Option<Record> {
        if let Some(personal) = self.records.personal.get(&(reader, key)) {
            return Some(personal.clone());
        }
        let record = self.records.single.get(&key)?;
        Some(for_reader(record, reader, &self.visible))
    }
}
