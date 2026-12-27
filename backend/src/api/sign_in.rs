//! Getting in and out.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        Query, State,
        rejection::{BytesRejection, QueryRejection},
    },
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use inupm_protocol::{
    CodeOutcome, CodeSent, Done, GoogleOutcome, GoogleStarted, Ways,
    sign_in::{CODE, CODE_CHECK, GOOGLE, GOOGLE_FINISH, SIGN_OUT, WAYS},
};

use super::{App, Refused, Supported, read};
use crate::{
    auth::{self, Caller, Returned, Session},
    calls,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(WAYS, get(ways))
        .route(CODE, post(send_code))
        .route(CODE_CHECK, post(check_code))
        .route(GOOGLE, post(start_google))
        .route(auth::CALLBACK, get(come_back))
        .route(GOOGLE_FINISH, post(finish_google))
        .route(SIGN_OUT, post(sign_out))
}

type Body = Result<Bytes, BytesRejection>;

async fn ways(State(app): State<Arc<App>>, _: Supported) -> Json<Ways> {
    let google = app.google.is_some();
    Json(Ways { google })
}

async fn send_code(
    State(app): State<Arc<App>>,
    _: Supported,
    caller: Caller,
    body: Body,
) -> Result<Json<CodeSent>, Refused> {
    let request = read(body)?;
    auth::send_code(&app, caller, &request).await.map(Json)
}

async fn check_code(
    State(app): State<Arc<App>>,
    _: Supported,
    body: Body,
) -> Result<Json<CodeOutcome>, Refused> {
    let check = read(body)?;
    auth::check_code(&app, &check).await.map(Json)
}

async fn start_google(
    State(app): State<Arc<App>>,
    _: Supported,
    caller: Caller,
    body: Body,
) -> Result<Json<GoogleStarted>, Refused> {
    let google = app.google.as_ref().ok_or(Refused::Unavailable)?;
    let request = read(body)?;
    let started = auth::start_google(&app, google, caller, &request).await?;
    Ok(Json(started))
}

/// Never logs what the browser brought.
async fn come_back(
    State(app): State<Arc<App>>,
    returned: Result<Query<Returned>, QueryRejection>,
) -> Result<Response, Refused> {
    let place = match (&app.google, &returned) {
        (Some(google), Ok(Query(returned))) => {
            auth::google_answered(&app, google, returned).await?
        }
        _ => None,
    };
    let referrer = (header::REFERRER_POLICY, "no-referrer");
    Ok(match place {
        Some(place) => {
            let place = (header::LOCATION, place);
            (StatusCode::FOUND, [referrer], [place]).into_response()
        }
        None => (StatusCode::BAD_REQUEST, [referrer], Html(LOST)).into_response(),
    })
}

/// For someone whose attempt is over or never was.
const LOST: &str = include_str!("lost.html");

async fn finish_google(
    State(app): State<Arc<App>>,
    _: Supported,
    body: Body,
) -> Result<Json<GoogleOutcome>, Refused> {
    let request = read(body)?;
    auth::finish_google(&app, &request).await.map(Json)
}

async fn sign_out(State(app): State<Arc<App>>, session: Session) -> Result<Json<Done>, Refused> {
    let work = app.clone();
    let ended = app.finish(async move {
        let ended = auth::end(&work.pool, session.id).await;
        if let Err(error) = calls::signed_out(&work, session.id).await {
            tracing::warn!(%error, "the sweep ends the call of a session");
        }
        // Also after an error, which may hide a commit that went through. After
        // the commit, so that a workspace they joined just now is among them.
        match auth::workspaces_of(&work.pool, session.account).await {
            Ok(workspaces) => workspaces.into_iter().for_each(|it| work.hub.wake(it)),
            Err(error) => {
                tracing::warn!(%error, "every sender has to look");
                work.hub.wake_all();
            }
        }
        Ok(ended?)
    });
    let ended = ended.await?;
    ended.then_some(Json(Done {})).ok_or(Refused::SignedOut)
}
