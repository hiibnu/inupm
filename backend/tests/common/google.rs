//! A Google that runs in the test. It gives out codes for whatever person the
//! test wants, and checks what a client must send.

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use axum::{Router, extract::State, http::StatusCode, routing::post};
use reqwest::Url;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;

pub const CLIENT: &str = "test-client";
pub const CLIENT_SECRET: &str = "test-client-password";

/// By code: the challenge, and the answer to it.
type Codes = Arc<Mutex<HashMap<String, (String, String)>>>;

pub struct Google {
    pub address: SocketAddr,
    codes: Codes,
    server: tokio::task::JoinHandle<()>,
}

impl Google {
    pub async fn start() -> Self {
        let codes = Codes::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = Router::new().route("/token", post(token));
        let router = router.with_state(codes.clone());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            address,
            codes,
            server,
        }
    }

    /// What the server must be configured with.
    pub fn urls(&self) -> [String; 2] {
        ["auth", "token"].map(|it| format!("http://{}/{it}", self.address))
    }

    /// Someone chooses an account in the browser. Returns the state and a code,
    /// which stands for the ID token after `change`.
    pub fn choose(&self, url: &str, change: impl FnOnce(&mut Value)) -> (String, String) {
        let url: Url = url.parse().unwrap();
        assert_eq!(
            url.origin().ascii_serialization(),
            format!("http://{}", self.address)
        );
        let asked: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(asked["response_type"], "code");
        assert_eq!(asked["client_id"], CLIENT);
        assert_eq!(asked["scope"], "openid email profile");
        assert_eq!(
            asked["redirect_uri"],
            "https://inupm.example/v1/google/callback"
        );
        assert_eq!(asked["code_challenge_method"], "S256");
        let mut claims = json!({
            "iss": "https://accounts.google.com",
            "aud": CLIENT,
            "exp": time::OffsetDateTime::now_utc().unix_timestamp() + 3600,
            "nonce": asked["nonce"],
            "sub": "1",
            "email_verified": true,
            "hd": "inupm.test",
        });
        change(&mut claims);
        let code = format!("4/{}", super::fresh());
        let token = format!(
            "{}.{}.x",
            base64url(b"{}"),
            base64url(claims.to_string().as_bytes())
        );
        let answer = (asked["code_challenge"].clone(), token);
        self.codes.lock().unwrap().insert(code.clone(), answer);
        (asked["state"].clone(), code)
    }
}

impl Drop for Google {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn token(State(codes): State<Codes>, body: String) -> (StatusCode, String) {
    let form: Url = format!("http://it/?{body}").parse().unwrap();
    let form: HashMap<_, _> = form.query_pairs().into_owned().collect();
    // A code counts once.
    let known = codes.lock().unwrap().remove(&form["code"]);
    let challenge = base64url(&Sha256::digest(&form["code_verifier"]));
    match known {
        Some((expected, token))
            if expected == challenge
                && form["grant_type"] == "authorization_code"
                && form["client_id"] == CLIENT
                && form["client_secret"] == CLIENT_SECRET
                && form["redirect_uri"] == "https://inupm.example/v1/google/callback" =>
        {
            (StatusCode::OK, json!({ "id_token": token }).to_string())
        }
        _ => (
            StatusCode::BAD_REQUEST,
            json!({ "error": "invalid_grant" }).to_string(),
        ),
    }
}

fn base64url(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let bits: Vec<_> = bytes
        .iter()
        .flat_map(|it| (0..8).rev().map(move |nth| it >> nth & 1))
        .collect();
    let digit = |six: &[u8]| {
        let value = (0..6).fold(0, |sum, nth| sum << 1 | six.get(nth).copied().unwrap_or(0));
        char::from(DIGITS[usize::from(value)])
    };
    bits.chunks(6).map(digit).collect()
}
