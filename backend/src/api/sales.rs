//! Deals, and who sees them.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State, rejection::BytesRejection},
    routing::{get, post},
};
use inupm_protocol::{DealId, Sales};
use serde::Deserialize;

use super::{App, Reader, Refused, read};
use crate::{sales, workspaces::Inviter};

pub fn routes() -> Router<Arc<App>> {
    let sales = "/v1/workspaces/{workspace}/sales";
    Router::new()
        .route(sales, get(list))
        .route(&format!("{sales}/people"), post(set_person))
        .route(&format!("{sales}/deals/{{id}}"), post(save))
        .route(&format!("{sales}/deals/{{id}}/delete"), post(delete))
}

type Body = Result<Bytes, BytesRejection>;

#[derive(Deserialize)]
struct Which {
    id: String,
}

impl Which {
    fn id(&self) -> Result<DealId, Refused> {
        let id = self.id.parse().ok().and_then(DealId::new);
        id.ok_or(Refused::Unavailable)
    }
}

async fn list(State(app): State<Arc<App>>, reader: Reader) -> Result<Json<Sales>, Refused> {
    sales::list(&app, reader).await.map(Json)
}

async fn save(
    State(app): State<Arc<App>>,
    reader: Reader,
    Path(which): Path<Which>,
    body: Body,
) -> Result<Json<Sales>, Refused> {
    let wanted = read(body)?;
    sales::save(&app, reader, which.id()?, wanted)
        .await
        .map(Json)
}

async fn delete(
    State(app): State<Arc<App>>,
    reader: Reader,
    Path(which): Path<Which>,
    body: Body,
) -> Result<Json<Sales>, Refused> {
    let wanted = read(body)?;
    sales::delete(&app, reader, which.id()?, wanted)
        .await
        .map(Json)
}

async fn set_person(
    State(app): State<Arc<App>>,
    Inviter { reader, .. }: Inviter,
    body: Body,
) -> Result<Json<Sales>, Refused> {
    let to = read(body)?;
    let work = {
        let app = app.clone();
        async move { sales::set_person(&app, reader, to).await }
    };
    app.finish(work).await.map(Json)
}
