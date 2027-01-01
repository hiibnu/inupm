//! What strangers try at the address that GitHub sends to.
#![cfg(debug_assertions)]

mod common;

use std::time::Duration;

use common::{github::*, *};
use inupm_protocol::github::{hook_remove, hook_renew};
use inupm_server::MIGRATOR;
use reqwest::Method;
use sqlx::PgPool;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

const LINES: &str = "SELECT count(*) FROM messages WHERE line ->> 'line' = 'push'";

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_what_is_signed_counts(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let setup = rani.connect(umum).await.setup.unwrap();
    let other = rani.connect(umum).await.setup.unwrap();
    let body = pushed(1, "Palsu").to_string();
    let good = sign(&setup.secret, &body);
    let json = ("content-type", "application/json");
    let event = ("x-github-event", "push");
    let signed = |it| [json, event, ("x-hub-signature-256", it)];

    assert_eq!(
        send(rani, &setup.url, &[json, event], body.clone()).await,
        404
    );
    let wrong = [
        sign(&other.secret, &body),
        sign("", &body),
        sign(&setup.secret, &format!("{body} ")),
        good.replace("sha256=", "sha1="),
        good.replace("sha256=", ""),
        good[..good.len() - 2].to_owned(),
        "sha256=".to_owned(),
    ];
    for signature in &wrong {
        let status = send(rani, &setup.url, &signed(signature), body.clone()).await;
        assert_eq!(status, 404, "{signature}");
    }
    // The signature is checked before anything that it says is read.
    let status = send(rani, &setup.url, &signed(&wrong[0]), "{".to_owned()).await;
    assert_eq!(status, 404);

    // Nor does the address of one connection open another.
    let key = |url: &str| url.rsplit_once('/').unwrap().1.to_owned();
    let (own, theirs) = (key(&setup.url), key(&other.url));
    let (base, _) = setup.url.split_at(setup.url.len() - own.len());
    for guess in [&*theirs, &"0".repeat(64), "x", &own.to_uppercase()] {
        let status = send(
            rani,
            &format!("{base}{guess}"),
            &signed(&good),
            body.clone(),
        )
        .await;
        assert_eq!(status, 404, "{guess}");
    }
    assert_eq!(world.number(LINES).await, 0);

    // GitHub can send forms too, which would have to be read differently.
    let form = ("content-type", "application/x-www-form-urlencoded");
    let headers = [form, event, ("x-hub-signature-256", &*good)];
    assert_eq!(send(rani, &setup.url, &headers, body.clone()).await, 415);
    assert_eq!(send(rani, &setup.url, &signed(&good), body).await, 204);
    assert_eq!(world.number(LINES).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn too_much_is_turned_away(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let setup = rani.connect(umum).await.setup.unwrap();
    let mut large = pushed(1, "Besar");
    large["padding"] = "x".repeat(5 * 1024 * 1024).into();
    assert_eq!(tell(rani, &setup, "push", &large).await, 413);
    large["padding"] = "x".repeat(4 * 1024 * 1024).into();
    assert_eq!(tell(rani, &setup, "push", &large).await, 204);

    let mut told = Vec::new();
    for n in 0..40 {
        told.push(push(rani, &setup, &format!("Ke-{n}")).await);
    }
    let turned_away = told.iter().filter(|it| **it == 429).count();
    assert!((9..=11).contains(&turned_away), "{told:?}");
    // Another connection is not held up by it.
    let other = rani.connect(umum).await.setup.unwrap();
    assert_eq!(push(rani, &other, "Tenang").await, 204);
}

/// Whoever ends a connection must be able to rely on it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_arrives_after_the_end(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let paths = [hook_remove, hook_renew];
    for path in paths {
        let hook = rani.connect(umum).await;
        let setup = hook.setup.unwrap();
        // The push is signed and read, and waits for its turn.
        let hold = world.hold().await;
        let late = push(rani, &setup, "Terlambat");
        let ends = async {
            world.wait_for_blocked(1).await;
            let end = sqlx::query("DELETE FROM github_hooks WHERE id = $1");
            let renew = sqlx::query("UPDATE github_hooks SET nonce = sha256('x') WHERE id = $1");
            let is_end = path(rani.workspace, hook.id).ends_with("/remove");
            let change = if is_end { end } else { renew };
            let mut hold = hold;
            change
                .bind(i64::from(hook.id))
                .execute(&mut *hold)
                .await
                .unwrap();
            hold.commit().await.unwrap();
        };
        assert_eq!(tokio::join!(late, ends).0, 404);
    }
    assert_eq!(world.number(LINES).await, 0);
}

/// A company that sends letter by letter keeps nobody else's places.
#[sqlx::test(migrator = "MIGRATOR")]
async fn slow_senders_only_slow_themselves(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, sari) = (&world.rani, &world.sari);
    let setup = rani
        .connect(rani.channel("umum").await)
        .await
        .setup
        .unwrap();
    let theirs = sari
        .connect(sari.channel("umum").await)
        .await
        .setup
        .unwrap();
    let path = theirs.url.strip_prefix("https://inupm.example").unwrap();
    let mut slow = Vec::new();
    for _ in 0..4 {
        let mut stream = TcpStream::connect(sari.address()).await.unwrap();
        let head = format!("POST {path} HTTP/1.1\r\nhost: x\r\ncontent-length: 1000\r\n\r\n{{");
        stream.write_all(head.as_bytes()).await.unwrap();
        slow.push(stream);
    }
    let full = async {
        while push(sari, &theirs, "Menunggu").await != 503 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(PATIENCE, full).await.unwrap();
    assert_eq!(push(rani, &setup, "Lancar").await, 204);
    // They are hung up on long before the connection itself would be.
    let mut answer = [0; 12];
    let ended = slow[0].read_exact(&mut answer);
    tokio::time::timeout(Duration::from_secs(12), ended)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&answer, b"HTTP/1.1 503");
}

/// GitHub hangs up after ten seconds and never sends it again by itself.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_busy_workspace_answers_in_time(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let setup = rani
        .connect(rani.channel("umum").await)
        .await
        .setup
        .unwrap();
    let hold = world.hold().await;
    let began = std::time::Instant::now();
    assert_eq!(push(rani, &setup, "Sibuk").await, 503);
    assert!(
        began.elapsed() < Duration::from_secs(9),
        "{:?}",
        began.elapsed()
    );
    drop(hold);
    // Nothing of it was kept, so sending it again by hand works.
    assert_eq!(push(rani, &setup, "Sibuk").await, 204);
    assert_eq!(world.number(LINES).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_of_it_is_logged(pool: PgPool) {
    logs::listen();
    let world = World::new(pool).await;
    let rani = &world.rani;
    let setup = rani
        .connect(rani.channel("umum").await)
        .await
        .setup
        .unwrap();
    assert_eq!(push(rani, &setup, "Judul rahasia").await, 204);
    let mut bad = pushed(1, "Judul rahasia");
    bad["head_commit"]["id"] = "Hash rahasia".into();
    assert_eq!(tell(rani, &setup, "push", &bad).await, 400);
    let key = setup.url.rsplit_once('/').unwrap().1;
    let path = hook_remove(rani.workspace, rani.hooks().await.unwrap()[0].id);
    rani.device().raw(Method::POST, &path, String::new()).await;
    assert_eq!(push(rani, &setup, "Judul rahasia").await, 404);
    let log = logs::all();
    assert!(log.contains("/v1/hooks/github/{workspace}/{hook}/{key}"));
    let hidden = [key, &setup.secret, REPOSITORY, HEAD, "rahasia", "sari-dev"];
    for hidden in hidden {
        assert!(!log.contains(hidden), "a log tells {hidden}");
    }
}
