//! Whom a company sells to. The same people see them as the deals, and nobody
//! hears of a change.

use inupm_protocol::{
    ContactFacts, ContactId, DeleteContact, SalesContact, SalesContacts, SaveContact, WorkspaceId,
    limits,
};
use sqlx::{FromRow, PgConnection};

use super::{check, line, open};
use crate::{
    Result,
    api::{App, Reader, Refused},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    name: String,
    client: String,
    job: String,
    phone: String,
    email: String,
    is_deleted: bool,
}

impl Row {
    fn facts(self) -> ContactFacts {
        ContactFacts {
            name: self.name,
            client: self.client,
            job: self.job,
            phone: self.phone,
            email: self.email,
        }
    }

    fn contact(self) -> Result<SalesContact> {
        Ok(SalesContact {
            id: self.id.try_into()?,
            facts: self.facts(),
        })
    }
}

pub async fn list(app: &App, reader: Reader) -> Result<SalesContacts, Refused> {
    let mut tx = app
        .pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    check(&mut tx, reader).await?;
    let find = "
        SELECT id, name, client, job, phone, email, false AS is_deleted FROM sales_contacts
        WHERE workspace_id = $1 AND deleted_at IS NULL ORDER BY folded(name), id
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(reader.workspace));
    let rows = query.fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let contacts = rows.into_iter().map(Row::contact);
    let contacts = contacts.collect::<Result<_>>()?;
    Ok(SalesContacts { contacts })
}

fn clean(mut facts: ContactFacts) -> Result<ContactFacts, Refused> {
    facts.name = line(&facts.name, limits::CONTACT_NAME)?;
    if facts.name.is_empty() {
        return Err(Refused::MALFORMED);
    }
    facts.client = line(&facts.client, limits::DEAL_CLIENT)?;
    facts.job = line(&facts.job, limits::CONTACT_JOB)?;
    facts.phone = line(&facts.phone, limits::CONTACT_PHONE)?;
    facts.email = line(&facts.email, limits::CONTACT_EMAIL)?;
    Ok(facts)
}

/// What a contact is, or was before it was deleted, and whether it is there.
async fn known(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    id: ContactId,
) -> Result<(Option<ContactFacts>, bool)> {
    let find = "
        SELECT id, name, client, job, phone, email, deleted_at IS NOT NULL AS is_deleted
        FROM sales_contacts WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(workspace));
    let known = query.bind(i64::from(id)).fetch_optional(conn).await?;
    let is_live = known.as_ref().is_some_and(|it| !it.is_deleted);
    Ok((known.map(Row::facts), is_live))
}

/// Whether a deal can get this one.
pub(super) async fn is_there(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    id: ContactId,
) -> Result<bool> {
    Ok(known(conn, workspace, id).await?.1)
}

/// Writes a contact down, changes it, or brings it back. Asking twice does no harm.
pub async fn save(
    app: &App,
    reader: Reader,
    id: ContactId,
    wanted: SaveContact,
) -> Result<SalesContacts, Refused> {
    let to = clean(wanted.to)?;
    let turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let workspace = i64::from(reader.workspace);
    let (before, is_live) = known(&mut tx, reader.workspace, id).await?;
    let before = before.filter(|_| is_live);
    if before.as_ref() != Some(&to) {
        // Someone else changed or deleted it meanwhile.
        if wanted.from != before {
            return Err(Refused::Changed);
        }
        if !is_live {
            let count = "
                SELECT count(*) FROM sales_contacts WHERE workspace_id = $1 AND deleted_at IS NULL
            ";
            let query = sqlx::query_scalar::<_, i64>(count).bind(workspace);
            if query.fetch_one(&mut *tx).await? >= i64::try_from(limits::CONTACTS)? {
                return Err(Refused::OverQuota);
            }
        }
        let store = "
            INSERT INTO sales_contacts (workspace_id, id, name, client, job, phone, email)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (workspace_id, id) DO UPDATE SET name = excluded.name,
                client = excluded.client, job = excluded.job, phone = excluded.phone,
                email = excluded.email, deleted_at = NULL
        ";
        let query = sqlx::query(store).bind(workspace).bind(i64::from(id));
        let query = query.bind(&to.name).bind(&to.client).bind(&to.job);
        let query = query.bind(&to.phone).bind(&to.email);
        query.execute(&mut *tx).await?;
    }
    tx.commit().await?;
    drop(turn);
    list(app, reader).await
}

/// Its deals keep it, so that they have it again when it comes back.
pub async fn delete(
    app: &App,
    reader: Reader,
    id: ContactId,
    wanted: DeleteContact,
) -> Result<SalesContacts, Refused> {
    let turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let (before, is_live) = known(&mut tx, reader.workspace, id).await?;
    if is_live {
        if before != Some(wanted.from) {
            return Err(Refused::Changed);
        }
        let delete = "
            UPDATE sales_contacts SET deleted_at = clock_timestamp()
            WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query(delete).bind(i64::from(reader.workspace));
        query.bind(i64::from(id)).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    drop(turn);
    list(app, reader).await
}
