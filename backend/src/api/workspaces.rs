//! Making a workspace, everything about invitations, and the audit.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        Path, Query, State,
        rejection::{BytesRejection, QueryRejection},
    },
    http::header,
    response::{Html, IntoResponse},
    routing::{get, post},
};
use inupm_protocol::{
    AuditId, AuditPage, Decline, Done, Invitation, Invitations, Invite, InviteId, Invited,
    LinkRequest, LookAt, Membership,
    workspaces::{DECLINE, JOIN, LOOK, WORKSPACES},
};
use serde::Deserialize;

use super::{App, Refused, read};
use crate::{
    audit,
    auth::Session,
    workspaces::{self, Inviter},
};

pub fn routes() -> Router<Arc<App>> {
    let invitations = "/v1/workspaces/{workspace}/invitations";
    Router::new()
        .route(WORKSPACES, post(found))
        .route(LOOK, post(look))
        .route(JOIN, post(join))
        .route(DECLINE, post(decline))
        .route(invitations, get(list).post(invite))
        .route(&format!("{invitations}/link"), post(change_link))
        .route(&format!("{invitations}/{{id}}/resend"), post(resend))
        .route(&format!("{invitations}/{{id}}/withdraw"), post(withdraw))
        .route("/v1/workspaces/{workspace}/audit", get(audited))
        .route("/i/{token}", get(page))
}

type Body = Result<Bytes, BytesRejection>;

async fn found(
    State(app): State<Arc<App>>,
    session: Session,
    body: Body,
) -> Result<Json<Membership>, Refused> {
    let wanted = read(body)?;
    let made = workspaces::found(&app, session.account, &wanted).await?;
    Ok(Json(made))
}

async fn look(
    State(app): State<Arc<App>>,
    session: Session,
    body: Body,
) -> Result<Json<Invitation>, Refused> {
    let LookAt { token } = read(body)?;
    let found = workspaces::look(&app, session.account, token).await?;
    Ok(Json(found))
}

async fn join(
    State(app): State<Arc<App>>,
    session: Session,
    body: Body,
) -> Result<Json<Membership>, Refused> {
    let wanted = read(body)?;
    let work = app.clone();
    let joined = app.finish(async move { workspaces::join(&work, session.account, &wanted).await });
    joined.await.map(Json)
}

async fn decline(
    State(app): State<Arc<App>>,
    session: Session,
    body: Body,
) -> Result<Json<Done>, Refused> {
    let Decline { id } = read(body)?;
    workspaces::decline(&app, session.account, id).await?;
    Ok(Json(Done {}))
}

async fn list(State(app): State<Arc<App>>, inviter: Inviter) -> Result<Json<Invitations>, Refused> {
    let list = workspaces::list(&app, inviter.reader).await?;
    Ok(Json(list))
}

async fn invite(
    State(app): State<Arc<App>>,
    inviter: Inviter,
    body: Body,
) -> Result<Json<Invited>, Refused> {
    let invite = read::<Invite>(body)?;
    let work = app.clone();
    let sent = app.finish(async move { workspaces::invite(&work, inviter, &invite).await });
    sent.await.map(Json)
}

#[derive(Deserialize)]
struct Which {
    id: String,
}

impl Which {
    fn id(&self) -> Result<InviteId, Refused> {
        let id = self.id.parse().ok().and_then(InviteId::new);
        id.ok_or(Refused::Unavailable)
    }
}

async fn resend(
    State(app): State<Arc<App>>,
    inviter: Inviter,
    Path(which): Path<Which>,
) -> Result<Json<Invitations>, Refused> {
    let id = which.id()?;
    let work = app.clone();
    app.finish(async move { workspaces::resend(&work, inviter, id).await })
        .await?;
    list(State(app), inviter).await
}

async fn withdraw(
    State(app): State<Arc<App>>,
    inviter: Inviter,
    Path(which): Path<Which>,
) -> Result<Json<Invitations>, Refused> {
    workspaces::withdraw(&app, inviter.reader, which.id()?).await?;
    list(State(app), inviter).await
}

async fn change_link(
    State(app): State<Arc<App>>,
    inviter: Inviter,
    body: Body,
) -> Result<Json<Invitations>, Refused> {
    let LinkRequest { to } = read(body)?;
    workspaces::change_link(&app, inviter.reader, to).await?;
    list(State(app), inviter).await
}

#[derive(Deserialize)]
struct Older {
    before: Option<AuditId>,
}

async fn audited(
    State(app): State<Arc<App>>,
    inviter: Inviter,
    older: Result<Query<Older>, QueryRejection>,
) -> Result<Json<AuditPage>, Refused> {
    let Query(Older { before }) = older.map_err(|_| Refused::MALFORMED)?;
    audit::page(&app, inviter.reader, before).await.map(Json)
}

/// What a browser shows for a link or the address in a mail. It never looks at
/// the token, so it cannot tell a right one from a wrong one.
async fn page() -> impl IntoResponse {
    let headers = [
        ("x-robots-tag", "noindex"),
        (header::REFERRER_POLICY.as_str(), "no-referrer"),
        (
            header::CONTENT_SECURITY_POLICY.as_str(),
            "default-src 'none'; style-src 'unsafe-inline'",
        ),
    ];
    (headers, Html(include_str!("invitation.html")))
}
