//! What GitHub sends. Nothing of it counts before its signature fits, and
//! nothing of it is ever logged.

use std::{sync::Arc, time::Duration};

use axum::{
    body::Bytes,
    extract::{FromRequest, FromRequestParts, Path, Request, rejection::BytesRejection},
    http::{HeaderMap, StatusCode, header, request::Parts},
};
use hmac::{Hmac, KeyInit, Mac};
use inupm_protocol::{Access, ChatLine, HookId, MemberId, Secret, WorkspaceId};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::{sync::OwnedSemaphorePermit, time::timeout};

use super::{
    hooks::secret_of,
    push::{self, Told},
};
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    chat,
    sync::Events,
    workspaces::{Alone, Stop, access_of},
};

pub const PATH: &str = "/v1/hooks/github/{workspace}/{hook}/{key}";
/// GitHub sends up to 25 MB. A push of a few hundred commits is far below this.
pub const BODY: usize = 5 * 1024 * 1024;
/// Bodies of one workspace in memory at the same time.
pub const AT_ONCE: usize = 2;
/// GitHub hangs up after 10 seconds and never tries again by itself, so both of
/// these together must be shorter.
const PLACE: Duration = Duration::from_secs(1);
const TURN: Duration = Duration::from_secs(7);
/// For a body to arrive. Whoever sends slowly must not keep a place from others.
const READ: Duration = Duration::from_secs(8);

/// What somebody enters at GitHub. The key keeps out everyone who only counts
/// through the numbers, before anything of theirs is read. It proves nothing:
/// that is for the signature.
pub fn address(app: &App, workspace: WorkspaceId, id: HookId) -> String {
    let parts = [i64::from(workspace), i64::from(id)].map(i64::to_be_bytes);
    let key = Secret::from_bytes(app.keys.mac("github_address", &[&parts[0], &parts[1]]));
    let base = &app.public_url;
    format!("{base}/v1/hooks/github/{workspace}/{id}/{}", key.reveal())
}

#[derive(Deserialize)]
struct Place {
    workspace: String,
    hook: String,
    key: String,
}

/// Whoever knows the address of a connection that is there, with a place for
/// what they send.
pub struct Caller {
    workspace: WorkspaceId,
    id: HookId,
    nonce: Vec<u8>,
    places: [OwnedSemaphorePermit; 2],
}

impl Caller {
    /// What they send, if it arrives in time.
    pub async fn body(&self, request: Request) -> Result<Result<Bytes, BytesRejection>, Refused> {
        let body = timeout(READ, Bytes::from_request(request, &())).await;
        Ok(body.map_err(|_| Error::Busy("GitHub sent too slowly"))?)
    }
}

impl FromRequestParts<Arc<App>> for Caller {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        let Path(place) = Path::<Place>::from_request_parts(parts, app)
            .await
            .map_err(|_| Refused::Unavailable)?;
        let workspace = place.workspace.parse().ok().and_then(WorkspaceId::new);
        let id = place.hook.parse().ok().and_then(HookId::new);
        let (Some(workspace), Some(id), Ok(key)) = (workspace, id, Secret::try_from(place.key))
        else {
            return Err(Refused::Unavailable);
        };
        let numbers = [i64::from(workspace), i64::from(id)].map(i64::to_be_bytes);
        let numbers: [&[u8]; 2] = [&numbers[0], &numbers[1]];
        if !app.keys.fits("github_address", &numbers, key.as_bytes()) {
            return Err(Refused::Unavailable);
        }
        let find = "SELECT nonce FROM github_hooks WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_scalar(find).bind(i64::from(workspace));
        let nonce = query.bind(i64::from(id)).fetch_optional(&app.pool).await?;
        let nonce = nonce.ok_or(Refused::Unavailable)?;
        let own = app.hooks.wait(workspace, PLACE).await?;
        let places = [own, app.all_hooks.wait((), PLACE).await?];
        Ok(Self {
            workspace,
            id,
            nonce,
            places,
        })
    }
}

pub async fn receive(
    app: &Arc<App>,
    caller: Caller,
    headers: &HeaderMap,
    body: Bytes,
) -> Result<(), Refused> {
    let Caller {
        workspace,
        id,
        nonce,
        places,
    } = caller;
    let secret = secret_of(app, workspace, id, &nonce);
    let word = |name| headers.get(name).and_then(|it| it.to_str().ok());
    let signature = word("x-hub-signature-256").unwrap_or_default();
    if !is_signed(&secret.reveal(), &body, signature) {
        return Err(Refused::Unavailable);
    }
    let kind = word(header::CONTENT_TYPE.as_str()).unwrap_or_default();
    if !kind.starts_with("application/json") {
        return Err(Refused::Malformed(StatusCode::UNSUPPORTED_MEDIA_TYPE));
    }
    let told = push::read(word("x-github-event").unwrap_or_default(), &body)?;
    if told == Told::Other {
        return Ok(());
    }
    let is_within = app.limits.pushes.take((workspace, id), 1);
    is_within.map_err(|wait| Refused::TooMany(Some(wait)))?;
    let body_hash = Sha256::digest(&body).into();
    // Waiting for the lock takes no memory worth a place.
    drop((body, places));
    let worker = Arc::clone(app);
    app.finish(async move {
        let done = write(&worker, (workspace, id), &nonce, told, body_hash).await;
        // Also after an error, which may hide a commit that went through.
        worker.hub.wake(workspace);
        done
    })
    .await
}

/// `signature` is the header `X-Hub-Signature-256`. Takes the same time whether
/// it fits or not.
fn is_signed(secret: &str, body: &[u8], signature: &str) -> bool {
    let signature = signature.strip_prefix("sha256=").unwrap_or_default();
    let Ok(signature) = Secret::try_from(signature.to_owned()) else {
        return false;
    };
    Hmac::<Sha256>::new_from_slice(secret.as_bytes()).is_ok_and(|mut mac| {
        mac.update(body);
        mac.verify_slice(signature.as_bytes()).is_ok()
    })
}

async fn write(
    app: &App,
    (workspace, id): (WorkspaceId, HookId),
    nonce: &[u8],
    told: Told,
    body_hash: [u8; 32],
) -> Result<(), Refused> {
    let opening = async {
        let turn = app.turn(workspace).await?;
        let alone = Alone::begin(&app.pool, workspace).await?;
        Ok::<_, Error>(alone.map(|it| (turn, it)))
    };
    let begun = timeout(TURN, opening).await;
    let begun = begun.map_err(|_| Error::Busy("a workspace had no time for GitHub"))??;
    let (_turn, mut alone) = begun.ok_or(Refused::Unavailable)?;
    let now = alone.now;
    let (repository, push) = match told {
        Told::Ping(repository) => (repository, None),
        Told::Push(push) => (Some(push.repository.clone()), Some(push)),
        Told::Other => return Ok(()),
    };
    // Again, because somebody may have ended it, or changed the secret.
    let hear = "
        UPDATE github_hooks h SET heard_at = $4, repository = coalesce($5, h.repository)
        FROM conversations c
        WHERE h.workspace_id = $1 AND h.id = $2 AND h.nonce = $3
            AND c.workspace_id = h.workspace_id AND c.id = h.conversation_id AND NOT c.is_archived
        RETURNING h.conversation_id, h.made_by
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(hear).bind(i64::from(workspace));
    let query = query.bind(i64::from(id)).bind(nonce);
    let query = query.bind(now).bind(repository);
    let heard = query.fetch_optional(alone.conn()).await?;
    let (conversation, member) = heard.ok_or(Refused::Unavailable)?;
    let Some(push) = push else {
        alone.commit(Events::default()).await?;
        return Ok(());
    };
    let insert = "
        INSERT INTO github_pushes (workspace_id, hook_id, body_hash, at) VALUES ($1, $2, $3, $4)
        ON CONFLICT DO NOTHING
    ";
    let query = sqlx::query(insert).bind(i64::from(workspace));
    let query = query.bind(i64::from(id)).bind(body_hash).bind(now);
    if query.execute(alone.conn()).await?.rows_affected() == 0 {
        // GitHub sent it again.
        return Ok(());
    }
    let member = MemberId::try_from(member)?;
    // Whoever connected it may have left. The line stays theirs, because every
    // message needs a member, but it never shows them.
    let access = access_of(alone.conn(), Reader { workspace, member }).await?;
    let mut change = alone.change(member, access.unwrap_or(Access::Guest), app.into());
    let id = chat::free_id(&mut change).await?;
    let line = ChatLine::Push { push };
    chat::tell_as(&mut change, id, member, conversation.try_into()?, &line).await?;
    change.settle().await.map_err(|stop| match stop {
        Stop::Refused(_) => Refused::Unavailable,
        Stop::TooMany(wait) => Refused::TooMany(Some(wait)),
        Stop::Failed(error) => Refused::Failed(error),
    })?;
    let events = change.finish().await?;
    alone.commit(events).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example in the documentation of GitHub.
    #[test]
    fn a_signature_is_the_one_of_github() {
        let secret = "It's a Secret to Everybody";
        let signature = "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";
        assert!(is_signed(secret, b"Hello, World!", signature));
        assert!(!is_signed(secret, b"Hello, World?", signature));
        assert!(!is_signed("another", b"Hello, World!", signature));
        for wrong in [
            "",
            "sha256=",
            &signature[7..],
            &signature[..70],
            "sha1=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17",
        ] {
            assert!(!is_signed(secret, b"Hello, World!", wrong), "{wrong}");
        }
    }
}
