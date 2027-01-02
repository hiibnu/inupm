//! Checking in and out, and who did today.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        Path, State,
        rejection::{BytesRejection, PathRejection},
    },
    routing::get,
};
use inupm_protocol::{Attend, Attendance, AttendanceToday, Day};
use serde::Deserialize;

use super::{App, Reader, Refused, read};
use crate::{attendance, workspaces::Inviter};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(
            "/v1/workspaces/{workspace}/attendance",
            get(own).post(attend),
        )
        .route("/v1/workspaces/{workspace}/attendance/today", get(today))
        .route(
            "/v1/workspaces/{workspace}/attendance/{first}/{last}",
            get(between),
        )
}

async fn own(State(app): State<Arc<App>>, reader: Reader) -> Result<Json<Attendance>, Refused> {
    attendance::own(&app, reader, None).await.map(Json)
}

#[derive(Deserialize)]
struct Days {
    first: Day,
    last: Day,
}

async fn between(
    State(app): State<Arc<App>>,
    reader: Reader,
    days: Result<Path<Days>, PathRejection>,
) -> Result<Json<Attendance>, Refused> {
    let Path(Days { first, last }) = days.map_err(|_| Refused::MALFORMED)?;
    let days = Some((first, last));
    attendance::own(&app, reader, days).await.map(Json)
}

async fn attend(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Attendance>, Refused> {
    let Attend { to } = read(body)?;
    attendance::attend(&app, reader, to).await.map(Json)
}

async fn today(
    State(app): State<Arc<App>>,
    Inviter { reader, .. }: Inviter,
) -> Result<Json<AttendanceToday>, Refused> {
    attendance::today(&app, reader).await.map(Json)
}
