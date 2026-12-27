//! Words that are not sent yet. Nothing in here ever drops any that the device
//! that sends a command did not know of.

use inupm_protocol::{
    ConversationId, Draft, DraftPlace, MemberId, OtherWords, Record, RecordKey, Scope, Seq,
    Timestamp, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use crate::{
    Result,
    chat::root_of,
    projects::is_room,
    sync::Events,
    tasks::living_projects,
    workspaces::{Change, Step, Stop, time_of, timestamp},
};

/// The three columns of a place, of which one is filled.
#[derive(Clone, Copy)]
struct Columns {
    conversation: Option<i64>,
    thread: Option<i64>,
    task: Option<i64>,
}

impl Columns {
    fn new(place: DraftPlace) -> Step<Self> {
        let mut columns = Self {
            conversation: None,
            thread: None,
            task: None,
        };
        match place {
            DraftPlace::Conversation { id } => columns.conversation = Some(id.into()),
            DraftPlace::Thread { id } => columns.thread = Some(id.into()),
            DraftPlace::Task { id } => columns.task = Some(id.into()),
            DraftPlace::Unknown => return Err(Stop::UNSUPPORTED),
        }
        Ok(columns)
    }
}

/// The words of one person in one place.
#[derive(Clone, Debug, PartialEq)]
struct Words {
    version: i64,
    text: String,
    written_at: OffsetDateTime,
    others: Vec<OtherWords>,
}

/// What `SetDraft` brings, under the number that it gets.
struct Written<'a> {
    version: i64,
    text: &'a str,
    at: OffsetDateTime,
    over: Option<i64>,
}

impl Words {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.others.is_empty()
    }

    /// The table of section 61, without its first two lines.
    fn write(&mut self, new: &Written<'_>) -> Step {
        let other = self.others.iter().position(|it| {
            let version = i64::try_from(it.version.0).ok();
            version.is_some() && version == new.over
        });
        let is_over_text = new.over == Some(self.version);
        // Whoever clears other words than these did not see them.
        let is_known = new.text == self.text || new.text.is_empty();
        if !is_over_text && other.is_none() && is_known {
            return Ok(());
        }
        // Two under one number could not be told apart.
        let mut versions = self.others.iter().map(|it| it.version.0);
        let is_twice =
            self.version == new.version || versions.any(|it| i64::try_from(it) == Ok(new.version));
        if is_twice && !new.text.is_empty() {
            return Err(Stop::INVALID);
        }
        if is_over_text {
            new.text.clone_into(&mut self.text);
            self.version = new.version;
            self.written_at = new.at;
        } else if let Some(nth) = other {
            self.others.remove(nth);
            if !new.text.is_empty() {
                self.push(new.version, new.text.to_owned())?;
            }
        } else if self.text.is_empty() || new.at > self.written_at {
            let (version, lost) = (self.version, std::mem::take(&mut self.text));
            new.text.clone_into(&mut self.text);
            self.version = new.version;
            self.written_at = new.at;
            if !lost.is_empty() {
                self.push(version, lost)?;
            }
        } else {
            self.push(new.version, new.text.to_owned())?;
        }
        Ok(())
    }

    fn push(&mut self, version: i64, text: String) -> Step {
        if self.others.len() >= limits::DRAFT_OTHERS {
            return Err(Stop::FULL);
        }
        let version = Seq(u64::try_from(version).map_err(crate::Error::from)?);
        self.others.push(OtherWords { version, text });
        self.others.sort_by_key(|it| it.version.0);
        Ok(())
    }
}

type WordsRow = (i64, String, OffsetDateTime, Json<Vec<OtherWords>>);

async fn find(change: &mut Change<'_>, at: Columns) -> Result<Option<Words>> {
    let find = "
        SELECT version, body, written_at, others FROM drafts
        WHERE workspace_id = $1 AND member_id = $2 AND conversation_id IS NOT DISTINCT FROM $3
            AND thread_id IS NOT DISTINCT FROM $4 AND task_id IS NOT DISTINCT FROM $5
    ";
    let query = sqlx::query_as::<_, WordsRow>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(at.conversation);
    let query = query.bind(at.thread).bind(at.task);
    let row = query.fetch_optional(&mut *change.conn).await?;
    Ok(row.map(|(version, text, written_at, Json(others))| Words {
        version,
        text,
        written_at,
        others,
    }))
}

/// Notes the change, and removes the row if nothing is left in it.
async fn store(
    change: &mut Change<'_>,
    place: DraftPlace,
    at: Columns,
    words: &Words,
    is_new: bool,
) -> Result<()> {
    change.own(RecordKey::Draft { place }, [!is_new, !words.is_empty()]);
    if words.is_empty() {
        let delete = "
            DELETE FROM drafts
            WHERE workspace_id = $1 AND member_id = $2
                AND conversation_id IS NOT DISTINCT FROM $3
                AND thread_id IS NOT DISTINCT FROM $4 AND task_id IS NOT DISTINCT FROM $5
        ";
        let query = sqlx::query(delete).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me)).bind(at.conversation);
        let query = query.bind(at.thread).bind(at.task);
        query.execute(&mut *change.conn).await?;
        return Ok(());
    }
    let write = "
        INSERT INTO drafts
            (workspace_id, member_id, conversation_id, thread_id, task_id, version, body,
                written_at, others)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
        ON CONFLICT ON CONSTRAINT one_draft_in_a_place DO UPDATE SET
            version = excluded.version, body = excluded.body, written_at = excluded.written_at,
            others = excluded.others
    ";
    let query = sqlx::query(write).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(at.conversation);
    let query = query.bind(at.thread).bind(at.task).bind(words.version);
    let query = query.bind(&words.text).bind(words.written_at);
    query
        .bind(Json(&words.others))
        .execute(&mut *change.conn)
        .await?;
    Ok(())
}

/// The place that is meant.
fn meant(change: &Change<'_>, place: DraftPlace) -> DraftPlace {
    match place {
        DraftPlace::Conversation { id } => DraftPlace::Conversation {
            id: change.meant(id),
        },
        place => place,
    }
}

async fn is_seen(change: &mut Change<'_>, place: DraftPlace) -> Result<bool> {
    let scope = match place {
        DraftPlace::Conversation { id } => Some(Scope::Conversation { id }),
        DraftPlace::Thread { id } => {
            let root = root_of(change, id).await?;
            root.map(|id| Scope::Conversation { id })
        }
        DraftPlace::Task { id } => {
            let living = living_projects(change.conn, change.workspace, &[id]).await?;
            let project = living.first().map(|it| it.1);
            project.map(|id| Scope::Project { id })
        }
        DraftPlace::Unknown => None,
    };
    match scope {
        Some(scope) => change.sees(scope).await,
        None => Ok(false),
    }
}

pub async fn set(
    change: &mut Change<'_>,
    place: DraftPlace,
    text: &str,
    written_at: Timestamp,
    over: Option<Seq>,
) -> Step {
    if !limits::fits(text, limits::MESSAGE) {
        return Err(Stop::INVALID);
    }
    let place = meant(change, place);
    let at = Columns::new(place)?;
    if !text.is_empty() && !is_seen(change, place).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let new = Written {
        version: change.next_seq,
        text,
        at: time_of(written_at)?.min(change.now),
        // One that no database could hold is none that anyone was told.
        over: over.and_then(|it| i64::try_from(it.0).ok()),
    };
    let Some(before) = find(change, at).await? else {
        if text.is_empty() {
            return Ok(());
        }
        let count = "SELECT count(*) FROM drafts WHERE workspace_id = $1 AND member_id = $2";
        let query = sqlx::query_scalar(count).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me));
        is_room(query.fetch_one(&mut *change.conn).await?, limits::DRAFTS)?;
        let words = Words {
            version: new.version,
            text: text.to_owned(),
            written_at: new.at,
            others: Vec::new(),
        };
        return Ok(store(change, place, at, &words, true).await?);
    };
    let mut after = before.clone();
    after.write(&new)?;
    if after != before {
        store(change, place, at, &after, false).await?;
    }
    Ok(())
}

pub async fn drop_words(change: &mut Change<'_>, place: DraftPlace, version: Seq) -> Step {
    let place = meant(change, place);
    let at = Columns::new(place)?;
    let Some(before) = find(change, at).await? else {
        return Ok(());
    };
    let mut after = before.clone();
    after.others.retain(|it| it.version != version);
    if after != before {
        store(change, place, at, &after, false).await?;
    }
    Ok(())
}

/// Places by their kinds.
#[derive(Default)]
pub struct Places {
    pub conversations: Vec<i64>,
    pub threads: Vec<i64>,
    pub tasks: Vec<i64>,
}

#[derive(FromRow)]
struct Row {
    member_id: i64,
    conversation_id: Option<i64>,
    thread_id: Option<i64>,
    task_id: Option<i64>,
    /// Of the thread.
    around: Option<i64>,
    version: i64,
    body: String,
    written_at: OffsetDateTime,
    others: Json<Vec<OtherWords>>,
}

pub async fn load(
    conn: &mut PgConnection,
    workspace: i64,
    readers: &[i64],
    places: &Places,
    whole: &[i64],
) -> Result<Vec<(MemberId, Record)>> {
    let Places {
        conversations,
        threads,
        tasks,
    } = places;
    let is_none = [conversations, threads, tasks]
        .iter()
        .all(|it| it.is_empty());
    if is_none && whole.is_empty() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT d.member_id, d.conversation_id, d.thread_id, d.task_id,
            m.conversation_id AS around, d.version, d.body, d.written_at, d.others
        FROM drafts d LEFT JOIN messages m
            ON m.workspace_id = d.workspace_id AND m.id = d.thread_id
        WHERE d.workspace_id = $1 AND d.member_id = ANY($2)
            AND (d.conversation_id = ANY($3) OR d.thread_id = ANY($4) OR d.task_id = ANY($5)
                OR d.member_id = ANY($6))
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(workspace);
    let query = query.bind(readers).bind(conversations).bind(threads);
    let rows = query.bind(tasks).bind(whole).fetch_all(conn).await?;
    let records = rows.into_iter().map(|row| {
        let place = place_of(row.conversation_id, row.thread_id, row.task_id)?;
        let record = Draft {
            place,
            conversation: row.around.map(ConversationId::try_from).transpose()?,
            version: Seq(row.version.try_into()?),
            text: row.body,
            written_at: timestamp(row.written_at),
            others: row.others.0,
        };
        Ok((row.member_id.try_into()?, Record::Draft(record)))
    });
    records.collect()
}

fn place_of(
    conversation: Option<i64>,
    thread: Option<i64>,
    task: Option<i64>,
) -> Result<DraftPlace> {
    Ok(match (conversation, thread, task) {
        (Some(id), _, _) => DraftPlace::Conversation { id: id.try_into()? },
        (_, Some(id), _) => DraftPlace::Thread { id: id.try_into()? },
        (_, _, Some(id)) => DraftPlace::Task { id: id.try_into()? },
        _ => return Err(crate::Error::Bug("a draft nowhere")),
    })
}

/// Before these messages go for good: the drafts of replies to them go along.
pub async fn forget_of_threads(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    messages: &[i64],
    events: &mut Events,
) -> Result<()> {
    let delete = "
        DELETE FROM drafts WHERE workspace_id = $1 AND thread_id = ANY($2)
        RETURNING member_id, conversation_id, thread_id, task_id
    ";
    let query = sqlx::query_as(delete).bind(i64::from(workspace));
    let gone = query.bind(messages).fetch_all(conn).await?;
    note_gone(gone, events)
}

/// The same for tasks.
pub async fn forget_of_tasks(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    tasks: &[i64],
    events: &mut Events,
) -> Result<()> {
    let delete = "
        DELETE FROM drafts WHERE workspace_id = $1 AND task_id = ANY($2)
        RETURNING member_id, conversation_id, thread_id, task_id
    ";
    let query = sqlx::query_as(delete).bind(i64::from(workspace));
    let gone = query.bind(tasks).fetch_all(conn).await?;
    note_gone(gone, events)
}

/// A member, and the three columns of a place.
pub(super) type Gone = (i64, Option<i64>, Option<i64>, Option<i64>);

pub(super) fn note_gone(gone: Vec<Gone>, events: &mut Events) -> Result<()> {
    for (member, conversation, thread, task) in gone {
        let place = place_of(conversation, thread, task)?;
        let member = Some(member.try_into()?);
        events.note(RecordKey::Draft { place }, member, Some(Scope::Own), None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(second).unwrap()
    }

    /// "a" of version 3, written at 10, next to "b" of version 2.
    fn words() -> Words {
        Words {
            version: 3,
            text: "a".to_owned(),
            written_at: at(10),
            others: vec![OtherWords {
                version: Seq(2),
                text: "b".to_owned(),
            }],
        }
    }

    /// The text and the others after someone wrote.
    fn after(text: &str, second: i64, over: Option<i64>) -> String {
        let mut words = words();
        let new = Written {
            version: 9,
            text,
            at: at(second),
            over,
        };
        words.write(&new).unwrap_or_else(|_| panic!("refused"));
        let mut shown = format!("{}{}", words.version, words.text);
        for other in &words.others {
            shown = format!("{shown} {}{}", other.version.0, other.text);
        }
        shown
    }

    #[test]
    fn no_words_are_lost_that_the_writer_did_not_know() {
        assert_eq!(after("c", 1, Some(3)), "9c 2b");
        assert_eq!(after("", 1, Some(3)), "9 2b");
        assert_eq!(after("c", 1, Some(2)), "3a 9c");
        assert_eq!(after("", 99, Some(2)), "3a");
        assert_eq!(after("a", 99, None), "3a 2b");
        assert_eq!(after("c", 11, None), "9c 2b 3a");
        assert_eq!(after("c", 10, Some(1)), "3a 2b 9c");
        assert_eq!(after("", 99, Some(1)), "3a 2b");
    }

    #[test]
    fn a_sixth_text_is_too_many_and_one_number_names_one_text() {
        let mut words = words();
        let new = |version, text| Written {
            version,
            text,
            at: at(1),
            over: None,
        };
        for (version, text) in (4..).zip(["c", "d", "e", "f"]) {
            assert!(words.write(&new(version, text)).is_ok());
        }
        let reason = |done: Step| match done {
            Err(Stop::Refused(reason)) => Some(reason),
            _ => None,
        };
        let full = Some(inupm_protocol::RefusalReason::Full);
        assert_eq!(reason(words.write(&new(9, "g"))), full);
        words.others.truncate(1);
        assert!(words.write(&new(9, "g")).is_ok());
        let invalid = Some(inupm_protocol::RefusalReason::Invalid);
        assert_eq!(reason(words.write(&new(9, "h"))), invalid);
    }
}
