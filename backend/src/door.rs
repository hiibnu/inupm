//! How many requests run at once, for one address and for all of them. Section
//! 27 of `docs/ARCHITECTURE.md`.

use std::{
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
    time::{Duration, Instant},
};

use axum::{
    body::{Body, BodyDataStream, Bytes, HttpBody},
    extract::{ConnectInfo, MatchedPath, Request, State},
    http::{HeaderValue, header},
    middleware::Next,
    response::Response,
};
use futures_core::Stream;
use tokio::sync::OwnedSemaphorePermit;

use crate::{
    api::{App, DOWNLOAD_PATH, HEALTH_PATH, Refused, SNAPSHOT_PATH},
    auth::Caller,
    patience::{Peer, TakesOnce},
    shares::Shares,
};

/// Requests of one address at the same time. An office of 100 people is one
/// address, and hardly any request takes a tenth of a second. A connection for
/// news is none once it is open.
const REQUESTS: usize = 200;
const ALL_REQUESTS: usize = 2_000;
/// Each snapshot is in memory until it was taken.
const SNAPSHOTS: usize = 4;
const ALL_SNAPSHOTS: usize = 12;
/// Who comes together after a restart only has to wait for a moment.
const TURN: Duration = Duration::from_secs(10);
/// An application waits a minute for a snapshot.
const SNAPSHOT_TURN: Duration = Duration::from_secs(20);
/// Seconds until it makes sense to ask again.
const LATER: u32 = 2;
/// Bytes of an answer that are handed on at once. Whatever the connection took
/// counts as gone, so this must be small.
const PIECE: usize = 64 * 1024;

/// Counted by the network that calls.
pub struct Door {
    requests: Shares<Vec<u8>>,
    all_requests: Shares<()>,
    snapshots: Shares<Vec<u8>>,
    all_snapshots: Shares<()>,
}

impl Default for Door {
    fn default() -> Self {
        Self {
            requests: Shares::new(REQUESTS),
            all_requests: Shares::new(ALL_REQUESTS),
            snapshots: Shares::new(SNAPSHOTS),
            all_snapshots: Shares::new(ALL_SNAPSHOTS),
        }
    }
}

impl Door {
    async fn enter(&self, caller: Caller, path: &str) -> Result<Places, Refused> {
        let network = caller.network();
        let is_snapshot = path == SNAPSHOT_PATH;
        let turn = if is_snapshot { SNAPSHOT_TURN } else { TURN };
        let end = Instant::now() + turn;
        let left = || end.saturating_duration_since(Instant::now());
        let mut places = Vec::with_capacity(4);
        // Those of one address come first, so that whoever waits for their own
        // takes nothing from the others. The fewest come last.
        if is_snapshot {
            places.push(self.snapshots.wait(network.clone(), left()).await);
        }
        places.push(self.requests.wait(network, left()).await);
        // A server that is full is healthy.
        if path != HEALTH_PATH {
            places.push(self.all_requests.wait((), left()).await);
        }
        if is_snapshot {
            places.push(self.all_snapshots.wait((), left()).await);
        }
        let places: Result<_, _> = places.into_iter().collect();
        places.map_err(|_| Refused::TooMany(Some(LATER)))
    }
}

type Places = Vec<OwnedSemaphorePermit>;

/// Lets a request in, and counts it until its answer was taken.
pub async fn guard(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    caller: Caller,
    path: Option<MatchedPath>,
    request: Request,
    next: Next,
) -> Result<Response, Refused> {
    let path = path.as_ref().map_or("", MatchedPath::as_str);
    let places = app.door.enter(caller, path).await?;
    let answer = next.run(request).await;
    // A file is read as it is taken, takes as long as it takes, and has places
    // of its own.
    if path == DOWNLOAD_PATH || answer.body().size_hint().exact() == Some(0) {
        return Ok(answer);
    }
    let (mut head, body) = answer.into_parts();
    if let Some(size) = body.size_hint().exact() {
        let size = HeaderValue::from(size);
        head.headers.entry(header::CONTENT_LENGTH).or_insert(size);
    }
    let body = Counted {
        body: body.into_data_stream(),
        piece: Bytes::new(),
        _takes: peer.takes_once(),
        _places: places,
    };
    Ok(Response::from_parts(head, Body::from_stream(body)))
}

/// An answer that keeps its places until the connection has taken it.
struct Counted {
    body: BodyDataStream,
    piece: Bytes,
    _takes: TakesOnce,
    _places: Places,
}

impl Stream for Counted {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        while self.piece.is_empty() {
            match ready!(Pin::new(&mut self.body).poll_next(context)) {
                Some(Ok(more)) => self.piece = more,
                end => return Poll::Ready(end),
            }
        }
        let size = self.piece.len().min(PIECE);
        Poll::Ready(Some(Ok(self.piece.split_to(size))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caller(address: &str) -> Caller {
        Caller::new(address.parse().unwrap())
    }

    /// Without an account anyone can fill their own places. Snapshots that wait
    /// for those must not keep the places of all.
    #[tokio::test]
    async fn whoever_waits_for_their_own_places_takes_none_of_all() {
        let door = Arc::new(Door::default());
        let full = ["192.0.2.1", "192.0.2.2", "2001:db8::1"];
        let mut held = Vec::new();
        for address in full {
            for _ in 0..REQUESTS {
                held.push(door.enter(caller(address), "").await.unwrap());
            }
            for _ in 0..SNAPSHOTS {
                let door = door.clone();
                tokio::spawn(
                    async move { door.enter(caller(address), SNAPSHOT_PATH).await.map(drop) },
                );
            }
        }
        // Until each of them waits.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let other = door.enter(caller("198.51.100.1"), SNAPSHOT_PATH);
        let other = tokio::time::timeout(Duration::from_secs(2), other).await;
        assert!(other.unwrap().is_ok());
    }
}
