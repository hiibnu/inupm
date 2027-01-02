//! Calls: who may be in one, how each of them ends, and that nobody is at LiveKit
//! who has no seat here. Sections 71 to 79 of `docs/ARCHITECTURE.md`. Against a
//! real LiveKit, see `common/calls.rs`.
#![cfg(debug_assertions)]

mod common;

use std::time::Duration;

use common::{calls::*, *};
use inupm_protocol::{
    Access, Call, CallAnswer, CallPass, CallState, ChannelField, Command, ConversationId,
    InboxReason, InboxSource, Load, MessageId, Position, limits, sign_in::SIGN_OUT,
};
use inupm_server::{MIGRATOR, run_due};
use reqwest::Method;
use serde_json::json;
use sqlx::PgPool;
use time::OffsetDateTime;

/// The call as this person sees its line.
async fn told(person: &Person, call: MessageId) -> Call {
    let copy = person.full_copy().await;
    copy.calls_agree();
    copy.told_call(call).expect("the line is there").clone()
}

async fn state(person: &Person, call: MessageId) -> CallState {
    told(person, call).await.state
}

/// Waits until a call has ended like this.
async fn ends(person: &Person, call: MessageId, state: CallState) {
    let is_so = async || self::state(person, call).await == state;
    until("it ends", SWEEP, is_so).await;
}

const LIVE: &str = "SELECT count(*) FROM calls WHERE ended_at IS NULL";
const OPEN: &str = "SELECT count(*) FROM call_people WHERE left_at IS NULL";

/// Everything about every seat happened half a minute earlier than it did.
async fn half_a_minute_passes(world: &World) {
    world
        .run(
            "UPDATE call_people SET first_at = first_at - interval '31 s',
                came_at = came_at - interval '31 s', heard_at = heard_at - interval '31 s',
                missing_at = missing_at - interval '31 s', left_at = left_at - interval '31 s'",
        )
        .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_channel_talks_and_its_line_tells_so(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let keuangan = rani.channel("keuangan").await;
    let mut hears = budi.full_copy().await;
    let mut live = budi.follow(&hears).await;

    let first = rani.call(keuangan).await;
    let call = first.call.id;
    assert_eq!(first.call.state, CallState::Running);
    assert_eq!(first.call.people, [rani.id]);
    let expected = json!({
        "roomJoin": true, "room": room(&first), "canSubscribe": true, "canPublish": true,
        "canPublishSources": ["microphone", "camera", "screen_share"],
        "canPublishData": true, "canUpdateOwnMetadata": true,
    });
    let claims = claims(&first.token);
    assert_eq!(claims["video"], expected);
    assert_eq!(claims["sub"], first.seat.to_string());
    assert_eq!(claims.as_object().unwrap().len(), 5);
    assert_eq!(first.url, url().replacen("http", "ws", 1));

    // Whoever does not see the place learns nothing, also not that it is one.
    let nowhere = message_id();
    for stranger in [budi, sari] {
        assert_eq!(stranger.try_call(keuangan).await, Err(404));
        assert_eq!(stranger.try_join(call).await, Err(404));
        assert_eq!(stranger.try_join(nowhere).await, Err(404));
        assert_eq!(stranger.decline(call).await, 404);
        assert_eq!(stranger.decline(nowhere).await, 404);
        assert_eq!(stranger.leave(call, first.seat).await, 404);
    }

    // Calling where a call lives is joining it.
    let second = dewi.call(keuangan).await;
    assert_eq!((second.call.id, room(&second)), (call, room(&first)));
    assert_eq!(second.call.people, [rani.id, dewi.id]);
    let line = told(dewi, call).await;
    assert_eq!(line, second.call);

    // Its thread is the chat of the call, and its only one.
    let reply = dewi.reply(keuangan, call).await;
    let mut copy = rani.full_copy().await;
    let mut follows = rani.follow(&copy).await;
    let lane = thread(keuangan, call);
    copy.load(&mut follows, Load::Latest { lane }).await;
    assert!(copy.message(reply).is_some());
    assert_eq!(
        copy.message(call).unwrap().replies.as_ref().unwrap().count,
        1
    );
    for refuses in [
        reacts(call, "👍", true),
        Command::PinMessage { message: call },
        Command::DeleteMessage { message: call },
        Command::SendMessage(passes_on(keuangan, call)),
    ] {
        assert_eq!(rani.try_to(refuses).await, refused(UNAVAILABLE));
    }

    // Whoever began it can go, and the others talk on.
    assert_eq!(rani.leave(call, first.seat).await, 200);
    assert_eq!(told(dewi, call).await.people, [dewi.id]);
    assert_eq!(dewi.leave(call, second.seat).await, 200);
    let line = told(dewi, call).await;
    assert_eq!((line.state, line.people), (CallState::Talked, vec![]));
    assert_eq!(line.guests, [rani.id, dewi.id]);
    assert_eq!(dewi.try_join(call).await, Err(404), "it is over");
    assert_eq!(
        dewi.leave(call, second.seat).await,
        200,
        "twice does no harm"
    );
    until("the room goes", SWEEP, async || {
        !is_room(&room(&first)).await
    })
    .await;

    // One that nobody came to leaves nothing, unless something was said there.
    let alone = rani.call(keuangan).await;
    assert_ne!(alone.call.id, call);
    assert_eq!(rani.leave(alone.call.id, alone.seat).await, 200);
    assert!(rani.full_copy().await.message(alone.call.id).is_none());
    let alone = rani.call(keuangan).await;
    rani.reply(keuangan, alone.call.id).await;
    rani.leave(alone.call.id, alone.seat).await;
    assert_eq!(state(rani, alone.call.id).await, CallState::Talked);
    copy.follow_to(&mut follows, rani.snapshot().await.seq)
        .await;
    copy.calls_agree();
    copy.must_match(rani).await;

    let umum = budi.channel("umum").await;
    let seq = budi.say_seq(umum).await;
    hears.follow_to(&mut live, seq).await;
    assert!(!live.heard.contains("\"call\""), "Budi hears of none of it");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_call_between_two_rings(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let chat = rani.start(&[dewi.id]).await;
    let soon = || OffsetDateTime::now_utc() + time::Duration::seconds(29);
    let late = || OffsetDateTime::now_utc() + time::Duration::seconds(31);

    // Answered, and over as soon as one of them goes.
    let calls = rani.call(chat).await;
    assert_eq!(calls.call.state, CallState::Ringing);
    let mut copy = dewi.full_copy().await;
    assert_eq!(
        copy.live_call(calls.call.id).unwrap().state,
        CallState::Ringing
    );
    let mut live = dewi.follow(&copy).await;
    assert_eq!(rani.decline(calls.call.id).await, 200, "it is their own");
    let answers = dewi.join(calls.call.id).await;
    assert_eq!(answers.call.state, CallState::Running);
    assert_eq!(answers.call.people, [rani.id, dewi.id]);
    assert_eq!(dewi.decline(calls.call.id).await, 200, "too late");
    run_due(&world.pool, late()).await.unwrap();
    assert_eq!(state(rani, calls.call.id).await, CallState::Running);
    rani.leave(calls.call.id, calls.seat).await;
    assert_eq!(state(dewi, calls.call.id).await, CallState::Talked);
    assert_eq!(world.number(OPEN).await, 0);

    // Declined.
    let calls = rani.call(chat).await;
    assert_eq!(dewi.decline(calls.call.id).await, 200);
    assert_eq!(state(rani, calls.call.id).await, CallState::Declined);
    assert_eq!(dewi.try_join(calls.call.id).await, Err(404));

    // Given up, which stays to be read, also without anyone who came.
    let calls = rani.call(chat).await;
    rani.leave(calls.call.id, calls.seat).await;
    assert_eq!(state(dewi, calls.call.id).await, CallState::Unanswered);

    // Not answered in time.
    let calls = rani.call(chat).await;
    run_due(&world.pool, soon()).await.unwrap();
    assert_eq!(state(dewi, calls.call.id).await, CallState::Ringing);
    run_due(&world.pool, late()).await.unwrap();
    assert_eq!(state(dewi, calls.call.id).await, CallState::Unanswered);
    assert_eq!(dewi.try_join(calls.call.id).await, Err(404));
    until("the caller goes", SWEEP, async || {
        !is_room(&room(&calls)).await
    })
    .await;

    // Whoever is called in return answers.
    let calls = rani.call(chat).await;
    let answers = dewi.call(chat).await;
    assert_eq!(answers.call.id, calls.call.id);
    assert_eq!(answers.call.state, CallState::Running);
    let seq = dewi.snapshot().await.seq;
    copy.follow_to(&mut live, seq).await;
    copy.calls_agree();
    copy.must_match(dewi).await;
}

/// Only a call that nobody answered is news, and only to whoever was called.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_missed_call_waits_in_the_inbox(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let chat = rani.start(&[dewi.id]).await;
    let mut copy = dewi.full_copy().await;
    let mut live = dewi.follow(&copy).await;

    // Answered, then declined.
    let calls = rani.call(chat).await;
    dewi.join(calls.call.id).await;
    rani.leave(calls.call.id, calls.seat).await;
    let calls = rani.call(chat).await;
    assert_eq!(dewi.decline(calls.call.id).await, 200);
    copy.follow_to(&mut live, dewi.snapshot().await.seq).await;
    assert_eq!(copy.items().count(), 0);

    // Given up, then not answered in time.
    let given_up = rani.call(chat).await;
    rani.leave(given_up.call.id, given_up.seat).await;
    let in_vain = rani.call(chat).await;
    let late = OffsetDateTime::now_utc() + time::Duration::seconds(31);
    run_due(&world.pool, late).await.unwrap();
    copy.follow_to(&mut live, dewi.snapshot().await.seq).await;
    let mut missed: Vec<_> = copy.items().collect();
    missed.sort_by_key(|it| it.raised);
    let wanted = [given_up.call.id, in_vain.call.id].map(|message| InboxSource::Message {
        conversation: chat,
        message,
        thread: None,
    });
    assert_eq!(
        missed.iter().map(|it| it.source).collect::<Vec<_>>(),
        wanted
    );
    for it in missed {
        assert_eq!((it.reason, it.from), (InboxReason::MissedCall, rani.id));
        assert!(!it.is_read);
    }
    assert_eq!(
        (copy.counts().all.unread, copy.counts().mentions.unread),
        (2, 0)
    );
    let count = "SELECT count(*) FROM inbox_items";
    assert_eq!(world.number(count).await, 2, "none for the caller");

    // Whoever reads the conversation has read it.
    let seen = Position(u64::MAX);
    dewi.act(Command::MarkRead {
        conversation: chat,
        seen,
    })
    .await;
    copy.follow_to(&mut live, dewi.snapshot().await.seq).await;
    assert!(copy.items().all(|it| it.is_read));
    assert_eq!(copy.counts().all.unread, 0);
    copy.must_match(dewi).await;
}

/// What the lock decides, in both orders.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_happens_at_once_ends_well(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let chat = rani.start(&[dewi.id]).await;

    for _ in 0..3 {
        let held = world.hold().await;
        let calls = [rani, dewi].map(|it| {
            let person = it.clone();
            tokio::spawn(async move { person.call(chat).await })
        });
        world.wait_for_blocked(2).await;
        held.rollback().await.unwrap();
        let [one, other] = calls;
        let (one, other) = (one.await.unwrap(), other.await.unwrap());
        assert_eq!(one.call.id, other.call.id, "they get one call");
        assert_eq!(room(&one), room(&other));
        assert_eq!(state(rani, one.call.id).await, CallState::Running);
        rani.leave(one.call.id, one.seat).await;
    }

    for is_job_first in [true, false] {
        let calls = rani.call(chat).await.call.id;
        let held = world.hold().await;
        let pool = world.pool.clone();
        let late = OffsetDateTime::now_utc() + time::Duration::seconds(31);
        let job = async move { run_due(&pool, late).await.unwrap() };
        let person = dewi.clone();
        let answer = async move { person.try_join(calls).await };
        let (job, answer) = if is_job_first {
            let job = tokio::spawn(job);
            world.wait_for_blocked(1).await;
            (job, tokio::spawn(answer))
        } else {
            let answer = tokio::spawn(answer);
            world.wait_for_blocked(1).await;
            (tokio::spawn(job), answer)
        };
        world.wait_for_blocked(2).await;
        held.rollback().await.unwrap();
        job.await.unwrap();
        let answer = answer.await.unwrap();
        if is_job_first {
            assert_eq!(answer, Err(404));
            assert_eq!(state(rani, calls).await, CallState::Unanswered);
        } else {
            let Ok(CallAnswer::In(pass)) = answer else {
                panic!("not in");
            };
            assert_eq!(state(rani, calls).await, CallState::Running);
            dewi.leave(calls, pass.seat).await;
        }
    }

    // One device answers while another one declines.
    for is_answer_first in [true, false] {
        let calls = rani.call(chat).await.call.id;
        let held = world.hold().await;
        let (one, other) = (dewi.clone(), dewi.another_device(&world, 1).await);
        let answer = async move { one.try_join(calls).await.is_ok() };
        let decline = async move { other.decline(calls).await == 200 };
        let (first, second) = if is_answer_first {
            let first = tokio::spawn(answer);
            world.wait_for_blocked(1).await;
            (first, tokio::spawn(decline))
        } else {
            let first = tokio::spawn(decline);
            world.wait_for_blocked(1).await;
            (first, tokio::spawn(answer))
        };
        world.wait_for_blocked(2).await;
        held.rollback().await.unwrap();
        assert!(first.await.unwrap());
        assert_eq!(second.await.unwrap(), is_answer_first);
        let expected = if is_answer_first {
            CallState::Running
        } else {
            CallState::Declined
        };
        assert_eq!(state(rani, calls).await, expected);
        if is_answer_first {
            let seat = dewi.join(calls).await.seat;
            dewi.leave(calls, seat).await;
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_person_is_in_one_call_with_one_device(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let chat = rani.start(&[dewi.id]).await;

    let first = dewi.call(umum).await;
    let budis = budi.join(first.call.id).await;
    let laptop = Caller::connect(&first.token).await.unwrap();
    let is_there = async |pass: &CallPass| {
        let seat = pass.seat.to_string();
        people(&room(pass)).await.contains(&seat)
    };
    until("she is there", SWEEP, async || is_there(&first).await).await;

    // The same call with another device ends the first one at LiveKit.
    let phone = dewi.another_device(&world, 2).await;
    let second = phone.join(first.call.id).await;
    assert_ne!(second.seat, first.seat);
    assert_eq!(second.call.people, [budi.id, dewi.id]);
    until("the laptop goes", SWEEP, async || !is_there(&first).await).await;
    assert_eq!(dewi.leave(first.call.id, first.seat).await, 200);
    let line = told(rani, first.call.id).await;
    assert_eq!(line.people, [budi.id, dewi.id], "a late one does nothing");

    // Another call ends her part in this one.
    let calls = phone.call(chat).await;
    assert_eq!(told(rani, first.call.id).await.people, [budi.id]);
    let ringing = told(rani, calls.call.id).await;
    assert_eq!(
        (ringing.state, ringing.people),
        (CallState::Ringing, vec![dewi.id])
    );
    // Her own device takes over what still rings.
    let again = dewi.call(chat).await;
    assert_eq!(again.call.id, calls.call.id);
    assert_eq!(again.call.state, CallState::Ringing);
    // Answering gets the other one up as well, and going back ends it for both.
    let answers = rani.join(calls.call.id).await;
    assert_eq!(answers.call.state, CallState::Running);
    rani.join(first.call.id).await;
    assert_eq!(state(rani, calls.call.id).await, CallState::Talked);
    assert_eq!(world.number(OPEN).await, 2);
    // Nobody ends the stay of someone else.
    assert_eq!(rani.leave(first.call.id, budis.seat).await, 404);
    drop(laptop);
}

/// Each row of section 75.
#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_loses_the_place_loses_the_call(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let team = rani.make_channel("tim", true, &[dewi.id, budi.id]).await;
    let mut copy = rani.full_copy().await;
    let mut live = rani.follow(&copy).await;
    let rest = async |call: MessageId| told(rani, call).await.people;

    // Taken out while connected. The token that LiveKit made newer is worth
    // nothing either.
    let first = rani.call(team).await;
    let call = first.call.id;
    let room = room(&first);
    let pass = dewi.join(call).await;
    let at_livekit = Caller::connect(&pass.token).await.unwrap();
    let newer = at_livekit.newer_token().await;
    assert_ne!(newer, pass.token);
    let is_there = async || people(&room).await.contains(&pass.seat.to_string());
    until("she is there", SWEEP, is_there).await;
    rani.act(removes(team, dewi.id)).await;
    assert_eq!(rest(call).await, [rani.id]);
    assert_eq!(dewi.try_join(call).await, Err(404));
    until("she is gone", SWEEP, async || !is_there().await).await;
    for (token, is_told) in [(&pass.token, true), (&newer, true), (&newer, false)] {
        let again = Caller::connect(token).await.expect("LiveKit lets her");
        until("she is there again", SWEEP, is_there).await;
        if is_told {
            nudge(rani, &room).await;
            let at_once = Duration::from_secs(2);
            until("she is out", at_once, async || !is_there().await).await;
        } else {
            until("the sweep finds her", SWEEP, async || !is_there().await).await;
        }
        drop(again);
    }

    // Left.
    budi.join(call).await;
    budi.act(removes(team, budi.id)).await;
    assert_eq!(rest(call).await, [rani.id]);
    // Signed out, which needs no sweep, and a session that ran out, which does.
    rani.act(adds(team, budi.id)).await;
    for signs_out in [true, false] {
        let phone = budi.another_device(&world, 3).await;
        phone.join(call).await;
        assert_eq!(rest(call).await, [rani.id, budi.id]);
        let at_most = if signs_out {
            let done = phone.request(Method::POST, SIGN_OUT).send().await.unwrap();
            assert_eq!(done.status(), 200);
            Duration::from_secs(3)
        } else {
            world
                .run(
                    "UPDATE sessions SET created_at = now() - interval '2 days',
                        expires_at = now() - interval '1 s'
                    WHERE id = (SELECT max(id) FROM sessions)",
                )
                .await;
            SWEEP
        };
        until("his seat ends", at_most, async || {
            rest(call).await == [rani.id]
        })
        .await;
    }
    // Deactivated, in a channel and between two.
    budi.join(call).await;
    let chat = dewi.start(&[budi.id]).await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    assert_eq!(rest(call).await, [rani.id]);
    rani.act(Command::RestoreMember { member: budi.id }).await;
    let rings = dewi.call(chat).await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    assert_eq!(state(dewi, rings.call.id).await, CallState::Unanswered);
    assert_eq!(dewi.try_call(chat).await, Err(404));
    // Someone who becomes a guest and does not see it any more.
    let umum = dewi.channel("umum").await;
    let open = dewi.call(umum).await.call.id;
    rani.act(removes(umum, dewi.id)).await;
    let access = Command::SetAccess {
        member: dewi.id,
        to: Access::Guest,
        only_if: None,
    };
    rani.act(access).await;
    assert_eq!(dewi.try_join(open).await, Err(404));
    // Archived: over for everyone, also for whoever did it.
    rani.act(sets_channel(
        team,
        ChannelField::Archived { is_archived: true },
    ))
    .await;
    assert_eq!(world.number(OPEN).await, 0);
    assert_eq!(state(rani, call).await, CallState::Talked);
    assert_eq!(rani.try_call(team).await, Err(404));
    until("the room goes", SWEEP, async || !is_room(&room).await).await;

    let seq = rani.snapshot().await.seq;
    copy.follow_to(&mut live, seq).await;
    copy.calls_agree();
    copy.must_match(rani).await;
}

/// The first two rows of the crashes in section 76, and that nothing in a
/// webhook is believed.
#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_is_not_at_livekit_loses_the_seat(pool: PgPool) {
    let _turn = turn().await;
    let mut world = world(pool).await;
    let umum = world.rani.channel("umum").await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());

    // Never came: the sweep alone ends it.
    let pass = rani.call(umum).await;
    let call = pass.call.id;
    let dewis = dewi.join(call).await;
    let at_livekit = Caller::connect(&dewis.token).await.unwrap();
    let is_heard = "SELECT count(*) FROM call_people WHERE heard_at IS NOT NULL";
    until("the sweep hears her", SWEEP, async || {
        world.number(is_heard).await == 1
    })
    .await;
    half_a_minute_passes(&world).await;
    until("he never came", SWEEP, async || {
        told(&dewi, call).await.people == [dewi.id]
    })
    .await;

    // A webhook that LiveKit did not sign, or signed for something else.
    drop(at_livekit);
    let gone = async || people(&room(&pass)).await.is_empty();
    until("LiveKit notices", Duration::from_mins(1), gone).await;
    let about = |room: &str| json!({ "event": "participant_left", "room": { "name": room } });
    let good = about(&room(&pass));
    let forged = SECRET.replace('6', "7");
    assert_eq!(hook(&rani, &forged, &good, &good, 0).await, 404);
    assert_eq!(hook(&rani, SECRET, &about("inupm-x"), &good, 0).await, 404);
    assert_eq!(hook(&rani, SECRET, &good, &good, -900).await, 404);
    // Those that say nothing about people here are heard and forgotten.
    for other in [
        json!({}),
        about("other"),
        about("inupm-x"),
        json!({ "event": "x", "room": {} }),
    ] {
        assert_eq!(hook(&rani, SECRET, &other, &other, 0).await, 200);
    }
    // Was there: half a minute to come back, however often it is told.
    let is_missing = "SELECT count(*) FROM call_people WHERE missing_at IS NOT NULL";
    until("she is missing", SWEEP, async || {
        world.number(is_missing).await == 1
    })
    .await;
    for _ in 0..3 {
        nudge(&rani, &room(&pass)).await;
    }
    assert_eq!(state(&dewi, call).await, CallState::Running);
    let back = Caller::connect(&dewis.token).await.unwrap();
    let is_back = async || world.number(is_missing).await == 0;
    until("she is back", SWEEP, is_back).await;

    // This server stops, and nobody notices. What it missed is made up for.
    let before = told(&dewi, call).await;
    world.restart().await;
    let dewi = world.dewi.clone();
    assert_eq!(told(&dewi, call).await, before);
    assert_eq!(people(&room(&pass)).await, [dewis.seat.to_string()]);
    world.stop().await;
    twirp(
        "CreateRoom",
        json!({ "name": "inupm-00000000000000000000000000000000" }),
    )
    .await;
    drop(back);
    until("LiveKit notices", Duration::from_mins(1), gone).await;
    world.server_again().await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    until("she is missing", SWEEP, async || {
        world.number(is_missing).await == 1
    })
    .await;
    half_a_minute_passes(&world).await;
    ends(&dewi, call, CallState::Talked).await;
    until("no room is left", SWEEP, async || {
        twirp("ListRooms", json!({})).await["rooms"]
            .as_array()
            .unwrap()
            .is_empty()
    })
    .await;

    // Nothing goes on for ever.
    let chat = rani.start(&[dewi.id]).await;
    let calls = rani.call(chat).await;
    dewi.join(calls.call.id).await;
    world
        .run(
            "UPDATE calls SET begun_at = begun_at - interval '12 hours'
            WHERE ended_at IS NULL",
        )
        .await;
    ends(&dewi, calls.call.id, CallState::Talked).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn without_livekit_nobody_calls(pool: PgPool) {
    let _turn = turn().await;
    let mut world = world(pool).await;
    let umum = world.rani.channel("umum").await;
    let chat = world.rani.start(&[world.dewi.id]).await;
    let pass = world.rani.call(umum).await;
    world.dewi.join(pass.call.id).await;
    let offered = |snapshot: inupm_protocol::Snapshot| {
        let names = serde_json::to_string(&snapshot.capabilities).unwrap();
        names.contains("live_calls")
    };
    assert!(offered(world.rani.snapshot().await));

    // It does not answer: nothing is left behind, not even of a call to someone.
    let budi = world.budi.start(&[world.dewi.id]).await;
    world.change("INUPM_LIVEKIT_URL", "http://127.0.0.1:9");
    world.restart().await;
    assert_eq!(world.budi.try_call(budi).await, Err(503));
    assert_eq!(world.number(LIVE).await, 1, "that of the others goes on");
    let left = "SELECT count(*) FROM messages WHERE line ->> 'line' = 'call'";
    assert_eq!(world.number(left).await, 1);
    // For half a minute, because nobody hears anybody.
    half_a_minute_passes(&world).await;
    ends(&world.dewi, pass.call.id, CallState::Talked).await;

    // It is not configured any more.
    let insert = "UPDATE calls SET ended_at = NULL, state = 'running'";
    let open = "UPDATE call_people SET left_at = NULL";
    let mut tx = world.pool.begin().await.unwrap();
    for sql in [insert, open] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    for name in ["URL", "PUBLIC_URL", "KEY", "SECRET"] {
        world.change(&format!("INUPM_LIVEKIT_{name}"), "");
    }
    world.restart().await;
    let is_over = async || world.number(LIVE).await == 0;
    until("the first sweep ends it", SWEEP, is_over).await;
    let rani = &world.rani;
    assert!(!offered(rani.snapshot().await));
    assert_eq!(rani.try_call(chat).await, Err(404));
    assert_eq!(rani.try_join(pass.call.id).await, Err(404));
    assert_eq!(rani.leave(pass.call.id, pass.seat).await, 404);
    assert_eq!(rani.decline(pass.call.id).await, 404);
    let event = json!({});
    assert_eq!(hook(rani, SECRET, &event, &event, 0).await, 404);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_call_and_a_person_have_limits(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let pass = rani.call(umum).await;
    // Until there are 24 with Rani.
    let crowd = "
        WITH accounts AS (
            INSERT INTO accounts (name) SELECT 'x' FROM generate_series(2, 24) RETURNING id
        ), people AS (
            INSERT INTO members (workspace_id, account_id, name)
            SELECT $1, id, 'x' FROM accounts RETURNING id
        )
        SELECT array_agg(id) FROM people
    ";
    let query = sqlx::query_scalar::<_, Vec<i64>>(crowd).bind(i64::from(rani.workspace));
    let crowd = query.fetch_one(&world.pool).await.unwrap();
    assert_eq!(crowd.len() + 2, limits::CALL_PEOPLE);
    let sit = "
        INSERT INTO call_people (workspace_id, call_id, member_id, stay, session_id, first_at,
            came_at)
        SELECT $1, $2, member, member, (SELECT max(id) FROM sessions), now(), now()
        FROM unnest($3::bigint[]) AS member
    ";
    let query = sqlx::query(sit).bind(i64::from(rani.workspace));
    let query = query.bind(i64::from(pass.call.id)).bind(crowd);
    query.execute(&world.pool).await.unwrap();
    let last = dewi.join(pass.call.id).await;
    assert_eq!(last.call.people.len(), limits::CALL_PEOPLE);
    assert_eq!(
        world.budi.try_join(pass.call.id).await,
        Ok(CallAnswer::Full)
    );
    assert_eq!(world.budi.try_call(umum).await, Ok(CallAnswer::Full));
    // The own seat is not counted, because it ends.
    let mut seat = dewi.join(pass.call.id).await.seat;
    for _ in 2..10 {
        seat = dewi.join(pass.call.id).await.seat;
    }
    assert_eq!(dewi.try_join(pass.call.id).await, Err(429));
    assert_eq!(dewi.leave(pass.call.id, seat).await, 200);
}

/// Whatever people do, a copy that follows is the same as a new one, record and
/// line agree, and nothing secret is in a log.
#[sqlx::test(migrator = "MIGRATOR")]
async fn any_walk_leaves_every_copy_right(pool: PgPool) {
    let _turn = turn().await;
    logs::listen();
    let mut world = world(pool).await;
    let mut people = [world.rani.clone(), world.dewi.clone(), world.budi.clone()];
    let [rani, dewi, budi] = &people;
    let team = rani.make_channel("tim", false, &[dewi.id, budi.id]).await;
    let secret = rani.channel("keuangan").await;
    let places = [
        team,
        secret,
        rani.start(&[dewi.id]).await,
        dewi.start(&[budi.id]).await,
    ];
    let mut copies = Vec::new();
    for person in &people {
        let copy = person.full_copy().await;
        let live = person.follow(&copy).await;
        copies.push((copy, live));
    }
    let mut dice = Dice(13);
    let mut calls: Vec<MessageId> = Vec::new();
    let mut passes: Vec<(usize, CallPass)> = Vec::new();
    let mut heard = String::new();
    for step in 0..240 {
        let who = dice.roll(3);
        let person = &people[who];
        match dice.roll(12) {
            0..3 => {
                let place: ConversationId = dice.pick(&places).unwrap();
                if let Ok(CallAnswer::In(pass)) = person.try_call(place).await {
                    calls.push(pass.call.id);
                    passes.push((who, pass));
                }
            }
            3..6 => {
                if let Some(call) = dice.pick(&calls)
                    && let Ok(CallAnswer::In(pass)) = person.try_join(call).await
                {
                    passes.push((who, pass));
                }
            }
            6 | 7 if !passes.is_empty() => {
                let (whose, pass) = &passes[dice.roll(passes.len())];
                assert_eq!(people[*whose].leave(pass.call.id, pass.seat).await, 200);
            }
            8 => {
                if let Some(call) = dice.pick(&calls) {
                    person.decline(call).await;
                }
            }
            9 => {
                let command = if dice.roll(2) == 0 {
                    adds(team, person.id)
                } else {
                    removes(team, person.id)
                };
                person.try_to(command).await;
            }
            10 => {
                if let Some(call) = dice.pick(&calls) {
                    let reply = replies(message_id(), dice.pick(&places).unwrap(), call);
                    person.try_to(Command::SendMessage(reply)).await;
                }
            }
            _ => {
                let late = OffsetDateTime::now_utc() + time::Duration::seconds(31);
                run_due(&world.pool, late).await.unwrap();
            }
        }
        if step % 40 < 39 {
            continue;
        }
        for (person, (copy, live)) in people.iter().zip(&mut copies) {
            let seq = person.snapshot().await.seq;
            copy.follow_to(live, seq).await;
            copy.calls_agree();
            copy.must_match(person).await;
            heard += &live.heard;
        }
        // With it everyone may call again: how often is not what this is about.
        world.restart().await;
        for (person, (copy, live)) in people.iter_mut().zip(&mut copies) {
            person.move_to(world.address);
            *live = person.follow(copy).await;
        }
    }
    assert!(passes.len() > 30, "it was a real walk: {}", passes.len());
    let log = logs::all();
    let tokens = passes.iter().map(|(_, it)| it.token.as_str());
    for hidden in tokens.chain([SECRET]) {
        assert!(!log.contains(hidden) && !heard.contains(hidden));
    }
    for (_, pass) in &passes {
        assert!(!log.contains(&room(pass)) && !heard.contains(&room(pass)));
    }
}
