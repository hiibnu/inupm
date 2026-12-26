//! What several readers must hear of a workspace, read once at one moment.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use inupm_protocol::{
    ConversationId, Delivery, MemberId, ReadMark, Record, RecordKey, Scope, ScopeContent, Seq,
    WorkspaceId,
};
use sqlx::PgConnection;

use super::events::{self, Event, What};
use crate::{
    Result, chat, tasks,
    workspaces::{self, Visible, visible},
};

/// Records at one moment, before anyone's rights are applied.
#[derive(Default)]
pub struct Records {
    /// Those that were asked for by themselves.
    single: HashMap<RecordKey, Record>,
    /// Those of whole scopes.
    scopes: HashMap<Scope, Vec<Record>>,
    marks: HashMap<(MemberId, ConversationId), ReadMark>,
}

impl Records {
    /// Reads these records and everything in these scopes, with the read marks
    /// of the readers in every conversation in `marked` and in `scopes`.
    pub async fn load(
        conn: &mut PgConnection,
        workspace: WorkspaceId,
        readers: &[MemberId],
        keys: &BTreeSet<RecordKey>,
        scopes: &BTreeSet<Scope>,
        marked: &BTreeSet<ConversationId>,
    ) -> Result<Self> {
        let [mut people, mut conversations, mut messages] = [const { Vec::new() }; 3];
        let [mut projects, mut single_tasks] = [const { Vec::new() }; 2];
        let mut with_workspace = false;
        for key in keys {
            match *key {
                RecordKey::Workspace => with_workspace = true,
                RecordKey::Member { id } => people.push(id.into()),
                RecordKey::Conversation { id } => conversations.push(id.into()),
                RecordKey::Message { id } => messages.push(id.into()),
                RecordKey::Project { id } => projects.push(id.into()),
                RecordKey::Task { id } => single_tasks.push(id.into()),
                RecordKey::ReadMark { .. } | RecordKey::Unknown => {}
            }
        }
        let [mut whole_conversations, mut whole_projects] = [const { Vec::new() }; 2];
        for scope in scopes {
            match *scope {
                Scope::Workspace => with_workspace = true,
                Scope::Conversation { id } => whole_conversations.push(id.into()),
                Scope::Project { id } => whole_projects.push(id.into()),
                Scope::Unknown => {}
            }
        }
        conversations.extend(&whole_conversations);
        projects.extend(&whole_projects);
        let people = (!scopes.contains(&Scope::Workspace)).then_some(people);

        let mut found =
            workspaces::load(conn, workspace, with_workspace, people.as_deref()).await?;
        let whole = &whole_conversations;
        found.extend(chat::load(conn, workspace, &conversations, &messages, whole).await?);
        let whole = &whole_projects;
        found.extend(tasks::load(conn, workspace, &projects, &single_tasks, whole).await?);
        let mut marked: Vec<_> = marked.iter().copied().map(i64::from).collect();
        marked.extend(whole_conversations);
        let marks = chat::load_marks(conn, workspace, readers, &marked).await?;

        let mut records = Self {
            marks,
            ..Self::default()
        };
        for record in found {
            let scope = record.scope();
            if keys.contains(&record.key()) {
                records.single.insert(record.key(), record.clone());
            }
            if scopes.contains(&scope) {
                records.scopes.entry(scope).or_default().push(record);
            }
        }
        Ok(records)
    }

    /// Everything in a scope that this reader sees.
    pub fn content(&self, reader: MemberId, scope: Scope, visible: &Visible) -> ScopeContent {
        let records = self.scopes.get(&scope).into_iter().flatten();
        let mut records: Vec<_> = records.map(|it| for_reader(it, reader, visible)).collect();
        if let Scope::Conversation { id } = scope
            && let Some(mark) = self.marks.get(&(reader, id))
        {
            records.push(Record::ReadMark(*mark));
        }
        ScopeContent { scope, records }
    }
}

fn for_reader(record: &Record, reader: MemberId, visible: &Visible) -> Record {
    let mut record = record.clone();
    if let Record::Conversation(it) = &mut record {
        it.project = it
            .project
            .filter(|id| visible.sees(reader, Scope::Project { id: *id }));
    }
    record
}

/// The projects that these conversations are linked to. Whether a reader is
/// told of one depends on whether they see it.
pub async fn linked_projects(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    scopes: &BTreeSet<Scope>,
) -> Result<Vec<Scope>> {
    let ids = scopes.iter().filter_map(|scope| match scope {
        Scope::Conversation { id } => Some(i64::from(*id)),
        _ => None,
    });
    let ids: Vec<_> = ids.collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let projects = "
        SELECT DISTINCT project_id FROM conversations
        WHERE workspace_id = $1 AND id = ANY($2) AND project_id IS NOT NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(projects).bind(i64::from(workspace));
    let projects = query.bind(ids).fetch_all(conn).await?;
    projects
        .into_iter()
        .map(|id| Ok(Scope::Project { id: id.try_into()? }))
        .collect()
}

/// Everything after a number for a group of readers.
pub struct News {
    to: i64,
    events: Vec<Event>,
    visible: Visible,
    records: Records,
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
        let named = events.iter().flat_map(|it| [it.before, it.after]);
        let mut scopes: BTreeSet<_> = named.flatten().collect();
        scopes.extend(linked_projects(conn, workspace, &scopes).await?);
        let visible = visible(conn, workspace, readers, Some(&scopes)).await?;

        let mut keys = BTreeSet::new();
        let mut marked = BTreeSet::new();
        let mut gained = BTreeSet::new();
        for event in &events {
            match event.what {
                What::Record(key) => {
                    keys.insert(key);
                }
                What::Mark(_) => {
                    if let Some(Scope::Conversation { id }) = event.after.or(event.before) {
                        marked.insert(id);
                    }
                }
                What::Access(member) => {
                    gained.extend(event.after.filter(|scope| visible.sees(member, *scope)));
                }
            }
        }
        let records = Records::load(conn, workspace, readers, &keys, &gained, &marked).await?;
        Ok(Self {
            to,
            events,
            visible,
            records,
        })
    }

    pub fn is_active(&self, reader: MemberId) -> bool {
        self.visible.is_active(reader)
    }

    /// What one reader must hear, complete from `after` on.
    pub fn delivery(&self, reader: MemberId, after: i64) -> Result<Delivery> {
        let mut lost = BTreeSet::new();
        let mut gained = BTreeSet::new();
        // The scopes that the record was ever in and that the reader sees.
        let mut changed = BTreeMap::<RecordKey, BTreeSet<Scope>>::new();
        for event in self.events.iter().filter(|it| it.seq > after) {
            let key = match event.what {
                What::Access(member) if member == reader => {
                    if let Some(scope) = event.after {
                        let sees = self.visible.sees(reader, scope);
                        if sees { &mut gained } else { &mut lost }.insert(scope);
                    }
                    continue;
                }
                What::Mark(owner) if owner == reader => match event.after.or(event.before) {
                    Some(Scope::Conversation { id }) => RecordKey::ReadMark { conversation: id },
                    _ => continue,
                },
                What::Access(_) | What::Mark(_) => continue,
                What::Record(key) => key,
            };
            let scopes = [event.before, event.after].into_iter().flatten();
            let seen = scopes.filter(|scope| self.visible.sees(reader, *scope));
            changed.entry(key).or_default().extend(seen);
        }

        let mut records = Vec::new();
        let mut removed = Vec::new();
        for (key, seen) in changed {
            let record = self.find(reader, key);
            let record = record.filter(|it| self.visible.sees(reader, it.scope()));
            match record {
                Some(it) if gained.contains(&it.scope()) => {}
                Some(it) => records.push(it),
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

    fn find(&self, reader: MemberId, key: RecordKey) -> Option<Record> {
        if let RecordKey::ReadMark { conversation } = key {
            let mark = self.records.marks.get(&(reader, conversation))?;
            return Some(Record::ReadMark(*mark));
        }
        let record = self.records.single.get(&key)?;
        Some(for_reader(record, reader, &self.visible))
    }
}
