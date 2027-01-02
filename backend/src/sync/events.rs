//! What is written down about a batch: which records changed and who could see
//! them, never what they hold.

use std::collections::BTreeMap;

use inupm_protocol::{DraftPlace, MemberId, RecordKey, Scope, WorkspaceId};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use crate::{Error, Result};

/// The scope of a record before and after.
type Move = (Option<Scope>, Option<Scope>);

/// The events of one batch, at most one for each record.
#[derive(Clone, Default)]
pub struct Events {
    /// By record and by the only person it concerns: the scope before the first
    /// change and after the last.
    records: BTreeMap<(RecordKey, Option<MemberId>), Move>,
    access: Vec<(MemberId, Scope)>,
}

impl Events {
    pub fn note(
        &mut self,
        record: RecordKey,
        only: Option<MemberId>,
        before: Option<Scope>,
        after: Option<Scope>,
    ) {
        let known = self.records.entry((record, only));
        known.or_insert((before, after)).1 = after;
    }

    /// Adds those of another change that goes under the same number.
    pub fn extend(&mut self, more: Self) {
        for ((record, only), (before, after)) in more.records {
            self.note(record, only, before, after);
        }
        self.access.extend(more.access);
    }

    pub fn note_access(&mut self, member: MemberId, scope: Scope) {
        self.access.push((member, scope));
    }

    /// Stores them under the next number, or under none if nothing happened.
    /// Returns the last number of the workspace, whose row must be locked.
    pub async fn store(
        self,
        conn: &mut PgConnection,
        workspace: WorkspaceId,
        seq: i64,
        now: OffsetDateTime,
    ) -> Result<i64> {
        let mut columns = Columns::default();
        for ((record, only), (before, after)) in self.records {
            // Made and deleted in one batch: nobody has to know.
            if before.is_some() || after.is_some() {
                columns.push(workspace, Some(record), only, before, after)?;
            }
        }
        for (member, scope) in self.access {
            columns.push(workspace, None, Some(member), None, Some(scope))?;
        }
        if columns.kinds.is_empty() {
            return Ok(seq);
        }
        let count = "
            UPDATE workspace_counters SET seq = seq + 1 WHERE workspace_id = $1 RETURNING seq
        ";
        let query = sqlx::query_scalar(count).bind(i64::from(workspace));
        let seq: i64 = query.fetch_one(&mut *conn).await?;
        let insert = "
            INSERT INTO events
                (workspace_id, seq, ordinal, kind, record_id, member_id,
                 before_kind, before_id, after_kind, after_id, happened_at)
            SELECT $1, $2, nth - 1, kind, record_id, member_id,
                before_kind, before_id, after_kind, after_id, $3
            FROM unnest($4::text[], $5::bigint[], $6::bigint[], $7::text[], $8::bigint[],
                $9::text[], $10::bigint[])
                WITH ORDINALITY AS event (kind, record_id, member_id,
                    before_kind, before_id, after_kind, after_id, nth)
        ";
        let query = sqlx::query(insert).bind(i64::from(workspace)).bind(seq);
        let query = query.bind(now).bind(columns.kinds).bind(columns.records);
        let query = query.bind(columns.members);
        let query = query.bind(columns.before_kinds).bind(columns.before_ids);
        let query = query.bind(columns.after_kinds).bind(columns.after_ids);
        query.execute(conn).await?;
        Ok(seq)
    }
}

/// One array for each column, so that any number of events is one statement.
#[derive(Default)]
struct Columns {
    kinds: Vec<&'static str>,
    records: Vec<Option<i64>>,
    members: Vec<Option<i64>>,
    before_kinds: Vec<Option<&'static str>>,
    before_ids: Vec<Option<i64>>,
    after_kinds: Vec<Option<&'static str>>,
    after_ids: Vec<Option<i64>>,
}

impl Columns {
    fn push(
        &mut self,
        workspace: WorkspaceId,
        record: Option<RecordKey>,
        member: Option<MemberId>,
        before: Option<Scope>,
        after: Option<Scope>,
    ) -> Result<()> {
        let (kind, id) = match record {
            None => ("access", None),
            Some(RecordKey::Workspace) => ("workspace", Some(workspace.into())),
            Some(RecordKey::Member { id }) => ("member", Some(id.into())),
            Some(RecordKey::Conversation { id }) => ("conversation", Some(id.into())),
            Some(RecordKey::Message { id }) => ("message", Some(id.into())),
            Some(RecordKey::Project { id }) => ("project", Some(id.into())),
            Some(RecordKey::Task { id }) => ("task", Some(id.into())),
            Some(RecordKey::ReadMark { conversation }) => ("read_mark", Some(conversation.into())),
            Some(RecordKey::ThreadMark { thread }) => ("thread_mark", Some(thread.into())),
            Some(RecordKey::Pin { message }) => ("pin", Some(message.into())),
            Some(RecordKey::Saved { message }) => ("saved", Some(message.into())),
            Some(RecordKey::Emoji { id }) => ("emoji", Some(id.into())),
            Some(RecordKey::Tag { id }) => ("tag", Some(id.into())),
            Some(RecordKey::Comment { id }) => ("comment", Some(id.into())),
            Some(RecordKey::Template { id }) => ("template", Some(id.into())),
            Some(RecordKey::Team { id }) => ("team", Some(id.into())),
            Some(RecordKey::Call { id }) => ("call", Some(id.into())),
            Some(RecordKey::Meeting { id }) => ("meeting", Some(id.into())),
            Some(RecordKey::MeetingRoom { id }) => ("meeting_room", Some(id.into())),
            Some(RecordKey::Doc { id }) => ("doc", Some(id.into())),
            Some(RecordKey::DocComment { id }) => ("doc_comment", Some(id.into())),
            Some(RecordKey::Goal { id }) => ("goal", Some(id.into())),
            Some(RecordKey::CheckIn { id }) => ("check_in", Some(id.into())),
            Some(RecordKey::Rule { id }) => ("rule", Some(id.into())),
            Some(RecordKey::ChatChoice { conversation }) => {
                ("chat_choice", Some(conversation.into()))
            }
            // One for each person, whose number it has.
            Some(RecordKey::Settings) => ("settings", member.map(i64::from)),
            // They follow from other events.
            Some(RecordKey::InboxCounts) => return Err(Error::Bug("an event about counts")),
            Some(RecordKey::InboxItem { id }) => ("inbox_item", Some(id.into())),
            Some(RecordKey::Section { id }) => ("section", Some(id.into())),
            Some(RecordKey::SavedView { id }) => ("saved_view", Some(id.into())),
            Some(RecordKey::Scheduled { message }) => ("scheduled", Some(message.into())),
            Some(RecordKey::Approval { id }) => ("approval", Some(id.into())),
            Some(RecordKey::Draft { place }) => match place {
                DraftPlace::Conversation { id } => ("chat_draft", Some(id.into())),
                DraftPlace::Thread { id } => ("thread_draft", Some(id.into())),
                DraftPlace::Task { id } => ("task_draft", Some(id.into())),
                DraftPlace::Unknown => return Err(Error::Bug("a draft nowhere")),
            },
            Some(RecordKey::Unknown) => return Err(Error::Bug("an event about nothing")),
        };
        self.kinds.push(kind);
        self.records.push(id);
        self.members.push(member.map(i64::from));
        let (kind, id) = scope_columns(workspace, member, before)?;
        self.before_kinds.push(kind);
        self.before_ids.push(id);
        let (kind, id) = scope_columns(workspace, member, after)?;
        self.after_kinds.push(kind);
        self.after_ids.push(id);
        Ok(())
    }
}

fn scope_columns(
    workspace: WorkspaceId,
    member: Option<MemberId>,
    scope: Option<Scope>,
) -> Result<(Option<&'static str>, Option<i64>)> {
    Ok(match scope {
        None => (None, None),
        Some(Scope::Workspace) => (Some("workspace"), Some(workspace.into())),
        Some(Scope::Conversation { id }) => (Some("conversation"), Some(id.into())),
        Some(Scope::Project { id }) => (Some("project"), Some(id.into())),
        Some(Scope::Goals) => (Some("goals"), Some(workspace.into())),
        Some(Scope::Own) => {
            let member = member.ok_or(Error::Bug("something of nobody"))?;
            (Some("own"), Some(member.into()))
        }
        Some(Scope::Unknown) => return Err(Error::Bug("an event nowhere")),
    })
}

/// An event as it was stored.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub seq: i64,
    pub what: What,
    pub before: Option<Scope>,
    pub after: Option<Scope>,
}

#[derive(Clone, Copy, Debug)]
pub enum What {
    Record(RecordKey),
    /// Only this person ever hears of it.
    Personal(RecordKey, MemberId),
    /// Someone may have gained or lost the scope in `after`.
    Access(MemberId),
}

#[derive(FromRow)]
struct EventRow {
    seq: i64,
    kind: String,
    record_id: Option<i64>,
    member_id: Option<i64>,
    before_kind: Option<String>,
    before_id: Option<i64>,
    after_kind: Option<String>,
    after_id: Option<i64>,
}

/// Every event with a higher number, in order.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    after: i64,
) -> Result<Vec<Event>> {
    let events = "
        SELECT seq, kind, record_id, member_id, before_kind, before_id, after_kind, after_id
        FROM events WHERE workspace_id = $1 AND seq > $2 ORDER BY seq, ordinal
    ";
    let query = sqlx::query_as::<_, EventRow>(events);
    let query = query.bind(i64::from(workspace)).bind(after);
    let rows = query.fetch_all(conn).await?;
    rows.iter().map(event).collect()
}

fn event(row: &EventRow) -> Result<Event> {
    let what = match (row.kind.as_str(), row.record_id, row.member_id) {
        ("access", None, Some(member)) => What::Access(member.try_into()?),
        (kind, Some(id), Some(member)) => What::Personal(own(kind, id)?, member.try_into()?),
        ("pin", Some(id), None) => {
            let message = id.try_into()?;
            What::Record(RecordKey::Pin { message })
        }
        ("emoji", Some(id), None) => What::Record(RecordKey::Emoji { id: id.try_into()? }),
        ("workspace", Some(_), None) => What::Record(RecordKey::Workspace),
        ("member", Some(id), None) => What::Record(RecordKey::Member { id: id.try_into()? }),
        ("conversation", Some(id), None) => {
            What::Record(RecordKey::Conversation { id: id.try_into()? })
        }
        ("message", Some(id), None) => What::Record(RecordKey::Message { id: id.try_into()? }),
        ("project", Some(id), None) => What::Record(RecordKey::Project { id: id.try_into()? }),
        ("task", Some(id), None) => What::Record(RecordKey::Task { id: id.try_into()? }),
        ("tag", Some(id), None) => What::Record(RecordKey::Tag { id: id.try_into()? }),
        ("comment", Some(id), None) => What::Record(RecordKey::Comment { id: id.try_into()? }),
        ("call", Some(id), None) => What::Record(RecordKey::Call { id: id.try_into()? }),
        ("meeting", Some(id), None) => What::Record(RecordKey::Meeting { id: id.try_into()? }),
        ("meeting_room", Some(id), None) => {
            What::Record(RecordKey::MeetingRoom { id: id.try_into()? })
        }
        ("doc", Some(id), None) => What::Record(RecordKey::Doc { id: id.try_into()? }),
        ("doc_comment", Some(id), None) => {
            What::Record(RecordKey::DocComment { id: id.try_into()? })
        }
        ("goal", Some(id), None) => What::Record(RecordKey::Goal { id: id.try_into()? }),
        ("check_in", Some(id), None) => What::Record(RecordKey::CheckIn { id: id.try_into()? }),
        ("rule", Some(id), None) => What::Record(RecordKey::Rule { id: id.try_into()? }),
        ("team", Some(id), None) => What::Record(RecordKey::Team { id: id.try_into()? }),
        ("template", Some(id), None) => What::Record(RecordKey::Template { id: id.try_into()? }),
        _ => return Err(Error::Bug("an event of an unknown kind")),
    };
    Ok(Event {
        seq: row.seq,
        what,
        before: scope(row.before_kind.as_deref(), row.before_id)?,
        after: scope(row.after_kind.as_deref(), row.after_id)?,
    })
}

/// What an event says that only one person hears of.
fn own(kind: &str, id: i64) -> Result<RecordKey> {
    let draft = |place| RecordKey::Draft { place };
    Ok(match kind {
        "read_mark" => RecordKey::ReadMark {
            conversation: id.try_into()?,
        },
        "thread_mark" => RecordKey::ThreadMark {
            thread: id.try_into()?,
        },
        "saved" => RecordKey::Saved {
            message: id.try_into()?,
        },
        "chat_choice" => RecordKey::ChatChoice {
            conversation: id.try_into()?,
        },
        "settings" => RecordKey::Settings,
        // Only for them is something in it that others do not have.
        "task" => RecordKey::Task { id: id.try_into()? },
        "member" => RecordKey::Member { id: id.try_into()? },
        "section" => RecordKey::Section { id: id.try_into()? },
        "saved_view" => RecordKey::SavedView { id: id.try_into()? },
        "chat_draft" => draft(DraftPlace::Conversation { id: id.try_into()? }),
        "thread_draft" => draft(DraftPlace::Thread { id: id.try_into()? }),
        "task_draft" => draft(DraftPlace::Task { id: id.try_into()? }),
        "scheduled" => RecordKey::Scheduled {
            message: id.try_into()?,
        },
        "approval" => RecordKey::Approval { id: id.try_into()? },
        "inbox_item" => RecordKey::InboxItem { id: id.try_into()? },
        _ => return Err(Error::Bug("an event of an unknown kind")),
    })
}

fn scope(kind: Option<&str>, id: Option<i64>) -> Result<Option<Scope>> {
    Ok(match (kind, id) {
        (None, None) => None,
        (Some("workspace"), Some(_)) => Some(Scope::Workspace),
        (Some("conversation"), Some(id)) => Some(Scope::Conversation { id: id.try_into()? }),
        (Some("own"), Some(_)) => Some(Scope::Own),
        (Some("goals"), Some(_)) => Some(Scope::Goals),
        (Some("project"), Some(id)) => Some(Scope::Project { id: id.try_into()? }),
        _ => return Err(Error::Bug("an event in an unknown scope")),
    })
}
