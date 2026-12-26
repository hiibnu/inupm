//! Which server this run talks to, and as whom.

use std::{env, fmt, net::IpAddr, sync::Arc};

use tungstenite::http::Uri;

const SERVER: &str = "INUPM_SERVER";
const TOKEN: &str = "INUPM_TOKEN";

/// Where the server is, and the session that opens it.
#[derive(Clone)]
pub struct Address {
    /// Without a slash at the end. It names the copies on the disk as well.
    server: Arc<str>,
    host: Arc<str>,
    port: u16,
    is_secret: bool,
    token: Arc<str>,
}

/// Never repeats the value, which may be a secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error("INUPM_SERVER is no address of a server")]
    Unclear,
    #[error("INUPM_SERVER needs https, because it is not on this computer")]
    Open,
    #[error("INUPM_TOKEN is missing or no session")]
    Token,
}

impl Address {
    /// `None` without a server. Signing in replaces this in step 2, so a release
    /// build never looks.
    pub fn from_env() -> Result<Option<Self>, AddressError> {
        if !cfg!(debug_assertions) {
            return Ok(None);
        }
        let value = |name| env::var(name).ok().filter(|it| !it.is_empty());
        let server = value(SERVER);
        let token = value(TOKEN).unwrap_or_default();
        server.map(|it| Self::new(&it, &token)).transpose()
    }

    pub fn new(server: &str, token: &str) -> Result<Self, AddressError> {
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
        let is_token = token.len() == 64 && token.bytes().all(|it| it.is_ascii_hexdigit());
        if !is_token {
            return Err(AddressError::Token);
        }
        Ok(Self {
            server: server.into(),
            host: host.into(),
            port: authority
                .port_u16()
                .unwrap_or(if is_secret { 443 } else { 80 }),
            is_secret,
            token: token.into(),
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

    /// The value of the header that opens the session.
    pub fn bearer(&self) -> String {
        format!("Bearer {}", self.token)
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Address").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn nothing_leaves_this_computer_in_the_open() {
        let read = |server| Address::new(server, TOKEN).map(|it| it.live("/x"));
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
    fn a_token_is_checked_and_never_shown() {
        let server = "http://127.0.0.1:1";
        assert_eq!(Address::new(server, "").err(), Some(AddressError::Token));
        let address = Address::new(server, TOKEN).expect("good");
        assert_eq!(address.host(), ("127.0.0.1", 1));
        assert!(!format!("{address:?}").contains("0011"));
    }
}
