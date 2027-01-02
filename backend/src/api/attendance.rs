//! Checking in and out, and who did today.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{State, rejection::BytesRejection},
    routing::get,
};
use inupm_protocol::{Attend, Attendance, AttendanceToday};

use super::{App, Reader, Refused, read};
use crate::{attendance, workspaces::Inviter};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(
            "/v1/workspaces/{workspace}/attendance",
            get(own).post(attend),
        )
        .route("/v1/workspaces/{workspace}/attendance/today", get(today))
}

async fn own(State(app): State<Arc<App>>, reader: Reader) -> Result<Json<Attendance>, Refused> {
    attendance::own(&app, reader).await.map(Json)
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
