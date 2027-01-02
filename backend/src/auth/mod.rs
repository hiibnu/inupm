//! Who someone is: sessions, and the two ways to begin one.

mod codes;
mod devices;
mod google;
mod keys;
mod limits;

use inupm_protocol::{
    AccountInfo, Invitation, MemberId, Membership, Secret, SessionInfo, SignedIn, WorkspaceId,
};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;

use crate::{
    Result,
    api::App,
    workspaces::{invitations_for, may_found, word},
};

pub use codes::{check as check_code, send as send_code};
pub use devices::{list as devices, name as name_device};
pub use google::{
    CALLBACK, Google, Returned, answered as google_answered, base64url, finish as finish_google,
    from_base64url, start as start_google,
};
pub use keys::{Keys, hash, random_secret};
pub use limits::{Caller, Limit, count as count_all, is_within, mailbox};

/// What opened a request or a connection.
#[derive(Clone, Copy, Debug)]
pub struct Session {
    pub id: i64,
    pub account: i64,
    pub expires_at: OffsetDateTime,
}

/// The session that a token opens, unless it is over.
pub async fn session(pool: &PgPool, token: &Secret) -> Result<Option<Session>> {
    let find = "
        SELECT id, account_id, expires_at FROM sessions
        WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()
    ";
    let query = sqlx::query_as(find).bind(hash(token));
    let found = query.fetch_optional(pool).await?;
    Ok(found.map(|(id, account, expires_at)| Session {
        id,
        account,
        expires_at,
    }))
}

/// Which of these sessions still open something.
pub async fn still_open(conn: &mut PgConnection, sessions: &[i64]) -> Result<Vec<i64>> {
    let open = "
        SELECT id FROM sessions WHERE id = ANY($1) AND revoked_at IS NULL AND expires_at > now()
    ";
    Ok(sqlx::query_scalar(open)
        .bind(sessions)
        .fetch_all(conn)
        .await?)
}

/// Begins a session. The token is nowhere but in what this returns.
pub async fn begin(conn: &mut PgConnection, account: i64) -> Result<Secret> {
    let token = random_secret()?;
    let insert = "INSERT INTO sessions (account_id, token_hash) VALUES ($1, $2)";
    let query = sqlx::query(insert).bind(account).bind(hash(&token));
    query.execute(conn).await?;
    Ok(token)
}

async fn sign_in(app: &App, conn: &mut PgConnection, account: i64) -> Result<SignedIn> {
    let token = begin(conn, account).await?;
    let session = session_info(app, conn, account).await?;
    Ok(SignedIn { token, session })
}

/// Ends a session of this account. Whoever calls this must close its connections
/// afterwards, also after an error, which may hide a commit that went through.
pub async fn end(pool: &PgPool, account: i64, session: i64) -> Result<bool> {
    let revoke = "
        UPDATE sessions SET revoked_at = now()
        WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL AND expires_at > now()
    ";
    let query = sqlx::query(revoke).bind(session).bind(account);
    let done = query.execute(pool).await?;
    Ok(done.rows_affected() > 0)
}

/// Every workspace that an account ever had a connection to.
pub async fn workspaces_of(pool: &PgPool, account: i64) -> Result<Vec<WorkspaceId>> {
    let all = "SELECT workspace_id FROM members WHERE account_id = $1";
    let ids: Vec<i64> = sqlx::query_scalar(all)
        .bind(account)
        .fetch_all(pool)
        .await?;
    ids.into_iter().map(|id| Ok(id.try_into()?)).collect()
}

pub async fn session_info(app: &App, conn: &mut PgConnection, account: i64) -> Result<SessionInfo> {
    let find = "SELECT email::text, name FROM accounts WHERE id = $1";
    let query = sqlx::query_as::<_, (Option<String>, Option<String>)>(find).bind(account);
    let (email, name) = query.fetch_one(&mut *conn).await?;
    let memberships = memberships(conn, account, None).await?;
    let invitations: Vec<Invitation> = invitations_for(conn, account).await?;
    let is_closed = !may_found(app, conn, account).await?;
    Ok(SessionInfo {
        memberships,
        account: email.map(|email| AccountInfo { email, name }),
        invitations,
        is_closed,
    })
}

/// Who an account is in a workspace, if they are still in it.
pub async fn membership(
    pool: &PgPool,
    account: i64,
    workspace: WorkspaceId,
) -> Result<Option<MemberId>> {
    let member = "
        SELECT id FROM members WHERE workspace_id = $1 AND account_id = $2 AND is_active
    ";
    let query = sqlx::query_scalar::<_, i64>(member);
    let query = query.bind(i64::from(workspace)).bind(account);
    let member = query.fetch_optional(pool).await?;
    Ok(member.map(MemberId::try_from).transpose()?)
}

/// Where an account is active: everywhere, or in one workspace.
pub async fn memberships(
    conn: &mut PgConnection,
    account: i64,
    only: Option<WorkspaceId>,
) -> Result<Vec<Membership>> {
    let memberships = "
        SELECT workspaces.id, members.id, workspaces.name, members.access,
            (SELECT count(*) FROM members AS others
             WHERE others.workspace_id = workspaces.id AND others.is_active)
        FROM members JOIN workspaces ON workspaces.id = members.workspace_id
        WHERE members.account_id = $1 AND members.is_active
            AND ($2::bigint IS NULL OR workspaces.id = $2)
        ORDER BY workspaces.id
    ";
    let query = sqlx::query_as::<_, (i64, i64, String, String, i64)>(memberships).bind(account);
    let rows = query.bind(only.map(i64::from)).fetch_all(conn).await?;
    rows.into_iter()
        .map(|(workspace, member, name, access, people)| {
            Ok(Membership {
                workspace: workspace.try_into()?,
                member: member.try_into()?,
                name,
                people: people.try_into()?,
                access: word(&access)?,
            })
        })
        .collect()
}

/// What someone is called, to propose it for their next workspace.
pub async fn remember_name(conn: &mut PgConnection, account: i64, name: &str) -> Result<()> {
    let update = "UPDATE accounts SET name = $2 WHERE id = $1 AND name IS DISTINCT FROM $2";
    let query = sqlx::query(update).bind(account).bind(name);
    query.execute(conn).await?;
    Ok(())
}
