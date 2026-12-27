//! Files: asking for room, sending parts, and getting the bytes back.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, FromRequestParts, Path, State, rejection::BytesRejection},
    http::{HeaderMap, request::Parts},
    response::Response,
    routing::{get, post, put},
};
use inupm_protocol::{Done, FileId, FileState, NewFile};
use serde::Deserialize;

use super::{App, Entrant, Reader, Refused, read};
use crate::{
    files::{self, Part},
    patience::Peer,
};

/// Ends the only path whose requests are large.
pub const PART_PATH: &str = "/v1/workspaces/{workspace}/files/{file}/parts/{part}";

/// The only path whose answers are large and read as they are taken.
pub const DOWNLOAD_PATH: &str = "/v1/workspaces/{workspace}/files/{file}";

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/v1/workspaces/{workspace}/files", post(begin))
        .route(DOWNLOAD_PATH, get(download))
        .route(
            "/v1/workspaces/{workspace}/files/{file}/upload",
            get(state).delete(cancel),
        )
        .route(PART_PATH, put(put_part))
}

#[derive(Deserialize)]
struct Place {
    file: String,
    part: Option<String>,
}

/// The file in the address, and whoever asks about it.
struct About {
    reader: Reader,
    account: i64,
    file: FileId,
    part: Option<String>,
}

impl FromRequestParts<Arc<App>> for About {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        let Entrant { reader, session } = Entrant::from_request_parts(parts, app).await?;
        let Path(place) = Path::<Place>::from_request_parts(parts, app)
            .await
            .map_err(|_| Refused::Unavailable)?;
        let file = place.file.parse().ok().and_then(FileId::new);
        Ok(Self {
            reader,
            account: session.account,
            file: file.ok_or(Refused::Unavailable)?,
            part: place.part,
        })
    }
}

async fn begin(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<FileState>, Refused> {
    let new = read::<NewFile>(body)?;
    files::begin(&app, reader, &new).await.map(Json)
}

async fn state(State(app): State<Arc<App>>, about: About) -> Result<Json<FileState>, Refused> {
    files::state(&app, about.reader, about.file).await.map(Json)
}

async fn cancel(State(app): State<Arc<App>>, about: About) -> Result<Json<Done>, Refused> {
    let work = app.clone();
    let cancel = async move { files::cancel(&work, about.reader, about.file).await };
    app.finish(cancel).await?;
    Ok(Json(Done {}))
}

async fn put_part(
    State(app): State<Arc<App>>,
    about: About,
    ConnectInfo(peer): ConnectInfo<Peer>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<FileState>, Refused> {
    let number = about.part.and_then(|it| it.parse().ok());
    let part = Part {
        reader: about.reader,
        account: about.account,
        file: about.file,
        number: number.ok_or(Refused::MALFORMED)?,
    };
    let state = files::put_part(&app, part, &headers, body, &peer).await;
    state.map(Json)
}

async fn download(
    State(app): State<Arc<App>>,
    about: About,
    headers: HeaderMap,
) -> Result<Response, Refused> {
    files::download(&app, about.reader, about.file, &headers).await
}
