//! The requests: who may ask, what is read, and what an error looks like.

mod attendance;
mod calls;
mod files;
mod github;
mod projects;
mod sales;
mod search;
mod sign_in;
mod workspaces;

pub use files::DOWNLOAD_PATH;

use std::{
    future::ready,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        ConnectInfo, DefaultBodyLimit, FromRequestParts, MatchedPath, Path, Request, State,
        rejection::BytesRejection,
        ws::{WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use inupm_protocol::{
    Answer, Batch, Capability, Command, ErrorBody, ErrorCode, MemberId, PROTOCOL, Secret,
    SessionInfo, Snapshot, WorkspaceId,
    http::{PROTOCOL_HEADER, SESSION},
    limits,
};
use serde::{Deserialize, de::DeserializeOwned};
use sqlx::PgPool;
use tokio::sync::{Notify, OwnedSemaphorePermit, oneshot, watch};

use crate::{
    Accounts, Error, Result,
    auth::{self, Caller, Google, Keys, Session},
    calls::{LiveKit, Watch},
    door::{self, Door},
    files::{Depot, Traffic},
    limits::Limits,
    mail::Mailer,
    patience::Peer,
    running::Running,
    shares::Shares,
    sync::{self, Hub},
    workspaces::{Inviter, Mint, accept, access_of, is_manager},
};

/// Longer than anything but a broken connection takes.
const REQUEST: Duration = Duration::from_secs(50);
/// Everything but a batch is small.
const BODY: usize = 16 * 1024;
/// Whatever an application says over an open connection is small.
const LIVE_FRAME: usize = 64 * 1024;
/// Open connections of one member. One whose cable was cut counts until the
/// server notices.
const CONNECTIONS: usize = 32;
/// Longer than one batch may wait for the lock of its workspace, and shorter
/// than the application waits for its answer.
const TURN: Duration = Duration::from_secs(25);
/// Longer than a part of a file may take, which has limits of its own.
const LARGE_REQUEST: Duration = Duration::from_mins(12);

pub const SNAPSHOT_PATH: &str = "/v1/workspaces/{workspace}/snapshot";
pub const HEALTH_PATH: &str = "/healthz";

/// What every request works with.
pub struct App {
    pub pool: PgPool,
    pub hub: Hub,
    /// Wakes whoever does what has a time.
    pub alarm: Notify,
    pub running: Running,
    pub mint: Mint,
    pub keys: Keys,
    pub mailer: Mailer,
    /// Without one, nobody is offered to sign in with Google.
    pub google: Option<Google>,
    /// Without one, nobody is offered to call.
    pub livekit: Option<LiveKit>,
    pub calls: Watch,
    pub public_url: String,
    is_behind_proxy: bool,
    /// Everybody else only joins the workspaces that are there.
    pub only_owners_found: bool,
    /// How many batches of one workspace may use the database, so that those who
    /// wait for its lock leave connections for everyone else.
    turns: Shares<WorkspaceId>,
    seats: Shares<Reader>,
    pub limits: Limits,
    pub door: Door,
    pub depot: Arc<Depot>,
    pub traffic: Traffic,
    /// Requests of GitHub that are in memory, of one workspace and of all.
    pub hooks: Shares<WorkspaceId>,
    pub all_hooks: Shares<()>,
    pub searches: Shares<WorkspaceId>,
    /// The same for all workspaces together.
    pub all_searches: Shares<()>,
    pub is_stopping: watch::Receiver<bool>,
}

impl App {
    pub fn new(
        pool: PgPool,
        accounts: Accounts,
        depot: Depot,
        is_stopping: watch::Receiver<bool>,
    ) -> Arc<Self> {
        let connections = pool.options().get_max_connections();
        let places = |share: u32| usize::try_from(share).unwrap_or(1).max(1);
        Arc::new(Self {
            pool,
            hub: Hub::default(),
            alarm: Notify::new(),
            running: Running::default(),
            mint: Mint::default(),
            keys: accounts.keys,
            mailer: accounts.mailer,
            google: accounts.google,
            livekit: accounts.livekit,
            calls: Watch::default(),
            public_url: accounts.public_url,
            is_behind_proxy: accounts.is_behind_proxy,
            only_owners_found: accounts.only_owners_found,
            turns: Shares::new(places(connections / 3)),
            seats: Shares::new(CONNECTIONS),
            limits: Limits::default(),
            door: Door::default(),
            depot: Arc::new(depot),
            traffic: Traffic::default(),
            hooks: Shares::new(crate::github::AT_ONCE),
            all_hooks: Shares::new(crate::github::AT_ONCE * 4),
            searches: Shares::new(crate::search::AT_ONCE),
            all_searches: Shares::new(places(connections / 2)),
            is_stopping,
        })
    }

    /// All of what this server can do.
    pub fn capabilities(&self) -> Vec<Capability> {
        let calls = self.livekit.is_some().then_some(Capability::Calls);
        let known = Capability::STEP_5.into_iter().chain(Capability::STEP_6);
        let known = known.chain(Capability::STEP_7).chain(Capability::STEP_8);
        let known = known.chain(Capability::STEP_9);
        let known = known.chain(Capability::STEP_10);
        let known = known.chain(Capability::STEP_11);
        let known = known.chain(Capability::STEP_12);
        let known = known.chain(Capability::STEP_13);
        let known = known.chain(Capability::STEP_14);
        let known = known.chain(Capability::STEP_15);
        let known = known.chain(Capability::STEP_16);
        let known = known.chain(Capability::STEP_17);
        let known = known.chain(Capability::STEP_18);
        let known = known.chain(Capability::STEP_19);
        let known = known.chain(Capability::STEP_20);
        let known = known.chain(Capability::STEP_21);
        let known = known.chain(Capability::STEP_22);
        let known = known.chain(Capability::STEP_23);
        let known = known.chain(Capability::STEP_24);
        let known = known.chain(Capability::STEP_25);
        known.chain(calls).collect()
    }

    /// Must be held by whoever is about to wait for the lock of a workspace.
    pub async fn turn(&self, workspace: WorkspaceId) -> Result<OwnedSemaphorePermit> {
        self.turns.wait(workspace, TURN).await
    }

    /// Does the work to its end, also if the application hangs up.
    pub async fn finish<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, Refused>> + Send + 'static,
    ) -> Result<T, Refused> {
        let (answer, answered) = oneshot::channel();
        self.running.spawn(async move {
            if answer.send(work.await).is_err() {
                tracing::debug!("nobody waited for an answer");
            }
        });
        answered.await?
    }
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route(SESSION, get(session))
        .route(SNAPSHOT_PATH, get(snapshot))
        .route(
            "/v1/workspaces/{workspace}/commands",
            post(commands).layer(DefaultBodyLimit::max(limits::BATCH_BYTES)),
        )
        .route("/v1/workspaces/{workspace}/live", get(live))
        .route(HEALTH_PATH, get(health))
        .merge(attendance::routes())
        .merge(sales::routes())
        .merge(calls::routes())
        .merge(files::routes())
        .merge(github::routes())
        .merge(projects::routes())
        .merge(search::routes())
        .merge(sign_in::routes())
        .merge(workspaces::routes())
        .fallback(async || Refused::Unavailable)
        .method_not_allowed_fallback(async || Refused::Malformed(StatusCode::METHOD_NOT_ALLOWED))
        .layer(DefaultBodyLimit::max(BODY))
        .layer(middleware::from_fn_with_state(app.clone(), door::guard))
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
    /// With the seconds until it makes sense to ask again, if time helps.
    TooMany(Option<u32>),
    OverQuota,
    NoRoom,
    Changed,
    Failed(Error),
}

impl Refused {
    pub const MALFORMED: Self = Self::Malformed(StatusCode::BAD_REQUEST);
}

impl<E: Into<Error>> From<E> for Refused {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let mut wait = None;
        let (status, error) = match self {
            Self::Malformed(status) => (status, ErrorCode::Malformed),
            Self::SignedOut => (StatusCode::UNAUTHORIZED, ErrorCode::SignedOut),
            Self::Unavailable => (StatusCode::NOT_FOUND, ErrorCode::Unavailable),
            Self::Outdated => (StatusCode::UPGRADE_REQUIRED, ErrorCode::Outdated),
            Self::TooMany(seconds) => {
                wait = seconds;
                (StatusCode::TOO_MANY_REQUESTS, ErrorCode::TooMany)
            }
            Self::OverQuota => (StatusCode::INSUFFICIENT_STORAGE, ErrorCode::OverQuota),
            Self::NoRoom => (StatusCode::INSUFFICIENT_STORAGE, ErrorCode::NoRoom),
            Self::Changed => (StatusCode::CONFLICT, ErrorCode::Changed),
            Self::Failed(error) => {
                tracing::error!(%error, "a request failed");
                (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Failed)
            }
        };
        (status, Json(ErrorBody { error, wait })).into_response()
    }
}

async fn watch_over(path: Option<MatchedPath>, request: Request, next: Next) -> Response {
    let began = Instant::now();
    let method = request.method().clone();
    // The pattern, because anyone can write anything into an address.
    let path = path.as_ref().map_or("unknown", MatchedPath::as_str);
    let at_most = match path {
        files::PART_PATH => LARGE_REQUEST,
        _ => REQUEST,
    };
    let answer = tokio::time::timeout(at_most, next.run(request)).await;
    let mut answer = answer.unwrap_or_else(|_| {
        tracing::warn!("a request took too long");
        let error = ErrorCode::Failed;
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ErrorBody::from(error)),
        )
            .into_response()
    });
    // Answers hold tokens, and all of them are only for whoever asked.
    let no_store = HeaderValue::from_static("no-store");
    answer.headers_mut().insert(header::CACHE_CONTROL, no_store);
    let status = answer.status().as_u16();
    let ms = began.elapsed().as_millis();
    tracing::debug!(%method, path, status, ms, "answered");
    answer
}

/// An application that is new enough, whoever uses it.
struct Supported;

impl FromRequestParts<Arc<App>> for Supported {
    type Rejection = Refused;

    fn from_request_parts(
        parts: &mut Parts,
        _: &Arc<App>,
    ) -> impl Future<Output = Result<Self, Refused>> {
        let is_supported = is_supported(&parts.headers);
        ready(is_supported.then_some(Self).ok_or(Refused::Outdated))
    }
}

/// Whoever has a session, on an application that is new enough.
impl FromRequestParts<Arc<App>> for Session {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        Supported::from_request_parts(parts, app).await?;
        let token = parts.headers.get(header::AUTHORIZATION);
        let token = token
            .and_then(|it| it.to_str().ok())
            .and_then(|it| it.strip_prefix("Bearer "))
            .and_then(|it| Secret::try_from(it.to_owned()).ok())
            .ok_or(Refused::SignedOut)?;
        let session = auth::session(&app.pool, &token).await?;
        session.ok_or(Refused::SignedOut)
    }
}

impl FromRequestParts<Arc<App>> for Caller {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        let ConnectInfo(peer) = ConnectInfo::<Peer>::from_request_parts(parts, app)
            .await
            .map_err(|_| Error::Bug("nobody knows who is calling"))?;
        // Whoever calls can write any address into this header. Only the last
        // one is from the proxy itself.
        let told = parts.headers.get_all("x-forwarded-for").iter().next_back();
        let told = told
            .filter(|_| app.is_behind_proxy)
            .and_then(|it| it.to_str().ok())
            .and_then(|it| it.rsplit(',').next())
            .and_then(|it| it.trim().parse().ok());
        Ok(Self::new(told.unwrap_or(peer.address.ip())))
    }
}

/// The JSON of a request.
fn read<T: DeserializeOwned>(body: Result<Bytes, BytesRejection>) -> Result<T, Refused> {
    serde_json::from_slice(&whole(body)?).map_err(|_| Refused::MALFORMED)
}

/// A body that arrived and is not too large.
fn whole(body: Result<Bytes, BytesRejection>) -> Result<Bytes, Refused> {
    body.map_err(|error| {
        Refused::Malformed(match error.status() {
            StatusCode::PAYLOAD_TOO_LARGE => StatusCode::PAYLOAD_TOO_LARGE,
            _ => StatusCode::BAD_REQUEST,
        })
    })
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

/// A reader with the session that lets them in.
struct Entrant {
    reader: Reader,
    session: Session,
}

/// Some paths go on after the workspace.
#[derive(Deserialize)]
struct Place {
    workspace: String,
}

impl FromRequestParts<Arc<App>> for Entrant {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        let session = Session::from_request_parts(parts, app).await?;
        let Path(place) = Path::<Place>::from_request_parts(parts, app)
            .await
            .map_err(|_| Refused::Unavailable)?;
        let workspace = place.workspace.parse().ok().and_then(WorkspaceId::new);
        let workspace = workspace.ok_or(Refused::Unavailable)?;
        let member = auth::membership(&app.pool, session.account, workspace).await?;
        let member = member.ok_or(Refused::Unavailable)?;
        let reader = Reader { workspace, member };
        Ok(Self { reader, session })
    }
}

impl FromRequestParts<Arc<App>> for Reader {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        let entrant = Entrant::from_request_parts(parts, app).await?;
        Ok(entrant.reader)
    }
}

/// Someone who runs the workspace, at least until the lock says otherwise.
impl FromRequestParts<Arc<App>> for Inviter {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Refused> {
        let Entrant { reader, session } = Entrant::from_request_parts(parts, app).await?;
        let mut conn = app.pool.acquire().await?;
        let access = access_of(&mut conn, reader).await?;
        if !access.is_some_and(is_manager) {
            return Err(Refused::Unavailable);
        }
        Ok(Self {
            reader,
            account: session.account,
        })
    }
}

async fn health(State(app): State<Arc<App>>) -> Result<StatusCode, Refused> {
    sqlx::query("SELECT 1").execute(&app.pool).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn session(
    State(app): State<Arc<App>>,
    session: Session,
) -> Result<Json<SessionInfo>, Refused> {
    let mut conn = app.pool.acquire().await?;
    let info = auth::session_info(&app, &mut conn, session.account).await?;
    Ok(Json(info))
}

async fn snapshot(State(app): State<Arc<App>>, reader: Reader) -> Result<Json<Snapshot>, Refused> {
    let snapshot = sync::snapshot(&app, reader).await?;
    snapshot.map(Json).ok_or(Refused::Unavailable)
}

async fn commands(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Answer>, Refused> {
    let batch = read::<Batch>(body)?;
    if batch.commands.is_empty() || batch.commands.len() > limits::BATCH_COMMANDS {
        return Err(Refused::MALFORMED);
    }
    let sizes = batch.commands.iter().map(|it| match it {
        Command::CreateTasks { tasks } => tasks.len().max(1),
        _ => 1,
    });
    let count = u32::try_from(sizes.sum::<usize>())?;
    let is_within = app.limits.commands.take(reader, count);
    is_within.map_err(|wait| Refused::TooMany(Some(wait)))?;
    // To its end, because a batch that was stored must still wake the sender.
    let work = app.clone();
    let answer = app.finish(async move {
        let done = async {
            let _turn = work.turn(reader.workspace).await?;
            accept(&work, reader, &batch).await
        };
        let done: Result<_, Refused> = done.await;
        // Also after an error, which may hide a commit that went through.
        work.hub.wake(reader.workspace);
        done
    });
    answer.await?.map(Json).ok_or(Refused::Unavailable)
}

async fn live(
    State(app): State<Arc<App>>,
    Entrant { reader, session }: Entrant,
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
            sync::converse(work, reader, session, socket).await;
            drop(seat);
        });
    }))
}
