//! How many requests run at once. Section 27 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use std::{
    io::{Read as _, Write as _},
    net::{Shutdown, SocketAddr, TcpStream},
    time::{Duration, Instant},
};

use common::*;
use inupm_protocol::{
    Command, ErrorCode, MemberId, PROTOCOL, http, http::ErrorBody, limits, sign_in,
};
use inupm_server::MIGRATOR;
use reqwest::Method;
use sqlx::PgPool;
use tokio::{task::JoinSet, time::sleep};

const BEHIND_PROXY: &[(&str, &str)] = &[("INUPM_BEHIND_PROXY", "true")];
/// More than any connection holds on its way.
const LARGE: usize = 24 * 1024 * 1024;

/// A hundred more people of the company, each with an account and a session.
async fn hundred(world: &World) -> Vec<Person> {
    let add = "
        WITH people AS (
            INSERT INTO accounts (email, name)
            SELECT 'a' || nth || '@many.test', 'Orang ' || nth
            FROM generate_series(1, 100) AS nth RETURNING id, name
        ), sessions AS (
            INSERT INTO sessions (account_id, token_hash, expires_at)
            SELECT id, sha256(decode(lpad(to_hex(id), 64, '0'), 'hex')),
                now() + interval '1 day'
            FROM people
        )
        INSERT INTO members (workspace_id, account_id, name, access)
        SELECT $1, id, name, 'member' FROM people RETURNING id, account_id
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(add).bind(i64::from(world.rani.workspace));
    let all = query.fetch_all(&world.pool).await.unwrap();
    let person = |(member, account): (i64, i64)| {
        let id = MemberId::try_from(member).unwrap();
        let mut person = world.rani.in_workspace(world.rani.workspace, id);
        person.token = format!("{account:064x}");
        person
    };
    all.into_iter().map(person).collect()
}

/// A request that is on its way, and maybe never whole.
fn begin(address: SocketAddr, from: &str, head: &str, more: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(PATIENCE * 2)).unwrap();
    let sent = format!("{head} HTTP/1.1\r\nhost: it\r\nx-forwarded-for: {from}\r\n{more}\r\n");
    stream.write_all(sent.as_bytes()).unwrap();
    stream
}

fn snapshot_of(who: &Person, from: &str) -> TcpStream {
    let head = format!("GET {}", http::snapshot(who.workspace));
    let more = format!(
        "authorization: Bearer {}\r\n{}: {PROTOCOL}\r\nconnection: close\r\n",
        who.token,
        http::PROTOCOL_HEADER
    );
    begin(who.address(), from, &head, &more)
}

/// Everything that comes, as text.
fn all(mut stream: TcpStream) -> String {
    let mut all = Vec::new();
    stream.read_to_end(&mut all).unwrap();
    String::from_utf8(all).unwrap()
}

/// Everyone's snapshot has at least so many bytes from now on.
async fn fill_with_words(world: &World, bytes: usize) {
    let project = world.rani.project("Gudang").await;
    let words = "\u{1f34a}".repeat(limits::TASK_DESCRIPTION);
    for _ in 0..=bytes / words.len() {
        let mut task = new_task(project, "Penuh", world.rani.id);
        task.description.clone_from(&words);
        world.rani.act(Command::CreateTask(task)).await;
    }
}

/// An office behind one address, whose server was just started again: who they
/// are, a new connection, everything anew, and the ways to sign in.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_whole_office_comes_back_at_once(pool: PgPool) {
    let mut world = World::new(pool).await;
    let mut people = hundred(&world).await;
    fill_with_words(&world, 1024 * 1024).await;
    world.restart().await;
    let began = Instant::now();
    let mut office = JoinSet::new();
    for person in &mut people {
        person.move_to(world.address);
        let person = person.clone();
        office.spawn(async move {
            // Like the application, also if the computer takes no more new
            // connections at a time.
            let asks = async |path: &str| {
                loop {
                    match person.request(Method::GET, path).send().await {
                        Ok(answer) => return assert_eq!(answer.status(), 200, "{path}"),
                        Err(error) => assert!(error.is_connect(), "{error}"),
                    }
                    sleep(Duration::from_millis(50)).await;
                }
            };
            let snapshot = http::snapshot(person.workspace);
            asks(http::SESSION).await;
            assert_eq!(person.try_open().await, 101);
            tokio::join!(asks(&snapshot), asks(sign_in::WAYS));
        });
    }
    while let Some(done) = office.join_next().await {
        done.unwrap();
    }
    let took = began.elapsed();
    println!("100 people were back after {took:?}");
    assert!(took < Duration::from_secs(10), "{took:?}");
}

/// Whoever takes all places of an address and gives none back keeps out only
/// their own address, which is told when to try again.
#[sqlx::test(migrator = "MIGRATOR")]
async fn one_address_does_not_take_every_place(pool: PgPool) {
    let world = World::with(pool, BEHIND_PROXY).await;
    let more = format!(
        "{}: {PROTOCOL}\r\ncontent-type: application/json\r\ncontent-length: 100\r\n",
        http::PROTOCOL_HEADER
    );
    let address = world.address;
    let slow = move |_| {
        let head = format!("POST {}", sign_in::CODE);
        // Only the last address is from the proxy. The rest is a lie.
        begin(address, "198.51.100.7, 192.0.2.1", &head, &more)
    };
    let slow = tokio::task::spawn_blocking(move || (0..200).map(slow).collect::<Vec<_>>());
    let slow = slow.await.unwrap();
    sleep(Duration::from_millis(500)).await;
    let from = async |address: &str, path: &str| {
        let request = world.rani.request(Method::GET, path);
        let request = request.header("x-forwarded-for", address);
        let began = Instant::now();
        let answer = request.send().await.unwrap();
        let status = answer.status().as_u16();
        (status, answer.text().await.unwrap(), began.elapsed())
    };
    for other in ["198.51.100.7", "192.0.2.2", "2001:db8::1"] {
        let (status, _, took) = from(other, http::SESSION).await;
        assert_eq!(status, 200);
        assert!(took < Duration::from_secs(1), "{took:?}");
    }
    let snapshot = http::snapshot(world.rani.workspace);
    let live = http::live(world.rani.workspace);
    let file = inupm_protocol::files::files(world.rani.workspace);
    let mine = |path: &'static str| from("192.0.2.1", path);
    let [snapshot, live, file] = [snapshot, live, file].map(|it| &*it.leak());
    let refused = tokio::join!(
        mine(http::SESSION),
        mine(sign_in::WAYS),
        mine(live),
        mine(file),
        mine(snapshot)
    );
    for (status, body, _) in [refused.0, refused.1, refused.2, refused.3, refused.4] {
        assert_eq!(status, 429);
        let error: ErrorBody = serde_json::from_str(&body).unwrap();
        assert_eq!((error.error, error.wait), (ErrorCode::TooMany, Some(2)));
    }
    // One that waits gets in as soon as there is room.
    let waits = async {
        sleep(Duration::from_millis(300)).await;
        for stream in &slow[..3] {
            stream.shutdown(Shutdown::Both).unwrap();
        }
    };
    let ((status, _, took), ()) = tokio::join!(mine(http::SESSION), waits);
    assert_eq!(status, 200);
    assert!(took < Duration::from_secs(3), "{took:?}");
}

/// Snapshots that nobody reads stay few, and all of each arrives in the end.
#[sqlx::test(migrator = "MIGRATOR")]
async fn slow_snapshots_keep_only_their_own_address_waiting(pool: PgPool) {
    let world = World::with(pool, BEHIND_PROXY).await;
    fill_with_words(&world, LARGE).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let mut slow: Vec<_> = (0..4).map(|_| snapshot_of(rani, "192.0.2.1")).collect();
    sleep(Duration::from_secs(1)).await;
    let read = |stream| tokio::task::spawn_blocking(move || all(stream));
    let is_whole = |text: &str| {
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(body.len() > LARGE);
        assert!(head.contains(&format!("content-length: {}", body.len())));
        serde_json::from_str::<inupm_protocol::Snapshot>(body).unwrap();
    };
    is_whole(&read(snapshot_of(dewi, "192.0.2.2")).await.unwrap());
    // Anything else of the same address goes on.
    let session = begin(
        rani.address(),
        "192.0.2.1",
        "GET /healthz",
        "connection: close\r\n",
    );
    assert!(read(session).await.unwrap().starts_with("HTTP/1.1 204"));

    let began = Instant::now();
    let fifth = read(snapshot_of(dewi, "192.0.2.1"));
    sleep(Duration::from_millis(500)).await;
    assert!(!fifth.is_finished());
    is_whole(&read(slow.pop().unwrap()).await.unwrap());
    is_whole(&fifth.await.unwrap());
    assert!(began.elapsed() < Duration::from_secs(15));

    // With nobody who reads, it is told to come later.
    slow.push(snapshot_of(rani, "192.0.2.1"));
    sleep(Duration::from_secs(1)).await;
    let late = read(snapshot_of(dewi, "192.0.2.1")).await.unwrap();
    assert!(late.starts_with("HTTP/1.1 429"), "{late}");
    assert!(late.ends_with(r#"{"error":"too_many","wait":2}"#), "{late}");

    // Whoever hangs up gives their place back at once, also in the middle.
    drop(slow);
    let began = Instant::now();
    is_whole(&read(snapshot_of(dewi, "192.0.2.1")).await.unwrap());
    assert!(began.elapsed() < Duration::from_secs(10));
}
