//! What the environment decides about a run.

use std::{
    env,
    fmt::{self, Debug},
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};

use inupm_protocol::limits;
use lettre::message::Mailbox;
use reqwest::Url;

use crate::{
    auth::{Google, Keys},
    calls::LiveKit,
    mail::Mailer,
};

const DATABASE: &str = "DATABASE_URL";
const LISTEN: &str = "INUPM_LISTEN";
const CONNECTIONS: &str = "INUPM_DB_CONNECTIONS";
const SECRET: &str = "INUPM_SECRET";
const PUBLIC_URL: &str = "INUPM_PUBLIC_URL";
const SMTP_URL: &str = "INUPM_SMTP_URL";
const MAIL_FROM: &str = "INUPM_MAIL_FROM";
const ADMIN_MAIL: &str = "INUPM_ADMIN_MAIL";
const BEHIND_PROXY: &str = "INUPM_BEHIND_PROXY";
/// Who may make workspaces: `everyone`, or only `owners` of one.
const NEW_WORKSPACES: &str = "INUPM_NEW_WORKSPACES";
/// Holds the bytes of all files.
pub const FOLDER: &str = "INUPM_FILES";
const QUOTA: &str = "INUPM_FILES_QUOTA_GB";
const KEEP_FREE: &str = "INUPM_FILES_KEEP_FREE_GB";
/// Where this server reaches LiveKit. Without it nobody is offered to call.
const LIVEKIT_URL: &str = "INUPM_LIVEKIT_URL";
/// Where applications do, if that is not `INUPM_PUBLIC_URL`.
const LIVEKIT_PUBLIC_URL: &str = "INUPM_LIVEKIT_PUBLIC_URL";
const LIVEKIT_KEY: &str = "INUPM_LIVEKIT_KEY";
const LIVEKIT_SECRET: &str = "INUPM_LIVEKIT_SECRET";
const GOOGLE_ID: &str = "GOOGLE_CLIENT_ID";
const GOOGLE_SECRET: &str = "GOOGLE_CLIENT_SECRET";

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
    #[error("{0} is not 32 random bytes in hex, as from `openssl rand -hex 32`")]
    Weak(&'static str),
    #[error("the folder in {0} {1}")]
    Folder(&'static str, &'static str),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::read(|name| env::var(name).ok())
    }

    fn read(value: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let value = |name| value(name).filter(|it| !it.is_empty());
        let listen = listen(value(LISTEN))?;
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

/// Where the server of this environment listens, whatever else is set.
pub fn listen_from_env() -> Result<SocketAddr, ConfigError> {
    listen(env::var(LISTEN).ok().filter(|it| !it.is_empty()))
}

fn listen(value: Option<String>) -> Result<SocketAddr, ConfigError> {
    value.map_or(Ok((Ipv4Addr::LOCALHOST, 8787).into()), |it| {
        it.parse().map_err(|_| ConfigError::Unclear(LISTEN))
    })
}

impl Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("listen", &self.listen)
            .field("connections", &self.connections)
            .finish_non_exhaustive()
    }
}

/// Where the bytes of files are, and how many there may be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Storage {
    pub(crate) folder: PathBuf,
    /// Bytes for each workspace.
    pub(crate) quota: u64,
    /// Bytes that stay free on the disk.
    pub(crate) keep_free: u64,
}

impl Storage {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::read(|name| env::var(name).ok())
    }

    /// From anything that knows values by the names of the environment.
    pub fn read(value: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let value = |name| value(name).filter(|it| !it.is_empty());
        let gigabytes = |name, default, least| {
            let count = value(name).map_or(Ok(default), |it| it.parse::<u64>());
            // What no disk has cannot be counted in the database either.
            let count = count.ok().filter(|it| (least..1 << 32).contains(it));
            count.map(|it| it << 30).ok_or(ConfigError::Unclear(name))
        };
        Ok(Self {
            folder: value(FOLDER).unwrap_or_else(|| "files".to_owned()).into(),
            quota: gigabytes(QUOTA, 10, 1)?,
            keep_free: gigabytes(KEEP_FREE, 2, 0)?,
        })
    }
}

/// What a server needs to let people in and to write to them.
pub struct Accounts {
    pub(crate) keys: Keys,
    /// Without a slash at the end.
    pub(crate) public_url: String,
    pub(crate) mailer: Mailer,
    pub(crate) google: Option<Google>,
    pub(crate) livekit: Option<LiveKit>,
    /// Whether a proxy in front says who the caller is.
    pub(crate) is_behind_proxy: bool,
    pub(crate) only_owners_found: bool,
}

impl Accounts {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::read(|name| env::var(name).ok())
    }

    /// From anything that knows values by the names of the environment.
    pub fn read(value: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let value = |name| value(name).filter(|it| !it.is_empty());
        let needed = |name| value(name).ok_or(ConfigError::Missing(name));
        let keys = Keys::read(&needed(SECRET)?).ok_or(ConfigError::Weak(SECRET))?;
        let public_url = origin(&needed(PUBLIC_URL)?).ok_or(ConfigError::Unclear(PUBLIC_URL))?;

        let smtp = needed(SMTP_URL)?;
        if !is_safe_to_mail_through(&smtp) {
            return Err(ConfigError::Unclear(SMTP_URL));
        }
        let from = needed(MAIL_FROM)?;
        let sender = from.parse::<Mailbox>().ok();
        if sender.is_none_or(|it| limits::clean_email(it.email.as_ref()).is_none()) {
            return Err(ConfigError::Unclear(MAIL_FROM));
        }
        let mailer = Mailer::new(&smtp, &from).ok_or(ConfigError::Unclear(SMTP_URL))?;

        let google = match (value(GOOGLE_ID), value(GOOGLE_SECRET)) {
            (None, None) => None,
            (Some(_), None) => return Err(ConfigError::Missing(GOOGLE_SECRET)),
            (None, Some(_)) => return Err(ConfigError::Missing(GOOGLE_ID)),
            (Some(id), Some(secret)) => {
                // A release never sends anyone anywhere but to Google.
                let endpoint = |name| value(name).filter(|_| cfg!(debug_assertions));
                let endpoints = ["GOOGLE_AUTH_URL", "GOOGLE_TOKEN_URL"].map(endpoint);
                let google = Google::new(id, secret, &public_url, endpoints);
                Some(google.ok_or(ConfigError::Unclear(GOOGLE_ID))?)
            }
        };
        let livekit = livekit(&value, &public_url)?;
        let is_behind_proxy = match value(BEHIND_PROXY).as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(_) => return Err(ConfigError::Unclear(BEHIND_PROXY)),
        };
        let only_owners_found = match value(NEW_WORKSPACES).as_deref() {
            None | Some("everyone") => false,
            Some("owners") => true,
            Some(_) => return Err(ConfigError::Unclear(NEW_WORKSPACES)),
        };
        Ok(Self {
            keys,
            public_url,
            mailer,
            google,
            livekit,
            is_behind_proxy,
            only_owners_found,
        })
    }
}

/// All of it or nothing. Half of it is a mistake that someone should hear of.
fn livekit(
    value: &impl Fn(&'static str) -> Option<String>,
    public_url: &str,
) -> Result<Option<LiveKit>, ConfigError> {
    let names = [LIVEKIT_URL, LIVEKIT_KEY, LIVEKIT_SECRET];
    let values = names.map(value);
    if values.iter().all(Option::is_none) {
        return Ok(None);
    }
    let missing = values.iter().position(Option::is_none);
    let [Some(url), Some(key), Some(secret)] = values else {
        return Err(ConfigError::Missing(names[missing.unwrap_or(0)]));
    };
    // Between two containers, so without TLS. The secret never goes this way.
    let url = bare(&url).filter(|it| matches!(it.scheme(), "http" | "https"));
    let url = url.ok_or(ConfigError::Unclear(LIVEKIT_URL))?;
    let is_plain = |it: char| it.is_ascii_alphanumeric() || it == '-' || it == '_';
    if !key.chars().all(is_plain) {
        return Err(ConfigError::Unclear(LIVEKIT_KEY));
    }
    if Keys::read(&secret).is_none() {
        return Err(ConfigError::Weak(LIVEKIT_SECRET));
    }
    let public = match value(LIVEKIT_PUBLIC_URL) {
        Some(it) => origin(&it).ok_or(ConfigError::Unclear(LIVEKIT_PUBLIC_URL))?,
        None => public_url.to_owned(),
    };
    let url = url.origin().ascii_serialization();
    // `https` becomes `wss`.
    let public = public.replacen("http", "ws", 1);
    let livekit = LiveKit::new(url, public, key, secret);
    livekit.map(Some).ok_or(ConfigError::Unclear(LIVEKIT_URL))
}

/// How to write to whoever runs the server. It has no `Debug`, because it holds
/// a password.
pub struct Notices {
    pub(crate) smtp_url: String,
    pub(crate) from: Mailbox,
    pub(crate) to: Mailbox,
}

impl Notices {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::read(|name| env::var(name).ok())
    }

    fn read(value: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let needed = |name| {
            let value = value(name).filter(|it| !it.is_empty());
            value.ok_or(ConfigError::Missing(name))
        };
        let mailbox = |name| {
            let mailbox = needed(name)?.parse::<Mailbox>();
            mailbox.map_err(|_| ConfigError::Unclear(name))
        };
        let smtp_url = needed(SMTP_URL)?;
        if !is_safe_to_mail_through(&smtp_url) {
            return Err(ConfigError::Unclear(SMTP_URL));
        }
        Ok(Self {
            smtp_url,
            from: mailbox(MAIL_FROM)?,
            to: mailbox(ADMIN_MAIL)?,
        })
    }
}

/// Only shows what is no secret.
impl Debug for Accounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Accounts")
            .field("public_url", &self.public_url)
            .field("offers_google", &self.google.is_some())
            .field("livekit", &self.livekit)
            .field("is_behind_proxy", &self.is_behind_proxy)
            .field("only_owners_found", &self.only_owners_found)
            .finish_non_exhaustive()
    }
}

/// The address of a server without anything behind it, reached over TLS or on
/// this computer.
fn origin(text: &str) -> Option<String> {
    let url = bare(text)?;
    let is_safe = url.scheme() == "https" || url.scheme() == "http" && is_this_computer(&url);
    is_safe.then(|| url.origin().ascii_serialization())
}

/// An address with nothing but a scheme, a host, and a port.
fn bare(text: &str) -> Option<Url> {
    let url: Url = text.parse().ok()?;
    let is_bare = url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    is_bare.then_some(url)
}

/// Codes and a password go this way, so it needs TLS that cannot be left out.
fn is_safe_to_mail_through(text: &str) -> bool {
    let Ok(url) = text.parse::<Url>() else {
        return false;
    };
    match (url.scheme(), url.query()) {
        ("smtps", None) | ("smtp", Some("tls=required")) => true,
        ("smtp", None) => is_this_computer(&url),
        _ => false,
    }
}

fn is_this_computer(url: &Url) -> bool {
    // An address of IPv6 stands in brackets.
    let host = url.host_str().unwrap_or_default();
    let address = host.trim_start_matches('[').trim_end_matches(']').parse();
    host == "localhost" || address.is_ok_and(|it: std::net::IpAddr| it.is_loopback())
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

    #[test]
    fn an_older_configuration_has_room_for_files() {
        let read = |values: &[(&str, &str)]| {
            Storage::read(|name| {
                let found = values.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| (*value).to_owned())
            })
        };
        let usual = read(&[]).unwrap();
        assert_eq!(usual.folder, PathBuf::from("files"));
        assert_eq!((usual.quota, usual.keep_free), (10 << 30, 2 << 30));
        let own = read(&[(FOLDER, "/srv/it"), (QUOTA, "1"), (KEEP_FREE, "0")]).unwrap();
        assert_eq!(own.folder, PathBuf::from("/srv/it"));
        assert_eq!((own.quota, own.keep_free), (1 << 30, 0));
        for (name, wrong) in [
            (QUOTA, "0"),
            (QUOTA, "1.5"),
            (QUOTA, "10 GB"),
            (KEEP_FREE, "-1"),
            (KEEP_FREE, "99999999999"),
        ] {
            assert_eq!(read(&[(name, wrong)]), Err(ConfigError::Unclear(name)));
        }
    }

    const GOOD: [(&str, &str); 4] = [
        (
            SECRET,
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
        ),
        (PUBLIC_URL, "https://inupm.example/"),
        (SMTP_URL, "smtps://it:hidden@mail.example"),
        (MAIL_FROM, "inupm <hello@inupm.example>"),
    ];

    /// The good values with some of them replaced or added.
    fn with(values: &[(&str, &str)]) -> Result<Accounts, ConfigError> {
        Accounts::read(|name| {
            let found = values.iter().chain(&GOOD).find(|(known, _)| *known == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn a_server_needs_everything_it_lets_people_in_with() {
        let accounts = with(&[]).unwrap();
        assert_eq!(accounts.public_url, "https://inupm.example");
        assert!(accounts.google.is_none() && !accounts.is_behind_proxy);
        assert!(!format!("{accounts:?}").contains("hidden"));
        let error = |name, value| with(&[(name, value)]).unwrap_err();
        for name in [SECRET, PUBLIC_URL, SMTP_URL, MAIL_FROM] {
            assert_eq!(error(name, ""), ConfigError::Missing(name));
        }
        let same = "0".repeat(64);
        let few = "0123456789abcdef".repeat(4);
        for weak in ["hidden", &same, &few] {
            assert_eq!(error(SECRET, weak), ConfigError::Weak(SECRET));
            assert!(!error(SECRET, weak).to_string().contains(weak));
        }
        assert!(
            with(&[(GOOGLE_ID, "a"), (GOOGLE_SECRET, "b")])
                .unwrap()
                .google
                .is_some()
        );
        assert_eq!(error(GOOGLE_ID, "a"), ConfigError::Missing(GOOGLE_SECRET));
        assert_eq!(error(GOOGLE_SECRET, "a"), ConfigError::Missing(GOOGLE_ID));
        assert_eq!(error(BEHIND_PROXY, "1"), ConfigError::Unclear(BEHIND_PROXY));
        assert_eq!(error(MAIL_FROM, "x"), ConfigError::Unclear(MAIL_FROM));
        assert!(!accounts.only_owners_found);
        let closed = with(&[(NEW_WORKSPACES, "owners")]).unwrap();
        assert!(closed.only_owners_found);
        assert_eq!(
            error(NEW_WORKSPACES, "owner"),
            ConfigError::Unclear(NEW_WORKSPACES)
        );
    }

    #[test]
    fn calls_need_all_of_their_settings() {
        let secret = GOOD[0].1;
        let all = [
            (LIVEKIT_URL, "http://livekit:7880"),
            (LIVEKIT_KEY, "inupm"),
            (LIVEKIT_SECRET, secret),
        ];
        assert!(with(&[]).unwrap().livekit.is_none());
        let accounts = with(&all).unwrap();
        assert!(!format!("{accounts:?}").contains(secret));
        let livekit = accounts.livekit.unwrap();
        assert_eq!(livekit.url, "http://livekit:7880");
        assert_eq!(livekit.public_url, "wss://inupm.example");
        let changed = |name, value| {
            let values = [&[(name, value)][..], &all].concat();
            with(&values).map(|it| it.livekit.unwrap().public_url)
        };
        for (name, _) in all {
            assert_eq!(changed(name, ""), Err(ConfigError::Missing(name)));
        }
        let other = changed(LIVEKIT_PUBLIC_URL, "http://127.0.0.1:7880");
        assert_eq!(other.as_deref(), Ok("ws://127.0.0.1:7880"));
        for (name, wrong) in [
            (LIVEKIT_URL, "livekit:7880"),
            (LIVEKIT_URL, "http://livekit/x"),
            (LIVEKIT_PUBLIC_URL, "http://a.example"),
            (LIVEKIT_KEY, "a: b"),
        ] {
            assert_eq!(changed(name, wrong), Err(ConfigError::Unclear(name)));
        }
        let weak = changed(LIVEKIT_SECRET, "hidden");
        assert_eq!(weak, Err(ConfigError::Weak(LIVEKIT_SECRET)));
    }

    #[test]
    fn whoever_runs_the_server_is_written_to_safely() {
        let read = |changed: (&str, &str)| {
            let admin = [(ADMIN_MAIL, "me@inupm.example")];
            let values: Vec<_> = [changed].into_iter().chain(admin).chain(GOOD).collect();
            Notices::read(|name| {
                let found = values.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| (*value).to_owned())
            })
        };
        assert!(read(("", "")).is_ok());
        for (name, wrong) in [(ADMIN_MAIL, "me"), (SMTP_URL, "smtp://a.example")] {
            assert_eq!(read((name, wrong)).err(), Some(ConfigError::Unclear(name)));
        }
        let missing = read((ADMIN_MAIL, "")).err();
        assert_eq!(missing, Some(ConfigError::Missing(ADMIN_MAIL)));
    }

    #[test]
    fn only_this_computer_is_reached_without_tls() {
        let is_good = |name, value| with(&[(name, value)]).is_ok();
        for good in [
            "http://127.0.0.1:8787",
            "http://localhost:1",
            "http://[::1]:80",
            "https://a.example:8443",
        ] {
            assert!(is_good(PUBLIC_URL, good), "{good}");
        }
        for wrong in [
            "http://a.example",
            "https://a.example/b",
            "https://a.example/?b",
            "https://it@a.example",
            "ftp://a.example",
            "a",
        ] {
            assert!(!is_good(PUBLIC_URL, wrong), "{wrong}");
        }
        for good in ["smtp://127.0.0.1:1025", "smtp://a.example?tls=required"] {
            assert!(is_good(SMTP_URL, good), "{good}");
        }
        for wrong in [
            "smtp://a.example",
            "smtp://a.example?tls=opportunistic",
            "https://a.example",
        ] {
            assert!(!is_good(SMTP_URL, wrong), "{wrong}");
        }
    }
}
