//! What is left when people write in one document: whose words stay, which
//! versions there are, and what they bring back. Section 91 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{approvals::LAST, docs::*, work::*, *};
use inupm_protocol::{Command, DocId, DocText, DocVersion, GuessedKey, Outcome, TaskId, limits};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// Rani and Dewi in the same text.
async fn both_write(world: &World, was: &DocText, first: &DocText, then: &DocText) -> DocId {
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, &was.title, &was.body).await;
    rani.act(writes(id, was, first)).await;
    dewi.act(writes(id, was, then)).await;
    id
}

async fn all_versions(person: &Person, doc: DocId) -> Vec<DocVersion> {
    let (versions, has_older) = person.versions(doc, None).await;
    assert!(!has_older);
    versions
}

async fn bodies(person: &Person, doc: DocId) -> Vec<String> {
    let versions = all_versions(person, doc).await.into_iter();
    versions.map(|it| it.body).collect()
}

/// As if the last sitting began this much earlier.
async fn earlier(world: &World, doc: DocId, minutes: i32) {
    let update = "UPDATE docs SET from_at = from_at - make_interval(mins => $2),
        written_at = written_at - make_interval(mins => $2) WHERE id = $1";
    let query = sqlx::query(update).bind(i64::from(doc)).bind(minutes);
    query.execute(&world.pool).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn changes_in_different_places_both_stay(pool: PgPool) {
    let world = World::new(pool).await;
    let was = text("Rencana toko", "Beli rak\nCat lantai\nUndang tamu");
    let first = text("Rencana toko", "Beli lima rak\nCat lantai\nUndang tamu");
    let then = text(
        "Rencana toko baru",
        "Beli rak\nCat lantai\nUndang semua tamu",
    );
    let id = both_write(&world, &was, &first, &then).await;
    let versions = all_versions(&world.budi, id).await;
    assert_eq!(versions.len(), 2);
    let now = text(
        "Rencana toko baru",
        "Beli lima rak\nCat lantai\nUndang semua tamu",
    );
    assert_eq!(text_of(&versions[0]), now);
    assert_eq!(text_of(&versions[1]), first);
    assert_eq!(
        [versions[0].by, versions[1].by],
        [world.dewi.id, world.rani.id]
    );
    assert_eq!([versions[0].number, versions[1].number], [2, 1]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn in_one_place_nothing_is_lost(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let was = text("Rapat", "Mulai jam delapan pagi");
    let first = text("Rapat", "Mulai jam sembilan pagi");
    let then = text("Rapat", "Mulai jam sepuluh pagi");
    let id = both_write(&world, &was, &first, &then).await;
    assert_eq!(bodies(rani, id).await, [&*then.body, &*first.body]);
    // Also when Dewi wrote both, on two devices: her sitting ends.
    let other = text("Rapat", "Mulai jam sebelas pagi");
    dewi.act(writes(id, &was, &other)).await;
    assert_eq!(
        bodies(rani, id).await,
        [&*other.body, &*then.body, &*first.body]
    );
    // The same for the title alone.
    let id = both_write(
        &world,
        &text("Rapat satu", ""),
        &text("Rapat dua", ""),
        &text("Rapat tiga", ""),
    )
    .await;
    let titles = all_versions(rani, id).await.into_iter();
    let titles: Vec<_> = titles.map(|it| it.title).collect();
    assert_eq!(titles, ["Rapat tiga", "Rapat dua"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_deletes_what_they_never_saw(pool: PgPool) {
    let world = World::new(pool).await;
    let was = text("", "satu\ndua\ntiga");
    let goes_on = text("", "satu\ndua, dan lagi\ntiga");
    let id = both_write(&world, &was, &goes_on, &text("", "satu\ntiga")).await;
    let now = world.rani.reads_doc(id).await.now;
    assert!(now.body.contains("dan lagi"), "{}", now.body);
    // And the other way round: what goes on wins over the line that went.
    let id = both_write(&world, &was, &text("", "satu\ntiga"), &goes_on).await;
    let now = world.rani.reads_doc(id).await.now;
    assert!(now.body.contains("dan lagi"), "{}", now.body);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_too_long_together_stays_in_the_version_before(pool: PgPool) {
    let world = World::new(pool).await;
    let old = "a".repeat(60_000);
    let first = text("", &format!("{} {old}", "b".repeat(30_000)));
    let then = text("", &format!("{old} {}", "c".repeat(30_000)));
    let id = both_write(&world, &text("", &old), &first, &then).await;
    assert_eq!(bodies(&world.budi, id).await, [then.body, first.body]);
    // The longest there is.
    let rani = &world.rani;
    let most = "é".repeat(limits::DOC);
    rani.rewrites(id, &most).await;
    assert_eq!(rani.reads_doc(id).await.now.body, most);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_changes_nothing_is_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let was = text("Rapat", "satu dua");
    let now = text("Rapat", "satu tiga");
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, &was.title, &was.body).await;
    let last = rani.act(writes(id, &was, &now)).await;
    let known = dewi.reads_doc(id).await;
    for command in [
        writes(id, &now, &now),
        writes(id, &was, &was),
        // Dewi wrote the very same.
        writes(id, &was, &now),
        brings_back(id, &was, &now, 1),
    ] {
        assert_eq!(dewi.act(command).await, last);
    }
    assert_eq!(dewi.reads_doc(id).await, known);
    assert_eq!(all_versions(rani, id).await.len(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_sitting_is_one_version(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_project(rani.project("Gudang").await);
    let id = rani.begin_doc(home, "Rapat", "a").await;
    let begun = rani.reads_doc(id).await.now;
    assert_eq!((begun.number, begun.from), (1, begun.at));
    earlier(&world, id, 29).await;
    rani.rewrites(id, "a b").await;
    let now = rani.reads_doc(id).await.now;
    assert_eq!(now.number, 1);
    assert_eq!(
        now.from.unix_millis(),
        begun.from.unix_millis() - 29 * 60_000
    );
    assert!(now.at >= begun.at);
    // It counts from the beginning, however often somebody goes on.
    earlier(&world, id, 2).await;
    rani.rewrites(id, "a b c").await;
    let now = rani.reads_doc(id).await.now;
    assert_eq!((now.number, now.from), (2, now.at));
    dewi.rewrites(id, "a b c d").await;
    rani.rewrites(id, "a b c d e").await;
    rani.rewrites(id, "a b c d e f").await;
    assert_eq!(
        bodies(dewi, id).await,
        ["a b c d e f", "a b c d", "a b c", "a b"]
    );
    let versions = all_versions(dewi, id).await;
    let by: Vec<_> = versions.iter().map(|it| it.by).collect();
    assert_eq!(by, [rani.id, dewi.id, rani.id, rani.id]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_version_can_be_brought_back_and_the_way_from_there(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, "Lama", "satu").await;
    // A day ago, so that the times differ.
    earlier(&world, id, 24 * 60).await;
    let old = rani.reads_doc(id).await.now;
    dewi.act(writes(id, &text("Lama", "satu"), &text("Baru", "dua")))
        .await;
    let (new, back) = (text("Baru", "dua"), text("Lama", "satu"));
    dewi.act(brings_back(id, &new, &back, 1)).await;
    let now = dewi.reads_doc(id).await.now;
    assert_eq!((now.number, now.restored), (3, Some(old.at)));
    assert_eq!(text_of(&now), back);
    // Taking it back is a version as well, although Dewi did both just now.
    dewi.act(writes(id, &back, &new)).await;
    let now = dewi.reads_doc(id).await.now;
    assert_eq!((now.number, now.restored, text_of(&now)), (4, None, new));
    let versions = all_versions(rani, id).await;
    let restored: Vec<_> = versions.iter().map(|it| it.restored).collect();
    assert_eq!(restored, [None, Some(old.at), None, None]);
    // What Rani wrote meanwhile stays, when an old version comes back.
    let long = rani.begin_doc(home, "", "satu\ndua\ntiga").await;
    dewi.rewrites(long, "SATU\ndua\ntiga").await;
    let known = text_of(&dewi.reads_doc(long).await.now);
    rani.rewrites(long, "SATU\ndua\ntiga empat").await;
    dewi.act(brings_back(long, &known, &text("", "satu\ndua\ntiga"), 1))
        .await;
    let now = dewi.reads_doc(long).await.now;
    assert_eq!(now.body, "satu\ndua\ntiga empat");
    assert!(now.restored.is_some());
    // One that is not there any more, or never was.
    for number in [1, 99, u32::MAX, 0] {
        world.run("DELETE FROM doc_versions").await;
        let was = text_of(&dewi.reads_doc(long).await.now);
        let next = text("", &format!("kembali {number}"));
        dewi.act(brings_back(long, &was, &next, number)).await;
        let now = dewi.reads_doc(long).await.now;
        assert_eq!((now.restored, text_of(&now)), (None, next));
        assert_eq!(all_versions(dewi, long).await.len(), 2, "it begins one");
    }
}

fn with_keys(doc: DocId, from: &DocText, to: &DocText, guessed: &[(TaskId, &str)]) -> Command {
    let guessed = guessed.iter().map(|(task, key)| GuessedKey {
        task: *task,
        key: (*key).to_owned(),
    });
    Command::WriteDoc {
        doc,
        from: from.clone(),
        to: to.clone(),
        guessed: guessed.collect(),
        restores: None,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_guessed_key_becomes_the_real_one(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let home = in_channel(rani.channel("umum").await);
    let first = rani.plan(gudang, "Rak").await;
    assert_eq!(rani.see(first).await.number, 1);
    let was = text("", "Beli (GD-1)\nCat");
    let id = rani.begin_doc(home, &was.title, &was.body).await;
    // Dewi guessed GD-1 as well, before she heard of that one.
    let new = new_task(gudang, "Cat", dewi.id);
    let task = new.id;
    let to = text("", "Beli (GD-1)\nCat (GD-1)");
    let write = with_keys(id, &was, &to, &[(task, "GD-1")]);
    let answer = dewi
        .send(&batch(vec![Command::CreateTask(new), write]))
        .await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(rani.see(task).await.number, 2);
    let now = dewi.reads_doc(id).await.now;
    assert_eq!(now.body, "Beli (GD-1)\nCat (GD-2)");
    // Of a task that is out of sight nothing is said, nor whether it is there.
    let own = rani.plan(rani.project("Pribadi").await, "Gaji").await;
    for hidden in [own, task_id()] {
        let was = text_of(&dewi.reads_doc(id).await.now);
        let to = text("", &format!("{}\nLagi (GD-9)", was.body));
        dewi.act(with_keys(id, &was, &to, &[(hidden, "GD-9")]))
            .await;
        assert_eq!(dewi.reads_doc(id).await.now.body, to.body);
    }
    // At most twenty, and an empty one is in every text.
    let was = text_of(&dewi.reads_doc(id).await.now);
    let to = text("", "Baru GD-8");
    let many = vec![(task, "GD-8"); 21];
    let write = with_keys(id, &was, &to, &many);
    dewi.refused(write, INVALID).await;
    dewi.act(with_keys(id, &was, &to, &[(task, ""), (task, "GD-8")]))
        .await;
    assert_eq!(dewi.reads_doc(id).await.now.body, "Baru GD-2");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_no_text_is_refused(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let home = in_channel(rani.channel("umum").await);
    let good = text("Rapat", "satu");
    let id = rani.begin_doc(home, &good.title, &good.body).await;
    let was = [world.number(DOC_ROWS).await, world.number(LAST).await];
    for bad in [
        text(&"é".repeat(limits::DOC_TITLE + 1), ""),
        text("dua\nbaris", ""),
        text(" depan", ""),
        text("belakang ", ""),
        text("dua  spasi", ""),
        text("a\0", ""),
        text("", "a\0"),
        text("", &"é".repeat(limits::DOC + 1)),
    ] {
        let new = creates_doc(doc_id(), home, &bad.title, &bad.body);
        rani.refused(new, INVALID).await;
        rani.refused(writes(id, &good, &bad), INVALID).await;
        rani.refused(writes(id, &bad, &good), INVALID).await;
        // It depends on the command alone, and says nothing about the document.
        world.sari.refused(writes(id, &good, &bad), INVALID).await;
    }
    let zero = with_keys(id, &good, &text("", "x"), &[(task_id(), "G\0")]);
    rani.refused(zero, INVALID).await;
    let now = [world.number(DOC_ROWS).await, world.number(LAST).await];
    assert_eq!(now, was);
    let title = "é".repeat(limits::DOC_TITLE);
    rani.act(writes(id, &good, &text(&title, ""))).await;
    assert_eq!(rani.reads_doc(id).await.now.title, title);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_oldest_versions_go(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let fill = async |doc: DocId, count: i32, body: &str| {
        let more = "INSERT INTO doc_versions (workspace_id, doc_id, number, title, body,
                written_by, from_at, written_at)
            SELECT workspace_id, id, n, '', $3, author_id, from_at, written_at
            FROM docs, generate_series(1, $2) AS n WHERE id = $1";
        let query = sqlx::query(more)
            .bind(i64::from(doc))
            .bind(count)
            .bind(body);
        query.execute(&world.pool).await.unwrap();
        let number = "UPDATE docs SET number = $2 WHERE id = $1";
        let query = sqlx::query(number).bind(i64::from(doc)).bind(count + 1);
        query.execute(&world.pool).await.unwrap();
    };
    let kept = async |doc: DocId| {
        let kept = "SELECT count(*), min(number)::bigint, max(number)::bigint,
                sum(octet_length(title) + octet_length(body))::bigint
            FROM doc_versions WHERE doc_id = $1";
        let query = sqlx::query_as::<_, (i64, i64, i64, i64)>(kept).bind(i64::from(doc));
        query.fetch_one(&world.pool).await.unwrap()
    };
    let most = i32::try_from(limits::DOC_VERSIONS).unwrap();
    let many = rani.begin_doc(home, "", "a").await;
    fill(many, most, "a").await;
    dewi.rewrites(many, "a b").await;
    let (count, first, last, _) = kept(many).await;
    assert_eq!((count, first, last), (200, 2, 201));
    assert_eq!(dewi.reads_doc(many).await.now.number, 202);
    // Going on with a version keeps none, so none goes.
    dewi.rewrites(many, "a b c").await;
    assert_eq!(kept(many).await.0, 200);

    let large = rani.begin_doc(home, "", "a").await;
    let body = "🙂".repeat(limits::DOC);
    fill(large, 30, &body).await;
    dewi.rewrites(large, "a b").await;
    let (count, first, last, bytes) = kept(large).await;
    // The one that went last is one letter, and 20 of the others fit.
    assert_eq!((count, first, last), (21, 11, 31));
    assert!(bytes <= limits::DOC_VERSIONS_BYTES);
    assert!(bytes + 400_000 > limits::DOC_VERSIONS_BYTES);
}

/// Each save of the other one begins a version, which must not push out what
/// was there for days.
#[sqlx::test(migrator = "MIGRATOR")]
async fn taking_turns_leaves_the_older_versions(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let was = text("Rapat", "Keputusan minggu lalu");
    let id = rani.begin_doc(home, &was.title, &was.body).await;
    earlier(&world, id, 7 * 24 * 60).await;
    let mut now = text("Rapat", "Rani:\nDewi:");
    dewi.act(writes(id, &was, &now)).await;
    for _ in 0..limits::DOC_VERSIONS / 2 + 20 {
        for (who, name) in [(rani, "Rani:"), (dewi, "Dewi:")] {
            let next = text("Rapat", &now.body.replace(name, &format!("{name} ya")));
            who.act(writes(id, &now, &next)).await;
            now = next;
        }
    }
    let kept = "SELECT number FROM doc_versions WHERE doc_id = $1 ORDER BY number DESC";
    let query = sqlx::query_scalar::<_, i32>(kept).bind(i64::from(id));
    let kept = query.fetch_all(&world.pool).await.unwrap();
    assert_eq!((kept.len(), kept.last()), (limits::DOC_VERSIONS, Some(&1)));
    // And the newest are all there.
    let newest: Vec<_> = (142..=241).rev().collect();
    assert_eq!(kept[..limits::DOC_VERSIONS / 2], newest);
    let (first, has_older) = rani.versions(id, Some(2)).await;
    assert_eq!((text_of(&first[0]), has_older), (was, false));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_same_command_twice_is_one(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, "", "a").await;
    let first = batch(vec![writes(id, &text("", "a"), &text("", "a b"))]);
    let answer = dewi.send(&first).await;
    rani.act(writes(id, &text("", "a b"), &text("", "a"))).await;
    let known = rani.reads_doc(id).await;
    assert_eq!(dewi.send(&first).await, answer);
    assert_eq!(rani.reads_doc(id).await, known);
    assert_eq!(bodies(rani, id).await, ["a", "a b", "a"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everyone_at_the_same_moment(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let was = text("", "satu\ndua\ntiga");
    let id = rani.begin_doc(home, &was.title, &was.body).await;
    let answers = at_once(
        &world,
        (rani, writes(id, &was, &text("", "satu lagi\ndua\ntiga"))),
        (dewi, writes(id, &was, &text("", "satu\ndua\ntiga lagi"))),
    )
    .await;
    assert_eq!(accepted(&answers), 2);
    let now = rani.reads_doc(id).await.now;
    assert_eq!(now.body, "satu lagi\ndua\ntiga lagi");
    // The same line by both: one is there, the other in the version before.
    let was = text_of(&now);
    let [a, b] = ["satu lagi\nDUA\ntiga lagi", "satu lagi\nZWEI\ntiga lagi"];
    let answers = at_once(
        &world,
        (rani, writes(id, &was, &text("", a))),
        (dewi, writes(id, &was, &text("", b))),
    )
    .await;
    assert_eq!(accepted(&answers), 2);
    let mut last = bodies(rani, id).await;
    last.truncate(2);
    last.sort();
    assert_eq!(last, [a, b]);
    // Written before it went, the words come back with it. After, not at all.
    let was = text_of(&rani.reads_doc(id).await.now);
    let answers = at_once(
        &world,
        (dewi, writes(id, &was, &text("", "Terakhir"))),
        (rani, deletes_doc(id)),
    )
    .await;
    assert_eq!(answers[1].outcome, Outcome::Accepted);
    let is_in = answers[0].outcome == Outcome::Accepted;
    assert!(is_in || answers[0].outcome == refused(UNAVAILABLE));
    rani.act(Command::RestoreDoc { doc: id }).await;
    let now = rani.reads_doc(id).await.now;
    assert_eq!(text_of(&now) == text("", "Terakhir"), is_in);
    // Two make one with the same number.
    let new = doc_id();
    let answers = at_once(
        &world,
        (rani, creates_doc(new, home, "Rani", "")),
        (dewi, creates_doc(new, home, "Dewi", "")),
    )
    .await;
    assert_eq!(accepted(&answers), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deleted_one_is_not_there_until_it_comes_back(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, "Rapat", "satu\ndua").await;
    let said = dewi.remark(id, Some(passage(1, "dua")), "Hai").await;
    let gone = dewi.remark(id, None, "Salah").await;
    dewi.act(Command::DeleteDocComment { comment: gone }).await;
    let known = rani.reads_doc(id).await;
    let remark = rani.reads_remark(said).await;
    // Whoever may write may delete it, not only who began it.
    dewi.act(deletes_doc(id)).await;
    let copy = rani.copy().await;
    assert!(copy.doc(id).is_none() && copy.remark(said).is_none());
    let write = writes(id, &text_of(&known.now), &text("", "x"));
    for command in [
        write,
        remarks(doc_comment_id(), id, None, "Hai"),
        responds(said, "Hai"),
        resolves(said, true),
        Command::DeleteDocComment { comment: said },
        Command::RestoreDocComment { comment: gone },
        Command::SendMessage(shows(rani.channel("umum").await, id)),
    ] {
        dewi.refused(command, UNAVAILABLE).await;
    }
    rani.act(Command::RestoreDoc { doc: id }).await;
    let copy = dewi.copy().await;
    assert_eq!(copy.doc(id), Some(&known));
    assert_eq!(copy.remark(said), Some(&remark));
    assert!(copy.remark(gone).is_none());
    // Not after thirty days, although it is still in the database.
    rani.act(deletes_doc(id)).await;
    world
        .run("UPDATE docs SET deleted_at = deleted_at - interval '30 days 1 minute'")
        .await;
    rani.refused(Command::RestoreDoc { doc: id }, UNAVAILABLE)
        .await;
}
