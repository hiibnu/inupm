//! One open connection.

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use axum::extract::ws::{Message, WebSocket};
use inupm_protocol::{
    ClientFrame, Epoch, GoodbyeReason, Hello, PROTOCOL, Resume, Seq, ServerFrame,
};
use time::OffsetDateTime;
use tokio::{
    sync::watch,
    time::{Instant, MissedTickBehavior, interval, sleep, timeout},
};

use super::{
    epoch,
    hub::{Hub, Outgoing, Seat},
    look,
};
use crate::{
    Result,
    api::{App, Reader},
    auth::{Session, still_open},
    workspaces::visible,
};

/// For the first frame of the application.
const START: Duration = Duration::from_secs(10);
const PING: Duration = Duration::from_secs(20);
/// After this long without a sign, nobody is there any more.
const SILENCE: Duration = Duration::from_secs(60);
/// Bytes that someone has to take in a second, besides that time.
const SLOWEST: usize = 32 * 1024;
const CLOSING: Duration = Duration::from_secs(5);
/// Between two signs of writing. Applications wait a little longer.
const WRITING: Duration = Duration::from_secs(2);
/// With more than this many events to catch up on, a snapshot is cheaper.
const EVENTS_TO_RELOAD: i64 = 5_000;

/// Why a conversation is over.
enum End {
    /// Told to the application, if there is something to tell.
    Say(Option<GoodbyeReason>),
    /// Nobody is there to hear anything.
    Gone,
}

/// Runs until either side ends it.
pub async fn converse(app: Arc<App>, reader: Reader, session: Session, mut socket: WebSocket) {
    let end = talk(&app, reader, session, &mut socket).await;
    // The sender may hold the last trace of this connection.
    app.hub.wake(reader.workspace);
    let End::Say(reason) = end else {
        return;
    };
    let said = match reason {
        Some(reason) => say(&mut socket, &ServerFrame::Goodbye { reason }).await,
        None => true,
    };
    if !said || !pass_on(&mut socket, Message::Close(None)).await {
        return;
    }
    // Until the application has closed as well. Closing with frames unread
    // could destroy the goodbye on its way.
    let rest = async { while let Some(Ok(_)) = socket.recv().await {} };
    if timeout(CLOSING, rest).await.is_err() {
        tracing::debug!("a connection was cut off");
    }
}

async fn talk(app: &Arc<App>, reader: Reader, session: Session, socket: &mut WebSocket) -> End {
    let mut is_stopping = app.is_stopping.clone();
    let start = tokio::select! {
        start = timeout(START, start(socket)) => start,
        () = stopped(&mut is_stopping) => return End::Say(Some(GoodbyeReason::ComeBack)),
    };
    let Ok(Some(ClientFrame::Start {
        protocol,
        epoch,
        cursor,
    })) = start
    else {
        return End::Say(None);
    };
    if protocol < PROTOCOL {
        return End::Say(Some(GoodbyeReason::Outdated));
    }
    let hello = match hello(app, reader, session, epoch, cursor).await {
        Ok(Ok(hello)) => hello,
        Ok(Err(reason)) => return End::Say(Some(reason)),
        Err(error) => {
            tracing::error!(%error, "a connection could not begin");
            return End::Say(Some(GoodbyeReason::ComeBack));
        }
    };
    let resume = hello.resume;
    if !say(socket, &ServerFrame::Hello(hello)).await {
        return End::Gone;
    }
    // A cursor that the database cannot hold was not one to continue from.
    match (resume, i64::try_from(cursor.0)) {
        (Resume::Continue, Ok(cursor)) => {
            let seat = Hub::join(app, reader, session.id, cursor);
            let left = session.expires_at - OffsetDateTime::now_utc();
            let left = left.try_into().unwrap_or(Duration::ZERO);
            tokio::select! {
                end = listen(socket, seat, is_stopping) => end,
                () = sleep(left) => End::Say(Some(GoodbyeReason::SignedOut)),
            }
        }
        _ => End::Say(None),
    }
}

async fn stopped(is_stopping: &mut watch::Receiver<bool>) {
    // Without anyone who could say so, the server is stopping too.
    if is_stopping.wait_for(|it| *it).await.is_err() {
        tracing::debug!("the server is gone");
    }
}

/// The first frame that this server knows.
async fn start(socket: &mut WebSocket) -> Option<ClientFrame> {
    loop {
        let Message::Text(text) = socket.recv().await?.ok()? else {
            continue;
        };
        match serde_json::from_str(&text).ok()? {
            ClientFrame::Load { .. } | ClientFrame::Typing { .. } | ClientFrame::Unknown => {}
            start @ ClientFrame::Start { .. } => return Some(start),
        }
    }
}

/// Or why there is none: the session may have ended after the door, and the
/// reader may have left the workspace.
async fn hello(
    app: &App,
    reader: Reader,
    session: Session,
    known: Epoch,
    cursor: Seq,
) -> Result<Result<Hello, GoodbyeReason>> {
    let workspace = reader.workspace;
    let (mut tx, counter) = look(&app.pool, workspace).await?;
    if still_open(&mut tx, &[session.id]).await?.is_empty() {
        return Ok(Err(GoodbyeReason::SignedOut));
    }
    let nowhere = BTreeSet::new();
    let visible = visible(&mut tx, workspace, &[reader.member], Some(&nowhere)).await?;
    if !visible.is_active(reader.member) {
        return Ok(Err(GoodbyeReason::Removed));
    }
    let epoch = epoch(&mut tx).await?;
    let cursor = i64::try_from(cursor.0).ok();
    let cursor = cursor.filter(|it| (counter.forgotten_seq..=counter.seq).contains(it));
    let resume = match cursor {
        Some(cursor) if known == epoch => {
            let waiting = "
                SELECT count(*) FROM (
                    SELECT 1 FROM events WHERE workspace_id = $1 AND seq > $2 LIMIT $3 + 1
                ) AS waiting
            ";
            let query = sqlx::query_scalar::<_, i64>(waiting).bind(i64::from(workspace));
            let query = query.bind(cursor).bind(EVENTS_TO_RELOAD);
            if query.fetch_one(&mut *tx).await? > EVENTS_TO_RELOAD {
                Resume::Reload
            } else {
                Resume::Continue
            }
        }
        _ => Resume::Reload,
    };
    tx.commit().await?;
    Ok(Ok(Hello {
        protocol: PROTOCOL,
        epoch,
        seq: Seq(counter.seq.try_into()?),
        me: reader.member,
        capabilities: app.capabilities(),
        resume,
    }))
}

async fn listen(
    socket: &mut WebSocket,
    mut seat: Seat,
    mut is_stopping: watch::Receiver<bool>,
) -> End {
    let mut ping = interval(PING);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut heard = Instant::now();
    let mut wrote = None;
    loop {
        let mut large = None;
        let message = tokio::select! {
            () = stopped(&mut is_stopping) => return End::Say(Some(GoodbyeReason::ComeBack)),
            frame = seat.news.recv() => match frame {
                Some(Outgoing::Frame(frame, place)) => {
                    drop(place);
                    Message::Text(frame.as_ref().into())
                }
                Some(Outgoing::Large(frame, place, among)) => {
                    drop(place);
                    large = Some(among);
                    Message::Text(frame.as_ref().into())
                }
                Some(Outgoing::Goodbye(reason)) => return End::Say(Some(reason)),
                None => return End::Say(Some(GoodbyeReason::ComeBack)),
            },
            heard_now = socket.recv() => match heard_now {
                Some(Ok(message)) => {
                    heard = Instant::now();
                    if hear(&seat, &mut wrote, heard, &message) {
                        continue;
                    }
                    return End::Say(Some(GoodbyeReason::ComeBack));
                }
                Some(Err(_)) | None => return End::Gone,
            },
            _ = ping.tick() => {
                if heard.elapsed() > SILENCE {
                    return End::Gone;
                }
                Message::Ping(axum::body::Bytes::new())
            }
        };
        let began = Instant::now();
        if !pass_on(socket, message).await {
            return End::Gone;
        }
        // Nobody listened meanwhile.
        heard += began.elapsed();
        if large.take().is_some() {
            seat.made_room();
        }
    }
}

/// Passes on what an application asks or says after its start. Anything else is
/// skipped. Returns whether it keeps the rules.
fn hear(seat: &Seat, wrote: &mut Option<Instant>, now: Instant, message: &Message) -> bool {
    let Message::Text(text) = message else {
        return true;
    };
    match serde_json::from_str(text) {
        Ok(ClientFrame::Load { request, load }) => return seat.ask(request, load),
        Ok(ClientFrame::Typing { lane }) => {
            if wrote.is_none_or(|it| now - it >= WRITING) {
                *wrote = Some(now);
                seat.write(lane);
            }
        }
        Ok(ClientFrame::Start { .. } | ClientFrame::Unknown) | Err(_) => {}
    }
    true
}

/// Whether the application is still there.
async fn say(socket: &mut WebSocket, frame: &ServerFrame) -> bool {
    match serde_json::to_string(frame) {
        Ok(text) => pass_on(socket, Message::Text(text.into())).await,
        Err(error) => {
            tracing::error!(%error, "a frame could not be written");
            false
        }
    }
}

async fn pass_on(socket: &mut WebSocket, message: Message) -> bool {
    let bytes = match &message {
        Message::Text(text) => text.len(),
        _ => 0,
    };
    let patience = patience(bytes);
    matches!(timeout(patience, socket.send(message)).await, Ok(Ok(())))
}

/// How long so many bytes may take.
fn patience(bytes: usize) -> Duration {
    SILENCE + Duration::from_secs((bytes / SLOWEST) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_frame_has_the_time_that_a_slow_link_needs() {
        assert_eq!(patience(1_000), SILENCE);
        // 10 MB at 1 Mbit/s take 80 seconds.
        assert!(patience(10_000_000) > Duration::from_mins(5));
    }
}
