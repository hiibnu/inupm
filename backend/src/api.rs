//! The requests: who may ask, what is read, and what an error looks like.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, FromRequestParts, MatchedPath, Path, Request, State,
        rejection::BytesRejection,
        ws::{WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use inupm_protocol::{
    Answer, Batch, ErrorBody, ErrorCode, MemberId, PROTOCOL, SessionInfo, Snapshot, WorkspaceId,
    http::{PROTOCOL_HEADER, SESSION},
    limits,
};
use sqlx::PgPool;
use tokio::sync::{oneshot, watch};

use crate::{
    Error, auth,
    running::Running,
    shares::Shares,
    sync::{self, Hub},
    workspaces::{self, Mint},
};

/// Longer than anything but a broken connection takes.
const REQUEST: Duration = Duration::from_secs(50);
/// A `Start` is tiny, and nothing else comes from an application yet.
const LIVE_FRAME: usize = 64 * 1024;
/// Open connections of one member. One whose cable was cut counts until the
/// server notices.
const CONNECTIONS: usize = 32;
/// Longer than one batch may wait for the lock of its workspace, and shorter
/// than the application waits for its answer.
const TURN: Duration = Duration::from_secs(25);

/// What every request works with.
pub struct App {
    pub pool: PgPool,
    pub hub: Hub,
    pub running: Running,
    pub mint: Mint,
    /// How many batches of one workspace may use the database, so that those who
    /// wait for its lock leave connections for everyone else.
    turns: Shares<WorkspaceId>,
    seats: Shares<Reader>,
    pub is_stopping: watch::Receiver<bool>,
}

impl App {
    pub fn new(pool: PgPool, is_stopping: watch::Receiver<bool>) -> Arc<Self> {
        let connections = pool.options().get_max_connections();
        let turns = usize::try_from(connections / 3).unwrap_or(1).max(1);
        Arc::new(Self {
            pool,
            hub: Hub::default(),
            running: Running::default(),
            mint: Mint::default(),
            turns: Shares::new(turns),
            seats: Shares::new(CONNECTIONS),
            is_stopping,
        })
    }
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route(SESSION, get(session))
        .route("/v1/workspaces/{workspace}/snapshot", get(snapshot))
        .route(
            "/v1/workspaces/{workspace}/commands",
            post(commands).layer(DefaultBodyLimit::max(limits::BATCH_BYTES)),
        )
        .route("/v1/workspaces/{workspace}/live", get(live))
        .route("/healthz", get(health))
        .fallback(async || Refused::Unavailable)
        .method_not_allowed_fallback(async || Refused::Malformed(StatusCode::METHOD_NOT_ALLOWED))
        .layer(middleware::from_fn(watch_over))
        .with_state(app)
}

/// Why a request got no answer.
#[derive(Debug)]
pub enum Refused {
    Malformed(StatusCode),
    SignedOut,
    Unavailable,
    Outdated,
    Failed(Error),
}

impl<E: Into<Error>> From<E> for Refused {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let (status, error) = match self {
            Self::Malformed(status) => (status, ErrorCode::Malformed),
            Self::SignedOut => (StatusCode::UNAUTHORIZED, ErrorCode::SignedOut),
            Self::Unavailable => (StatusCode::NOT_FOUND, ErrorCode::Unavailable),
            Self::Outdated => (StatusCode::UPGRADE_REQUIRED, ErrorCode::Outdated),
            Self::Failed(error) => {
                tracing::error!(%error, "a request failed");
                (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Failed)
            }
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}

async fn watch_over(path: Option<MatchedPath>, request: Request, next: Next) -> Response {
    let began = Instant::now();
    let method = request.method().clone();
    let answer = tokio::time::timeout(REQUEST, next.run(request)).await;
    let answer = answer.unwrap_or_else(|_| {
        tracing::warn!("a request took too long");
        let error = ErrorCode::Failed;
        (StatusCode::SERVICE_UNAVAILABLE, Json(ErrorBody { error })).into_response()
    });
    // The pattern, because anyone can write anything into an address.
    let path = path.as_ref().map_or("unknown", MatchedPath::as_str);
    let status = answer.status().as_u16();
    let ms = began.elapsed().as_millis();
    tracing::debug!(%method, path, status, ms, "answered");
    answer
}

/// Whoever has a session, on an application that is new enough.
struct Account(i64);

impl FromRequestParts<Arc<App>> for Account {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        if !is_supported(&parts.headers) {
            return Err(Refused::Outdated);
        }
        let token = parts.headers.get(header::AUTHORIZATION);
        let token = token
            .and_then(|it| it.to_str().ok())
            .and_then(|it| it.strip_prefix("Bearer "))
            .and_then(auth::Token::read)
            .ok_or(Refused::SignedOut)?;
        let account = auth::account(&app.pool, &token).await?;
        account.map(Self).ok_or(Refused::SignedOut)
    }
}

fn is_supported(headers: &HeaderMap) -> bool {
    let protocol = headers.get(PROTOCOL_HEADER).and_then(|it| it.to_str().ok());
    let protocol = protocol.and_then(|it| it.parse::<u32>().ok());
    protocol.is_some_and(|it| it >= PROTOCOL)
}

/// An active member of the workspace in the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Reader {
    pub workspace: WorkspaceId,
    pub member: MemberId,
}

impl FromRequestParts<Arc<App>> for Reader {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        let Account(account) = Account::from_request_parts(parts, app).await?;
        let Path(workspace) = Path::<String>::from_request_parts(parts, app)
            .await
            .map_err(|_| Refused::Unavailable)?;
        let workspace = workspace.parse().ok().and_then(WorkspaceId::new);
        let workspace = workspace.ok_or(Refused::Unavailable)?;
        let member = auth::membership(&app.pool, account, workspace).await?;
        let member = member.ok_or(Refused::Unavailable)?;
        Ok(Self { workspace, member })
    }
}

async fn health(State(app): State<Arc<App>>) -> Result<StatusCode, Refused> {
    sqlx::query("SELECT 1").execute(&app.pool).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn session(
    State(app): State<Arc<App>>,
    Account(account): Account,
) -> Result<Json<SessionInfo>, Refused> {
    let memberships = auth::memberships(&app.pool, account).await?;
    Ok(Json(SessionInfo { memberships }))
}

async fn snapshot(State(app): State<Arc<App>>, reader: Reader) -> Result<Json<Snapshot>, Refused> {
    let snapshot = sync::snapshot(&app.pool, reader).await?;
    snapshot.map(Json).ok_or(Refused::Unavailable)
}

async fn commands(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Answer>, Refused> {
    let body = body.map_err(|error| {
        Refused::Malformed(match error.status() {
            StatusCode::PAYLOAD_TOO_LARGE => StatusCode::PAYLOAD_TOO_LARGE,
            _ => StatusCode::BAD_REQUEST,
        })
    })?;
    let malformed = Refused::Malformed(StatusCode::BAD_REQUEST);
    let Ok(batch) = serde_json::from_slice::<Batch>(&body) else {
        return Err(malformed);
    };
    if batch.commands.is_empty() || batch.commands.len() > limits::BATCH_COMMANDS {
        return Err(malformed);
    }
    // In a task of its own: a request ends when the application hangs up, and
    // a batch that was stored by then must still wake the sender.
    let (answer, answered) = oneshot::channel();
    let work = app.clone();
    app.running.spawn(async move {
        let done = async {
            let _turn = work.turns.wait(reader.workspace, TURN).await?;
            workspaces::accept(&work.pool, &work.mint, reader, &batch).await
        };
        let done = done.await;
        // Also after an error, which may hide a commit that went through.
        work.hub.wake(reader.workspace);
        if answer.send(done).is_err() {
            tracing::debug!("nobody waited for an answer");
        }
    });
    let answer = answered.await??;
    answer.map(Json).ok_or(Refused::Unavailable)
}

async fn live(
    State(app): State<Arc<App>>,
    reader: Reader,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, Refused> {
    let upgrade = upgrade.map_err(|_| Refused::Malformed(StatusCode::BAD_REQUEST))?;
    let seat = app.seats.take(reader)?;
    let upgrade = upgrade
        .max_message_size(LIVE_FRAME)
        .max_frame_size(LIVE_FRAME);
    Ok(upgrade.on_upgrade(async move |socket| {
        let work = app.clone();
        app.running.spawn(async move {
            sync::converse(work, reader, socket).await;
            drop(seat);
        });
    }))
}
