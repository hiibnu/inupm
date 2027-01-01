//! What managers do about invitations. None of it makes an event, because only
//! they may know of it, but all of it takes the lock of the workspace.

use std::{collections::BTreeSet, time::Duration};

use inupm_protocol::{
    Access, Audited, ConversationId, Invitations, Invite, InviteId, InviteLink, Invited, Language,
    LinkChange, Scope, Secret, WaitingInvitation, WorkspaceId, limits, workspaces::INVITATION_PAGE,
};
use sqlx::{FromRow, PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use tokio::time::timeout;

use super::{
    access_of,
    change::lock,
    managing::{access_word, is_manager},
    timestamp, visible, word,
};
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    audit,
    auth::{self, Limit},
    mail,
};

const FOR_WORKSPACE: i32 = 200;
const FOR_ACCOUNT: i32 = 100;
const IN_ALL: i32 = 5_000;
/// Above this one is still invited, but without a mail.
const FOR_ADDRESS: i32 = 5;
/// Invitations of one workspace that wait at the same time.
const WAITING: i64 = 500;
/// Until one is sent again.
const RESEND_SECONDS: f64 = 60.0;
/// For all mails of one request.
const MAILING: Duration = Duration::from_secs(25);

/// Someone who asks about invitations, with their account.
#[derive(Clone, Copy)]
pub struct Inviter {
    pub reader: Reader,
    pub account: i64,
}

/// Opens a transaction with the lock held, if the reader still runs the
/// workspace.
pub async fn open(app: &App, reader: Reader) -> Result<Transaction<'static, Postgres>, Refused> {
    let mut tx = app.pool.begin().await?;
    lock(&mut tx, reader.workspace)
        .await?
        .ok_or(Refused::Unavailable)?;
    check_manager(&mut tx, reader).await?;
    Ok(tx)
}

pub async fn check_manager(conn: &mut PgConnection, reader: Reader) -> Result<(), Refused> {
    let access = access_of(conn, reader).await?;
    let access = access.filter(|it| is_manager(*it));
    access.map(|_| ()).ok_or(Refused::Unavailable)
}

#[derive(FromRow)]
struct Waiting {
    id: i64,
    email: String,
    access: String,
    conversation_id: Option<i64>,
    invited_by: i64,
    sent_at: OffsetDateTime,
    is_mailed: bool,
    expires_at: OffsetDateTime,
}

pub async fn list(app: &App, reader: Reader) -> Result<Invitations, Refused> {
    let mut tx = app
        .pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    check_manager(&mut tx, reader).await?;
    let waiting = "
        SELECT id, email::text, access, conversation_id, invited_by, sent_at, is_mailed, expires_at
        FROM invitations WHERE workspace_id = $1 AND outcome IS NULL
        ORDER BY sent_at DESC, id DESC
    ";
    let query = sqlx::query_as::<_, Waiting>(waiting).bind(i64::from(reader.workspace));
    let rows = query.fetch_all(&mut *tx).await?;
    let channels = rows.iter().filter_map(|it| it.conversation_id);
    let channels = channels.map(|id| Ok(Scope::Conversation { id: id.try_into()? }));
    let channels = channels.collect::<Result<BTreeSet<_>>>()?;
    let me = reader.member;
    let visible = visible(&mut tx, reader.workspace, &[me], Some(&channels)).await?;
    let waiting = rows.into_iter().map(|it| {
        let channel = it
            .conversation_id
            .map(ConversationId::try_from)
            .transpose()?;
        Ok(WaitingInvitation {
            id: it.id.try_into()?,
            email: it.email,
            access: word(&it.access)?,
            channel: channel.filter(|id| visible.sees(me, Scope::Conversation { id: *id })),
            by: it.invited_by.try_into()?,
            sent_at: timestamp(it.sent_at),
            is_mailed: it.is_mailed,
            expires_at: timestamp(it.expires_at),
        })
    });
    let waiting = waiting.collect::<Result<_>>()?;
    let link = link_of(&mut tx, app, reader.workspace).await?;
    tx.commit().await?;
    Ok(Invitations { waiting, link })
}

/// The one that lets people in, if it can still be told.
async fn link_of(
    conn: &mut PgConnection,
    app: &App,
    workspace: WorkspaceId,
) -> Result<Option<InviteLink>> {
    let find = "
        SELECT nonce, token_hash::bytea, expires_at FROM invitation_links
        WHERE workspace_id = $1 AND expires_at > clock_timestamp()
    ";
    let query = sqlx::query_as::<_, (Vec<u8>, Vec<u8>, OffsetDateTime)>(find);
    let found = query
        .bind(i64::from(workspace))
        .fetch_optional(conn)
        .await?;
    Ok(found.and_then(|(nonce, token_hash, expires_at)| {
        let token = link_token(app, workspace, &nonce);
        // Otherwise it was made with another INUPM_SECRET.
        (auth::hash(&token)[..] == token_hash).then(|| InviteLink {
            url: address(app, &token),
            expires_at: timestamp(expires_at),
        })
    }))
}

fn link_token(app: &App, workspace: WorkspaceId, nonce: &[u8]) -> Secret {
    let workspace = i64::from(workspace).to_be_bytes();
    Secret::from_bytes(app.keys.mac("link", &[&workspace, nonce]))
}

fn address(app: &App, token: &Secret) -> String {
    format!("{}{INVITATION_PAGE}{}", app.public_url, token.reveal())
}

pub async fn change_link(app: &App, reader: Reader, to: LinkChange) -> Result<(), Refused> {
    let _turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let workspace = i64::from(reader.workspace);
    let is_there = link_of(&mut tx, app, reader.workspace).await?.is_some();
    match to {
        LinkChange::Unknown => return Err(Refused::MALFORMED),
        LinkChange::On if is_there => {}
        LinkChange::On | LinkChange::Renew => {
            let nonce = auth::random_secret()?;
            let token = link_token(app, reader.workspace, nonce.as_bytes());
            let store = "
                INSERT INTO invitation_links (workspace_id, nonce, token_hash, made_by)
                VALUES ($1, $2, $3, $4)
                ON CONFLICT (workspace_id) DO UPDATE SET nonce = excluded.nonce,
                    token_hash = excluded.token_hash, made_by = excluded.made_by,
                    expires_at = excluded.expires_at
            ";
            let query = sqlx::query(store)
                .bind(workspace)
                .bind(&nonce.as_bytes()[..]);
            let query = query.bind(auth::hash(&token));
            query
                .bind(i64::from(reader.member))
                .execute(&mut *tx)
                .await?;
            let what = match to {
                LinkChange::Renew => Audited::LinkRenewed,
                _ => Audited::Link { is_on: true },
            };
            audit::note(&mut tx, reader.workspace, reader.member, what).await?;
        }
        LinkChange::Off => {
            if end_link(&mut tx, reader.workspace).await? {
                let what = Audited::Link { is_on: false };
                audit::note(&mut tx, reader.workspace, reader.member, what).await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}

/// For someone who may know it and shall not use it, also not as somebody else.
/// The lock must be held. Returns whether it still let people in.
pub async fn end_link(conn: &mut PgConnection, workspace: WorkspaceId) -> Result<bool> {
    let delete = "
        DELETE FROM invitation_links WHERE workspace_id = $1
        RETURNING expires_at > clock_timestamp()
    ";
    let query = sqlx::query_scalar(delete).bind(i64::from(workspace));
    Ok(query.fetch_optional(conn).await?.unwrap_or(false))
}

pub async fn withdraw(app: &App, reader: Reader, id: InviteId) -> Result<(), Refused> {
    let _turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let end = "
        UPDATE invitations SET outcome = 'withdrawn', ended_at = clock_timestamp()
        WHERE workspace_id = $1 AND id = $2 AND outcome IS NULL
        RETURNING email::text
    ";
    let query = sqlx::query_scalar(end).bind(i64::from(reader.workspace));
    let ended = query.bind(i64::from(id)).fetch_optional(&mut *tx).await?;
    if let Some(email) = ended {
        let what = Audited::InviteWithdrawn { email };
        audit::note(&mut tx, reader.workspace, reader.member, what).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// One mail that has to go out after the commit.
struct Letter {
    email: String,
    token: Secret,
}

/// What stands in every letter of a request.
struct Envelope {
    workspace: String,
    by: String,
    language: Language,
}

/// Those who hang up do not stop the mails, so this must run in a task of its
/// own.
pub async fn invite(app: &App, inviter: Inviter, invite: &Invite) -> Result<Invited, Refused> {
    let mut emails = Vec::new();
    for typed in &invite.emails {
        let email = limits::clean_email(typed).ok_or(Refused::MALFORMED)?;
        if !emails.contains(&email) {
            emails.push(email);
        }
    }
    let is_one_place = (invite.access == Access::Guest) == invite.channel.is_some();
    let is_possible = !matches!(invite.access, Access::Owner | Access::Unknown) && is_one_place;
    if emails.is_empty() || invite.emails.len() > limits::INVITED_AT_ONCE || !is_possible {
        return Err(Refused::MALFORMED);
    }
    let reader = inviter.reader;
    let turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    if let Some(channel) = invite.channel
        && !is_open_to(&mut tx, reader, channel).await?
    {
        return Ok(Invited::NoChannel);
    }
    if let Some(answer) = known(&mut tx, reader.workspace, &emails).await? {
        return Ok(answer);
    }
    count(&mut tx, app, inviter, emails.len()).await?;
    let waiting = "
        SELECT count(*) FROM invitations
        WHERE workspace_id = $1 AND outcome IS NULL AND expires_at > clock_timestamp()
    ";
    let query = sqlx::query_scalar::<_, i64>(waiting).bind(i64::from(reader.workspace));
    if query.fetch_one(&mut *tx).await? + i64::try_from(emails.len())? > WAITING {
        // Time does not help here.
        return Err(Refused::TooMany(None));
    }
    // One order for all, so that two who invite never wait for each other.
    emails.sort_unstable();
    let replace = "
        UPDATE invitations SET outcome = 'replaced', ended_at = clock_timestamp()
        WHERE workspace_id = $1 AND email = ANY($2) AND outcome IS NULL
    ";
    let query = sqlx::query(replace).bind(i64::from(reader.workspace));
    query.bind(&emails).execute(&mut *tx).await?;
    let mut letters = Vec::new();
    for email in emails {
        let token = auth::random_secret()?;
        let insert = "
            INSERT INTO invitations
                (workspace_id, email, access, conversation_id, invited_by, token_hash, language)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
        ";
        let query = sqlx::query(insert).bind(i64::from(reader.workspace));
        let query = query.bind(&email).bind(access_word(invite.access)?);
        let query = query.bind(invite.channel.map(i64::from));
        let query = query.bind(i64::from(reader.member));
        let query = query.bind(auth::hash(&token));
        let query = query.bind(language_word(invite.language));
        query.execute(&mut *tx).await?;
        let what = Audited::Invited {
            email: email.clone(),
            access: invite.access,
        };
        audit::note(&mut tx, reader.workspace, reader.member, what).await?;
        if may_be_mailed(&mut tx, app, &email).await? {
            letters.push(Letter { email, token });
        }
    }
    let envelope = envelope(&mut tx, reader, None, invite.language).await?;
    tx.commit().await?;
    drop(turn);
    mail_all(app, &envelope, letters).await;
    Ok(Invited::Sent(list(app, reader).await?))
}

fn language_word(language: Language) -> &'static str {
    match language {
        Language::Id => "id",
        Language::En | Language::Unknown => "en",
    }
}

/// Whether the reader writes in the channel.
pub async fn is_open_to(
    conn: &mut PgConnection,
    reader: Reader,
    channel: ConversationId,
) -> Result<bool> {
    let find = "
        SELECT EXISTS (
            SELECT 1 FROM conversations c JOIN conversation_members i
                ON i.workspace_id = c.workspace_id AND i.conversation_id = c.id
            WHERE c.workspace_id = $1 AND c.id = $2 AND i.member_id = $3 AND NOT c.is_archived
                AND c.kind = 'channel'
        )
    ";
    let query = sqlx::query_scalar(find).bind(i64::from(reader.workspace));
    let query = query
        .bind(i64::from(channel))
        .bind(i64::from(reader.member));
    Ok(query.fetch_one(conn).await?)
}

/// The first address that needs no invitation.
async fn known(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    emails: &[String],
) -> Result<Option<Invited>> {
    let members = "
        SELECT a.email::text FROM members m JOIN accounts a ON a.id = m.account_id
        WHERE m.workspace_id = $1 AND a.email = ANY($2)
    ";
    let query = sqlx::query_scalar(members).bind(i64::from(workspace));
    let members: Vec<String> = query.bind(emails).fetch_all(&mut *conn).await?;
    let waiting = "
        SELECT email::text FROM invitations
        WHERE workspace_id = $1 AND email = ANY($2) AND outcome IS NULL
            AND expires_at > clock_timestamp()
    ";
    let query = sqlx::query_scalar(waiting).bind(i64::from(workspace));
    let waiting: Vec<String> = query.bind(emails).fetch_all(conn).await?;
    Ok(emails.iter().find_map(|email| {
        let email = email.clone();
        if members.contains(&email) {
            Some(Invited::Member { email })
        } else if waiting.contains(&email) {
            Some(Invited::Waiting { email })
        } else {
            None
        }
    }))
}

async fn count(
    conn: &mut PgConnection,
    app: &App,
    inviter: Inviter,
    mails: usize,
) -> Result<(), Refused> {
    let workspace = i64::from(inviter.reader.workspace).to_be_bytes();
    let account = inviter.account.to_be_bytes();
    let limit = |kind, of, most| Limit { kind, of, most };
    let limits = [
        limit("invite_workspace", vec![&workspace[..]], FOR_WORKSPACE),
        limit("invite_account", vec![&account], FOR_ACCOUNT),
        limit("invite_total", vec![], IN_ALL),
    ];
    auth::count_all(conn, &app.keys, i32::try_from(mails)?, &limits).await
}

/// Refusing would tell that others invited this address too.
async fn may_be_mailed(conn: &mut PgConnection, app: &App, email: &str) -> Result<bool> {
    let mailbox = auth::mailbox(email);
    let limit = Limit {
        kind: "invite_address",
        of: vec![mailbox.as_bytes()],
        most: FOR_ADDRESS,
    };
    auth::is_within(conn, &app.keys, 1, &limit).await
}

/// `by` is the reader, or whoever sent this invitation.
async fn envelope(
    conn: &mut PgConnection,
    reader: Reader,
    invitation: Option<InviteId>,
    language: Language,
) -> Result<Envelope> {
    let names = "
        SELECT w.name, m.name FROM workspaces w JOIN members m ON m.workspace_id = w.id
        WHERE w.id = $1 AND m.id = coalesce(
            (SELECT invited_by FROM invitations WHERE workspace_id = $1 AND id = $3), $2)
    ";
    let query = sqlx::query_as(names).bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(reader.member));
    let query = query.bind(invitation.map(i64::from));
    let (workspace, by) = query.fetch_one(conn).await?;
    Ok(Envelope {
        workspace,
        by,
        language,
    })
}

/// An invitation counts without its mail too, so nothing here is an error for
/// whoever asked: the list says which mails went out.
async fn mail_all(app: &App, envelope: &Envelope, letters: Vec<Letter>) {
    let Envelope {
        workspace,
        by,
        language,
    } = envelope;
    let all = async {
        for letter in letters {
            let url = address(app, &letter.token);
            let mail = mail::invitation(*language, by, workspace, &url);
            let sent = async {
                app.mailer.send(&letter.email, mail).await?;
                // By the token, so that another one that was sent since then is
                // not meant.
                let update = "UPDATE invitations SET is_mailed = true WHERE token_hash = $1";
                let query = sqlx::query(update).bind(auth::hash(&letter.token));
                query.execute(&app.pool).await?;
                Ok::<_, Error>(())
            };
            if let Err(error) = sent.await {
                tracing::warn!(%error, "an invitation was not mailed");
            }
        }
    };
    if timeout(MAILING, all).await.is_err() {
        tracing::warn!("not every invitation was mailed in time");
    }
}

/// As [`invite`], for one that waits.
pub async fn resend(app: &App, inviter: Inviter, id: InviteId) -> Result<(), Refused> {
    let reader = inviter.reader;
    let turn = app.turn(reader.workspace).await?;
    let mut tx = open(app, reader).await?;
    let find = "
        SELECT email::text, language,
            ceil(extract(epoch FROM sent_at - clock_timestamp()) + $3)::integer
        FROM invitations WHERE workspace_id = $1 AND id = $2 AND outcome IS NULL
    ";
    let query = sqlx::query_as::<_, (String, String, i32)>(find);
    let query = query.bind(i64::from(reader.workspace)).bind(i64::from(id));
    let found = query.bind(RESEND_SECONDS).fetch_optional(&mut *tx).await?;
    let Some((email, language, wait)) = found else {
        return Ok(());
    };
    if let Ok(wait) = u32::try_from(wait)
        && wait > 0
    {
        return Err(Refused::TooMany(Some(wait)));
    }
    count(&mut tx, app, inviter, 1).await?;
    let token = auth::random_secret()?;
    let update = "
        UPDATE invitations SET token_hash = $3, sent_at = now(), is_mailed = false,
            expires_at = now() + interval '14 days'
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(id)).bind(auth::hash(&token));
    query.execute(&mut *tx).await?;
    let letter = may_be_mailed(&mut tx, app, &email).await?;
    let letter = letter.then_some(Letter { email, token });
    let envelope = envelope(&mut tx, reader, Some(id), word(&language)?).await?;
    tx.commit().await?;
    drop(turn);
    mail_all(app, &envelope, letter.into_iter().collect()).await;
    Ok(())
}
