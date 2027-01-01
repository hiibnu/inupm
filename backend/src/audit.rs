//! What people did to run the workspace, for those who run it. Section 106 of
//! `docs/ARCHITECTURE.md`. Addresses stand in it, so none of it is ever logged.

use inupm_protocol::{
    AuditEntry, AuditId, AuditPage, Audited, MemberId, Scope, WorkspaceId, limits,
};
use sqlx::{PgConnection, types::Json};
use time::OffsetDateTime;

use crate::{
    Result,
    api::{App, Reader, Refused},
    workspaces::{Change, check_manager, timestamp, visible},
};

/// With the home that a rule had then.
type Row = (i64, i64, OffsetDateTime, Json<Audited>, Option<Json<Scope>>);

/// Must be called in the transaction of what it is about, and only if that
/// changed something.
pub async fn note(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    by: MemberId,
    what: Audited,
) -> Result<()> {
    write(conn, workspace, by, what, None).await
}

/// The same about a rule. Its name is only for those who see this home.
pub async fn note_rule(change: &mut Change<'_>, home: Scope, what: Audited) -> Result<()> {
    write(change.conn, change.workspace, change.me, what, Some(home)).await
}

async fn write(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    by: MemberId,
    what: Audited,
    home: Option<Scope>,
) -> Result<()> {
    let insert = "
        INSERT INTO audit_entries (workspace_id, by_id, at, what, home)
        VALUES ($1, $2, clock_timestamp(), $3, $4)
    ";
    let query = sqlx::query(insert).bind(i64::from(workspace));
    let query = query.bind(i64::from(by)).bind(Json(what));
    query.bind(home.map(Json)).execute(conn).await?;
    Ok(())
}

/// The newest entries, or those right before one of them.
pub async fn page(
    app: &App,
    reader: Reader,
    before: Option<AuditId>,
) -> Result<AuditPage, Refused> {
    let mut tx = app
        .pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    check_manager(&mut tx, reader).await?;
    let find = "
        SELECT id, by_id, at, what, home FROM audit_entries
        WHERE workspace_id = $1 AND ($2::bigint IS NULL OR id < $2)
        ORDER BY id DESC LIMIT $3
    ";
    let query = sqlx::query_as::<_, Row>(find);
    let query = query.bind(i64::from(reader.workspace));
    let query = query.bind(before.map(i64::from));
    let query = query.bind(i64::try_from(limits::AUDIT_PAGE)? + 1);
    let mut rows = query.fetch_all(&mut *tx).await?;
    let has_older = rows.len() > limits::AUDIT_PAGE;
    rows.truncate(limits::AUDIT_PAGE);
    let homes = rows.iter().filter_map(|it| it.4.as_ref());
    let homes = homes.map(|it| it.0);
    let places = rows.iter().filter_map(|it| channel_of(&it.3));
    let homes = homes.chain(places).collect();
    let visible = visible(&mut tx, reader.workspace, &[reader.member], Some(&homes)).await?;
    tx.commit().await?;
    let entries = rows.into_iter().map(|(id, by, at, Json(mut what), home)| {
        if let Some(name) = name_in(&mut what)
            && !home.is_some_and(|it| visible.sees(reader.member, it.0))
        {
            *name = None;
        }
        if channel_of(&what).is_some_and(|it| !visible.sees(reader.member, it)) {
            forget_channel(&mut what);
        }
        Ok(AuditEntry {
            id: id.try_into()?,
            by: by.try_into()?,
            at: timestamp(at),
            what,
        })
    });
    let entries = entries.collect::<Result<Vec<_>>>()?;
    Ok(AuditPage { entries, has_older })
}

/// What a rule was called.
fn name_in(what: &mut Audited) -> Option<&mut Option<String>> {
    match what {
        Audited::RuleMade { name, .. }
        | Audited::RuleChanged { name, .. }
        | Audited::RuleSwitched { name, .. }
        | Audited::RuleDeleted { name, .. } => Some(name),
        _ => None,
    }
}

fn channel_of(what: &Audited) -> Option<Scope> {
    let (Audited::GithubConnected { channel }
    | Audited::GithubRenewed { channel }
    | Audited::GithubRemoved { channel }) = what
    else {
        return None;
    };
    channel.map(|id| Scope::Conversation { id })
}

fn forget_channel(what: &mut Audited) {
    if let Audited::GithubConnected { channel }
    | Audited::GithubRenewed { channel }
    | Audited::GithubRemoved { channel } = what
    {
        *channel = None;
    }
}
