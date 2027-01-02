//! Signing in with a code, and how a session ends.
#![cfg(debug_assertions)]

mod common;

use std::time::Duration;

use common::{
    device::{MALFORMED, NOT_THERE, SIGNED_OUT, TOO_MANY, known, new_workspace},
    mailbox::{self, address, mails},
    *,
};
use inupm_protocol::{
    CodeOutcome, CodeRequest, Devices, Done, EndDevice, ErrorBody, GoodbyeReason, Language,
    Membership, Secret, System, Ways,
    http::{DEVICE_END, DEVICES, THIS_DEVICE},
    limits, sign_in, workspaces,
};
use inupm_server::MIGRATOR;
use reqwest::Method;
use sqlx::PgPool;

/// Another code of six digits.
fn wrong(code: &str) -> String {
    let last = if code.ends_with('7') { '8' } else { '7' };
    format!("{}{last}", &code[..5])
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_code_opens_one_session(pool: PgPool) {
    let world = World::new(pool).await;
    let device = world.device();
    assert_eq!(device.get(sign_in::WAYS).await, Ok(Ways { google: false }));
    let email = address("dewi");
    // The same address, as people type it.
    let typed = format!(" {} ", email.to_uppercase());
    let attempt = device.ask_code(&typed, None).await.unwrap();
    let mail = mails(&email, 1).await.remove(0);
    let code = mail.code();
    assert!(!mail.subject.contains(&code));
    assert!(!mail.text.contains("://"), "no link");
    assert!(mail.text.contains("10 menit"));
    assert!(!mail.raw.contains(&attempt.reveal()));

    // Two at once are one session.
    let (one, two) = tokio::join!(
        device.check(attempt, &email, &code),
        device.check(attempt, &email, &code)
    );
    let (right, other) = match one {
        CodeOutcome::SignedIn(_) => (one, two),
        _ => (two, one),
    };
    assert_eq!(other, CodeOutcome::Void);
    let (inside, signed_in) = device.signed_in(right);
    assert_eq!(
        device.check(attempt, &email, &code).await,
        CodeOutcome::Void
    );
    let session = inside.session().await.unwrap();
    assert_eq!(session, signed_in.session);
    assert_eq!(session.account.unwrap().email, email);
    assert!(session.memberships.is_empty() && session.invitations.is_empty());
    let sessions = "SELECT count(*) FROM sessions WHERE account_id NOT IN
        (SELECT account_id FROM members)";
    assert_eq!(world.number(sessions).await, 1);
    let days = "SELECT extract(day FROM max(expires_at) - now())::bigint FROM sessions";
    assert_eq!(world.number(days).await, 179);

    // The people of dev-seed sign in like everyone else.
    let seeded = inupm_server::dev_seed(&world.pool).await.unwrap().remove(0);
    let expected = format!("rani@{}.test", seeded.workspace);
    assert_eq!(seeded.email, expected);
    device.ask_code(&expected, None).await.unwrap();
    assert!(mailbox::count(&expected).await > 0);
    let (rani, _) = device.sign_in(&world.rani.email).await;
    let session = rani.session().await.unwrap();
    assert_eq!(session.memberships[0].member, world.rani.id);

    // In the language of the application.
    let email = address("en");
    let request = CodeRequest {
        email: email.clone(),
        language: Language::En,
        again: None,
    };
    let sent = device.post::<serde_json::Value>(sign_in::CODE, &request);
    sent.await.unwrap();
    assert!(mails(&email, 1).await[0].text.contains("10 minutes"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn five_wrong_tries_end_an_attempt(pool: PgPool) {
    let world = World::new(pool).await;
    let device = world.device();
    let email = address("dewi");
    let attempt = device.ask_code(&email, None).await.unwrap();
    let code = mails(&email, 1).await[0].code();
    for left in [4, 3] {
        let outcome = device.check(attempt, &email, &wrong(&code)).await;
        assert_eq!(outcome, CodeOutcome::Wrong { left });
    }
    // Another code goes on counting, and the one before is worth nothing.
    assert_eq!(device.ask_code(&email, Some(attempt)).await, Err(TOO_MANY));
    let request = CodeRequest {
        email: email.clone(),
        language: Language::Id,
        again: Some(attempt),
    };
    let request = serde_json::to_string(&request).unwrap();
    let (_, body) = device.raw(Method::POST, sign_in::CODE, request).await;
    let wait = serde_json::from_str::<ErrorBody>(&body).unwrap().wait;
    assert!((1..=30).contains(&wait.unwrap()));
    assert_eq!(mailbox::count(&email).await, 1);
    let earlier = "UPDATE sign_in_attempts SET sent_at = sent_at - interval '30 seconds'";
    world.run(earlier).await;
    assert_eq!(device.ask_code(&email, Some(attempt)).await, Ok(attempt));
    let new = mails(&email, 2).await[0].code();
    if new == code {
        device.check(attempt, &email, &wrong(&code)).await;
    } else {
        let outcome = device.check(attempt, &email, &code).await;
        assert_eq!(outcome, CodeOutcome::Wrong { left: 2 });
    }
    // The last two at once.
    let bad = wrong(&new);
    let (one, two) = tokio::join!(
        device.check(attempt, &email, &bad),
        device.check(attempt, &email, &bad)
    );
    assert!([&one, &two].contains(&&CodeOutcome::Void));
    assert!([&one, &two].contains(&&CodeOutcome::Wrong { left: 1 }));
    assert_eq!(device.check(attempt, &email, &new).await, CodeOutcome::Void);

    // It never comes back to life. Asking again begins another one.
    world.run(earlier).await;
    let next = device.ask_code(&email, Some(attempt)).await.unwrap();
    assert_ne!(next, attempt);
    assert_eq!(device.check(attempt, &email, &new).await, CodeOutcome::Void);
    let code = mails(&email, 3).await[0].code();
    device.signed_in(device.check(next, &email, &code).await);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_code_counts_only_for_its_attempt_and_its_time(pool: PgPool) {
    let world = World::new(pool).await;
    let device = world.device();
    let (email, other) = (address("dewi"), address("budi"));
    let attempt = device.ask_code(&email, None).await.unwrap();
    let code = mails(&email, 1).await[0].code();
    let others = device.ask_code(&other, None).await.unwrap();
    // Whoever has only the code, or only another attempt, has nothing.
    let invented = Secret::from_bytes([5; 32]);
    let outcome = device.check(invented, &email, &code).await;
    assert_eq!(outcome, CodeOutcome::Expired);
    let outcome = device.check(others, &email, &code).await;
    assert_eq!(outcome, CodeOutcome::Expired);
    let outcome = device.check(attempt, &other, &code).await;
    assert_eq!(outcome, CodeOutcome::Expired);
    let second = device.ask_code(&email, None).await.unwrap();
    let codes = mails(&email, 2).await;
    if codes[0].code() != code {
        let outcome = device.check(second, &email, &code).await;
        assert_eq!(outcome, CodeOutcome::Wrong { left: 4 });
    }
    // None of that hurt the first attempt, but time does.
    world
        .run(
            "UPDATE sign_in_attempts SET sent_at = now() - interval '11 minutes',
            expires_at = now() - interval '1 second'",
        )
        .await;
    let outcome = device.check(attempt, &email, &code).await;
    assert_eq!(outcome, CodeOutcome::Expired);
    assert_eq!(world.number("SELECT count(*) FROM accounts").await, 4);

    let nonsense = [
        ("x", "123456"),
        (&email, "12345"),
        (&email, "12345a"),
        (&email, "١٢٣"),
    ];
    for (email, code) in nonsense {
        let check = serde_json::json!({ "attempt": attempt, "email": email, "code": code });
        let answer = device.post::<CodeOutcome>(sign_in::CODE_CHECK, &check);
        assert_eq!(answer.await, Err(MALFORMED));
    }
    assert_eq!(
        device.ask_code("a@b\r\nBcc: c@d.test", None).await,
        Err(MALFORMED)
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn known_and_unknown_addresses_get_the_same(pool: PgPool) {
    let world = World::new(pool).await;
    let device = world.device();
    let mut told = Vec::new();
    for email in [world.dewi.email.clone(), address("nobody")] {
        let request = serde_json::json!({ "email": email, "language": "en" }).to_string();
        let (status, body) = device.raw(Method::POST, sign_in::CODE, request).await;
        let sent: inupm_protocol::CodeSent = serde_json::from_str(&body).unwrap();
        let body = body.replace(&sent.attempt.reveal(), "attempt");
        let mail = mails(&email, 1).await.remove(0);
        let code = mail.code();
        let outcome = device.check(sent.attempt, &email, &wrong(&code)).await;
        let too_soon = device.ask_code(&email, Some(sent.attempt)).await;
        let text = mail.text.replace(&code, "code");
        told.push((status, body, mail.subject, text, outcome, too_soon));
    }
    assert_eq!(told[0], told[1]);
    // Not even an account is made before the right code.
    assert_eq!(world.number("SELECT count(*) FROM accounts").await, 4);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn each_limit_holds(pool: PgPool) {
    let world = World::with(pool, &[("INUPM_BEHIND_PROXY", "true")]).await;
    let mut device = world.device();
    let from = |ip: &str| Some(format!("203.0.113.9, {ip}"));
    device.forwarded = from("192.0.2.1");
    let email = address("dewi");
    // At once, so that it is the database that counts.
    let asked = async |device: &Device, times: usize| {
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..times {
            let (device, email) = (device.clone(), email.clone());
            tasks.spawn(async move { device.ask_code(&email, None).await });
        }
        let done = tasks.join_all().await;
        let refused: Vec<_> = done.iter().filter_map(|it| it.err()).collect();
        assert!(refused.iter().all(|it| *it == TOO_MANY), "{refused:?}");
        done.len() - refused.len()
    };
    // For one address from one place.
    assert_eq!(asked(&device, 9).await, 6);
    // Only what the proxy itself added counts.
    device.forwarded = Some("198.51.100.7, 192.0.2.1".to_owned());
    assert_eq!(asked(&device, 1).await, 0);
    // For one address from everywhere.
    device.forwarded = from("192.0.2.2");
    assert_eq!(asked(&device, 6).await, 6);
    device.forwarded = from("192.0.2.3");
    assert_eq!(asked(&device, 6).await, 3);
    assert_eq!(mails(&email, 15).await.len(), 15);
    // What was refused was not counted anywhere.
    let total = "SELECT count::bigint FROM daily_counts WHERE kind = 'code_total'";
    assert_eq!(world.number(total).await, 15);

    // From one place, and in all.
    let full = "UPDATE daily_counts SET count = 60 WHERE kind = 'code_ip'";
    world.run(full).await;
    let other = address("budi");
    assert_eq!(device.ask_code(&other, None).await, Err(TOO_MANY));
    device.forwarded = from("2001:db8::1");
    device.ask_code(&other, None).await.unwrap();
    world
        .run("UPDATE daily_counts SET count = 5000 WHERE kind = 'code_total'")
        .await;
    device.forwarded = from("192.0.2.9");
    assert_eq!(device.ask_code(&other, None).await, Err(TOO_MANY));
    // Another day.
    world.run("UPDATE daily_counts SET day = day - 1").await;
    device.ask_code(&other, None).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn without_a_proxy_nobody_chooses_their_address(pool: PgPool) {
    let world = World::new(pool).await;
    let mut device = world.device();
    device.ask_code(&address("a"), None).await.unwrap();
    device.forwarded = Some("192.0.2.1".to_owned());
    device.ask_code(&address("b"), None).await.unwrap();
    let callers = "SELECT count(*) FROM daily_counts WHERE kind = 'code_ip'";
    assert_eq!(world.number(callers).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_mail_that_fails_is_told(pool: PgPool) {
    // Nobody listens on this port.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let smtp = format!("smtp://127.0.0.1:{port}");
    let world = World::with(pool, &[("INUPM_SMTP_URL", &smtp)]).await;
    let sent = world.device().ask_code(&address("dewi"), None).await;
    assert_eq!(sent.unwrap_err().0, 503);
    let total = "SELECT count::bigint FROM daily_counts WHERE kind = 'code_total'";
    assert_eq!(world.number(total).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn neither_logs_nor_tables_tell(pool: PgPool) {
    logs::listen();
    let world = World::new(pool).await;
    let device = world.device();
    let email = address("rahasia");
    let attempt = device.ask_code(&email, None).await.unwrap();
    let code = mails(&email, 1).await[0].code();
    let table = world.dump(&["sign_in_attempts", "daily_counts"]).await;
    assert!(!table.contains(&email) && !table.contains("rahasia"));
    // A code of six digits can turn up in any hash, so it is looked for as a
    // word.
    let is_word = |text: &str| {
        let mut words = text.split(|it: char| !it.is_ascii_alphanumeric());
        words.any(|it| it == code)
    };
    assert!(!is_word(&table));
    // As bytes too, which PostgreSQL writes in hex.
    let hex = |text: &str| {
        let digits = text.bytes().flat_map(|it| [it >> 4, it & 15]);
        let digits = digits.map(|it| char::from_digit(it.into(), 16).unwrap());
        digits.collect::<String>()
    };
    assert!(!table.contains(&hex(&code)) && !table.contains(&hex(&email)));
    assert!(!table.contains(&attempt.reveal()));

    let (inside, signed_in) = device.signed_in(device.check(attempt, &email, &code).await);
    let token = signed_in.token.reveal();
    let rani = inside.found("Perusahaan Rahasia").await;
    let umum = rani.channel("umum").await;
    rani.say(umum, "Gaji rahasia").await;
    inside
        .post::<Done>(sign_in::SIGN_OUT, &Done {})
        .await
        .unwrap();
    let everything = [
        "accounts",
        "sessions",
        "sign_in_attempts",
        "google_attempts",
        "daily_counts",
        "workspaces",
        "members",
        "commands",
        "events",
    ];
    let tables = world.dump(&everything).await;
    assert!(!tables.contains(&token) && !tables.contains(&attempt.reveal()));
    // The one place that needs it: the account.
    assert_eq!(tables.matches(&email).count(), 1);
    let log = logs::all();
    assert!(log.contains("answered") && log.contains("/v1/sign-in/code/check"));
    for secret in [&email, &token, &attempt.reveal(), "rahasia", "Rahasia"] {
        assert!(!log.contains(secret), "a log tells {secret}");
    }
    assert!(!is_word(&log), "a log tells the code");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn signing_out_closes_what_the_session_opened(pool: PgPool) {
    let world = World::new(pool).await;
    let device = world.device();
    let (laptop, _) = device.sign_in(&world.rani.email).await;
    let mut there = world.rani.clone();
    there.token = laptop.token.clone().unwrap();
    let copy = world.rani.copy().await;
    let mut closing = there.follow(&copy).await;
    let mut staying = world.rani.follow(&copy).await;
    let mut dewi = world.dewi.follow(&world.dewi.copy().await).await;
    // Connected, but nothing said yet.
    let start = inupm_protocol::ClientFrame::Start {
        protocol: inupm_protocol::PROTOCOL,
        epoch: copy.epoch,
        cursor: copy.cursor,
    };
    let (go, wait) = std::sync::mpsc::channel();
    let start = serde_json::to_string(&start).unwrap();
    let mut waiting = Live::open_after(&there, start, wait).await;

    laptop
        .post::<Done>(sign_in::SIGN_OUT, &Done {})
        .await
        .unwrap();
    assert_eq!(closing.goodbye().await, GoodbyeReason::SignedOut);
    assert!(closing.is_closed().await);
    go.send(()).unwrap();
    assert_eq!(waiting.goodbye().await, GoodbyeReason::SignedOut);
    // Every request is refused, also signing out again.
    assert_eq!(laptop.session().await, Err(SIGNED_OUT));
    let again = laptop.post::<Done>(sign_in::SIGN_OUT, &Done {}).await;
    assert_eq!(again, Err(SIGNED_OUT));
    assert_eq!(there.try_open().await, 401);
    assert_eq!(
        there
            .get(&inupm_protocol::http::snapshot(there.workspace))
            .await
            .0,
        401
    );
    let umum = world.dewi.channel("umum").await;
    let batch = batch(vec![says(message_id(), umum, "Halo")]);
    assert_eq!(there.post(&batch).await.0, 401);
    // The other device of the same person and everyone else go on, and nobody
    // was told anything.
    let seq = world.dewi.say_seq(umum).await;
    for live in [&mut staying, &mut dewi] {
        let delivery = live.delivery().await;
        assert_eq!((delivery.from, delivery.to), (copy.cursor, seq));
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_lost_device_is_signed_out_from_another(pool: PgPool) {
    let world = World::new(pool).await;
    let phone = world.rani.device();
    let (laptop, _) = world.device().sign_in(&world.rani.email).await;
    let called = |name: &str| inupm_protocol::Device {
        system: System::Macos,
        name: name.to_owned(),
    };
    let long = "a".repeat(limits::DEVICE_NAME + 1);
    for bad in [" Mac", "Mac\nRani", "\u{7}", &long] {
        let told = laptop.post::<Done>(THIS_DEVICE, &called(bad)).await;
        assert_eq!(told, Err(MALFORMED), "{bad:?}");
    }
    let mac = called("Mac Rani");
    laptop.post::<Done>(THIS_DEVICE, &mac).await.unwrap();

    let all = phone.get::<Devices>(DEVICES).await.unwrap().devices;
    assert_eq!(all.iter().filter(|it| it.is_this).count(), 1);
    // The latest comes first.
    assert_eq!((all[0].is_this, &all[0].device), (false, &mac));
    let lost = EndDevice { id: all[0].id };

    // Nobody else ends it, or learns that it is there.
    let dewi = world.dewi.device();
    let others = dewi.get::<Devices>(DEVICES).await.unwrap().devices;
    assert!(others.iter().all(|it| it.id != lost.id));
    for id in [lost.id, u64::MAX] {
        let ended = dewi.post::<Done>(DEVICE_END, &EndDevice { id }).await;
        assert_eq!(ended, Err(NOT_THERE));
    }
    let mut there = world.rani.clone();
    there.token = laptop.token.clone().unwrap();
    let mut closing = there.follow(&world.rani.copy().await).await;

    phone.post::<Done>(DEVICE_END, &lost).await.unwrap();
    assert_eq!(closing.goodbye().await, GoodbyeReason::SignedOut);
    assert_eq!(laptop.session().await, Err(SIGNED_OUT));
    assert!(phone.session().await.is_ok());
    let again = phone.post::<Done>(DEVICE_END, &lost).await;
    assert_eq!(again, Err(NOT_THERE));
    let left = phone.get::<Devices>(DEVICES).await.unwrap().devices;
    assert_eq!(left, all[1..]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_closed_server_lets_only_owners_make_workspaces(pool: PgPool) {
    let world = World::with(pool, &[("INUPM_NEW_WORKSPACES", "owners")]).await;
    let count = "SELECT count(*) FROM workspaces";
    let before = world.number(count).await;
    let stranger = known(&world, &address("baru")).await;
    let wanted = new_workspace("Baru");
    let make = || stranger.post::<Membership>(workspaces::WORKSPACES, &wanted);
    assert!(stranger.session().await.unwrap().is_closed);
    assert_eq!(make().await, Err(NOT_THERE));
    // A link still lets them in, and being a member is not enough.
    let link = world.rani.link_token().await;
    stranger.join(link, "Baru").await.unwrap();
    assert!(stranger.session().await.unwrap().is_closed);
    assert_eq!(make().await, Err(NOT_THERE));
    assert_eq!(world.number(count).await, before);

    let owner = world.rani.device();
    assert!(!owner.session().await.unwrap().is_closed);
    owner.found("Cabang").await;
    assert_eq!(world.number(count).await, before + 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_session_ends_by_itself(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let ending = "
        UPDATE sessions SET expires_at = now() + interval '2 seconds'
        WHERE account_id = (SELECT account_id FROM members WHERE workspace_id = $1 AND id = $2)
    ";
    world.sql(ending, rani.id).await;
    let mut live = rani.follow(&rani.copy().await).await;
    assert_eq!(live.goodbye().await, GoodbyeReason::SignedOut);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(rani.device().session().await, Err(SIGNED_OUT));
    assert_eq!(rani.try_open().await, 401);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_over_is_deleted(pool: PgPool) {
    let mut world = World::new(pool).await;
    let device = world.device();
    device.ask_code(&address("a"), None).await.unwrap();
    let recent =
        "SELECT (SELECT count(*) FROM sign_in_attempts) + (SELECT count(*) FROM daily_counts)
        + (SELECT count(*) FROM sessions)";
    assert_eq!(world.number(recent).await, 1 + 4 + 4);
    world
        .run(
            "UPDATE sign_in_attempts SET sent_at = now() - interval '2 days',
        expires_at = now() - interval '25 hours'",
        )
        .await;
    world
        .run("UPDATE daily_counts SET day = day - 2 WHERE kind <> 'code_total'")
        .await;
    world
        .sql(
            "UPDATE sessions SET revoked_at = now() - interval '31 days'
        WHERE account_id = (SELECT account_id FROM members WHERE workspace_id = $1 AND id = $2)",
            world.dewi.id,
        )
        .await;
    world.stop().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = inupm_server::serve(
        listener,
        world.pool.clone(),
        accounts(&[]),
        world.storage(),
        std::future::pending(),
    );
    let server = tokio::spawn(server);
    let deleted = async {
        while world.number(recent).await > 1 + 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(PATIENCE, deleted).await.unwrap();
    server.abort();
}
