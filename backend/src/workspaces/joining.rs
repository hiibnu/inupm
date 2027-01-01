//! What someone does with an invitation that they got.

use inupm_protocol::{
    Access, Audited, Invitation, InvitationKey, InviteId, Join, MemberId, Membership, RecordKey,
    Scope, Secret, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection};

use super::{
    Change,
    change::{lock, moment},
    founding::{add_member, add_private_project},
    word,
};
use crate::{
    Result,
    api::{App, Reader, Refused},
    audit, auth, chat,
};

/// Something that lets an account in.
#[derive(FromRow)]
struct Found {
    workspace_id: i64,
    /// Missing for a link.
    id: Option<i64>,
    workspace: String,
    people: i64,
    by: String,
    access: String,
    conversation_id: Option<i64>,
    channel: Option<String>,
    /// Whether it was accepted already, by this very account.
    is_accepted: bool,
}

impl Found {
    fn invitation(self) -> Result<Invitation> {
        Ok(Invitation {
            id: self.id.map(InviteId::try_from).transpose()?,
            workspace: self.workspace,
            people: self.people.try_into()?,
            by: self.by,
            access: word(&self.access)?,
            channel: self.channel,
        })
    }
}

/// The only place that knows which invitations count for an account: for its
/// address, without an answer, in time, and into a channel that is open. The
/// parameters are the account, and an ID or the hash of a token, if only one is
/// meant.
const FOR_ACCOUNT: &str = "
    SELECT i.workspace_id, i.id, w.name AS workspace, b.name AS by, i.access, i.conversation_id,
        c.name AS channel, i.outcome IS NOT NULL AS is_accepted,
        (SELECT count(*) FROM members m WHERE m.workspace_id = w.id AND m.is_active) AS people
    FROM invitations i
    JOIN accounts a ON a.email = i.email
    JOIN workspaces w ON w.id = i.workspace_id
    JOIN members b ON b.workspace_id = i.workspace_id AND b.id = i.invited_by
    LEFT JOIN conversations c ON c.workspace_id = i.workspace_id AND c.id = i.conversation_id
    LEFT JOIN members t ON t.workspace_id = i.workspace_id AND t.id = i.accepted_by
    WHERE a.id = $1
        AND ($2::bigint IS NULL OR i.id = $2)
        AND ($3::bytea IS NULL OR i.token_hash = $3)
        AND (
            i.outcome IS NULL AND i.expires_at > clock_timestamp() AND c.is_archived IS NOT TRUE
            OR t.account_id = a.id
        )
    ORDER BY i.sent_at DESC, i.id DESC
";

/// The invitations that show up after signing in.
pub async fn invitations_for(conn: &mut PgConnection, account: i64) -> Result<Vec<Invitation>> {
    let query = sqlx::query_as::<_, Found>(FOR_ACCOUNT).bind(account);
    let query = query.bind(None::<i64>).bind(None::<&[u8]>);
    let found = query.fetch_all(&mut *conn).await?;
    let known = "SELECT workspace_id FROM members WHERE account_id = $1";
    let query = sqlx::query_scalar(known).bind(account);
    let known: Vec<i64> = query.fetch_all(conn).await?;
    let new = found.into_iter();
    let new = new.filter(|it| !it.is_accepted && !known.contains(&it.workspace_id));
    new.map(Found::invitation).collect()
}

async fn find(
    conn: &mut PgConnection,
    account: i64,
    key: InvitationKey,
) -> Result<Option<Found>, Refused> {
    let (id, token) = match key {
        InvitationKey::Id { id } => (Some(i64::from(id)), None),
        InvitationKey::Token { token } => (None, Some(auth::hash(&token))),
        InvitationKey::Unknown => return Err(Refused::MALFORMED),
    };
    let token = token.as_ref().map(|it| &it[..]);
    let query = sqlx::query_as::<_, Found>(FOR_ACCOUNT).bind(account);
    let found = query
        .bind(id)
        .bind(token)
        .fetch_optional(&mut *conn)
        .await?;
    let (None, Some(token)) = (&found, token) else {
        return Ok(found);
    };
    let link = "
        SELECT l.workspace_id, NULL::bigint AS id, w.name AS workspace, b.name AS by,
            'member' AS access, NULL::bigint AS conversation_id, NULL::text AS channel,
            false AS is_accepted,
            (SELECT count(*) FROM members m WHERE m.workspace_id = w.id AND m.is_active) AS people
        FROM invitation_links l
        JOIN workspaces w ON w.id = l.workspace_id
        JOIN members b ON b.workspace_id = l.workspace_id AND b.id = l.made_by
        WHERE l.token_hash = $1 AND l.expires_at > clock_timestamp()
    ";
    let query = sqlx::query_as(link).bind(token);
    Ok(query.fetch_optional(conn).await?)
}

/// Who an account is or was there, and whether they still are.
async fn member_of(
    conn: &mut PgConnection,
    account: i64,
    workspace: i64,
) -> Result<Option<(MemberId, bool)>> {
    let find = "SELECT id, is_active FROM members WHERE workspace_id = $1 AND account_id = $2";
    let query = sqlx::query_as::<_, (i64, bool)>(find).bind(workspace);
    let found = query.bind(account).fetch_optional(conn).await?;
    found
        .map(|(id, is_active)| Ok((id.try_into()?, is_active)))
        .transpose()
}

pub async fn look(app: &App, account: i64, token: Secret) -> Result<Invitation, Refused> {
    let mut conn = app.pool.acquire().await?;
    let found = find(&mut conn, account, InvitationKey::Token { token }).await?;
    let found = found.filter(|it| !it.is_accepted);
    let found = found.ok_or(Refused::Unavailable)?;
    match member_of(&mut conn, account, found.workspace_id).await? {
        Some((_, false)) => Err(Refused::Unavailable),
        _ => Ok(found.invitation()?),
    }
}

/// Must run in a task of its own, like a batch.
pub async fn join(app: &App, account: i64, wanted: &Join) -> Result<Membership, Refused> {
    let name = limits::clean_title(&wanted.person);
    if name.is_empty() || !limits::fits(&name, limits::PERSON_NAME) {
        return Err(Refused::MALFORMED);
    }
    let found = {
        let mut conn = app.pool.acquire().await?;
        find(&mut conn, account, wanted.invitation).await?
    };
    let found = found.ok_or(Refused::Unavailable)?;
    let workspace = WorkspaceId::try_from(found.workspace_id)?;
    let _turn = app.turn(workspace).await?;
    let done = enter(app, account, wanted.invitation, workspace, &name).await;
    // Also after an error, which may hide a commit that went through.
    app.hub.wake(workspace);
    done
}

async fn enter(
    app: &App,
    account: i64,
    key: InvitationKey,
    workspace: WorkspaceId,
    name: &str,
) -> Result<Membership, Refused> {
    let mut tx = app.pool.begin().await?;
    let seq = lock(&mut tx, workspace).await?;
    let seq = seq.ok_or(Refused::Unavailable)?;
    let now = moment(&mut tx).await?;
    let found = find(&mut tx, account, key).await?;
    let found = found.filter(|it| it.workspace_id == i64::from(workspace));
    let found = found.ok_or(Refused::Unavailable)?;
    let member = match member_of(&mut tx, account, found.workspace_id).await? {
        Some((_, false)) => return Err(Refused::Unavailable),
        Some((member, true)) => member,
        None => {
            let access = word::<Access>(&found.access)?;
            let member = add_member(&mut tx, workspace, account, name, access).await?;
            // Without an event: only they see it, and they have no copy yet.
            add_private_project(&mut tx, &app.mint, workspace, member).await?;
            audit::note(&mut tx, workspace, member, Audited::Joined { access }).await?;
            auth::remember_name(&mut tx, account, name).await?;
            let reader = Reader { workspace, member };
            let mut change = Change::begin(&mut tx, reader, access, now, seq, app.into());
            change.created(RecordKey::Member { id: member }, Scope::Workspace);
            let channel = match found.conversation_id {
                Some(id) => Some(id),
                None => first_channel(&mut change).await?,
            };
            if let Some(id) = channel {
                chat::enter(&mut change, id.try_into()?).await?;
            }
            let events = change.finish().await?;
            events.store(&mut tx, workspace, seq, now).await?;
            member
        }
    };
    // Also the one for their address, if they came through the link.
    let end = "
        UPDATE invitations SET outcome = 'accepted', ended_at = $3, accepted_by = $4
        WHERE workspace_id = $1 AND outcome IS NULL
            AND email = (SELECT email FROM accounts WHERE id = $2)
    ";
    let query = sqlx::query(end).bind(i64::from(workspace)).bind(account);
    let query = query.bind(now).bind(i64::from(member));
    query.execute(&mut *tx).await?;
    let membership = auth::memberships(&mut tx, account, Some(workspace)).await?;
    tx.commit().await?;
    // A rule may have heard them come.
    app.alarm.notify_one();
    membership.into_iter().next().ok_or(Refused::Unavailable)
}

/// The oldest one that is open to everyone.
async fn first_channel(change: &mut Change<'_>) -> Result<Option<i64>> {
    let first = "
        SELECT id FROM conversations
        WHERE workspace_id = $1 AND NOT is_private AND NOT is_archived ORDER BY id LIMIT 1
    ";
    let query = sqlx::query_scalar(first).bind(i64::from(change.workspace));
    Ok(query.fetch_optional(&mut *change.conn).await?)
}

/// Says nothing about whether there was one.
pub async fn decline(app: &App, account: i64, id: InviteId) -> Result<(), Refused> {
    let find = "
        SELECT i.workspace_id FROM invitations i JOIN accounts a ON a.email = i.email
        WHERE a.id = $1 AND i.id = $2 AND i.outcome IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(find).bind(account);
    let found = query.bind(i64::from(id)).fetch_optional(&app.pool).await?;
    let Some(workspace) = found else {
        return Ok(());
    };
    let workspace = WorkspaceId::try_from(workspace)?;
    let _turn = app.turn(workspace).await?;
    let mut tx = app.pool.begin().await?;
    lock(&mut tx, workspace).await?;
    let end = "
        UPDATE invitations SET outcome = 'declined', ended_at = clock_timestamp()
        WHERE workspace_id = $1 AND id = $2 AND outcome IS NULL
        RETURNING email::text, invited_by
    ";
    let query = sqlx::query_as::<_, (String, i64)>(end).bind(i64::from(workspace));
    let ended = query.bind(i64::from(id)).fetch_optional(&mut *tx).await?;
    if let Some((email, by)) = ended {
        // Whoever declines is nobody here.
        let what = Audited::InviteDeclined { email };
        audit::note(&mut tx, workspace, by.try_into()?, what).await?;
    }
    tx.commit().await?;
    Ok(())
}
