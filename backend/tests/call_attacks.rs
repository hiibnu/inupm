//! What people try with calls who are not supposed to. Against a real LiveKit, as
//! in `calls.rs`.
#![cfg(debug_assertions)]

mod common;

use std::time::Duration;

use common::{calls::*, *};
use inupm_protocol::{CallAnswer, CallPass, CallSeat, CallState, ConversationId, MessageId};
use inupm_server::{MIGRATOR, run_due};
use reqwest::Method;
use serde_json::json;
use sqlx::PgPool;
use time::OffsetDateTime;

const OPEN: &str = "SELECT count(*) FROM call_people WHERE left_at IS NULL";
const LIVE: &str = "SELECT count(*) FROM calls WHERE ended_at IS NULL";

/// Everyone in a call knows the seats of the others, because LiveKit tells them.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_seat_is_only_for_its_member(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let keuangan = rani.channel("keuangan").await;
    let theirs = rani.call(keuangan).await;
    let call = theirs.call.id;
    dewi.join(call).await;
    // Dewi is in the call, Budi does not see it, Sari is in another company.
    for other in [dewi, budi, sari] {
        let mixed = CallSeat {
            member: other.id,
            stay: theirs.seat.stay,
        };
        other.leave(call, mixed).await;
        assert_eq!(world.number(OPEN).await, 2, "nobody got up");
    }

    // With the numbers of a company that one is not in.
    let mut intruder = sari.clone();
    intruder.workspace = rani.workspace;
    assert_eq!(intruder.try_call(keuangan).await, Err(404));
    assert_eq!(intruder.try_join(call).await, Err(404));
    assert_eq!(intruder.decline(call).await, 404);
    assert_eq!(intruder.leave(call, theirs.seat).await, 404);

    // The pass is signed with the key of the webhooks, and is none.
    let request = dewi
        .request(Method::POST, "/v1/media/events")
        .header("authorization", &theirs.token)
        .body(json!({ "event": "room_finished", "room": { "name": room(&theirs) } }).to_string());
    assert_eq!(request.send().await.unwrap().status(), 404);
    // Nor does it open anything of LiveKit but its room.
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    for method in [
        "ListRooms",
        "ListParticipants",
        "RemoveParticipant",
        "CreateRoom",
    ] {
        let request = http
            .post(format!("{}/twirp/livekit.RoomService/{method}", url()))
            .bearer_auth(&theirs.token)
            .header("content-type", "application/json")
            .body(json!({ "room": room(&theirs), "identity": "1-1", "name": "x" }).to_string());
        assert_eq!(request.send().await.unwrap().status(), 401, "{method}");
    }
}

/// LiveKit gives everyone in a call newer tokens, so it would let in for as long as
/// the call runs whoever comes back again and again. Caddy asks here before.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_token_opens_nothing_after_its_seat(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let team = rani.make_channel("tim", true, &[dewi.id]).await;
    let first = rani.call(team).await;
    let old = dewi.join(first.call.id).await;
    let at_livekit = Caller::connect(&old.token).await.unwrap();
    let newer = at_livekit.newer_token().await;
    let enter = async |asked: String, bearer: Option<&str>| {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let entry = format!("http://{}/v1/media/entry", rani.address());
        let mut request = http.get(entry).header("x-forwarded-uri", asked);
        if let Some(token) = bearer {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        request.send().await.unwrap().status().as_u16()
    };
    let path = |token: &str| format!("/rtc?access_token={token}&protocol=15");
    for good in [&first.token, &old.token, &newer] {
        assert_eq!(enter(path(good), None).await, 200);
        assert_eq!(enter("/rtc/validate".to_owned(), Some(good)).await, 200);
    }
    // Another device takes over: only its own seat counts.
    let now = dewi.join(first.call.id).await;
    for late in [&old.token, &newer] {
        assert_eq!(enter(path(late), None).await, 401);
        // LiveKit reads the header first, and of two in the address the first.
        assert_eq!(enter(path(&now.token), Some(late)).await, 401);
        let two = format!("{}&access%5Ftoken={late}", path(&now.token));
        assert_eq!(enter(two, None).await, 401);
        let two = format!("{}&access_token={}", path(late), now.token);
        assert_eq!(enter(two, None).await, 401);
    }
    for nothing in [
        "/rtc",
        "/rtc?access_token=",
        "/rtc?access_token=a.b.c",
        "//",
        "",
    ] {
        assert_eq!(enter(nothing.to_owned(), None).await, 401, "{nothing}");
    }
    assert_eq!(enter(path(&now.token), None).await, 200);
    rani.act(removes(team, dewi.id)).await;
    assert_eq!(enter(path(&now.token), None).await, 401);
    // Signed out, before anyone looked at the call.
    let out = "UPDATE sessions SET revoked_at = now()";
    assert_eq!(enter(path(&first.token), None).await, 200);
    world.run(out).await;
    assert_eq!(enter(path(&first.token), None).await, 401);
}

/// A company whose lock is taken for long, such as by a large change.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_busy_company_holds_up_no_other_one(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, sari) = (&world.rani, &world.sari);
    let busy = room(&rani.call(rani.channel("umum").await).await);
    let phone = sari.another_device(&world, 1).await;
    let place = sari.make_channel("ramai", false, &[]).await;
    let pass = phone.call(place).await;
    let at_livekit = Caller::connect(&pass.token).await.unwrap();
    until("she is there", SWEEP, async || {
        !people(&room(&pass)).await.is_empty()
    })
    .await;

    let held = world.hold().await;
    nudge(rani, &busy).await;
    world.wait_for_blocked(1).await;
    let done = phone
        .request(Method::POST, inupm_protocol::sign_in::SIGN_OUT)
        .send()
        .await
        .unwrap();
    assert_eq!(done.status(), 200);
    until("she is out", Duration::from_secs(3), async || {
        people(&room(&pass)).await.is_empty()
    })
    .await;
    held.rollback().await.unwrap();
    drop(at_livekit);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_rings_someone_without_end(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let chat = rani.start(&[dewi.id]).await;
    for _ in 0..10 {
        let pass = rani.call(chat).await;
        assert_eq!(dewi.decline(pass.call.id).await, 200);
    }
    // Long enough to start three calls again, but not to ring her.
    tokio::time::sleep(Duration::from_secs(19)).await;
    assert_eq!(rani.try_call(chat).await, Err(429));
    // It is about these two and this direction: anyone else is called as before.
    let other = rani.start(&[world.budi.id]).await;
    let pass = rani.call(other).await;
    assert_eq!(rani.leave(pass.call.id, pass.seat).await, 200);
    let back = dewi.call(chat).await;
    let answers = rani.call(chat).await;
    assert_eq!(answers.call.id, back.call.id);
    assert_eq!(answers.call.state, CallState::Running);
}

/// Everyone does everything at the same moment. No request breaks, and nobody
/// misses an event.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_storm_leaves_every_copy_right(pool: PgPool) {
    let _turn = turn().await;
    let mut world = world(pool).await;
    let mut people = [world.rani.clone(), world.dewi.clone(), world.budi.clone()];
    let team = people[0]
        .make_channel("tim", false, &[people[1].id, people[2].id])
        .await;
    let places = [team, people[0].start(&[people[1].id]).await];
    let mut copies = Vec::new();
    for person in &people {
        let copy = person.full_copy().await;
        let live = person.follow(&copy).await;
        copies.push((copy, live));
    }
    let mut dice = Dice(7);
    let mut calls: Vec<MessageId> = Vec::new();
    let mut passes: Vec<(usize, CallPass)> = Vec::new();
    for _ in 0..8 {
        let mut doing = Vec::new();
        for _ in 0..14 {
            let who = dice.roll(3);
            let person = people[who].clone();
            let place: ConversationId = dice.pick(&places).unwrap();
            let call = dice.pick(&calls);
            let pass = (!passes.is_empty()).then(|| passes[dice.roll(passes.len())].clone());
            let what = dice.roll(6);
            let pool = world.pool.clone();
            doing.push(tokio::spawn(async move {
                let sat = match (what, call, pass) {
                    (1, Some(call), _) => person.try_join(call).await,
                    (2, _, Some((whose, pass))) if whose == who => {
                        assert_eq!(person.leave(pass.call.id, pass.seat).await, 200);
                        Err(0)
                    }
                    (3, Some(call), _) => {
                        assert_ne!(person.decline(call).await, 503);
                        Err(0)
                    }
                    (4, ..) => {
                        let command = if who == 1 {
                            removes(team, person.id)
                        } else {
                            adds(team, person.id)
                        };
                        person.try_to(command).await;
                        Err(0)
                    }
                    (5, ..) => {
                        let late = OffsetDateTime::now_utc() + time::Duration::seconds(31);
                        run_due(&pool, late).await.unwrap();
                        Err(0)
                    }
                    _ => person.try_call(place).await,
                };
                assert_ne!(sat, Err(503));
                sat.ok().map(|it| (who, it))
            }));
        }
        for one in doing {
            if let Some((who, CallAnswer::In(pass))) = one.await.unwrap() {
                calls.push(pass.call.id);
                passes.push((who, pass));
            }
        }
        for (person, (copy, live)) in people.iter().zip(&mut copies) {
            let seq = person.snapshot().await.seq;
            copy.follow_to(live, seq).await;
            copy.calls_agree();
            copy.must_match(person).await;
        }
        world.restart().await;
        for (person, (copy, live)) in people.iter_mut().zip(&mut copies) {
            person.move_to(world.address);
            *live = person.follow(copy).await;
        }
    }
    assert!(passes.len() > 20, "a real storm: {}", passes.len());
    // Nobody ever connected, so nothing is left after half a minute.
    world
        .run("UPDATE call_people SET first_at = first_at - interval '31 s', came_at = came_at - interval '31 s'
            WHERE left_at IS NULL")
        .await;
    until("all is over", SWEEP, async || world.number(LIVE).await == 0).await;
}
