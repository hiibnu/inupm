//! Words that are not sent yet, on two devices of one person.
#![cfg(debug_assertions)]

mod common;

use std::collections::BTreeSet;

use common::{own::*, work::*, *};
use inupm_protocol::{Command, DraftPlace, MessageId, Outcome, Seq, Timestamp, limits};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn drops(place: DraftPlace, version: Seq) -> Command {
    Command::DropWords { place, version }
}

/// The text, and the others with a line between them.
async fn words(person: &Person, place: DraftPlace) -> Option<String> {
    let copy = person.copy().await;
    let draft = copy.draft(place)?;
    let others = draft.others.iter().map(|it| format!("|{}", it.text));
    Some(draft.text.clone() + &others.collect::<Vec<_>>().concat())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn no_word_is_lost_between_two_devices(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let place = in_chat(rani.channel("umum").await);
    let mut copy = rani.copy().await;
    let mut live = rani.follow(&copy).await;
    let write = |text: &str, over| drafts(place, text, over);
    // Nothing where nothing is.
    let before = rani.snapshot().await.seq;
    assert_eq!(rani.act(write("", None)).await, before);
    let one = rani.act(write("Halo", None)).await;
    let two = rani.act(write("Halo semua", Some(one))).await;
    // The other device never saw these words, and its clock is later.
    let three = rani.act(write("Selamat pagi", Some(one))).await;
    assert_eq!(words(rani, place).await.unwrap(), "Selamat pagi|Halo semua");
    // The first one goes on writing its own words and makes no third.
    let four = rani.act(write("Halo semuanya", Some(two))).await;
    assert_eq!(
        words(rani, place).await.unwrap(),
        "Selamat pagi|Halo semuanya"
    );
    // Clearing words that are not known does nothing.
    assert_eq!(rani.act(write("", Some(one))).await, four);
    copy.follow_to(&mut live, four).await;
    let draft = copy.draft(place).unwrap();
    assert_eq!((draft.version, draft.others[0].version), (three, four));
    copy.must_match(rani).await;
    // Sent from the second device: what the first one has stays.
    let seq = rani.act(write("", Some(three))).await;
    assert_eq!(words(rani, place).await.unwrap(), "|Halo semuanya");
    assert_eq!(rani.act(drops(place, three)).await, seq);
    let seq = rani.act(drops(place, four)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.draft(place).is_none());
    assert_eq!(rani.act(drops(place, four)).await, seq);
    copy.must_match(rani).await;

    // A clock that is a year ahead wins once, and not for ever.
    let at = |text: &str, written_at: Timestamp| Command::SetDraft {
        place,
        text: text.to_owned(),
        written_at,
        over: None,
    };
    rani.act(at("depan", ahead(365 * DAY))).await;
    rani.act(at("sekarang", ahead(2 * SECOND))).await;
    assert_eq!(words(rani, place).await.unwrap(), "sekarang|depan");
    // One that is behind loses, but is there.
    rani.act(at("dulu", ahead(-DAY))).await;
    assert_eq!(words(rani, place).await.unwrap(), "sekarang|depan|dulu");
    for nth in 2..limits::DRAFT_OTHERS {
        rani.act(at(&format!("lagi {nth}"), ahead(-DAY))).await;
    }
    rani.refused(at("terlalu banyak", ahead(-DAY)), FULL).await;
    rani.refused(at(&"a".repeat(limits::MESSAGE + 1), ahead(0)), INVALID)
        .await;
    rani.refused(drafts(DraftPlace::Unknown, "x", None), UNSUPPORTED)
        .await;
    // Two texts under one number could not be told apart.
    let twice = batch(vec![write("a", None), write("b", None)]);
    assert!(matches!(
        rani.send(&twice).await.outcome,
        Outcome::Refused(_)
    ));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_draft_stands_in_a_place_that_is_there(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    let private = rani.make_channel("rahasia", true, &[dewi.id]).await;
    let root = rani.say(private, "Tanya").await;
    let reply = dewi.reply(private, root).await;
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Rak").await;
    let thread = DraftPlace::Thread { id: root };
    let on_task = DraftPlace::Task { id: task };
    for place in [
        DraftPlace::Thread { id: reply },
        DraftPlace::Thread { id: message_id() },
        DraftPlace::Task { id: task_id() },
        in_chat(conversation_id()),
    ] {
        dewi.refused(drafts(place, "x", None), UNAVAILABLE).await;
    }
    for place in [in_chat(private), thread, on_task] {
        dewi.act(drafts(place, "Belum jadi", None)).await;
    }
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let draft = copy.draft(thread).unwrap();
    assert_eq!(draft.conversation, Some(private));
    rani.act(removes(private, dewi.id)).await;
    rani.act(Command::DeleteTask { task }).await;
    // Still theirs, but only to clear.
    for place in [in_chat(private), thread, on_task] {
        let version = copy.draft(place).unwrap().version;
        assert_eq!(words(&dewi, place).await.unwrap(), "Belum jadi");
        dewi.refused(drafts(place, "Lagi", Some(version)), UNAVAILABLE)
            .await;
    }
    let version = copy.draft(in_chat(private)).unwrap().version;
    let seq = dewi.act(drafts(in_chat(private), "", Some(version))).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(&dewi).await;
    drop(live);
    // The place goes for good, and the words with it.
    for message in [reply, root] {
        let person = if message == reply { &dewi } else { &rani };
        rani.act(adds(private, dewi.id)).await;
        person.act(Command::DeleteMessage { message }).await;
    }
    let old = "UPDATE messages SET deleted_at = now() - interval '31 days'
        WHERE deleted_at IS NOT NULL";
    world.run(old).await;
    world
        .run(
            "UPDATE tasks SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL",
        )
        .await;
    world.restart().await;
    world.until("SELECT count(*) FROM drafts", 0).await;
    let dewi = world.dewi.clone();
    let mut live = dewi.follow(&copy).await;
    let seq = dewi.say_seq(umum).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.draft(thread).is_none() && copy.draft(on_task).is_none());
    copy.must_match(&dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_devices_write_and_send_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let place = in_chat(umum);
    for _ in 0..10 {
        let first = rani.act(drafts(place, "Dasar", None)).await;
        // Both are there, whoever comes first.
        let [one, two] = ["satu", "dua"].map(|it| drafts(place, it, Some(first)));
        let answers = at_once(&world, (rani, one), (rani, two)).await;
        assert_eq!(accepted(&answers), 2);
        let there = words(rani, place).await.unwrap();
        assert!(there == "satu|dua" || there == "dua|satu", "{there}");

        // One sends what it shows, and the other writes on.
        let copy = rani.copy().await;
        let draft = copy.draft(place).unwrap().clone();
        let (version, other) = (draft.version, draft.others[0].version);
        let sent = batch(vec![
            says(message_id(), umum, &draft.text),
            drafts(place, "", Some(version)),
            drops(place, other),
        ]);
        let held = world.hold().await;
        let (sender, writer) = (rani.clone(), rani.clone());
        let send = tokio::spawn(async move { sender.send(&sent).await });
        world.wait_for_blocked(1).await;
        let more = batch(vec![drafts(place, "lanjut", Some(version))]);
        let write = tokio::spawn(async move { writer.send(&more).await });
        world.wait_for_blocked(2).await;
        held.commit().await.unwrap();
        assert_eq!(send.await.unwrap().outcome, Outcome::Accepted);
        let written = write.await.unwrap();
        assert_eq!(written.outcome, Outcome::Accepted);
        assert_eq!(words(rani, place).await.unwrap(), "lanjut");
        rani.act(drafts(place, "", Some(written.seq))).await;
        assert!(words(rani, place).await.is_none());
    }
    // A refused message takes its words with it nowhere.
    let version = rani.act(drafts(place, "Tetap", None)).await;
    let sent = batch(vec![
        drafts(place, "", Some(version)),
        says(message_id(), conversation_id(), "Tetap"),
    ]);
    assert!(matches!(
        rani.send(&sent).await.outcome,
        Outcome::Refused(_)
    ));
    assert_eq!(words(rani, place).await.unwrap(), "Tetap");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_to_drafts(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let more = rani.say(umum, "Halo").await;
    // As if they had been written over the years.
    world
        .run(
            "WITH said AS (
                INSERT INTO messages (workspace_id, id, conversation_id, position, author_id,
                    sent_at, body)
                SELECT workspace_id, 100000 + n, conversation_id, position + n, author_id, now(), 'Halo'
                FROM messages, generate_series(1, 500) AS n RETURNING *
            )
            INSERT INTO drafts (workspace_id, member_id, thread_id, version, body, written_at)
            SELECT workspace_id, author_id, id, 1, 'Balas', now() FROM said",
        )
        .await;
    let write = |id| drafts(DraftPlace::Thread { id }, "Lain", None);
    rani.refused(write(more), FULL).await;
    rani.act(write(MessageId::new(100_001).unwrap())).await;
    world
        .run("DELETE FROM drafts WHERE thread_id = 100002")
        .await;
    rani.act(write(more)).await;
}

/// One device that often does not know what the other one wrote. Returns the
/// words it wrote, and those that it took away and knew of.
async fn write_on(person: &Person, place: DraftPlace, seed: u64) -> [BTreeSet<String>; 2] {
    let mut dice = Dice(seed);
    let mut copy = person.copy().await;
    let mut live = person.follow(&copy).await;
    let [mut written, mut dropped] = [const { BTreeSet::new() }; 2];
    for nth in 0..60 {
        let draft = copy.draft(place);
        let mut known: Vec<_> = draft
            .iter()
            .map(|it| (it.version, it.text.clone()))
            .collect();
        let others = draft.iter().flat_map(|it| &it.others);
        known.extend(others.map(|it| (it.version, it.text.clone())));
        let over = (dice.roll(5) > 0 && !known.is_empty()).then(|| dice.roll(known.len()));
        let over = over.map(|it| known.swap_remove(it));
        let words = format!("{seed}-{nth}");
        let version = over.as_ref().map(|it| it.0);
        let command = match (dice.roll(4), version) {
            (0, Some(version)) => drops(place, version),
            (1, _) => drafts(place, "", version),
            _ => drafts(place, &words, version),
        };
        let is_new = matches!(&command, Command::SetDraft { text, .. } if !text.is_empty());
        let answer = person.send(&batch(vec![command])).await;
        if answer.outcome != Outcome::Accepted {
            assert_eq!(answer.outcome, refused(FULL));
            continue;
        }
        if is_new {
            written.insert(words);
        }
        dropped.extend(over.map(|it| it.1));
        if dice.roll(3) == 0 {
            copy.follow_to(&mut live, answer.seq).await;
        }
    }
    [written, dropped]
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_word_is_there_until_someone_who_saw_it_removes_it(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    for seed in 0..3 {
        let place = rani.make_channel(&format!("k{seed}"), false, &[]).await;
        let place = in_chat(place);
        let (one, two) = tokio::join!(
            write_on(rani, place, 100 + seed),
            write_on(rani, place, 200 + seed)
        );
        let copy = rani.copy().await;
        let draft = copy.draft(place);
        let mut there: BTreeSet<_> = draft.iter().map(|it| it.text.clone()).collect();
        let others = draft.iter().flat_map(|it| &it.others);
        there.extend(others.map(|it| it.text.clone()));
        let written = one[0].union(&two[0]);
        for words in written.filter(|it| !there.contains(*it)) {
            assert!(one[1].contains(words) || two[1].contains(words), "{words}");
        }
        assert!(there.len() <= limits::DRAFT_OTHERS + 1);
    }
}
