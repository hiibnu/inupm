//! The log of how a project goes.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        Path, Query, State,
        rejection::{BytesRejection, QueryRejection},
    },
    routing::{get, post},
};
use inupm_protocol::{ProjectId, ProjectUpdateId, ProjectUpdates};
use serde::Deserialize;

use super::{App, Reader, Refused, read};
use crate::projects::updates::{self, Deed};

pub fn routes() -> Router<Arc<App>> {
    let updates = "/v1/workspaces/{workspace}/projects/{project}/updates";
    Router::new()
        .route(updates, get(list))
        .route(&format!("{updates}/{{id}}"), post(say))
        .route(&format!("{updates}/{{id}}/delete"), post(delete))
        .route(&format!("{updates}/{{id}}/restore"), post(restore))
}

type Answer = Result<Json<ProjectUpdates>, Refused>;

#[derive(Deserialize)]
struct Place {
    project: String,
}

#[derive(Deserialize)]
struct Which {
    project: String,
    id: String,
}

fn project(typed: &str) -> Result<ProjectId, Refused> {
    let id = typed.parse().ok().and_then(ProjectId::new);
    id.ok_or(Refused::Unavailable)
}

impl Which {
    fn ids(&self) -> Result<(ProjectId, ProjectUpdateId), Refused> {
        let id = self.id.parse().ok().and_then(ProjectUpdateId::new);
        Ok((project(&self.project)?, id.ok_or(Refused::Unavailable)?))
    }
}

#[derive(Deserialize)]
struct Older {
    before: Option<ProjectUpdateId>,
}

async fn list(
    State(app): State<Arc<App>>,
    reader: Reader,
    Path(place): Path<Place>,
    older: Result<Query<Older>, QueryRejection>,
) -> Answer {
    let Query(Older { before }) = older.map_err(|_| Refused::MALFORMED)?;
    let project = project(&place.project)?;
    updates::page(&app, reader, project, before).await.map(Json)
}

async fn say(
    State(app): State<Arc<App>>,
    reader: Reader,
    Path(which): Path<Which>,
    body: Result<Bytes, BytesRejection>,
) -> Answer {
    let said = read(body)?;
    act(app, reader, &which, Deed::Say(said)).await
}

async fn delete(State(app): State<Arc<App>>, reader: Reader, Path(which): Path<Which>) -> Answer {
    act(app, reader, &which, Deed::Delete).await
}

async fn restore(State(app): State<Arc<App>>, reader: Reader, Path(which): Path<Which>) -> Answer {
    act(app, reader, &which, Deed::Restore).await
}

async fn act(app: Arc<App>, reader: Reader, which: &Which, deed: Deed) -> Answer {
    let ids = which.ids()?;
    let work = {
        let app = app.clone();
        async move { updates::act(&app, reader, ids, deed).await }
    };
    app.finish(work).await.map(Json)
}
