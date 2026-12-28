//! A real LiveKit, as far as it goes without sound: whoever connects here is
//! known to it by name, takes part in its signalling, and says nothing.
//!
//! It is the one of `compose.yml`, or that in `TEST_LIVEKIT_URL`. Every server
//! deletes the rooms that it does not know, so no other one may use it
//! meanwhile, and these tests take turns.

use std::{
    env,
    net::TcpStream,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use hmac::{Hmac, KeyInit, Mac};
use inupm_protocol::{
    Call, CallAnswer, CallPass, CallSeat, ChatLine, ConversationId, DeclineCall, JoinCall,
    LeaveCall, MessageContent, MessageId, Record, RecordKey, Secret, StartCall, calls,
};
use reqwest::Method;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    sync::MutexGuard,
    time::{sleep, timeout},
};
use tungstenite::{Message, client::IntoClientRequest};

use super::{Copy, PATIENCE, Person, World, answer};

/// As in `compose.yml`.
pub const SECRET: &str = "6b1f0c9e52d84a73be0697d1c3f8a25e4d7b90163cfa28e5710b9dc64ea2f387";
const KEY: &str = "inupm";
/// Longer than a sweep takes to come.
pub const SWEEP: Duration = Duration::from_secs(16);

pub fn url() -> String {
    env::var("TEST_LIVEKIT_URL").unwrap_or_else(|_| "http://127.0.0.1:7880".to_owned())
}

static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().await
}

pub async fn world(pool: sqlx::PgPool) -> World {
    let url = url();
    let settings = [
        ("INUPM_LIVEKIT_URL", &*url),
        ("INUPM_LIVEKIT_PUBLIC_URL", &url),
        ("INUPM_LIVEKIT_KEY", KEY),
        ("INUPM_LIVEKIT_SECRET", SECRET),
    ];
    World::with(pool, &settings).await
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let at = |nth: usize| u32::from(three.get(nth).copied().unwrap_or(0));
        let group = at(0) << 16 | at(1) << 8 | at(2);
        for nth in 0..4 {
            let digit = DIGITS[(group >> (18 - 6 * nth) & 63) as usize];
            text.push(if nth <= three.len() {
                digit.into()
            } else {
                '='
            });
        }
    }
    text
}

fn base64url(bytes: &[u8]) -> String {
    let text = base64(bytes).replace('+', "-").replace('/', "_");
    text.trim_end_matches('=').to_owned()
}

/// What a token says.
pub fn claims(token: &str) -> Value {
    let part = token.split('.').nth(1).unwrap().replace('-', "+");
    let part = part.replace('_', "/");
    let digits = part.bytes().map(|it| DIGITS.iter().position(|d| *d == it));
    let digits: Vec<_> = digits
        .map(|it| u32::try_from(it.unwrap()).unwrap())
        .collect();
    let mut bytes = Vec::new();
    for four in digits.chunks(4) {
        let group = (0..4).fold(0, |all, nth| all << 6 | four.get(nth).copied().unwrap_or(0));
        bytes.extend(&group.to_be_bytes()[1..four.len()]);
    }
    serde_json::from_slice(&bytes).unwrap()
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

fn sign(secret: &str, claims: &Value) -> String {
    let head = base64url(br#"{"alg":"HS256","typ":"JWT"}"#);
    let text = format!("{head}.{}", base64url(claims.to_string().as_bytes()));
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(text.as_bytes());
    format!("{text}.{}", base64url(&mac.finalize().into_bytes()))
}

/// Asks LiveKit without the server.
pub async fn twirp(method: &str, request: Value) -> Value {
    let claims = json!({
        "iss": KEY, "nbf": now() - 5, "exp": now() + 60,
        "video": {
            "roomCreate": true, "roomList": true, "roomAdmin": true, "room": request["room"],
        },
    });
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = http
        .post(format!("{}/twirp/livekit.RoomService/{method}", url()))
        .bearer_auth(sign(SECRET, &claims))
        .header("content-type", "application/json")
        .body(request.to_string());
    let (_, body) = answer(request).await;
    serde_json::from_str(&body).unwrap()
}

pub async fn people(room: &str) -> Vec<String> {
    let found = twirp("ListParticipants", json!({ "room": room })).await;
    let people = found["participants"].as_array().unwrap().iter();
    people
        .map(|it| it["identity"].as_str().unwrap().to_owned())
        .collect()
}

pub async fn is_room(room: &str) -> bool {
    let found = twirp("ListRooms", json!({ "names": [room] })).await;
    !found["rooms"].as_array().unwrap().is_empty()
}

/// Waits until it is so.
pub async fn until(what: &str, at_most: Duration, is_so: impl AsyncFn() -> bool) {
    let wait = async {
        while !is_so().await {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(at_most, wait).await.expect(what);
}

/// Tells the server what LiveKit would, signed with `secret`. Returns the status.
pub async fn hook(person: &Person, secret: &str, signed: &Value, sent: &Value, at: i64) -> u16 {
    let hash = base64(&Sha256::digest(signed.to_string()));
    let claims = json!({ "iss": KEY, "nbf": now() + at, "exp": now() + at + 300, "sha256": hash });
    let url = format!("http://{}/v1/media/events", person.address());
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = http
        .post(url)
        .header("content-type", "application/webhook+json")
        .header("authorization", sign(secret, &claims))
        .body(sent.to_string());
    answer(request).await.0
}

/// Lets the server look at a room right now.
pub async fn nudge(person: &Person, room: &str) {
    let event = json!({ "event": "participant_joined", "room": { "name": room } });
    assert_eq!(hook(person, SECRET, &event, &event, 0).await, 200);
}

impl Person {
    async fn call_to(&self, path: &str, body: &impl Serialize) -> (u16, String) {
        let body = serde_json::to_string(body).unwrap();
        answer(self.request(Method::POST, path).body(body)).await
    }

    /// The answer, or the status of a refusal.
    pub async fn try_call(&self, conversation: ConversationId) -> Result<CallAnswer, u16> {
        self.go_to(conversation, None).await
    }

    /// Goes to a meeting of that conversation.
    pub async fn try_meet(
        &self,
        conversation: ConversationId,
        meeting: MessageId,
    ) -> Result<CallAnswer, u16> {
        self.go_to(conversation, Some(meeting)).await
    }

    async fn go_to(
        &self,
        conversation: ConversationId,
        meeting: Option<MessageId>,
    ) -> Result<CallAnswer, u16> {
        let path = calls::start(self.workspace);
        let start = StartCall {
            conversation,
            meeting,
        };
        read(self.call_to(&path, &start).await)
    }

    pub async fn try_join(&self, call: MessageId) -> Result<CallAnswer, u16> {
        let path = calls::join(self.workspace);
        read(self.call_to(&path, &JoinCall { call }).await)
    }

    pub async fn call(&self, conversation: ConversationId) -> CallPass {
        pass(self.try_call(conversation).await)
    }

    pub async fn meet(&self, conversation: ConversationId, meeting: MessageId) -> CallPass {
        pass(self.try_meet(conversation, meeting).await)
    }

    pub async fn join(&self, call: MessageId) -> CallPass {
        pass(self.try_join(call).await)
    }

    pub async fn leave(&self, call: MessageId, seat: CallSeat) -> u16 {
        let path = calls::leave(self.workspace);
        self.call_to(&path, &LeaveCall { call, seat }).await.0
    }

    pub async fn decline(&self, call: MessageId) -> u16 {
        let path = calls::decline(self.workspace);
        self.call_to(&path, &DeclineCall { call }).await.0
    }

    /// The same person on another device.
    pub async fn another_device(&self, world: &World, nth: u8) -> Self {
        let mut bytes = [nth; 32];
        bytes[..8].copy_from_slice(&super::fresh().to_be_bytes());
        let insert = "
            INSERT INTO sessions (account_id, token_hash)
            SELECT account_id, $3 FROM members WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query(insert).bind(i64::from(self.workspace));
        let query = query.bind(i64::from(self.id));
        let query = query.bind(&Sha256::digest(bytes)[..]);
        query.execute(&world.pool).await.unwrap();
        Self {
            token: Secret::from_bytes(bytes).reveal(),
            ..self.clone()
        }
    }
}

fn read((status, body): (u16, String)) -> Result<CallAnswer, u16> {
    match status {
        200 => Ok(serde_json::from_str(&body).unwrap()),
        _ => Err(status),
    }
}

fn pass(answer: Result<CallAnswer, u16>) -> CallPass {
    match answer {
        Ok(CallAnswer::In(pass)) => pass,
        other => panic!("not in: {other:?}"),
    }
}

pub fn room(pass: &CallPass) -> String {
    claims(&pass.token)["video"]["room"]
        .as_str()
        .unwrap()
        .to_owned()
}

impl Copy {
    pub fn live_call(&self, id: MessageId) -> Option<&Call> {
        match self.records.get(&RecordKey::Call { id })? {
            Record::Call(it) => Some(it),
            _ => None,
        }
    }

    /// What the line of a call says.
    pub fn told_call(&self, id: MessageId) -> Option<&Call> {
        match &self.message(id)?.content {
            MessageContent::Line {
                line: ChatLine::Call { call },
            } => Some(call),
            _ => None,
        }
    }

    /// Record and line are never different, and the record goes with the call.
    pub fn calls_agree(&self) {
        for record in self.records.values() {
            match record {
                Record::Call(it) => {
                    assert!(!it.state.is_over());
                    if let Some(told) = self.told_call(it.id) {
                        assert_eq!(told, it);
                    }
                }
                Record::Message(it) => {
                    if let Some(told) = self.told_call(it.id) {
                        assert_eq!(told.ended.is_some(), told.state.is_over());
                        assert_eq!(self.live_call(it.id).is_none(), told.state.is_over());
                    }
                }
                _ => {}
            }
        }
    }
}

/// Someone at LiveKit. Dropped without a word.
pub struct Caller {
    stream: TcpStream,
    tokens: Arc<Mutex<Vec<String>>>,
}

impl Caller {
    /// The status of the refusal, if LiveKit does not let them in.
    pub async fn connect(token: &str) -> Result<Self, u16> {
        let address = url().replacen("http://", "", 1);
        let request =
            format!("ws://{address}/rtc?protocol=15&auto_subscribe=0&access_token={token}");
        let tokens = Arc::new(Mutex::new(Vec::new()));
        let found = Arc::clone(&tokens);
        let connecting = tokio::task::spawn_blocking(move || {
            let stream = TcpStream::connect(address).unwrap();
            let kept = stream.try_clone().unwrap();
            let request = request.into_client_request().unwrap();
            let mut socket = match tungstenite::client(request, stream) {
                Ok((socket, _)) => socket,
                Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(answer))) => {
                    return Err(answer.status().as_u16());
                }
                Err(error) => panic!("{error}"),
            };
            thread::spawn(move || {
                while let Ok(message) = socket.read() {
                    if let Message::Binary(bytes) = message {
                        // The answers are protobuf, where a token is plain text.
                        let text = String::from_utf8_lossy(&bytes);
                        let signs = |it: char| !(it.is_ascii_alphanumeric() || "._-".contains(it));
                        let tokens = text
                            .split(signs)
                            .filter_map(|it| it.find("eyJ").map(|at| &it[at..]));
                        let tokens = tokens.filter(|it| it.split('.').count() == 3);
                        found.lock().unwrap().extend(tokens.map(str::to_owned));
                    }
                }
            });
            Ok(kept)
        });
        let connected = timeout(PATIENCE, connecting).await.expect("in time");
        Ok(Self {
            stream: connected.unwrap()?,
            tokens,
        })
    }

    /// The newer one that LiveKit gives to everyone soon after they came.
    pub async fn newer_token(&self) -> String {
        let has_one = async || !self.tokens.lock().unwrap().is_empty();
        until("a newer token comes", PATIENCE, has_one).await;
        self.tokens.lock().unwrap()[0].clone()
    }
}

impl Drop for Caller {
    fn drop(&mut self) {
        self.stream.shutdown(std::net::Shutdown::Both).ok();
    }
}
