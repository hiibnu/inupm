//! Deals that a company wants to win. Section 115 of `docs/ARCHITECTURE.md`. Only
//! managers and whom they chose ever hear of one, so none makes an event.

pub mod contacts;

use inupm_protocol::{
    Access, Audited, Deal, DealFacts, DealId, DealStage, DeleteDeal, MemberId, ProjectId,
    RecordKey, Sales, SaveDeal, Scope, SetSalesPerson, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection, Postgres, Transaction};
use time::OffsetDateTime;

use crate::{
    Result,
    api::{App, Reader, Refused},
    audit,
    sync::Events,
    workspaces::{check_manager, is_manager, lock, moment, timestamp, visible, word},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    client: String,
    title: String,
    value: i64,
    stage: String,
    owner_id: i64,
    contact: String,
    project_id: Option<i64>,
    contact_id: Option<i64>,
    due_on: Option<i32>,
    since: OffsetDateTime,
    is_deleted: bool,
}

impl Row {
    fn deal(self) -> Result<Deal> {
        Ok(Deal {
            id: self.id.try_into()?,
            facts: DealFacts {
                client: self.client,
                title: self.title,
                value: self.value,
                stage: word(&self.stage)?,
                owner: self.owner_id.try_into()?,
                contact: self.contact,
                project: self.project_id.map(TryInto::try_into).transpose()?,
                person: self.contact_id.map(TryInto::try_into).transpose()?,
                due: self.due_on.map(TryInto::try_into).transpose()?,
            },
            since: timestamp(self.since),
        })
    }
}

/// Whether someone sees the deals, and so can take care of one.
async fn takes_part(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    member: MemberId,
) -> Result<bool> {
    let find = "
        SELECT access, sees_sales FROM members WHERE workspace_id = $1 AND id = $2 AND is_active
    ";
    let query = sqlx::query_as::<_, (String, bool)>(find).bind(i64::from(workspace));
    let found = query.bind(i64::from(member)).fetch_optional(conn).await?;
    let Some((access, is_chosen)) = found else {
        return Ok(false);
    };
    let access = word::<Access>(&access)?;
    Ok(is_manager(access) || is_chosen && access != Access::Guest)
}

async fn check(conn: &mut PgConnection, reader: Reader) -> Result<(), Refused> {
    let may = takes_part(conn, reader.workspace, reader.member).await?;
    may.then_some(()).ok_or(Refused::Unavailable)
}

pub async fn list(app: &App, reader: Reader) -> Result<Sales, Refused> {
    let mut tx = app
        .pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    check(&mut tx, reader).await?;
    let find = "
        SELECT id, client, title, value, stage, owner_id, contact, project_id, contact_id,
            due_on, since, false AS is_deleted
        FROM deals
        WHERE workspace_id = $1 AND deleted_at IS NULL ORDER BY since DESC, id DESC
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(reader.workspace));
    let rows = query.fetch_all(&mut *tx).await?;
    let find = "
        SELECT id FROM members
        WHERE workspace_id = $1 AND sees_sales AND is_active AND access <> 'guest' ORDER BY id
    ";
    let query = sqlx::query_scalar::<_, i64>(find).bind(i64::from(reader.workspace));
    let people = query.fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let deals = rows
        .into_iter()
        .map(Row::deal)
        .collect::<Result<Vec<_>>>()?;
    let people = people.into_iter().map(MemberId::try_from);
    let people = people.collect::<Result<_, _>>()?;
    Ok(Sales { deals, people })
}

/// Opens a transaction with the lock held, if the reader sees the deals.
async fn open(app: &App, reader: Reader) -> Result<Transaction<'static, Postgres>, Refused> {
    let mut tx = app.pool.begin().await?;
    lock(&mut tx, reader.workspace)
        .await?
        .ok_or(Refused::Unavailable)?;
    check(&mut tx, reader).await?;
    Ok(tx)
}

/// One line as it is stored.
fn line(typed: &str, most: usize) -> Result<String, Refused> {
    let line = limits::clean_title(typed);
    let is_right = limits::fits(&line, most) && !line.chars().any(char::is_control);
    is_right.then_some(line).ok_or(Refused::MALFORMED)
}

/// The facts as they are stored, with the word for the stage.
fn clean(mut facts: DealFacts) -> Result<(DealFacts, &'static str), Refused> {
    let stage = match facts.stage {
        DealStage::Lead => "lead",
        DealStage::Proposal => "proposal",
        DealStage::Negotiation => "negotiation",
        DealStage::Won => "won",
        DealStage::Lost => "lost",
        DealStage::Unknown => return Err(Refused::MALFORMED),
    };
    if !(0..=limits::DEAL_VALUE).contains(&facts.value) {
        return Err(Refused::MALFORMED);
    }
    facts.client = line(&facts.client, limits::DEAL_CLIENT)?;
    facts.title = line(&facts.title, limits::DEAL_TITLE)?;
    if facts.client.is_empty() || facts.title.is_empty() {
        return Err(Refused::MALFORMED);
    }
    facts.contact = line(&facts.contact, limits::DEAL_CONTACT)?;
    Ok((facts, stage))
}

async fn sees_project(conn: &mut PgConnection, reader: Reader, id: ProjectId) -> Result<bool> {
    let scope = Scope::Project { id };
    let (scopes, who) = ([scope].into(), [reader.member]);
    let seen = visible(conn, reader.workspace, &who, Some(&scopes)).await?;
    Ok(seen.sees(reader.member, scope))
}

/// What a deal is, or was before it was deleted, and whether it is there.
async fn known(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    id: DealId,
) -> Result<(Option<DealFacts>, bool)> {
    let find = "
        SELECT id, client, title, value, stage, owner_id, contact, project_id, contact_id,
            due_on, since, deleted_at IS NOT NULL AS is_deleted
        FROM deals WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(workspace));
    let known = query.bind(i64::from(id)).fetch_optional(conn).await?;
    let is_live = known.as_ref().is_some_and(|it| !it.is_deleted);
    let facts = known.map(Row::deal).transpose()?.map(|it| it.facts);
    Ok((facts, is_live))
}

/// Whether all that a deal is about to point to can be chosen. What it had before
/// may stay.
async fn can_point(
    conn: &mut PgConnection,
    reader: Reader,
    had: Option<&DealFacts>,
    to: &DealFacts,
) -> Result<bool> {
    let workspace = reader.workspace;
    if had.map(|it| it.owner) != Some(to.owner) && !takes_part(conn, workspace, to.owner).await? {
        return Ok(false);
    }
    let project = to
        .project
        .filter(|_| had.and_then(|it| it.project) != to.project);
    if let Some(project) = project
        && !sees_project(conn, reader, project).await?
    {
        return Ok(false);
    }
    let person = to
        .person
        .filter(|_| had.and_then(|it| it.person) != to.person);
    match person {
        Some(person) => contacts::is_there(conn, workspace, person).await,
        None => Ok(true),
    }
}

/// Writes a deal down, changes it, or brings it back. Asking twice does no harm.
pub async fn save(
    app: &App,
    reader: Reader,
    id: DealId,
    wanted: SaveDeal,
) -> Result<Sales, Refused> {
    let (to, stage) = clean(wanted.to)?;
    let turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let workspace = i64::from(reader.workspace);
    let (before, is_live) = known(&mut tx, reader.workspace, id).await?;
    if !is_live || before.as_ref() != Some(&to) {
        // Someone else changed or deleted it meanwhile.
        if wanted.from.as_ref() != before.as_ref().filter(|_| is_live) {
            return Err(Refused::Changed);
        }
        if !can_point(&mut tx, reader, before.as_ref(), &to).await? {
            return Err(Refused::Changed);
        }
        if !is_live {
            let count = "SELECT count(*) FROM deals WHERE workspace_id = $1 AND deleted_at IS NULL";
            let query = sqlx::query_scalar::<_, i64>(count).bind(workspace);
            if query.fetch_one(&mut *tx).await? >= i64::try_from(limits::DEALS)? {
                return Err(Refused::OverQuota);
            }
        }
        let now = moment(&mut tx).await?;
        let store = "
            INSERT INTO deals AS d (workspace_id, id, client, title, value, stage, owner_id, since,
                contact, project_id, contact_id, due_on)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
            ON CONFLICT (workspace_id, id) DO UPDATE SET client = excluded.client,
                title = excluded.title, value = excluded.value, stage = excluded.stage,
                owner_id = excluded.owner_id, deleted_at = NULL,
                contact = excluded.contact, project_id = excluded.project_id,
                contact_id = excluded.contact_id, due_on = excluded.due_on,
                since = CASE WHEN d.stage = excluded.stage THEN d.since ELSE excluded.since END
        ";
        let query = sqlx::query(store).bind(workspace).bind(i64::from(id));
        let query = query.bind(&to.client).bind(&to.title).bind(to.value);
        let query = query.bind(stage).bind(i64::from(to.owner)).bind(now);
        let query = query.bind(&to.contact).bind(to.project.map(i64::from));
        let query = query
            .bind(to.person.map(i64::from))
            .bind(to.due.map(i32::from));
        query.execute(&mut *tx).await?;
    }
    tx.commit().await?;
    drop(turn);
    list(app, reader).await
}

/// Only what somebody saw, because they may bring just that back.
pub async fn delete(
    app: &App,
    reader: Reader,
    id: DealId,
    wanted: DeleteDeal,
) -> Result<Sales, Refused> {
    let turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let (before, is_live) = known(&mut tx, reader.workspace, id).await?;
    if is_live {
        if before != Some(wanted.from) {
            return Err(Refused::Changed);
        }
        let delete = "
            UPDATE deals SET deleted_at = clock_timestamp() WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query(delete).bind(i64::from(reader.workspace));
        query.bind(i64::from(id)).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    drop(turn);
    list(app, reader).await
}

/// Must run in a task of its own, like a batch.
pub async fn set_person(app: &App, reader: Reader, to: SetSalesPerson) -> Result<Sales, Refused> {
    let turn = app.turn(reader.workspace).await?;
    let done = choose(app, reader, to).await;
    // Also after an error, which may hide a commit that went through.
    app.hub.wake(reader.workspace);
    drop(turn);
    done?;
    list(app, reader).await
}

async fn choose(app: &App, reader: Reader, to: SetSalesPerson) -> Result<(), Refused> {
    let SetSalesPerson { member, is_in } = to;
    let workspace = reader.workspace;
    let mut tx = app.pool.begin().await?;
    let seq = lock(&mut tx, workspace).await?;
    let seq = seq.ok_or(Refused::Unavailable)?;
    check_manager(&mut tx, reader).await?;
    let update = "
        UPDATE members SET sees_sales = $3 WHERE workspace_id = $1 AND id = $2
            AND sees_sales <> $3 AND (NOT $3 OR is_active AND access <> 'guest')
    ";
    let query = sqlx::query(update).bind(i64::from(workspace));
    let query = query.bind(i64::from(member)).bind(is_in);
    if query.execute(&mut *tx).await?.rows_affected() > 0 {
        let what = Audited::SalesAccess {
            member,
            is_on: is_in,
        };
        audit::note(&mut tx, workspace, reader.member, what).await?;
        // Nobody else hears of it, see `for_reader`.
        let mut events = Events::default();
        let here = Some(Scope::Workspace);
        events.note(RecordKey::Member { id: member }, Some(member), here, here);
        let now = moment(&mut tx).await?;
        events.store(&mut tx, workspace, seq, now).await?;
    }
    tx.commit().await?;
    Ok(())
}
