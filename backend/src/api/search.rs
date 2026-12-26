//! Looking for something. With a body, because an address ends up in logs.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{State, rejection::BytesRejection},
    routing::post,
};
use inupm_protocol::{FileSearch, FoundFiles, FoundMessages, MessageSearch};

use super::{App, Reader, Refused, read};
use crate::search;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/v1/workspaces/{workspace}/search/messages", post(messages))
        .route("/v1/workspaces/{workspace}/search/files", post(files))
}

async fn messages(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<FoundMessages>, Refused> {
    let wanted = read::<MessageSearch>(body)?;
    search::find_messages(&app, reader, &wanted).await.map(Json)
}

async fn files(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<FoundFiles>, Refused> {
    let wanted = read::<FileSearch>(body)?;
    search::find_files(&app, reader, &wanted).await.map(Json)
}
