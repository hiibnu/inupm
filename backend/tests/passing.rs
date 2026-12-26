//! Who writes and who is there: told to nobody else, and gone without a trace.
#![cfg(debug_assertions)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use inupm_protocol::{
    ChannelField, ClientFrame, Command, Lane, MemberId, Posting, Seq, ServerFrame,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;
use tokio::time::sleep;

/// Everyone who was heard writing up to now, once everything that has a number
/// is there as well.
async fn heard(copy: &mut Copy, live: &mut Live, last: Seq) -> Vec<(Lane, MemberId)> {
    copy.follow_to(live, last).await;
    let heard = live.passing.drain(..).filter_map(|it| match it {
        ServerFrame::Typing { lane, member } => Some((lane, member)),
        _ => None,
    });
    heard.collect()
}

/// The next word about who is there.
async fn presence(live: &mut Live) -> (bool, Vec<MemberId>, Vec<MemberId>) {
    loop {
        if let Some(ServerFrame::Presence {
            is_whole,
            came,
            left,
        }) = live.frame().await
        {
            return (is_whole, came, left);
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_those_in_the_place_hear_who_writes(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let direct = rani.start(&[dewi.id]).await;
    // Open, and Budi only looks at it.
    let open = rani.make_channel("terbuka", false, &[dewi.id]).await;
    let root = rani.say(umum, "Halo").await;
    let mut ears = Vec::new();
    for person in [dewi, budi, rani] {
        let copy = person.copy().await;
        let live = person.follow(&copy).await;
        ears.push((copy, live));
    }
    let foreign = world.sari.copy().await;
    let mut other = world.sari.follow(&foreign).await;
    assert!(matches!(
        other.frame().await,
        Some(ServerFrame::Presence { .. })
    ));

    // Each from its own connection, because each may say so only now and then.
    let writer = rani.copy().await;
    let mut mouths = Vec::new();
    let lanes = [
        timeline(umum),
        thread(umum, root),
        timeline(keuangan),
        timeline(direct),
        timeline(open),
        // Not there, or not where it says.
        timeline(conversation_id()),
        thread(keuangan, root),
        thread(umum, message_id()),
    ];
    for lane in lanes {
        let mut live = rani.follow(&writer).await;
        // The second one comes too soon.
        for _ in 0..2 {
            live.say(&ClientFrame::Typing { lane });
        }
        mouths.push(live);
    }
    sleep(Duration::from_millis(500)).await;
    let last = rani.act(says(message_id(), umum, "Selesai")).await;
    let mut all = Vec::new();
    for (copy, live) in &mut ears {
        let mut heard = heard(copy, live, last).await;
        heard.sort_unstable();
        assert!(heard.iter().all(|(_, member)| *member == rani.id));
        let lanes: Vec<_> = heard.into_iter().map(|(lane, _)| lane).collect();
        all.push(lanes);
    }
    let mut expected = lanes[..5].to_vec();
    expected.sort_unstable();
    assert_eq!(all[0], expected, "Dewi is in all of them");
    let mut expected = lanes[..2].to_vec();
    expected.sort_unstable();
    assert_eq!(all[1], expected, "Budi is in one");
    assert_eq!(all[2], [], "nobody hears of themselves");

    // Someone who may only answer is not heard in the place itself, and nobody
    // is in a closed one, or without being in it.
    let managers = ChannelField::Posting {
        value: Posting::Managers,
    };
    rani.act(sets_channel(umum, managers)).await;
    let archived = ChannelField::Archived { is_archived: true };
    rani.act(sets_channel(keuangan, archived)).await;
    let mut mouths = Vec::new();
    for (person, lane) in [
        (budi, timeline(umum)),
        (budi, thread(umum, root)),
        (budi, timeline(open)),
        (budi, timeline(keuangan)),
        (rani, timeline(keuangan)),
    ] {
        let mut live = person.follow(&person.copy().await).await;
        live.say(&ClientFrame::Typing { lane });
        mouths.push(live);
    }
    sleep(Duration::from_millis(500)).await;
    let last = rani.act(says(message_id(), umum, "Selesai")).await;
    let (copy, live) = &mut ears[0];
    let heard = heard(copy, live, last).await;
    assert_eq!(heard, [(thread(umum, root), budi.id)]);
    world
        .sari
        .say(world.sari.channel("umum").await, "Sepi")
        .await;
    let next = other.numbered().await;
    assert!(matches!(next, Some(ServerFrame::Delivery(_))), "{next:?}");
    for word in &other.passing {
        // In another company one hears only of oneself.
        let ServerFrame::Presence { came, left, .. } = word else {
            panic!("{word:?}");
        };
        assert!(left.is_empty() && *came == [world.sari.id]);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_is_out_hears_nobody_write(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let umum = rani.channel("umum").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let writer = rani.copy().await;
    let mut mouth = rani.follow(&writer).await;
    mouth.say(&ClientFrame::Typing {
        lane: timeline(umum),
    });
    let first = async {
        loop {
            if let Some(ServerFrame::Typing { member, .. }) = live.frame().await {
                return member;
            }
        }
    };
    assert_eq!(first.await, rani.id);
    // Who may hear it is in memory by now, and must not stay there.
    let last = rani.act(removes(umum, budi.id)).await;
    let mut mouth = rani.follow(&writer).await;
    mouth.say(&ClientFrame::Typing {
        lane: timeline(umum),
    });
    sleep(Duration::from_millis(300)).await;
    let later = rani.act(says(message_id(), umum, "Tanpa Budi")).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(heard(&mut copy, &mut live, later).await, []);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn someone_is_there_until_a_while_after_they_left(pool: PgPool) {
    logs::listen();
    let mut world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let copy = rani.copy().await;
    // Waits for her, and still comes after who is there.
    dewi.say(umum, "Halo").await;
    // Everything but what a snapshot never changes.
    let mut names: Vec<String> = sqlx::query_scalar(
        "SELECT tablename::text FROM pg_tables WHERE schemaname = 'public' ORDER BY tablename",
    )
    .fetch_all(&world.pool)
    .await
    .unwrap();
    names.retain(|it| it != "_sqlx_migrations");
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let tables = world.dump(&names).await;

    let mut live = rani.follow(&copy).await;
    // The first word after the hello, whatever else waits.
    let first = live.frame().await;
    let Some(ServerFrame::Presence { is_whole, came, .. }) = first else {
        panic!("{first:?}");
    };
    assert!(is_whole && came == [rani.id]);
    assert_eq!(presence(&mut live).await, (false, vec![rani.id], vec![]));

    let other = dewi.copy().await;
    let laptop = dewi.follow(&other).await;
    let mut phone = dewi.follow(&other).await;
    let (is_whole, mut came, _) = presence(&mut phone).await;
    came.sort_unstable();
    assert!(is_whole && came == [rani.id, dewi.id]);
    assert_eq!(presence(&mut live).await, (false, vec![dewi.id], vec![]));
    phone.say(&ClientFrame::Typing {
        lane: timeline(umum),
    });
    let typing = live.frame().await;
    assert!(matches!(typing, Some(ServerFrame::Typing { member, .. }) if member == dewi.id));

    // One device is enough. The last one that ends is heard of after a while,
    // and nobody has to do anything for it.
    drop(laptop);
    sleep(Duration::from_secs(2)).await;
    drop(phone);
    let ended = Instant::now();
    // A short break is none.
    sleep(Duration::from_secs(3)).await;
    let back = dewi.follow(&other).await;
    sleep(Duration::from_secs(1)).await;
    drop(back);
    let again = Instant::now();
    let word = tokio::time::timeout(Duration::from_secs(45), async {
        loop {
            // Longer than the usual patience, and nothing else comes.
            if let Some(frame) = live.frames.recv().await {
                return serde_json::from_str::<ServerFrame>(&frame).unwrap();
            }
        }
    });
    let word = word.await.unwrap();
    let ServerFrame::Presence { came, left, .. } = &word else {
        panic!("{word:?}");
    };
    assert!(came.is_empty() && left == &[dewi.id], "{word:?}");
    assert!(again.elapsed() >= Duration::from_secs(29));
    assert!(ended.elapsed() < Duration::from_secs(40));
    assert!(
        tables == world.dump(&names).await,
        "nothing is written down"
    );

    // Someone who does not work here any more is gone at once.
    let other = budi.copy().await;
    let gone = budi.follow(&other).await;
    assert_eq!(presence(&mut live).await, (false, vec![budi.id], vec![]));
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    let since = Instant::now();
    assert_eq!(presence(&mut live).await, (false, vec![], vec![budi.id]));
    assert!(since.elapsed() < Duration::from_secs(5));
    drop(gone);

    // A new server knows of nobody.
    world.restart().await;
    let copy = world.budi.workspace;
    assert_eq!(copy, world.rani.workspace);
    let mut live = world.rani.follow(&world.rani.copy().await).await;
    assert_eq!(
        presence(&mut live).await,
        (true, vec![world.rani.id], vec![])
    );
    let log = logs::all();
    let said = log.lines().filter(|it| it.contains("inupm_server"));
    let said: Vec<_> = said.collect();
    assert_ne!(said.len(), 0);
    for word in ["presence", "typing", "Dewi"] {
        assert!(!said.iter().any(|it| it.contains(word)), "{word}");
    }
}
