use std::fmt;

/// What can go wrong inside the server. None of it ever reaches a client in
/// words: they get an `ErrorCode` of the protocol.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the configuration is wrong: {0}")]
    Config(#[from] crate::ConfigError),
    #[error("the database failed: {}", Quiet(.0))]
    Database(#[from] sqlx::Error),
    #[error("the database could not be brought up to date: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("the network failed: {0}")]
    Network(#[from] std::io::Error),
    #[error("the folder of files failed: {}", Kind(.0))]
    Files(#[from] object_store::Error),
    #[error("the operating system gave no random bytes: {0}")]
    Random(#[from] getrandom::Error),
    #[error("a frame could not be written: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the database holds an impossible ID: {0}")]
    Id(#[from] inupm_protocol::NotAnId),
    #[error("the database holds an impossible value: {0}")]
    Value(#[from] inupm_protocol::NotAValue),
    #[error("the database holds an impossible number: {0}")]
    Number(#[from] std::num::TryFromIntError),
    #[error("the database holds an impossible date: {0}")]
    Date(#[from] time::error::ComponentRange),
    #[error("a mail did not go out: {0}")]
    Mail(&'static str),
    #[error("Google was no help: {0}")]
    Google(&'static str),
    #[error("LiveKit was no help: {0}")]
    LiveKit(&'static str),
    #[error("the server is broken: {0}")]
    Bug(&'static str),
    #[error("the server is busy: {0}")]
    Busy(&'static str),
    #[error("a task of the server ended early: {0}")]
    Ended(#[from] tokio::sync::oneshot::error::RecvError),
    #[error("work on the disk ended early")]
    Broken(#[from] tokio::task::JoinError),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The database quotes values of people in its messages, so only the code and
/// the constraint are told.
struct Quiet<'a>(&'a sqlx::Error);

impl fmt::Display for Quiet<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            sqlx::Error::Database(error) => write!(
                f,
                "code {}, constraint {}",
                error.code().as_deref().unwrap_or("none"),
                error.constraint().unwrap_or("none")
            ),
            sqlx::Error::ColumnDecode { index, .. } => write!(f, "column {index} is unreadable"),
            sqlx::Error::Decode(_) => f.write_str("a value is unreadable"),
            sqlx::Error::Encode(_) => f.write_str("a value cannot be sent"),
            other => other.fmt(f),
        }
    }
}

/// Only what went wrong, without the path that it happened at.
struct Kind<'a>(&'a object_store::Error);

impl fmt::Display for Kind<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut cause = std::error::Error::source(self.0);
        while let Some(error) = cause {
            if let Some(error) = error.downcast_ref::<std::io::Error>() {
                return write!(f, "{}", error.kind());
            }
            cause = error.source();
        }
        f.write_str("not a fault of the disk")
    }
}
