//! A new workspace with everything it begins with.

use inupm_protocol::{
    Access, ConversationId, MemberId, Membership, NewWorkspace, WorkspaceId, limits,
};
use sqlx::PgConnection;
use time::OffsetDateTime;

use super::{Mint, managing::access_word};
use crate::{
    Result,
    api::{App, Refused},
    auth::{self, Limit},
};

const FOR_ACCOUNT: i32 = 10;

/// The same key again answers with the same workspace.
pub async fn found(app: &App, account: i64, wanted: &NewWorkspace) -> Result<Membership, Refused> {
    let is_title = |text: &str, most| {
        !text.is_empty() && limits::fits(text, most) && limits::clean_title(text) == text
    };
    let is_good = is_title(&wanted.name, limits::WORKSPACE_NAME)
        && is_title(&wanted.project, limits::PROJECT_NAME)
        && is_title(&wanted.person, limits::PERSON_NAME)
        && is_title(&wanted.channel, limits::CHANNEL_NAME)
        && inupm_domain::channel_name(&wanted.channel) == wanted.channel;
    if !is_good {
        return Err(Refused::MALFORMED);
    }
    let mut tx = app.pool.begin().await?;
    let key = &wanted.key.as_bytes()[..];
    // Waits for the same request if that one is not done yet.
    let insert = "
        INSERT INTO workspaces (name, founder_id, founding_key) VALUES ($1, $2, $3)
        ON CONFLICT (founder_id, founding_key) DO NOTHING RETURNING id
    ";
    let query = sqlx::query_scalar::<_, i64>(insert).bind(&wanted.name);
    let made = query
        .bind(account)
        .bind(key)
        .fetch_optional(&mut *tx)
        .await?;
    let id = if let Some(id) = made {
        let account_key = account.to_be_bytes();
        let limit = Limit {
            kind: "workspace_account",
            of: vec![&account_key],
            most: FOR_ACCOUNT,
        };
        auth::count_all(&mut tx, &app.keys, 1, &[limit]).await?;
        let company = Company::begin(&mut tx, &app.mint, id.try_into()?).await?;
        let person = &wanted.person;
        let founder = company
            .member(&mut tx, account, person, Access::Owner)
            .await?;
        auth::remember_name(&mut tx, account, person).await?;
        let prefix = inupm_domain::prefix_of(&wanted.project);
        company
            .project(&mut tx, &wanted.project, &prefix, None)
            .await?;
        company
            .channel(&mut tx, &wanted.channel, false, &[founder])
            .await?;
        id
    } else {
        let known = "SELECT id FROM workspaces WHERE founder_id = $1 AND founding_key = $2";
        let query = sqlx::query_scalar(known).bind(account).bind(key);
        query.fetch_one(&mut *tx).await?
    };
    let membership = auth::memberships(&mut tx, account, Some(id.try_into()?)).await?;
    tx.commit().await?;
    membership.into_iter().next().ok_or(Refused::Unavailable)
}

/// A workspace that nobody else can know before the commit, so its counter needs
/// no lock and nothing in it makes an event.
pub struct Company<'a> {
    pub id: WorkspaceId,
    mint: &'a Mint,
}

impl<'a> Company<'a> {
    pub async fn begin(conn: &mut PgConnection, mint: &'a Mint, id: WorkspaceId) -> Result<Self> {
        let insert = "INSERT INTO workspace_counters (workspace_id) VALUES ($1)";
        let query = sqlx::query(insert).bind(i64::from(id));
        query.execute(conn).await?;
        Ok(Self { id, mint })
    }

    pub async fn member(
        &self,
        conn: &mut PgConnection,
        account: i64,
        name: &str,
        access: Access,
    ) -> Result<MemberId> {
        add_member(conn, self.id, account, name, access).await
    }

    /// The first person leads it.
    pub async fn channel(
        &self,
        conn: &mut PgConnection,
        name: &str,
        is_private: bool,
        members: &[MemberId],
    ) -> Result<()> {
        let id = u64::from(self.mint.next(OffsetDateTime::now_utc())?);
        let id = i64::from(ConversationId::try_from(id)?);
        let insert = "
            INSERT INTO conversations (workspace_id, id, kind, name, is_private, last_place)
            VALUES ($1, $2, 'channel', $3, $4, cardinality($5::bigint[]))
        ";
        let members: Vec<_> = members.iter().copied().map(i64::from).collect();
        let query = sqlx::query(insert).bind(i64::from(self.id)).bind(id);
        let query = query.bind(name).bind(is_private).bind(&members);
        query.execute(&mut *conn).await?;
        let insert = "
            INSERT INTO conversation_members
                (workspace_id, conversation_id, member_id, place, is_manager)
            SELECT $1, $2, member, nth, nth = 1
            FROM unnest($3::bigint[]) WITH ORDINALITY AS people (member, nth)
        ";
        let query = sqlx::query(insert).bind(i64::from(self.id)).bind(id);
        query.bind(&members).execute(conn).await?;
        Ok(())
    }

    pub async fn project(
        &self,
        conn: &mut PgConnection,
        name: &str,
        prefix: &str,
        keeper: Option<MemberId>,
    ) -> Result<()> {
        let id = self.mint.next_project(OffsetDateTime::now_utc())?;
        let id = i64::from(id);
        let insert = "
            INSERT INTO projects (workspace_id, id, name, prefix, keeper_id)
            VALUES ($1, $2, $3, $4, $5)
        ";
        let query = sqlx::query(insert).bind(i64::from(self.id)).bind(id);
        let query = query.bind(name).bind(prefix).bind(keeper.map(i64::from));
        query.execute(&mut *conn).await?;
        // The application derives the number of a standard stage from its kind.
        let insert = "
            INSERT INTO stages (workspace_id, id, project_id, kind, place)
            SELECT $1, $2 * 10 + number, $2, kind, number
            FROM (VALUES (0, 'not_started'), (1, 'in_progress'), (2, 'in_review'),
                (3, 'blocked'), (4, 'done')) AS standard (number, kind)
        ";
        let query = sqlx::query(insert).bind(i64::from(self.id)).bind(id);
        query.execute(conn).await?;
        Ok(())
    }
}

pub async fn add_member(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    account: i64,
    name: &str,
    access: Access,
) -> Result<MemberId> {
    let insert = "
        INSERT INTO members (workspace_id, account_id, name, access)
        VALUES ($1, $2, $3, $4) RETURNING id
    ";
    let query = sqlx::query_scalar::<_, i64>(insert).bind(i64::from(workspace));
    let query = query.bind(account).bind(name).bind(access_word(access)?);
    Ok(query.fetch_one(conn).await?.try_into()?)
}
