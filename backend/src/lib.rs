//! The server that several people share a workspace through. How it works is in
//! `docs/ARCHITECTURE.md`.

mod api;
mod approvals;
mod attendance;
mod audit;
mod auth;
mod calls;
mod chat;
mod cleaning;
mod config;
#[cfg(debug_assertions)]
mod dev_seed;
mod docs;
mod door;
mod error;
mod files;
mod github;
mod goals;
mod inbox;
mod jobs;
mod limits;
mod mail;
mod meetings;
mod operating;
mod own;
mod patience;
mod projects;
mod rules;
mod running;
mod sales;
mod search;
mod shares;
mod sync;
mod tasks;
mod teams;
mod workspaces;

use std::time::Duration;

use sqlx::{
    Connection, PgConnection, PgPool,
    migrate::{MigrateError, Migrator},
    postgres::{PgConnectOptions, PgPoolOptions},
};
use tokio::{net::TcpListener, signal, sync::watch, time::timeout};

pub use config::{Accounts, Config, ConfigError, Notices, Storage, listen_from_env};
#[cfg(debug_assertions)]
pub use dev_seed::{Seeded, dev_seed};
pub use error::{Error, Result};
pub use jobs::run_due;
pub use operating::{healthy, notify, schema};

use api::App;
use files::Depot;
use patience::{Patient, Peer};

/// Every change of the database, in order.
pub static MIGRATOR: Migrator = sqlx::migrate!();

/// How long requests and connections may take to end when the server stops.
const FAREWELL: Duration = Duration::from_secs(10);

/// To the database.
const CONNECTING: Duration = Duration::from_secs(5);

/// Brings the database up to date and serves until the process is told to end.
pub async fn run(config: &Config, accounts: Accounts, storage: Storage) -> Result<()> {
    let pool = connect(config).await?;
    let listener = TcpListener::bind(config.listen).await?;
    tracing::info!(address = %listener.local_addr()?, "listening");
    serve(listener, pool.clone(), accounts, storage, ended()).await?;
    if timeout(FAREWELL, pool.close()).await.is_err() {
        tracing::warn!("the database is still busy");
    }
    Ok(())
}

/// Opens the database and brings it up to date.
pub async fn connect(config: &Config) -> Result<PgPool> {
    let options = config.database_url.parse::<PgConnectOptions>()?;
    migrate(&options).await?;
    // Nobody waits longer than an application waits for its answer.
    let options = options.options([
        ("statement_timeout", "20s"),
        ("idle_in_transaction_session_timeout", "30s"),
    ]);
    let pool = PgPoolOptions::new()
        .max_connections(config.connections)
        .acquire_timeout(CONNECTING)
        .connect_with(options)
        .await?;
    Ok(pool)
}

/// On a connection of its own, because a change of a large table may take longer
/// than any request.
async fn migrate(options: &PgConnectOptions) -> Result<()> {
    let connecting = timeout(CONNECTING, PgConnection::connect_with(options));
    let mut conn = connecting
        .await
        .map_err(|_| Error::Busy("the database does not answer"))??;
    let done = MIGRATOR.run(&mut conn).await;
    if let Err(MigrateError::VersionMissing(newest)) = done {
        tracing::error!(
            newest,
            known = schema(),
            "a newer version of inupm changed this database. Start that version, \
            or restore a backup from before the update"
        );
    }
    done?;
    conn.close().await?;
    Ok(())
}

/// Serves until `stop` is done, and then lets everyone finish. The database
/// must be up to date.
pub async fn serve(
    listener: TcpListener,
    pool: PgPool,
    accounts: Accounts,
    storage: Storage,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<()> {
    let depot = Depot::open(storage).await?;
    let (stopping, is_stopping) = watch::channel(false);
    let app = App::new(pool, accounts, depot, is_stopping.clone());
    sync::start_forgetting(&app);
    jobs::start(&app);
    calls::start_watching(&app);
    let mut told = is_stopping.clone();
    let router = api::router(app.clone()).into_make_service_with_connect_info::<Peer>();
    let server = axum::serve(Patient::new(listener), router)
        .with_graceful_shutdown(async move {
            stop.await;
            stopping.send_replace(true);
        })
        .into_future();
    let too_late = async {
        // An error means that the server itself is gone already.
        if told.wait_for(|it| *it).await.is_ok() {
            tokio::time::sleep(FAREWELL).await;
        }
    };
    tokio::select! {
        ended = server => ended?,
        () = too_late => tracing::warn!("a request did not end in time"),
    }
    app.running.finish(FAREWELL).await;
    Ok(())
}

async fn ended() {
    let interrupted = async {
        if let Err(error) = signal::ctrl_c().await {
            tracing::error!(%error, "cannot hear an interrupt");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminated = async {
        match signal::unix::signal(signal::unix::SignalKind::terminate()) {
            Ok(mut terminate) => {
                terminate.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "cannot hear a request to end");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminated = std::future::pending::<()>();
    tokio::select! {
        () = interrupted => {}
        () = terminated => {}
    }
}
