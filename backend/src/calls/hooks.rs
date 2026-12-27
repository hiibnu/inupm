//! What LiveKit tells about a room. It says only that something happened there:
//! what to do about it is read from the database and from LiveKit itself, so one
//! that is lost, late, or told twice does no harm. Section 76 of
//! `docs/ARCHITECTURE.md`. And what Caddy asks before it lets anyone get there.

use axum::{
    body::Bytes,
    http::{HeaderMap, header},
};
use reqwest::Url;
use serde::Deserialize;
use time::OffsetDateTime;

use super::{
    livekit::PREFIX,
    seats::{self, room_of},
};
use crate::api::{App, Refused};

#[derive(Deserialize)]
struct Heard {
    #[serde(default)]
    event: String,
    room: Option<Room>,
}

#[derive(Deserialize)]
struct Room {
    #[serde(default)]
    name: String,
}

/// The signature covers a hash of the body, and both are checked before anything
/// in it is read. The answer does not wait for what follows.
pub fn heard(app: &App, headers: &HeaderMap, body: &Bytes) -> Result<(), Refused> {
    let livekit = app.livekit.as_ref().ok_or(Refused::Unavailable)?;
    if !livekit.vouches_for(headers, body, OffsetDateTime::now_utc()) {
        return Err(Refused::Unavailable);
    }
    let heard: Heard = serde_json::from_slice(body).map_err(|_| Refused::MALFORMED)?;
    let is_about_people = matches!(
        &*heard.event,
        "participant_joined"
            | "participant_left"
            | "participant_connection_aborted"
            | "room_finished"
    );
    let room = heard.room.filter(|it| it.name.starts_with(PREFIX));
    if let Some(room) = room.filter(|_| is_about_people) {
        app.calls.look(room.name);
    }
    Ok(())
}

/// Where Caddy puts what the caller asked for.
const ASKED: &str = "x-forwarded-uri";

/// Whether someone may go on to LiveKit, which itself lets in every token that is
/// new enough, also after the seat ended. Every token in the request must be for
/// an open seat, because LiveKit may read another one than this server would.
pub async fn may_enter(app: &App, headers: &HeaderMap) -> Result<(), Refused> {
    let livekit = app.livekit.as_ref().ok_or(Refused::Unavailable)?;
    let asked = headers.get(ASKED).and_then(|it| it.to_str().ok());
    let asked = asked.and_then(|it| Url::parse("http://livekit").ok()?.join(it).ok());
    let asked = asked.ok_or(Refused::SignedOut)?;
    let in_path = asked
        .query_pairs()
        .filter(|(name, _)| name == "access_token");
    let mut tokens: Vec<String> = in_path.map(|(_, it)| it.into_owned()).collect();
    for told in headers.get_all(header::AUTHORIZATION) {
        let token = told.to_str().ok().and_then(|it| it.strip_prefix("Bearer "));
        tokens.push(token.ok_or(Refused::SignedOut)?.to_owned());
    }
    if tokens.is_empty() {
        return Err(Refused::SignedOut);
    }
    for token in tokens {
        let pass = livekit.pass(&token);
        let pass = pass.and_then(|(room, seat)| Some((room_of(&room)?, seat)));
        let (room, seat) = pass.ok_or(Refused::SignedOut)?;
        if !seats::is_open(&app.pool, &room, seat).await? {
            return Err(Refused::SignedOut);
        }
    }
    Ok(())
}
