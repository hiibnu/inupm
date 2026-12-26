//! What the environment decides about a run.

use std::{
    env,
    fmt::{self, Debug},
    net::{Ipv4Addr, SocketAddr},
};

const DATABASE: &str = "DATABASE_URL";
const LISTEN: &str = "INUPM_LISTEN";
const CONNECTIONS: &str = "INUPM_DB_CONNECTIONS";

#[derive(Clone)]
pub struct Config {
    /// Holds a password.
    pub database_url: String,
    pub listen: SocketAddr,
    /// To the database, at most.
    pub connections: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    /// Never repeats the value, which may be a secret.
    #[error("{0} makes no sense")]
    Unclear(&'static str),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::read(|name| env::var(name).ok())
    }

    fn read(value: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let value = |name| value(name).filter(|it| !it.is_empty());
        let listen = value(LISTEN).map_or(Ok((Ipv4Addr::LOCALHOST, 8787).into()), |it| {
            it.parse().map_err(|_| ConfigError::Unclear(LISTEN))
        })?;
        let connections = value(CONNECTIONS).map_or(Ok(10), |it| {
            let count = it.parse().ok().filter(|count| *count > 0);
            count.ok_or(ConfigError::Unclear(CONNECTIONS))
        })?;
        Ok(Self {
            database_url: value(DATABASE).ok_or(ConfigError::Missing(DATABASE))?,
            listen,
            connections,
        })
    }
}

impl Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("listen", &self.listen)
            .field("connections", &self.connections)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(values: &[(&str, &str)]) -> Result<Config, ConfigError> {
        Config::read(|name| {
            let found = values.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn only_this_computer_reaches_a_server_that_nobody_configured() {
        let config = read(&[(DATABASE, "postgres://it:secret@host/db")]).unwrap();
        assert!(config.listen.ip().is_loopback());
        assert!(!format!("{config:?}").contains("secret"));
    }

    #[test]
    fn a_wrong_value_is_named_and_not_repeated() {
        let error = |values: &[_]| read(values).map(|_| ()).unwrap_err();
        assert_eq!(error(&[]), ConfigError::Missing(DATABASE));
        assert_eq!(
            error(&[(DATABASE, "x"), (LISTEN, "here")]),
            ConfigError::Unclear(LISTEN)
        );
        assert_eq!(
            error(&[(DATABASE, "x"), (CONNECTIONS, "0")]),
            ConfigError::Unclear(CONNECTIONS)
        );
    }
}
