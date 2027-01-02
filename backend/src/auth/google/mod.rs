//! Signing in with Google: the application asks, the browser comes back to this
//! server, and the application gets a code that counts once and only for it.

mod id_token;

use std::time::Duration;

use inupm_protocol::{
    GoogleFinish, GoogleOutcome, GoogleReturnProblem, GoogleStart, GoogleStarted, ReturnTag,
    Secret, limits as texts,
    sign_in::{GOOGLE_SECONDS, google_return},
};
use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use super::{
    Caller, hash,
    limits::{self, Limit},
    random_secret, sign_in,
};
use crate::{
    Error, Result,
    api::{App, Refused},
};
use id_token::Claims;
pub use id_token::{base64url, from_base64url};

const AUTH: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
/// The path that Google sends the browser to.
pub const CALLBACK: &str = "/v1/google/callback";
/// For the whole exchange of a code.
const EXCHANGE: Duration = Duration::from_secs(10);
const LARGEST_ANSWER: usize = 64 * 1024;
const FOR_CALLER: i32 = 60;
const IN_ALL: i32 = 5_000;
/// The lowest port that a program without special rights can listen on.
const FIRST_PORT: u16 = 1024;

/// What Google knows this server by. It has no `Debug`.
pub struct Google {
    client_id: String,
    client_secret: String,
    auth: Url,
    token: Url,
    redirect: String,
    http: Client,
}

impl Google {
    /// Other endpoints than those of Google are for tests. `None` if one of
    /// them is no address.
    pub fn new(
        client_id: String,
        client_secret: String,
        public_url: &str,
        [auth, token]: [Option<String>; 2],
    ) -> Option<Self> {
        let is_real = token.is_none();
        let http = Client::builder()
            .timeout(EXCHANGE)
            .redirect(Policy::none())
            .https_only(is_real)
            .build();
        Some(Self {
            client_id,
            client_secret,
            auth: auth.as_deref().unwrap_or(AUTH).parse().ok()?,
            token: token.as_deref().unwrap_or(TOKEN).parse().ok()?,
            redirect: format!("{public_url}{CALLBACK}"),
            http: http.ok()?,
        })
    }

    /// Turns the code of the browser into what Google says about the person.
    async fn exchange(&self, code: &str, verifier: &str) -> Result<Claims> {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &self.client_id),
            ("client_secret", &self.client_secret),
            ("redirect_uri", &self.redirect),
            ("code_verifier", verifier),
        ];
        let request = self.http.post(self.token.clone()).form(&form);
        // The address in an error of the client says nothing new.
        let failed = |error: reqwest::Error| {
            Error::Google(if error.is_timeout() {
                "it took too long"
            } else {
                "it cannot be reached"
            })
        };
        let mut answer = request.send().await.map_err(failed)?;
        if !answer.status().is_success() {
            return Err(Error::Google("it did not take the code"));
        }
        let mut body = Vec::new();
        while let Some(part) = answer.chunk().await.map_err(failed)? {
            body.extend_from_slice(&part);
            if body.len() > LARGEST_ANSWER {
                return Err(Error::Google("its answer is too large"));
            }
        }
        let answer: TokenAnswer =
            serde_json::from_slice(&body).map_err(|_| Error::Google("its answer is unreadable"))?;
        Claims::read(&answer.id_token).ok_or(Error::Google("its ID token is unreadable"))
    }
}

#[derive(Deserialize)]
struct TokenAnswer {
    id_token: String,
}

pub async fn start(
    app: &App,
    google: &Google,
    caller: Caller,
    request: &GoogleStart,
) -> Result<GoogleStarted, Refused> {
    if request.port < FIRST_PORT {
        return Err(Refused::MALFORMED);
    }
    let state = random_secret()?;
    let mut tx = app.pool.begin().await?;
    let (home, network) = (caller.home(), caller.network());
    let mut limits: Vec<_> = limits::of_caller("google_ip", &home, &network, FOR_CALLER).collect();
    limits.push(Limit {
        kind: "google_total",
        of: vec![],
        most: IN_ALL,
    });
    limits::count(&mut tx, &app.keys, 1, &limits).await?;
    let insert = "
        INSERT INTO google_attempts (state_hash, port, tag, verifier_hash, expires_at)
        VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5))
    ";
    let query = sqlx::query(insert).bind(hash(&state));
    let query = query.bind(i32::from(request.port));
    let query = query.bind(&request.tag.as_bytes()[..]);
    let query = query.bind(hash(&request.verifier));
    let query = query.bind(f64::from(GOOGLE_SECONDS));
    query.execute(&mut *tx).await?;
    tx.commit().await?;

    let challenge = Sha256::digest(derived(app, "pkce", &state).as_bytes());
    let mut url = google.auth.clone();
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &google.client_id)
        .append_pair("redirect_uri", &google.redirect)
        .append_pair("scope", "openid email profile")
        .append_pair("prompt", "select_account")
        .append_pair("state", &state.reveal())
        .append_pair("nonce", &derived(app, "nonce", &state))
        .append_pair("code_challenge", &base64url(&challenge))
        .append_pair("code_challenge_method", "S256");
    Ok(GoogleStarted { url: url.into() })
}

/// What only this server can make out of a state, as hex.
fn derived(app: &App, label: &str, state: &Secret) -> String {
    Secret::from_bytes(app.keys.mac(label, &[state.as_bytes()])).reveal()
}

/// What the browser brought back from Google.
#[derive(Deserialize)]
pub struct Returned {
    state: Secret,
    code: Option<String>,
    error: Option<String>,
}

/// Where to send the browser. `None` if the state was never given out, is too
/// old, or came back before.
pub async fn answered(
    app: &App,
    google: &Google,
    returned: &Returned,
) -> Result<Option<String>, Refused> {
    let take = "
        UPDATE google_attempts SET answered_at = now()
        WHERE state_hash = $1 AND answered_at IS NULL AND expires_at > now()
        RETURNING port, tag
    ";
    let state = &returned.state;
    let query = sqlx::query_as::<_, (i32, Vec<u8>)>(take).bind(hash(state));
    let Some((port, tag)) = query.fetch_optional(&app.pool).await? else {
        return Ok(None);
    };
    let port = u16::try_from(port)?;
    let path = google_return(ReturnTag::try_from(tag.as_slice())?);
    let result = match one_time_code(app, google, returned).await {
        Ok(code) => format!("code={}", code.reveal()),
        Err(GoogleReturnProblem::Cancelled) => "problem=cancelled".to_owned(),
        Err(GoogleReturnProblem::Failed) => "problem=failed".to_owned(),
    };
    Ok(Some(format!("http://127.0.0.1:{port}{path}?{result}")))
}

async fn one_time_code(
    app: &App,
    google: &Google,
    returned: &Returned,
) -> Result<Secret, GoogleReturnProblem> {
    let code = match (returned.error.as_deref(), returned.code.as_deref()) {
        (None, Some(code)) => code,
        (Some("access_denied"), _) => return Err(GoogleReturnProblem::Cancelled),
        _ => return Err(GoogleReturnProblem::Failed),
    };
    let found = async {
        let state = &returned.state;
        let verifier = derived(app, "pkce", state);
        let claims = google.exchange(code, &verifier).await?;
        claims
            .check(&google.client_id, &derived(app, "nonce", state))
            .map_err(Error::Google)?;
        store(&app.pool, state, &claims).await
    };
    found.await.map_err(|error| {
        tracing::warn!(%error, "signing in with Google failed");
        GoogleReturnProblem::Failed
    })
}

/// Finds or makes the account, and keeps it for whoever has the code.
async fn store(pool: &PgPool, state: &Secret, claims: &Claims) -> Result<Secret> {
    let code = random_secret()?;
    for _ in 0..3 {
        let mut tx = pool.begin().await?;
        let account = match account_of(&mut tx, claims).await {
            Ok(Some(account)) => account,
            // Somebody else made the row just now. Next time it is found.
            Ok(None) => continue,
            Err(Error::Database(sqlx::Error::Database(it))) if it.is_unique_violation() => continue,
            Err(error) => return Err(error),
        };
        let keep =
            "UPDATE google_attempts SET account_id = $2, code_hash = $3 WHERE state_hash = $1";
        let query = sqlx::query(keep).bind(hash(state)).bind(account);
        query.bind(hash(&code)).execute(&mut *tx).await?;
        tx.commit().await?;
        return Ok(code);
    }
    Err(Error::Busy("an account is changing"))
}

/// `None` if the answer changed while it was looked for.
async fn account_of(conn: &mut PgConnection, claims: &Claims) -> Result<Option<i64>> {
    let name = claims.name.as_deref().map(texts::clean_title);
    let name = name.map(|it| it.chars().take(texts::PERSON_NAME).collect::<String>());
    let name = name.filter(|it| !it.is_empty() && texts::fits(it, texts::PERSON_NAME));
    let known = "
        UPDATE accounts SET name = coalesce(name, $2) WHERE google_sub = $1 RETURNING id
    ";
    let query = sqlx::query_scalar(known).bind(&claims.sub).bind(&name);
    if let Some(account) = query.fetch_optional(&mut *conn).await? {
        return Ok(Some(account));
    }
    let email = claims.email.as_deref().and_then(texts::clean_email);
    let email = email.filter(|it| claims.vouches_for(it));
    let email = email.ok_or(Error::Google("it does not vouch for the address"))?;
    let insert = "
        INSERT INTO accounts (email, google_sub, name) VALUES ($1, $2, $3)
        ON CONFLICT DO NOTHING RETURNING id
    ";
    let query = sqlx::query_scalar(insert).bind(&email).bind(&claims.sub);
    let made = query.bind(&name).fetch_optional(&mut *conn).await?;
    if made.is_some() {
        return Ok(made);
    }
    let find = "SELECT id, google_sub FROM accounts WHERE email = $1 FOR UPDATE";
    let query = sqlx::query_as::<_, (i64, Option<String>)>(find).bind(&email);
    match query.fetch_optional(&mut *conn).await? {
        Some((_, Some(sub))) if sub != claims.sub => Err(Error::Google(
            "the address belongs to another account of Google",
        )),
        Some((account, None)) => {
            let link =
                "UPDATE accounts SET google_sub = $2, name = coalesce(name, $3) WHERE id = $1";
            let query = sqlx::query(link).bind(account).bind(&claims.sub);
            query.bind(&name).execute(conn).await?;
            Ok(Some(account))
        }
        _ => Ok(None),
    }
}

pub async fn finish(app: &App, request: &GoogleFinish) -> Result<GoogleOutcome, Refused> {
    let mut tx = app.pool.begin().await?;
    let take = "
        UPDATE google_attempts SET finished_at = now()
        WHERE code_hash = $1 AND verifier_hash = $2 AND finished_at IS NULL
            AND answered_at > now() - interval '60 seconds'
        RETURNING account_id
    ";
    let query = sqlx::query_scalar(take).bind(hash(&request.code));
    let query = query.bind(hash(&request.verifier));
    let Some(account) = query.fetch_optional(&mut *tx).await? else {
        return Ok(GoogleOutcome::Failed);
    };
    let signed_in = sign_in(app, &mut tx, account).await?;
    tx.commit().await?;
    Ok(GoogleOutcome::SignedIn(signed_in))
}
