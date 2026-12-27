//! Two companies to try things out with. Not part of a release build.

use inupm_protocol::{Access, MemberId, WorkspaceId};
use sqlx::{PgConnection, PgPool};

use crate::{
    Result, auth,
    workspaces::{Company, Mint, add_private_project},
};

/// Someone with a session.
pub struct Seeded {
    pub name: &'static str,
    /// Reaches only a mailbox that takes everything.
    pub email: String,
    pub workspace: WorkspaceId,
    pub member: MemberId,
    pub token: String,
}

/// Adds both companies, each time new ones.
pub async fn dev_seed(pool: &PgPool) -> Result<Vec<Seeded>> {
    let mint = Mint::default();
    let mut tx = pool.begin().await?;
    let rakit = company(&mut tx, &mint, "Rakit").await?;
    let rani = person(&mut tx, &rakit, "Rani", Access::Owner).await?;
    let dewi = person(&mut tx, &rakit, "Dewi", Access::Member).await?;
    let budi = person(&mut tx, &rakit, "Budi", Access::Member).await?;
    let [r, d, b] = [&rani, &dewi, &budi].map(|it| it.member);
    rakit.channel(&mut tx, "umum", false, &[r, d, b]).await?;
    rakit.channel(&mut tx, "keuangan", true, &[r, d]).await?;
    rakit.project(&mut tx, "Gudang", "GD", None).await?;
    rakit.project(&mut tx, "Pribadi", "PR", Some(r)).await?;

    let lain = company(&mut tx, &mint, "Lain").await?;
    let sari = person(&mut tx, &lain, "Sari", Access::Owner).await?;
    lain.channel(&mut tx, "umum", false, &[sari.member]).await?;
    lain.project(&mut tx, "Lain", "LN", None).await?;
    // Everyone has one, but a database of an older version, which tests fill as
    // well, has room for a single `PR` in a workspace, and gets the others when
    // it is brought up to date.
    let is_present = "
        SELECT EXISTS (
            SELECT 1 FROM information_schema.columns
            WHERE table_schema = current_schema() AND table_name = 'workspaces'
                AND column_name = 'private_prefix'
        )
    ";
    if sqlx::query_scalar(is_present).fetch_one(&mut *tx).await? {
        for person in [&dewi, &budi, &sari] {
            add_private_project(&mut tx, &mint, person.workspace, person.member).await?;
        }
    }
    tx.commit().await?;
    Ok(vec![rani, dewi, budi, sari])
}

async fn company<'a>(conn: &mut PgConnection, mint: &'a Mint, name: &str) -> Result<Company<'a>> {
    let insert = "INSERT INTO workspaces (name) VALUES ($1) RETURNING id";
    let query = sqlx::query_scalar::<_, i64>(insert).bind(name);
    let id = query.fetch_one(&mut *conn).await?;
    Company::begin(conn, mint, id.try_into()?).await
}

async fn person(
    conn: &mut PgConnection,
    company: &Company<'_>,
    name: &'static str,
    access: Access,
) -> Result<Seeded> {
    // The number of the company makes it another one each time.
    let email = format!("{}@{}.test", name.to_ascii_lowercase(), company.id);
    let account = "INSERT INTO accounts (email, name) VALUES ($1, $2) RETURNING id";
    let query = sqlx::query_scalar::<_, i64>(account)
        .bind(&email)
        .bind(name);
    let account = query.fetch_one(&mut *conn).await?;
    let token = auth::begin(conn, account).await?.reveal();
    let member = company.member(conn, account, name, access).await?;
    Ok(Seeded {
        name,
        email,
        workspace: company.id,
        member,
        token,
    })
}
