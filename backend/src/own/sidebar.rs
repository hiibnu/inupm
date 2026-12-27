//! Stars, sections, and how loud each conversation is.

use inupm_protocol::{
    Attention, ChatChoice, ConversationId, MemberId, Rank, Record, RecordKey, Scope, Section,
    SectionId, Timestamp, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::{Which, time_ahead};
use crate::{
    Result,
    projects::{is_room, title},
    tasks::{List, RESTORE_DAYS, Spot, rank_in},
    workspaces::{Change, Step, Stop, timestamp, word},
};

/// What someone chose about one conversation.
#[derive(Clone, FromRow, PartialEq)]
pub struct Choice {
    pub is_starred: bool,
    pub section_id: Option<i64>,
    pub attention: String,
    pub muted_until: Option<OffsetDateTime>,
    /// Whether the section is there.
    #[sqlx(default)]
    has_section: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            is_starred: false,
            section_id: None,
            attention: attention_name(Attention::All).to_owned(),
            muted_until: None,
            has_section: false,
        }
    }
}

pub fn attention_name(attention: Attention) -> &'static str {
    match attention {
        Attention::All => "all",
        Attention::Mentions => "mentions",
        Attention::Nothing => "nothing",
    }
}

impl Choice {
    async fn find(change: &mut Change<'_>, conversation: ConversationId) -> Result<Self> {
        let find = "
            SELECT c.is_starred, c.section_id, c.attention, c.muted_until,
                s.id IS NOT NULL AND s.deleted_at IS NULL AS has_section
            FROM chat_choices c LEFT JOIN sections s
                ON s.workspace_id = c.workspace_id AND s.id = c.section_id
            WHERE c.workspace_id = $1 AND c.member_id = $2 AND c.conversation_id = $3
        ";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let query = query
            .bind(i64::from(change.me))
            .bind(i64::from(conversation));
        let known = query.fetch_optional(&mut *change.conn).await?;
        Ok(known.unwrap_or_default())
    }

    /// Whether it says anything, and so is a record.
    fn is_something(&self) -> bool {
        self.is_starred
            || self.has_section
            || self.attention != attention_name(Attention::All)
            || self.muted_until.is_some()
    }

    pub fn put_in(&mut self, section: Option<i64>) {
        self.section_id = section;
        self.has_section = section.is_some();
    }
}

/// Changes what they chose about a conversation. Nothing happens if that is the
/// same. Whether they may must be known by now.
async fn choose(
    change: &mut Change<'_>,
    conversation: ConversationId,
    set: impl FnOnce(&mut Choice),
) -> Result<()> {
    let before = Choice::find(change, conversation).await?;
    let mut after = before.clone();
    set(&mut after);
    if after == before {
        return Ok(());
    }
    store(change, conversation, &before, &after).await
}

async fn store(
    change: &mut Change<'_>,
    conversation: ConversationId,
    before: &Choice,
    after: &Choice,
) -> Result<()> {
    let write = "
        INSERT INTO chat_choices
            (workspace_id, member_id, conversation_id, is_starred, section_id, attention,
                muted_until)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        ON CONFLICT (workspace_id, member_id, conversation_id) DO UPDATE SET
            is_starred = excluded.is_starred, section_id = excluded.section_id,
            attention = excluded.attention, muted_until = excluded.muted_until, unseen_at = NULL
    ";
    let query = sqlx::query(write).bind(change.workspace_id());
    let query = query
        .bind(i64::from(change.me))
        .bind(i64::from(conversation));
    let query = query.bind(after.is_starred).bind(after.section_id);
    let query = query.bind(&after.attention).bind(after.muted_until);
    query.execute(&mut *change.conn).await?;
    note_choice(
        change,
        conversation,
        [before.is_something(), after.is_something()],
    );
    Ok(())
}

fn note_choice(change: &mut Change<'_>, conversation: ConversationId, was_and_is: [bool; 2]) {
    let key = RecordKey::ChatChoice { conversation };
    change.personal(key, change.me, conversation, was_and_is);
}

/// The conversation that is meant, if whoever changes something sees it.
async fn seen(change: &mut Change<'_>, id: ConversationId) -> Step<ConversationId> {
    let id = change.meant(id);
    let is_seen = change.sees(Scope::Conversation { id }).await?;
    is_seen.then_some(id).ok_or(Stop::UNAVAILABLE)
}

pub async fn star(change: &mut Change<'_>, id: ConversationId, is_starred: bool) -> Step {
    let id = seen(change, id).await?;
    Ok(choose(change, id, |it| it.is_starred = is_starred).await?)
}

pub async fn put(change: &mut Change<'_>, id: ConversationId, section: Option<SectionId>) -> Step {
    let id = seen(change, id).await?;
    let section = match section {
        Some(section) => Some(Row::living(change, section).await?.id),
        None => None,
    };
    Ok(choose(change, id, |it| it.put_in(section)).await?)
}

pub async fn attend(
    change: &mut Change<'_>,
    id: ConversationId,
    to: Attention,
    muted_until: Option<Timestamp>,
) -> Step {
    let id = change.meant(id);
    let muted_until = muted_until.map(|it| time_ahead(change, it)).transpose()?;
    if !is_in(change, id).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let set = |it: &mut Choice| {
        attention_name(to).clone_into(&mut it.attention);
        it.muted_until = muted_until;
    };
    Ok(choose(change, id, set).await?)
}

async fn is_in(change: &mut Change<'_>, id: ConversationId) -> Result<bool> {
    let is_in = "
        SELECT EXISTS (
            SELECT 1 FROM conversation_members
            WHERE workspace_id = $1 AND member_id = $2 AND conversation_id = $3
        )
    ";
    let query = sqlx::query_scalar(is_in).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(i64::from(id));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Sets what a device kept, unless something is set already. What they may not
/// choose is left out.
pub async fn take(change: &mut Change<'_>, kept: &ChatChoice) -> Step {
    let id = change.meant(kept.conversation);
    if !change.sees(Scope::Conversation { id }).await? {
        return Ok(());
    }
    let before = Choice::find(change, id).await?;
    if before.is_something() {
        return Ok(());
    }
    let mut after = Choice {
        is_starred: kept.is_starred,
        ..before.clone()
    };
    if let Some(section) = kept.section {
        match Row::living(change, section).await {
            Ok(section) => after.put_in(Some(section.id)),
            Err(Stop::Refused(_)) => {}
            Err(stop) => return Err(stop),
        }
    }
    if is_in(change, id).await? {
        attention_name(kept.attention).clone_into(&mut after.attention);
        // One that is too far ahead was made by nobody.
        after.muted_until = match kept.muted_until.map(|it| time_ahead(change, it)) {
            Some(Ok(at)) => Some(at),
            Some(Err(Stop::Failed(error))) => return Err(error.into()),
            _ => None,
        };
    }
    if after.is_something() {
        store(change, id, &before, &after).await?;
    }
    Ok(())
}

/// A section of whoever changes something.
#[derive(FromRow)]
struct Row {
    id: i64,
    name: String,
    deleted_at: Option<OffsetDateTime>,
}

impl Row {
    async fn find(change: &mut Change<'_>, id: SectionId) -> Step<Self> {
        let find = "
            SELECT id, name, deleted_at FROM sections
            WHERE workspace_id = $1 AND member_id = $2 AND id = $3
        ";
        let id = change.meant_section(id);
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me)).bind(i64::from(id));
        let row = query.fetch_optional(&mut *change.conn).await?;
        row.ok_or(Stop::UNAVAILABLE)
    }

    async fn living(change: &mut Change<'_>, id: SectionId) -> Step<Self> {
        let row = Self::find(change, id).await?;
        let is_there = row.deleted_at.is_none();
        is_there.then_some(row).ok_or(Stop::UNAVAILABLE)
    }

    fn key(&self) -> Result<RecordKey> {
        let id = self.id.try_into()?;
        Ok(RecordKey::Section { id })
    }
}

/// The living section of whoever changes something, if they have it.
pub async fn is_living(change: &mut Change<'_>, id: SectionId) -> Step<Option<SectionId>> {
    match Row::living(change, id).await {
        Ok(row) => Ok(Some(row.id.try_into()?)),
        Err(Stop::Refused(_)) => Ok(None),
        Err(stop) => Err(stop),
    }
}

/// The one that has this name already, whatever its capitals.
async fn named(change: &mut Change<'_>, name: &str) -> Result<Option<i64>> {
    let find = "
        SELECT id FROM sections
        WHERE workspace_id = $1 AND member_id = $2 AND folded(name) = folded($3)
            AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(find).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(name);
    Ok(query.fetch_optional(&mut *change.conn).await?)
}

async fn has_room(change: &mut Change<'_>) -> Step {
    let count = "
        SELECT count(*) FROM sections
        WHERE workspace_id = $1 AND member_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me));
    is_room(query.fetch_one(&mut *change.conn).await?, limits::SECTIONS)
}

pub async fn create(change: &mut Change<'_>, id: SectionId, name: &str) -> Step {
    let name = title(name, limits::SECTION_NAME)?;
    if let Some(there) = named(change, &name).await? {
        let there = there.try_into()?;
        if there != id {
            change.replace_section(id, there);
        }
        return Ok(());
    }
    let is_free = "
        SELECT NOT EXISTS (SELECT 1 FROM sections WHERE workspace_id = $1 AND id = $2)
    ";
    let query = sqlx::query_scalar(is_free).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    if !query.fetch_one(&mut *change.conn).await? {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change).await?;
    let me = i64::from(change.me);
    let rank = rank_in(change, &List::SECTIONS, me, Spot::Last, id.into()).await?;
    let insert = "
        INSERT INTO sections (workspace_id, id, member_id, name, rank) VALUES ($1, $2, $3, $4, $5)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(me).bind(name);
    query.bind(rank).execute(&mut *change.conn).await?;
    change.own(RecordKey::Section { id }, [false, true]);
    Ok(())
}

pub async fn rename(change: &mut Change<'_>, id: SectionId, name: &str) -> Step {
    let name = title(name, limits::SECTION_NAME)?;
    let row = Row::living(change, id).await?;
    if row.name == name {
        return Ok(());
    }
    if named(change, &name).await?.is_some_and(|it| it != row.id) {
        return Err(Stop::TAKEN);
    }
    let update = "UPDATE sections SET name = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(name);
    query.execute(&mut *change.conn).await?;
    change.own(row.key()?, [true, true]);
    Ok(())
}

pub async fn place(change: &mut Change<'_>, id: SectionId, after: Option<SectionId>) -> Step {
    let row = Row::living(change, id).await?;
    let after = after.map(|it| i64::from(change.meant_section(it)));
    let me = i64::from(change.me);
    let spot = Spot::After(after);
    let Some(rank) = rank_in(change, &List::SECTIONS, me, spot, row.id).await? else {
        return Ok(());
    };
    let update = "UPDATE sections SET rank = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(rank);
    query.execute(&mut *change.conn).await?;
    // Room for one can take a new rank for each of the few others.
    let all = "
        SELECT id, name, deleted_at FROM sections
        WHERE workspace_id = $1 AND member_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, Row>(all).bind(change.workspace_id());
    for row in query.bind(me).fetch_all(&mut *change.conn).await? {
        change.own(row.key()?, [true, true]);
    }
    Ok(())
}

/// The conversations in a section, each with whether something else is set
/// about it.
async fn conversations_in(
    change: &mut Change<'_>,
    section: i64,
) -> Result<Vec<(ConversationId, bool)>> {
    let find = "
        SELECT conversation_id, is_starred OR attention <> 'all' OR muted_until IS NOT NULL
        FROM chat_choices WHERE workspace_id = $1 AND member_id = $2 AND section_id = $3
    ";
    let query = sqlx::query_as::<_, (i64, bool)>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(section);
    let rows = query.fetch_all(&mut *change.conn).await?.into_iter();
    rows.map(|(id, has_more)| Ok((id.try_into()?, has_more)))
        .collect()
}

pub async fn delete(change: &mut Change<'_>, id: SectionId) -> Step {
    let row = Row::find(change, id).await?;
    if row.deleted_at.is_some() {
        return Ok(());
    }
    set_deleted(change, row.id, Some(change.now)).await?;
    change.own(row.key()?, [true, false]);
    for (conversation, has_more) in conversations_in(change, row.id).await? {
        note_choice(change, conversation, [true, has_more]);
    }
    Ok(())
}

async fn set_deleted(change: &mut Change<'_>, id: i64, at: Option<OffsetDateTime>) -> Result<()> {
    let update = "UPDATE sections SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(id);
    query.bind(at).execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: SectionId) -> Step {
    let row = Row::find(change, id).await?;
    let Some(deleted_at) = row.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    let conversations = conversations_in(change, row.id).await?;
    if let Some(there) = named(change, &row.name).await? {
        let join = "
            UPDATE chat_choices SET section_id = $4
            WHERE workspace_id = $1 AND member_id = $2 AND section_id = $3
        ";
        let query = sqlx::query(join).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me)).bind(row.id).bind(there);
        query.execute(&mut *change.conn).await?;
        let delete = "DELETE FROM sections WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query(delete).bind(change.workspace_id());
        query.bind(row.id).execute(&mut *change.conn).await?;
        change.replace_section(row.id.try_into()?, there.try_into()?);
    } else {
        has_room(change).await?;
        set_deleted(change, row.id, None).await?;
        change.own(row.key()?, [false, true]);
    }
    for (conversation, had_more) in conversations {
        note_choice(change, conversation, [had_more, true]);
    }
    Ok(())
}

#[derive(FromRow)]
struct ChoiceRow {
    member_id: i64,
    conversation_id: i64,
    #[sqlx(flatten)]
    choice: Choice,
}

pub async fn load_choices(
    conn: &mut PgConnection,
    workspace: i64,
    readers: &[i64],
    conversations: &[i64],
) -> Result<Vec<(MemberId, Record)>> {
    if conversations.is_empty() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT c.member_id, c.conversation_id, c.is_starred, c.section_id, c.attention,
            c.muted_until, s.id IS NOT NULL AND s.deleted_at IS NULL AS has_section
        FROM chat_choices c LEFT JOIN sections s
            ON s.workspace_id = c.workspace_id AND s.id = c.section_id
        WHERE c.workspace_id = $1 AND c.member_id = ANY($2) AND c.conversation_id = ANY($3)
    ";
    let query = sqlx::query_as::<_, ChoiceRow>(find).bind(workspace);
    let rows = query.bind(readers).bind(conversations);
    let rows = rows.fetch_all(conn).await?.into_iter();
    let records = rows.filter(|it| it.choice.is_something()).map(|row| {
        let choice = row.choice;
        let section = choice.section_id.filter(|_| choice.has_section);
        let record = ChatChoice {
            conversation: row.conversation_id.try_into()?,
            is_starred: choice.is_starred,
            section: section.map(SectionId::try_from).transpose()?,
            attention: word(&choice.attention)?,
            muted_until: choice.muted_until.map(timestamp),
        };
        Ok((row.member_id.try_into()?, Record::ChatChoice(record)))
    });
    records.collect()
}

pub async fn load_sections(
    conn: &mut PgConnection,
    workspace: i64,
    which: Which<'_>,
) -> Result<Vec<(MemberId, Record)>> {
    if which.is_none() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT member_id, id, name, rank FROM sections
        WHERE workspace_id = $1 AND member_id = ANY($2) AND deleted_at IS NULL
            AND (id = ANY($3) OR member_id = ANY($4))
    ";
    let query = sqlx::query_as::<_, (i64, i64, String, i64)>(find).bind(workspace);
    let query = query.bind(which.readers).bind(which.ids).bind(which.whole);
    let rows = query.fetch_all(conn).await?.into_iter();
    let records = rows.map(|(member, id, name, rank)| {
        let record = Section {
            id: id.try_into()?,
            name,
            rank: Rank(rank),
        };
        Ok((member.try_into()?, Record::Section(record)))
    });
    records.collect()
}
