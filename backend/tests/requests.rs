//! Who gets in, what an error looks like, and how a connection ends.
#![cfg(debug_assertions)]

mod common;

use common::*;
use inupm_protocol::{
    ErrorBody, ErrorCode, GoodbyeReason, PROTOCOL, Seq, SessionInfo, http, limits,
};
use inupm_server::MIGRATOR;
use reqwest::Method;
use sqlx::PgPool;

async fn ask(request: reqwest::RequestBuilder) -> (u16, Option<ErrorCode>) {
    let answer = request.send().await.unwrap();
    let status = answer.status().as_u16();
    let body = answer.text().await.unwrap();
    let error = serde_json::from_str::<ErrorBody>(&body).ok();
    (status, error.map(|it| it.error))
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn each_reason_has_one_status(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let own = rani.workspace;
    let plain = reqwest::Client::builder().no_proxy().build().unwrap();
    let health = plain.get(format!("http://{}/healthz", world.address));
    assert_eq!(ask(health).await, (204, None));

    let signed_out = (401, Some(ErrorCode::SignedOut));
    let unavailable = (404, Some(ErrorCode::Unavailable));
    let malformed = (400, Some(ErrorCode::Malformed));
    let outdated = (426, Some(ErrorCode::Outdated));
    let paths = [
        (Method::GET, http::snapshot(own)),
        (Method::POST, http::commands(own)),
        (Method::GET, http::live(own)),
        (Method::GET, http::SESSION.to_owned()),
    ];
    let mut stranger = rani.clone();
    stranger.token = "0".repeat(64);
    for (method, path) in paths {
        let url = format!("http://{}{path}", world.address);
        // Everything is wrong here, and the version comes first.
        let old = plain.request(method.clone(), &url);
        assert_eq!(ask(old).await, outdated);
        let old = plain.request(method.clone(), &url);
        let old = old.header(http::PROTOCOL_HEADER, 0);
        assert_eq!(ask(old).await, outdated);
        let nobody = plain.request(method.clone(), &url);
        let nobody = nobody.header(http::PROTOCOL_HEADER, PROTOCOL);
        assert_eq!(ask(nobody).await, signed_out);
        let nobody = stranger.request(method.clone(), &path);
        assert_eq!(ask(nobody).await, signed_out);
        if path != http::SESSION {
            // Another company, none at all, and no number.
            assert_eq!(
                ask(world.sari.request(method.clone(), &path)).await,
                unavailable
            );
            for other in ["4000000000", "0", "99999999999999999999", "x"] {
                let path = path.replace(&own.to_string(), other);
                assert_eq!(ask(rani.request(method.clone(), &path)).await, unavailable);
            }
        }
    }
    assert_eq!(ask(rani.request(Method::GET, "/v1/x")).await, unavailable);

    let commands = http::commands(own);
    let umum = rani.channel("umum").await;
    let too_many = batch(vec![
        inupm_protocol::Command::Unknown;
        limits::BATCH_COMMANDS + 1
    ]);
    let sent = serde_json::to_string(&batch(vec![says(message_id(), umum, "Halo")])).unwrap();
    for body in [
        String::new(),
        "{".to_owned(),
        serde_json::to_string(&batch(vec![])).unwrap(),
        serde_json::to_string(&too_many).unwrap(),
        // An ID that no conversation can have.
        sent.replace(&umum.to_string(), "36028797018963968"),
    ] {
        let request = rani.request(Method::POST, &commands).body(body);
        assert_eq!(ask(request).await, malformed);
    }
    let huge = " ".repeat(limits::BATCH_BYTES + 1);
    let request = rani.request(Method::POST, &commands).body(huge);
    assert_eq!(ask(request).await, (413, Some(ErrorCode::Malformed)));
    // Not a WebSocket at all.
    let request = rani.request(Method::GET, &http::live(own));
    assert_eq!(ask(request).await, malformed);
    assert_eq!(rani.snapshot().await.seq, Seq(0));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_session_opens_only_its_own_workspaces(pool: PgPool) {
    let world = World::new(pool).await;
    let session = async |person: &Person| {
        let (status, body) = person.get(http::SESSION).await;
        let session = serde_json::from_str::<SessionInfo>(&body);
        (status, session.map_or_else(|_| vec![], |it| it.memberships))
    };
    let (_, memberships) = session(&world.sari).await;
    assert_eq!(memberships.len(), 1);
    assert_eq!(memberships[0].workspace, world.sari.workspace);
    assert_eq!(memberships[0].member, world.sari.id);
    assert_eq!(memberships[0].name, "Lain");

    let stored = "SELECT count(*) FROM sessions WHERE position($1 IN sessions::text) > 0";
    let query = sqlx::query_scalar::<_, i64>(stored).bind(&world.sari.token);
    assert_eq!(query.fetch_one(&world.pool).await.unwrap(), 0);

    sqlx::query(
        "UPDATE sessions SET revoked_at = now()
        WHERE account_id = (SELECT account_id FROM members WHERE id = $1)",
    )
    .bind(i64::from(world.sari.id))
    .execute(&world.pool)
    .await
    .unwrap();
    assert_eq!(session(&world.sari).await.0, 401);
    assert_eq!(session(&world.rani).await.0, 200);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_is_removed_is_told_and_gets_nothing_more(pool: PgPool) {
    let world = World::new(pool).await;
    let budi = &world.budi;
    let umum = world.rani.channel("umum").await;
    let copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let sent = batch(vec![says(message_id(), umum, "Terlambat")]);

    // The batch passed the door before Budi was deactivated.
    let mut lock = world.hold().await;
    let ((status, body), ()) = tokio::join!(budi.post(&sent), async {
        world.wait_for_blocked(1).await;
        let update = "UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query(update).bind(i64::from(budi.workspace));
        let query = query.bind(i64::from(budi.id));
        query.execute(&mut *lock).await.unwrap();
        lock.commit().await.unwrap();
    });
    assert_eq!(status, 404);
    assert_eq!(budi.get(&http::snapshot(budi.workspace)).await, (404, body));

    world.rani.say(umum, "Setelah Budi").await;
    assert_eq!(live.goodbye().await, GoodbyeReason::Removed);
    assert!(live.is_closed().await);
    assert!(!live.heard.contains("Setelah Budi"));
    let (_, sessions) = budi.get(http::SESSION).await;
    assert!(!sessions.contains("Rakit"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_connection_that_does_not_begin_well_ends(pool: PgPool) {
    let world = World::new(pool).await;
    let epoch = "0".repeat(32);
    let old = format!(r#"{{"frame":"start","protocol":0,"epoch":"{epoch}","cursor":0}}"#);
    let mut live = Live::open_with(&world.rani, old).await;
    assert_eq!(live.goodbye().await, GoodbyeReason::Outdated);
    assert!(live.is_closed().await);
    let mut live = Live::open_with(&world.rani, "halo".to_owned()).await;
    assert!(live.is_closed().await);
    let mut live = Live::open_with(&world.rani, "x".repeat(65 * 1024)).await;
    assert!(live.is_closed().await);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn one_slow_reader_holds_up_nobody(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let mut slow_copy = world.budi.copy().await;
    let mut slow = world.budi.follow(&slow_copy).await;
    let mut copy = world.dewi.copy().await;
    let mut live = world.dewi.follow(&copy).await;
    // Far more than the network between them can hold, in few enough commands.
    let body = "\u{1f34a}".repeat(limits::MESSAGE);
    let mut last = Seq(0);
    for _ in 0..25 {
        let many = (0..24).map(|_| says(message_id(), umum, &body));
        last = world.rani.send(&batch(many.collect())).await.seq;
        copy.follow_to(&mut live, last).await;
    }
    assert_eq!(last, Seq(25));

    // Whatever Budi still got has no hole, then comes the end of it.
    loop {
        match slow.numbered().await {
            Some(inupm_protocol::ServerFrame::Delivery(it)) => slow_copy.apply(it),
            Some(inupm_protocol::ServerFrame::Goodbye { reason }) => {
                assert_eq!(reason, GoodbyeReason::ComeBack);
                break;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(slow_copy.cursor < last);
    let mut again = world.budi.follow(&slow_copy).await;
    slow_copy.follow_to(&mut again, last).await;
    assert_eq!(slow_copy.messages().len(), copy.messages().len());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_server_that_stops_finishes_and_says_so(pool: PgPool) {
    let mut world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let rani = world.rani.clone();
    let mut live = world.dewi.follow(&world.dewi.copy().await).await;
    let sent = batch(vec![says(message_id(), umum, "Masih sempat")]);

    let lock = world.hold().await;
    let writing = tokio::spawn({
        let sent = sent.clone();
        async move { rani.post(&sent).await }
    });
    world.wait_for_blocked(1).await;
    let pool = world.pool.clone();
    let release = async {
        assert_eq!(live.goodbye().await, GoodbyeReason::ComeBack);
        assert!(live.is_closed().await);
        lock.commit().await.unwrap();
    };
    tokio::join!(world.stop(), release);
    assert_eq!(writing.await.unwrap().0, 200);
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_busy_company_leaves_room_for_others(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let lock = world.hold().await;
    // More than the database has connections for.
    let waiting: Vec<_> = (0..30)
        .map(|_| {
            let rani = world.rani.clone();
            let sent = batch(vec![says(message_id(), umum, "Halo")]);
            tokio::spawn(async move { rani.post(&sent).await.0 })
        })
        .collect();
    // For as long as a request takes to get stuck.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let other = world.sari.channel("umum");
    let other = tokio::time::timeout(std::time::Duration::from_secs(3), other).await;
    let sent = batch(vec![says(message_id(), other.expect("in time"), "Halo")]);
    assert_eq!(world.sari.post(&sent).await.0, 200);
    lock.commit().await.unwrap();
    for it in waiting {
        assert_eq!(it.await.unwrap(), 200);
    }
    assert_eq!(world.rani.copy().await.messages().len(), 30);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_waits_for_a_slow_reader_is_small(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let mut copy = world.budi.copy().await;
    let mut slow = world.budi.follow(&copy).await;
    // Few enough frames to wait, if only their number counted.
    let body = "\u{1f34a}".repeat(limits::MESSAGE);
    let mut last = Seq(0);
    for _ in 0..15 {
        let many = (0..24).map(|_| says(message_id(), umum, &body));
        last = world.rani.send(&batch(many.collect())).await.seq;
    }
    // Makes sure that the sender is through with them.
    let mut dewi = world.dewi.copy().await;
    let mut live = world.dewi.follow(&dewi).await;
    last = last.max(world.rani.say_seq(umum).await);
    dewi.follow_to(&mut live, last).await;
    loop {
        match slow.numbered().await {
            Some(inupm_protocol::ServerFrame::Delivery(it)) => copy.apply(it),
            Some(inupm_protocol::ServerFrame::Goodbye { reason }) => {
                assert_eq!(reason, GoodbyeReason::ComeBack);
                break;
            }
            other => panic!("{other:?}"),
        }
        assert!(copy.cursor < last, "all of it was kept for them");
    }
    let mut again = world.budi.follow(&copy).await;
    copy.follow_to(&mut again, last).await;
    copy.must_match(&world.budi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_opens_connections_without_end(pool: PgPool) {
    let world = World::new(pool).await;
    let copy = world.budi.copy().await;
    let mut open = Vec::new();
    for _ in 0..32 {
        open.push(world.budi.follow(&copy).await);
    }
    assert_eq!(world.budi.try_open().await, 503);
    // Others are not counted with him, and one that ends makes room.
    world.dewi.follow(&world.dewi.copy().await).await;
    open.pop();
    let again = async {
        while world.budi.try_open().await != 101 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(PATIENCE, again).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_is_removed_before_the_start_learns_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let budi = world.budi.clone();
    let epoch = budi.copy().await.epoch;
    let start = inupm_protocol::ClientFrame::Start {
        protocol: PROTOCOL,
        epoch,
        cursor: Seq(1),
    };
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let start = serde_json::to_string(&start).unwrap();
    let mut live = Live::open_after(&budi, start, wait).await;
    world
        .sql(
            "WITH gone AS (
                UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2
            )
            UPDATE workspace_counters SET seq = seq + 1 WHERE workspace_id = $1",
            budi.id,
        )
        .await;
    go.send(()).unwrap();
    // Not even a hello, which tells how much happened since.
    assert_eq!(live.goodbye().await, GoodbyeReason::Removed);
    assert!(live.is_closed().await);
    world.rani.say(umum, "Setelah Budi").await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn frames_that_make_no_sense_hurt_only_their_sender(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let mut copy = world.dewi.copy().await;
    let mut good = world.dewi.follow(&copy).await;
    let huge = [&[0x81, 0xff][..], &u64::MAX.to_be_bytes(), &[0; 4]].concat();
    for frame in [
        // Without the mask that every application must use.
        b"\x81\x01x".to_vec(),
        // Longer than any memory, and one byte more than is allowed.
        huge,
        [&[0x82, 0xff][..], &65_537_u64.to_be_bytes(), &[0; 4]].concat(),
        // Of no kind, not a text, and a middle without a beginning.
        b"\x83\x80\0\0\0\0".to_vec(),
        b"\x81\x81\0\0\0\0\xff".to_vec(),
        b"\x80\x80\0\0\0\0".to_vec(),
    ] {
        let mut bad = world.budi.follow(&world.budi.copy().await).await;
        bad.write(&frame);
        assert!(bad.is_closed().await, "{frame:?}");
    }
    // What is well formed but means nothing is passed over.
    let mut odd = world.budi.follow(&world.budi.copy().await).await;
    for _ in 0..1000 {
        odd.write(b"\x81\x84\0\0\0\0halo\x82\x80\0\0\0\0");
    }
    let last = world.rani.say_seq(umum).await;
    assert_eq!(odd.delivery().await.to, last);
    copy.follow_to(&mut good, last).await;
    copy.must_match(&world.dewi).await;
}
