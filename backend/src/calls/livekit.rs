//! How this server reaches LiveKit, and what it signs for it.

use std::{
    collections::HashSet,
    fmt::{self, Debug},
    time::Duration,
};

use axum::http::{HeaderMap, header};
use hmac::{Hmac, KeyInit, Mac};
use inupm_protocol::CallSeat;
use reqwest::{Client, StatusCode, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use crate::{
    Error, Result,
    auth::{base64url, from_base64url},
};

/// For one request.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long a token of an application lets it in.
const VALID: i64 = 10 * 60;
/// How long one of this server does.
const VALID_HERE: i64 = 60;
/// As far as two clocks may be apart.
const SKEW: i64 = 10;
/// More than may be in a call, because a seat that ended can still be there
/// when the new one comes.
const MOST: u32 = 30;
/// Longer than this server waits for anyone, because it decides when a room goes.
const EMPTY: u32 = 120;
/// In front of the name of every room that this server makes.
pub const PREFIX: &str = "inupm-";

/// The settings, there only if calls are offered.
pub struct LiveKit {
    /// For this server, without a slash at the end.
    pub(crate) url: String,
    /// For applications, `wss://` or on this computer `ws://`.
    pub(crate) public_url: String,
    key: String,
    secret: String,
    http: Client,
}

/// Never shows the secret.
impl Debug for LiveKit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveKit")
            .field("url", &self.url)
            .field("public_url", &self.public_url)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Rooms {
    #[serde(default)]
    rooms: Vec<Room>,
}

#[derive(Deserialize)]
struct Room {
    name: String,
}

#[derive(Default, Deserialize)]
struct People {
    #[serde(default)]
    participants: Vec<Person>,
}

#[derive(Deserialize)]
struct Person {
    identity: String,
}

#[derive(Deserialize)]
struct Refusal {
    code: String,
}

/// What a token of an application says, as far as it matters here.
#[derive(Deserialize)]
struct Pass {
    sub: CallSeat,
    video: Grant,
}

#[derive(Deserialize)]
struct Grant {
    room: String,
}

/// What a webhook carries in its header.
#[derive(Deserialize)]
struct Claims {
    iss: String,
    exp: i64,
    #[serde(default)]
    nbf: i64,
    sha256: String,
}

impl LiveKit {
    /// `None` if this computer cannot make requests.
    pub fn new(url: String, public_url: String, key: String, secret: String) -> Option<Self> {
        let http = Client::builder()
            .timeout(PATIENCE)
            .redirect(Policy::none())
            .no_proxy()
            .build();
        Some(Self {
            url,
            public_url,
            key,
            secret,
            http: http.ok()?,
        })
    }

    fn mac(&self) -> Result<Hmac<Sha256>> {
        let mac = Hmac::new_from_slice(self.secret.as_bytes());
        mac.map_err(|_| Error::Bug("the secret of LiveKit is no key"))
    }

    fn sign(&self, claims: &Value) -> Result<String> {
        let head = base64url(br#"{"alg":"HS256","typ":"JWT"}"#);
        let text = format!("{head}.{}", base64url(claims.to_string().as_bytes()));
        let mut mac = self.mac()?;
        mac.update(text.as_bytes());
        Ok(format!(
            "{text}.{}",
            base64url(&mac.finalize().into_bytes())
        ))
    }

    /// Lets one seat into one room.
    pub fn token(&self, room: &str, seat: CallSeat, now: OffsetDateTime) -> Result<String> {
        let now = now.unix_timestamp();
        self.sign(&json!({
            "iss": self.key,
            "sub": seat.to_string(),
            "nbf": now - SKEW,
            "exp": now + VALID,
            "video": {
                "roomJoin": true,
                "room": room,
                "canSubscribe": true,
                "canPublish": true,
                "canPublishSources": ["microphone", "camera", "screen_share"],
                "canPublishData": true,
                "canUpdateOwnMetadata": true,
            },
        }))
    }

    /// `None` if what it is about is not there.
    async fn ask<T: DeserializeOwned>(
        &self,
        method: &str,
        right: Value,
        request: &Value,
    ) -> Result<Option<T>> {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let token = self.sign(&json!({
            "iss": self.key,
            "nbf": now - SKEW,
            "exp": now + VALID_HERE,
            "video": right,
        }))?;
        let url = format!("{}/twirp/livekit.RoomService/{method}", self.url);
        // The address in an error of the client says nothing new.
        let failed = |error: reqwest::Error| {
            Error::LiveKit(if error.is_timeout() {
                "it took too long"
            } else {
                "it cannot be reached"
            })
        };
        let request = self
            .http
            .post(url)
            .bearer_auth(token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(request.to_string());
        let answer = request.send().await.map_err(failed)?;
        let status = answer.status();
        let body = answer.bytes().await.map_err(failed)?;
        if status == StatusCode::NOT_FOUND {
            // A proxy or a wrong address answers 404 as well.
            let refusal = serde_json::from_slice::<Refusal>(&body);
            if refusal.is_ok_and(|it| it.code == "not_found") {
                return Ok(None);
            }
        }
        if !status.is_success() {
            return Err(Error::LiveKit("it refused a request"));
        }
        let answer = serde_json::from_slice(&body);
        let answer = answer.map_err(|_| Error::LiveKit("its answer is unreadable"))?;
        Ok(Some(answer))
    }

    /// Does nothing if it is there.
    pub async fn create(&self, room: &str) -> Result<()> {
        let request = json!({
            "name": room,
            "emptyTimeout": EMPTY,
            "departureTimeout": EMPTY,
            "maxParticipants": MOST,
        });
        let right = json!({ "roomCreate": true });
        let made: Option<Room> = self.ask("CreateRoom", right, &request).await?;
        made.map(|_| ())
            .ok_or(Error::LiveKit("it did not make a room"))
    }

    /// Ends the connection of everyone in it.
    pub async fn delete(&self, room: &str) -> Result<()> {
        let right = json!({ "roomCreate": true });
        let request = json!({ "room": room });
        self.ask::<Value>("DeleteRoom", right, &request).await?;
        Ok(())
    }

    /// The names of all rooms that this server made.
    pub async fn rooms(&self) -> Result<Vec<String>> {
        let right = json!({ "roomList": true });
        let found: Option<Rooms> = self.ask("ListRooms", right, &json!({})).await?;
        let rooms = found.map_or_else(Vec::new, |it| it.rooms);
        let names = rooms.into_iter().map(|it| it.name);
        Ok(names.filter(|it| it.starts_with(PREFIX)).collect())
    }

    /// The identities of those who are in it.
    pub async fn people(&self, room: &str) -> Result<HashSet<String>> {
        let right = json!({ "roomAdmin": true, "room": room });
        let request = json!({ "room": room });
        let found: Option<People> = self.ask("ListParticipants", right, &request).await?;
        let people = found.unwrap_or_default().participants;
        Ok(people.into_iter().map(|it| it.identity).collect())
    }

    pub async fn remove(&self, room: &str, identity: &str) -> Result<()> {
        let right = json!({ "roomAdmin": true, "room": room });
        let request = json!({ "room": room, "identity": identity });
        self.ask::<Value>("RemoveParticipant", right, &request)
            .await?;
        Ok(())
    }

    /// The room and the seat of a token that this server or LiveKit signed for an
    /// application. How old it is, LiveKit looks at.
    pub fn pass(&self, token: &str) -> Option<(String, CallSeat)> {
        let pass: Pass = self.claims(token)?;
        Some((pass.video.room, pass.sub))
    }

    /// Whether LiveKit itself says this, now, and in exactly these bytes.
    pub fn vouches_for(&self, headers: &HeaderMap, body: &[u8], now: OffsetDateTime) -> bool {
        let token = headers.get(header::AUTHORIZATION);
        let token = token.and_then(|it| it.to_str().ok());
        let claims: Option<Claims> = token.and_then(|it| self.claims(it));
        let now = now.unix_timestamp();
        claims.is_some_and(|it| {
            // In the standard alphabet there, where the hash has other signs.
            let hash = it.sha256.replace('+', "-").replace('/', "_");
            it.iss == self.key
                && now < it.exp.saturating_add(SKEW)
                && it.nbf <= now.saturating_add(SKEW)
                && hash.trim_end_matches('=') == base64url(&Sha256::digest(body))
        })
    }

    /// Those of a token with the right signature. Nothing is read before that.
    fn claims<T: DeserializeOwned>(&self, token: &str) -> Option<T> {
        let (text, signature) = token.rsplit_once('.')?;
        let mut mac = self.mac().ok()?;
        mac.update(text.as_bytes());
        mac.verify_slice(&from_base64url(signature)?).ok()?;
        let (_, claims) = text.split_once('.')?;
        serde_json::from_slice(&from_base64url(claims)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

    fn livekit(secret: &str) -> LiveKit {
        let [url, public] = ["http://livekit:7880", "wss://a.example"].map(str::to_owned);
        LiveKit::new(url, public, "inupm".to_owned(), secret.to_owned()).unwrap()
    }

    #[test]
    fn a_token_holds_nothing_but_a_seat() {
        let livekit = livekit(SECRET);
        let now = OffsetDateTime::from_unix_timestamp(1_000_000).unwrap();
        let token = livekit.token("inupm-1", "3-7".parse().unwrap(), now);
        let token = token.unwrap();
        let claims = token.split('.').nth(1).unwrap();
        let claims: Value = serde_json::from_slice(&from_base64url(claims).unwrap()).unwrap();
        let expected = json!({
            "iss": "inupm", "sub": "3-7", "nbf": 999_990, "exp": 1_000_600,
            "video": {
                "roomJoin": true, "room": "inupm-1", "canSubscribe": true, "canPublish": true,
                "canPublishSources": ["microphone", "camera", "screen_share"],
                "canPublishData": true, "canUpdateOwnMetadata": true,
            },
        });
        assert_eq!(claims, expected);
    }

    #[test]
    fn only_livekit_itself_is_believed() {
        let livekit = livekit(SECRET);
        let now = OffsetDateTime::now_utc();
        let at = now.unix_timestamp();
        let body = b"{\"event\": \"participant_joined\"}";
        // Of bytes whose hash has `+` and `/` in the standard alphabet as well.
        let standard = |body: &[u8]| {
            let hash = base64url(&Sha256::digest(body));
            hash.replace('-', "+").replace('_', "/") + "="
        };
        let claims = |iss: &str, nbf: i64, exp: i64, body: &[u8]| json!({ "iss": iss, "nbf": nbf, "exp": exp, "sha256": standard(body) });
        let vouches = |token: &str, body: &[u8]| {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, token.parse().unwrap());
            livekit.vouches_for(&headers, body, now)
        };
        let good = claims("inupm", at, at + 300, body);
        let token = livekit.sign(&good).unwrap();
        assert!(vouches(&token, body));
        assert!(!vouches(&token, b"{}"), "another body");
        for wrong in [
            claims("other", at, at + 300, body),
            claims("inupm", at - 600, at - 300, body),
            claims("inupm", at + 300, at + 600, body),
            claims("inupm", at, at + 300, b"{}"),
            json!({ "iss": "inupm", "nbf": at, "exp": at + 300 }),
        ] {
            assert!(!vouches(&livekit.sign(&wrong).unwrap(), body), "{wrong}");
        }
        let forged = self::livekit(&SECRET.replace('0', "9"));
        assert!(!vouches(&forged.sign(&good).unwrap(), body));
        let (text, _) = token.rsplit_once('.').unwrap();
        for wrong in [
            text,
            "",
            "a.b.c",
            &format!("{text}."),
            &format!("Bearer {token}"),
        ] {
            assert!(!vouches(wrong, body), "{wrong}");
        }
        assert!(!livekit.vouches_for(&HeaderMap::new(), body, now));
    }
}
