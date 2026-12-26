//! Two companies to try things out with. Not part of a release build.

use inupm_protocol::{ConversationId, MemberId, WorkspaceId};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;

use crate::{Result, auth::Token, workspaces::Mint};

/// Someone with a session.
pub struct Seeded {
    pub name: &'static str,
    pub workspace: WorkspaceId,
    pub member: MemberId,
    pub token: String,
}

/// Adds both companies, each time new ones.
pub async fn dev_seed(pool: &PgPool) -> Result<Vec<Seeded>> {
    let mint = Mint::default();
    let mut tx = pool.begin().await?;
    let rakit = Company::add(&mut tx, &mint, "Rakit").await?;
    let rani = rakit.person(&mut tx, "Rani", "owner").await?;
    let dewi = rakit.person(&mut tx, "Dewi", "member").await?;
    let budi = rakit.person(&mut tx, "Budi", "member").await?;
    let [r, d, b] = [&rani, &dewi, &budi].map(|it| it.member);
    rakit.channel(&mut tx, "umum", false, &[r, d, b]).await?;
    rakit.channel(&mut tx, "keuangan", true, &[r, d]).await?;
    rakit.project(&mut tx, "Gudang", "GD", None).await?;
    rakit.project(&mut tx, "Pribadi", "PR", Some(r)).await?;

    let lain = Company::add(&mut tx, &mint, "Lain").await?;
    let sari = lain.person(&mut tx, "Sari", "owner").await?;
    lain.channel(&mut tx, "umum", false, &[sari.member]).await?;
    lain.project(&mut tx, "Lain", "LN", None).await?;
    tx.commit().await?;
    Ok(vec![rani, dewi, budi, sari])
}

struct Company<'a> {
    id: WorkspaceId,
    mint: &'a Mint,
}

impl<'a> Company<'a> {
    /// Nobody else can know the workspace before the commit, so its counter
    /// needs no lock.
    async fn add(conn: &mut PgConnection, mint: &'a Mint, name: &str) -> Result<Self> {
        let insert = "INSERT INTO workspaces (name) VALUES ($1) RETURNING id";
        let query = sqlx::query_scalar::<_, i64>(insert).bind(name);
        let id = query.fetch_one(&mut *conn).await?;
        let insert = "INSERT INTO workspace_counters (workspace_id) VALUES ($1)";
        sqlx::query(insert).bind(id).execute(conn).await?;
        let id = id.try_into()?;
        Ok(Self { id, mint })
    }

    async fn person(
        &self,
        conn: &mut PgConnection,
        name: &'static str,
        access: &str,
    ) -> Result<Seeded> {
        let account = "INSERT INTO accounts DEFAULT VALUES RETURNING id";
        let account: i64 = sqlx::query_scalar(account).fetch_one(&mut *conn).await?;
        let token = Token::random()?;
        let session = "INSERT INTO sessions (account_id, token_hash) VALUES ($1, $2)";
        let query = sqlx::query(session).bind(account).bind(token.hash());
        query.execute(&mut *conn).await?;
        let member = "
            INSERT INTO members (workspace_id, account_id, name, access)
            VALUES ($1, $2, $3, $4) RETURNING id
        ";
        let query = sqlx::query_scalar::<_, i64>(member).bind(i64::from(self.id));
        let query = query.bind(account).bind(name).bind(access);
        Ok(Seeded {
            name,
            workspace: self.id,
            member: query.fetch_one(conn).await?.try_into()?,
            token: token.reveal(),
        })
    }

    /// The first person leads it.
    async fn channel(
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

    async fn project(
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
