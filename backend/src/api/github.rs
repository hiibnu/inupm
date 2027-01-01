//! Connecting repositories at GitHub, and what GitHub sends from them.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Request, State, rejection::BytesRejection},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use inupm_protocol::{GithubConnected, GithubHooks, HookId, NewGithubHook};
use serde::Deserialize;

use super::{App, Refused, read, whole};
use crate::{
    github::{self, BODY, Caller, PATH},
    workspaces::Inviter,
};

pub fn routes() -> Router<Arc<App>> {
    let hooks = "/v1/workspaces/{workspace}/hooks";
    Router::new()
        .route(hooks, get(list).post(connect))
        .route(&format!("{hooks}/{{id}}/renew"), post(renew))
        .route(&format!("{hooks}/{{id}}/remove"), post(remove))
        .route(PATH, post(receive).layer(DefaultBodyLimit::max(BODY)))
}

type Body = Result<Bytes, BytesRejection>;

async fn list(
    State(app): State<Arc<App>>,
    Inviter { reader, .. }: Inviter,
) -> Result<Json<GithubHooks>, Refused> {
    github::list(&app, reader).await.map(Json)
}

async fn connect(
    State(app): State<Arc<App>>,
    Inviter { reader, .. }: Inviter,
    body: Body,
) -> Result<Json<GithubConnected>, Refused> {
    let NewGithubHook { channel } = read(body)?;
    github::connect(&app, reader, channel).await.map(Json)
}

#[derive(Deserialize)]
struct Which {
    id: String,
}

impl Which {
    fn id(&self) -> Result<HookId, Refused> {
        let id = self.id.parse().ok().and_then(HookId::new);
        id.ok_or(Refused::Unavailable)
    }
}

async fn renew(
    State(app): State<Arc<App>>,
    inviter: Inviter,
    Path(which): Path<Which>,
) -> Result<Json<GithubHooks>, Refused> {
    github::renew(&app, inviter.reader, which.id()?).await?;
    list(State(app), inviter).await
}

async fn remove(
    State(app): State<Arc<App>>,
    inviter: Inviter,
    Path(which): Path<Which>,
) -> Result<Json<GithubHooks>, Refused> {
    github::remove(&app, inviter.reader, which.id()?).await?;
    list(State(app), inviter).await
}

/// Without a session: the signature says that it is GitHub. The caller comes
/// first, so that nothing is read from anyone who knows no address.
async fn receive(
    State(app): State<Arc<App>>,
    caller: Caller,
    headers: HeaderMap,
    request: Request,
) -> Result<StatusCode, Refused> {
    let body = whole(caller.body(request).await?)?;
    github::receive(&app, caller, &headers, body).await?;
    Ok(StatusCode::NO_CONTENT)
}
