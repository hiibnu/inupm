//! Which server this run talks to.

use std::{env, net::IpAddr, sync::Arc};

use inupm_protocol::Secret;
use tungstenite::http::Uri;

const SERVER: &str = "INUPM_SERVER";
const TOKEN: &str = "INUPM_TOKEN";

/// Where the server is. Who talks to it is in `keys.rs`.
#[derive(Clone, Debug)]
pub struct Address {
    /// Without a slash at the end. It names the copies on the disk as well.
    server: Arc<str>,
    host: Arc<str>,
    port: u16,
    is_secret: bool,
}

/// Never repeats the value, which may be a secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error("INUPM_SERVER is no address of a server")]
    Unclear,
    #[error("INUPM_SERVER needs https, because it is not on this computer")]
    Open,
    #[error("INUPM_TOKEN is no session")]
    Token,
}

impl Address {
    /// `None` without a server. A release build has the one it was built with,
    /// so nothing around it can send its session somewhere else.
    pub fn from_env() -> Result<Option<Self>, AddressError> {
        let server = if cfg!(debug_assertions) {
            value(SERVER)
        } else {
            option_env!("INUPM_SERVER").map(str::to_owned)
        };
        let server = server.filter(|it| !it.is_empty());
        server.map(|it| Self::new(&it)).transpose()
    }

    pub fn new(server: &str) -> Result<Self, AddressError> {
        let server = server.trim_end_matches('/');
        let uri: Uri = server.parse().map_err(|_| AddressError::Unclear)?;
        let is_secret = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err(AddressError::Unclear),
        };
        let authority = uri.authority().ok_or(AddressError::Unclear)?;
        if authority.as_str().contains('@') || uri.query().is_some() || uri.path() != "/" {
            return Err(AddressError::Unclear);
        }
        let host = authority.host();
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let is_here = host.parse().is_ok_and(|ip: IpAddr| ip.is_loopback()) || host == "localhost";
        if !is_secret && !is_here {
            return Err(AddressError::Open);
        }
        Ok(Self {
            server: server.into(),
            host: host.into(),
            port: authority
                .port_u16()
                .unwrap_or(if is_secret { 443 } else { 80 }),
            is_secret,
        })
    }

    pub fn server(&self) -> &Arc<str> {
        &self.server
    }

    /// For a socket.
    pub fn host(&self) -> (&str, u16) {
        (&self.host, self.port)
    }

    pub fn request(&self, path: &str) -> String {
        format!("{}{path}", self.server)
    }

    /// The same for a WebSocket.
    pub fn live(&self, path: &str) -> String {
        let scheme = if self.is_secret { "wss" } else { "ws" };
        let (_, rest) = self.server.split_once(':').unwrap_or_default();
        format!("{scheme}:{rest}{path}")
    }

    /// Whether an address in front of a path is this one.
    pub fn is_at(&self, other: &str) -> bool {
        let other = other.trim();
        let whole = if other.contains("://") {
            other.to_owned()
        } else {
            format!("https://{other}")
        };
        Self::new(&whole).is_ok_and(|other| {
            (other.host.to_lowercase(), other.port) == (self.host.to_lowercase(), self.port)
        })
    }
}

fn value(name: &str) -> Option<String> {
    env::var(name).ok()
}

/// A session from outside, for `backend/scripts/two_apps.py`. With it nobody
/// signs in, and nothing about an account is kept.
pub fn session_from_env() -> Result<Option<Secret>, AddressError> {
    let token = value(TOKEN).filter(|it| cfg!(debug_assertions) && !it.is_empty());
    let token = token.map(|it| it.to_lowercase().try_into());
    token.transpose().map_err(|_| AddressError::Token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leaves_this_computer_in_the_open() {
        let read = |server| Address::new(server).map(|it| it.live("/x"));
        assert_eq!(
            read("http://127.0.0.1:8787/").as_deref(),
            Ok("ws://127.0.0.1:8787/x")
        );
        assert_eq!(read("http://[::1]:80").as_deref(), Ok("ws://[::1]:80/x"));
        assert_eq!(
            read("https://kerja.example").as_deref(),
            Ok("wss://kerja.example/x")
        );
        assert_eq!(read("http://kerja.example"), Err(AddressError::Open));
        assert_eq!(read("http://127.0.0.1.example"), Err(AddressError::Open));
        for unclear in [
            "kerja",
            "ftp://127.0.0.1",
            "http://a@127.0.0.1",
            "http://127.0.0.1/a",
        ] {
            assert_eq!(read(unclear), Err(AddressError::Unclear), "{unclear}");
        }
    }

    #[test]
    fn a_link_of_another_server_is_noticed() {
        let address = Address::new("https://kerja.example").expect("good");
        for same in [
            "https://kerja.example",
            "kerja.example",
            " https://Kerja.example/",
        ] {
            assert!(address.is_at(same), "{same}");
        }
        for other in [
            "https://kerja.example.test",
            "https://kerja.example:444",
            "",
            "kerja",
        ] {
            assert!(!address.is_at(other), "{other}");
        }
    }
}
