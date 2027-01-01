//! Which repositories write into which channel. None of it makes an event,
//! because only managers may know of it, but every change takes the lock of the
//! workspace.

use std::collections::BTreeSet;

use inupm_protocol::{
    Audited, ConversationId, GithubConnected, GithubHook, GithubHooks, HookId, HookSetup, Scope,
    Secret, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::receiving::address;
use crate::{
    Result,
    api::{App, Reader, Refused},
    audit, auth,
    workspaces::{check_manager, is_open_to, open, timestamp, visible},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    conversation_id: i64,
    made_by: i64,
    made_at: OffsetDateTime,
    nonce: Vec<u8>,
    repository: Option<String>,
    heard_at: Option<OffsetDateTime>,
}

/// What GitHub signs with, and only managers are shown.
pub fn secret_of(app: &App, workspace: WorkspaceId, id: HookId, nonce: &[u8]) -> Secret {
    let parts = [i64::from(workspace), i64::from(id)].map(i64::to_be_bytes);
    let mac = app.keys.mac("github", &[&parts[0], &parts[1], nonce]);
    Secret::from_bytes(mac)
}

pub async fn list(app: &App, reader: Reader) -> Result<GithubHooks, Refused> {
    let mut tx = app
        .pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    check_manager(&mut tx, reader).await?;
    let find = "
        SELECT id, conversation_id, made_by, made_at, nonce, repository, heard_at
        FROM github_hooks WHERE workspace_id = $1 ORDER BY id DESC
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(reader.workspace));
    let rows = query.fetch_all(&mut *tx).await?;
    let channels = rows.iter().map(|it| channel(it.conversation_id));
    let channels = channels.collect::<Result<BTreeSet<_>>>()?;
    let me = reader.member;
    let visible = visible(&mut tx, reader.workspace, &[me], Some(&channels)).await?;
    tx.commit().await?;
    let hooks = rows.into_iter().map(|it| {
        let id = HookId::try_from(it.id)?;
        let is_seen = visible.sees(me, channel(it.conversation_id)?);
        let setup = || HookSetup {
            url: address(app, reader.workspace, id),
            secret: secret_of(app, reader.workspace, id, &it.nonce).reveal(),
        };
        Ok(GithubHook {
            id,
            by: it.made_by.try_into()?,
            at: timestamp(it.made_at),
            channel: is_seen.then(|| it.conversation_id.try_into()).transpose()?,
            setup: is_seen.then(setup),
            repository: it.repository.filter(|_| is_seen),
            heard_at: it.heard_at.map(timestamp),
        })
    });
    let hooks = hooks.collect::<Result<_>>()?;
    Ok(GithubHooks { hooks })
}

fn channel(id: i64) -> Result<Scope> {
    let id = id.try_into()?;
    Ok(Scope::Conversation { id })
}

pub async fn connect(
    app: &App,
    reader: Reader,
    channel: ConversationId,
) -> Result<GithubConnected, Refused> {
    let turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    if !is_open_to(&mut tx, reader, channel).await? {
        return Ok(GithubConnected::NoChannel);
    }
    let count = "SELECT count(*) FROM github_hooks WHERE workspace_id = $1";
    let query = sqlx::query_scalar::<_, i64>(count).bind(i64::from(reader.workspace));
    if query.fetch_one(&mut *tx).await? >= i64::try_from(limits::HOOKS)? {
        return Ok(GithubConnected::Full);
    }
    let nonce = auth::random_secret()?;
    let insert = "
        INSERT INTO github_hooks (workspace_id, conversation_id, made_by, nonce)
        VALUES ($1, $2, $3, $4) RETURNING id
    ";
    let query = sqlx::query_scalar::<_, i64>(insert).bind(i64::from(reader.workspace));
    let query = query
        .bind(i64::from(channel))
        .bind(i64::from(reader.member));
    let query = query.bind(&nonce.as_bytes()[..]);
    let id = query.fetch_one(&mut *tx).await?.try_into()?;
    let channel = Some(channel);
    note(&mut tx, reader, Audited::GithubConnected { channel }).await?;
    tx.commit().await?;
    drop(turn);
    let GithubHooks { hooks } = list(app, reader).await?;
    Ok(GithubConnected::Made { id, hooks })
}

/// Only for somebody who sees the channel: nobody else gets the new secret, so
/// they would only cut it off.
pub async fn renew(app: &App, reader: Reader, id: HookId) -> Result<(), Refused> {
    let _turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let find = "SELECT conversation_id FROM github_hooks WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query_scalar::<_, i64>(find).bind(i64::from(reader.workspace));
    let found = query.bind(i64::from(id)).fetch_optional(&mut *tx).await?;
    let found = found.ok_or(Refused::Unavailable)?;
    let scope = channel(found)?;
    let scopes = BTreeSet::from([scope]);
    let visible = visible(&mut tx, reader.workspace, &[reader.member], Some(&scopes)).await?;
    if !visible.sees(reader.member, scope) {
        return Err(Refused::Unavailable);
    }
    let nonce = auth::random_secret()?;
    let update = "
        UPDATE github_hooks SET nonce = $3, heard_at = NULL WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(id));
    let query = query.bind(&nonce.as_bytes()[..]);
    query.execute(&mut *tx).await?;
    let channel = Some(found.try_into()?);
    note(&mut tx, reader, Audited::GithubRenewed { channel }).await?;
    tx.commit().await?;
    Ok(())
}

/// Also for a channel out of sight: whoever runs the workspace must be able to
/// end what writes into it.
pub async fn remove(app: &App, reader: Reader, id: HookId) -> Result<(), Refused> {
    let _turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let delete = "
        DELETE FROM github_hooks WHERE workspace_id = $1 AND id = $2 RETURNING conversation_id
    ";
    let query = sqlx::query_scalar::<_, i64>(delete).bind(i64::from(reader.workspace));
    let removed = query.bind(i64::from(id)).fetch_optional(&mut *tx).await?;
    if let Some(channel) = removed {
        let channel = Some(channel.try_into()?);
        note(&mut tx, reader, Audited::GithubRemoved { channel }).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn note(conn: &mut PgConnection, reader: Reader, what: Audited) -> Result<()> {
    audit::note(conn, reader.workspace, reader.member, what).await
}
