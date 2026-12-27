//! Calls, and what LiveKit tells about them.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{State, rejection::BytesRejection},
    http::HeaderMap,
    routing::{get, post},
};
use inupm_protocol::{CallAnswer, Done};

use super::{App, Entrant, Reader, Refused, read};
use crate::calls;

/// Only LiveKit calls it, from inside. Caddy answers 404 to everyone else.
const HOOK_PATH: &str = "/v1/media/events";
/// Only Caddy does, before it passes someone on to LiveKit.
const ENTRY_PATH: &str = "/v1/media/entry";

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/v1/workspaces/{workspace}/calls/start", post(start))
        .route("/v1/workspaces/{workspace}/calls/join", post(join))
        .route("/v1/workspaces/{workspace}/calls/leave", post(leave))
        .route("/v1/workspaces/{workspace}/calls/decline", post(decline))
        .route(HOOK_PATH, post(heard))
        .route(ENTRY_PATH, get(may_enter))
}

type Body = Result<Bytes, BytesRejection>;

/// To its end, also if the application hangs up: whoever sits in a call without
/// an answer would be waited for.
async fn start(
    State(app): State<Arc<App>>,
    Entrant { reader, session }: Entrant,
    body: Body,
) -> Result<Json<CallAnswer>, Refused> {
    let wanted = read(body)?;
    let worker = Arc::clone(&app);
    let work = async move { calls::start(&worker, reader, session, wanted).await };
    app.finish(work).await.map(Json)
}

async fn join(
    State(app): State<Arc<App>>,
    Entrant { reader, session }: Entrant,
    body: Body,
) -> Result<Json<CallAnswer>, Refused> {
    let wanted = read(body)?;
    let worker = Arc::clone(&app);
    let work = async move { calls::join(&worker, reader, session, wanted).await };
    app.finish(work).await.map(Json)
}

async fn leave(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Body,
) -> Result<Json<Done>, Refused> {
    let wanted = read(body)?;
    let worker = Arc::clone(&app);
    let work = async move { calls::leave(&worker, reader, wanted).await };
    app.finish(work).await.map(|()| Json(Done {}))
}

async fn decline(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Body,
) -> Result<Json<Done>, Refused> {
    let wanted = read(body)?;
    let worker = Arc::clone(&app);
    let work = async move { calls::decline(&worker, reader, wanted).await };
    app.finish(work).await.map(|()| Json(Done {}))
}

async fn heard(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Result<(), Refused> {
    let body = body.map_err(|_| Refused::MALFORMED)?;
    calls::heard(&app, &headers, &body)
}

async fn may_enter(State(app): State<Arc<App>>, headers: HeaderMap) -> Result<(), Refused> {
    calls::may_enter(&app, &headers).await
}
