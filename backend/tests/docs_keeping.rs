//! How much room documents take, and that they go for good. Sections 62, 45,
//! and 89 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{docs::*, work::*, *};
use inupm_protocol::{Command, DocHome, Load, Outcome, Record, Scope, limits};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const SHARED: &str = "SELECT coalesce(sum(used_bytes), 0)::bigint FROM held_bytes
    WHERE keeper_id = 0";
const OWN: &str = "SELECT coalesce(sum(used_bytes), 0)::bigint FROM held_bytes
    WHERE keeper_id <> 0";

/// What the documents of a place need on the wire.
async fn size(person: &Person, home: DocHome) -> i64 {
    let snapshot = person.snapshot().await;
    let place: Scope = home.scope();
    let scope = snapshot.scopes.into_iter().find(|it| it.scope == place);
    let records = scope.expect("they see it").records.into_iter();
    let records = records.filter(|it| matches!(it, Record::Doc(_) | Record::DocComment(_)));
    let bytes = records.map(|it| serde_json::to_string(&it).unwrap().len());
    i64::try_from(bytes.sum::<usize>()).unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_byte_is_counted_where_it_belongs(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let dalam = in_channel(rani.make_channel("dalam", true, &[dewi.id]).await);
    let gudang = in_project(rani.project("Gudang").await);
    let own = in_project(rani.project("Pribadi").await);
    for home in [dalam, gudang, own] {
        let was = [world.number(SHARED).await, world.number(OWN).await];
        let grown = async || {
            let now = [world.number(SHARED).await, world.number(OWN).await];
            [now[0] - was[0], now[1] - was[1]]
        };
        // Texts that take the most room there is.
        for one in ["\"", "\u{1}", "🙂", "é"] {
            let line = one.repeat(limits::PASSAGE);
            let body = format!("{line}\n{}", one.repeat(5_000));
            let id = rani
                .begin_doc(home, &one.repeat(limits::DOC_TITLE), &body)
                .await;
            let said = rani.remark(id, Some(passage(0, &line)), &body).await;
            let other = rani.remark(id, None, "x").await;
            rani.do_all(vec![
                responds(said, &body),
                responds(said, one),
                resolves(said, true),
                Command::DeleteDocComment { comment: other },
            ])
            .await;
            world.counts_every_byte().await;
            // The words of a line that went are kept by the comment.
            rani.rewrites(id, "Pendek").await;
            world.counts_every_byte().await;
            rani.act(Command::RestoreDocComment { comment: other })
                .await;
            world.counts_every_byte().await;
        }
        let [shared, private] = grown().await;
        let counted = if home == own { private } else { shared };
        assert_eq!(shared + private, counted, "only one of them grew");
        let sent = size(rani, home).await;
        assert!(sent > 100_000 && sent <= counted, "{sent} {counted}");
        // Deleted counts no longer, and restored it does again.
        let docs: Vec<_> = rani
            .copy()
            .await
            .docs()
            .map(|it| (it.id, it.home))
            .collect();
        for (doc, _) in docs.iter().filter(|it| it.1 == home) {
            rani.act(deletes_doc(*doc)).await;
        }
        assert_eq!(grown().await, [0, 0]);
        for (doc, _) in docs.iter().filter(|it| it.1 == home) {
            rani.act(Command::RestoreDoc { doc: *doc }).await;
        }
        assert_eq!(grown().await, [shared, private]);
        world.counts_every_byte().await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn above_the_ceiling_only_less_is_possible(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = in_channel(rani.channel("umum").await);
    let own = in_project(rani.project("Pribadi").await);
    // As if the rest were held by others.
    let leaves = async |keeper: i64, most: i64, room: i64| {
        let update = "INSERT INTO held_bytes VALUES ($1, $2, $3) ON CONFLICT
            (workspace_id, keeper_id) DO UPDATE SET used_bytes = excluded.used_bytes";
        let query = sqlx::query(update).bind(i64::from(rani.workspace));
        let query = query.bind(keeper).bind(most - room);
        query.execute(&world.pool).await.unwrap();
    };
    let me = i64::from(rani.id);
    for (home, keeper, most, other) in [
        (umum, 0, limits::SHARED_BYTES, own),
        (own, me, limits::OWN_BYTES, umum),
    ] {
        let body = "a".repeat(500);
        let line = "b".repeat(100);
        let id = rani.begin_doc(home, "", &format!("{line}\n{body}")).await;
        let said = rani.remark(id, Some(passage(0, &line)), "Hai").await;
        let gone = rani.begin_doc(home, "Lama", "").await;
        rani.act(deletes_doc(gone)).await;
        let hidden = rani.remark(id, None, "Salah").await;
        rani.act(Command::DeleteDocComment { comment: hidden })
            .await;
        for room in [0, -5_000_000] {
            leaves(keeper, most, room).await;
            let now = text_of(&rani.reads_doc(id).await.now);
            let longer = text("", &format!("{}a", now.body));
            for command in [
                creates_doc(doc_id(), home, "", ""),
                writes(id, &now, &longer),
                remarks(doc_comment_id(), id, None, "x"),
                responds(said, "x"),
                Command::RestoreDoc { doc: gone },
                Command::RestoreDocComment { comment: hidden },
            ] {
                rani.refused(command, FULL).await;
            }
            assert_eq!(text_of(&rani.reads_doc(id).await.now), now);
            // As long as before, and shorter.
            let same = text("", &now.body.replace('a', "c"));
            rani.act(writes(id, &now, &same)).await;
            let shorter = text("", &same.body[..same.body.len() - 1]);
            rani.act(writes(id, &same, &shorter)).await;
            rani.act(resolves(said, true)).await;
            rani.act(resolves(said, false)).await;
            // The other place has its own room.
            rani.begin_doc(other, "", "masih").await;
        }
        // Room for exactly one more letter.
        leaves(keeper, most, 1).await;
        let now = text_of(&rani.reads_doc(id).await.now);
        let two = text("", &format!("{}dd", now.body));
        rani.refused(writes(id, &now, &two), FULL).await;
        let one = text("", &format!("{}d", now.body));
        rani.act(writes(id, &now, &one)).await;
        // The line goes, and its comment keeps more than what went.
        world
            .run("UPDATE doc_comments SET passage = 'x' WHERE part IS NOT NULL")
            .await;
        leaves(keeper, most, 0).await;
        let rest = one.body.split_once('\n').unwrap().1.to_owned();
        rani.act(writes(id, &one, &text("", &rest))).await;
        rani.act(Command::DeleteDocComment { comment: said }).await;
        rani.act(deletes_doc(id)).await;
        leaves(keeper, most, 1_000_000).await;
        rani.act(Command::RestoreDoc { doc: id }).await;
    }
}

/// Comments keep the words of a line that went, which can be more than the
/// whole text had.
#[sqlx::test(migrator = "MIGRATOR")]
async fn emptying_documents_does_not_go_on_above_the_ceiling(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let home = in_channel(rani.channel("umum").await);
    let lines = vec!["🙂".repeat(1_999); 50].join("\n");
    let mut docs = Vec::new();
    for _ in 0..2 {
        let id = rani.begin_doc(home, "", &lines).await;
        let said = "INSERT INTO doc_comments
                (workspace_id, id, doc_id, author_id, said_at, body, passage, part)
            SELECT workspace_id, $2 + n, id, author_id, now(), 'x', 'x', n % 50
            FROM docs, generate_series(1, 500) AS n WHERE id = $1";
        let query = sqlx::query(said).bind(i64::from(id));
        let query = query.bind(i64::from(id));
        query.execute(&world.pool).await.unwrap();
        docs.push(id);
    }
    let plain = rani.begin_doc(home, "", "satu dua").await;
    let fill = "UPDATE held_bytes SET used_bytes = $1 WHERE keeper_id = 0";
    let query = sqlx::query(fill).bind(limits::SHARED_BYTES);
    query.execute(&world.pool).await.unwrap();
    let empties = |id| writes(id, &text("", &lines), &text("", ""));
    rani.act(empties(docs[0])).await;
    let above = "SELECT max(used_bytes) FROM held_bytes WHERE keeper_id = 0";
    assert!(world.number(above).await > limits::SHARED_BYTES + 3_000_000);
    rani.refused(empties(docs[1]), FULL).await;
    // What needs less than before is always possible.
    rani.rewrites(plain, "satu").await;
    rani.act(deletes_doc(docs[1])).await;
}

const OLD: &str = "SELECT (SELECT count(*) FROM docs WHERE deleted_at < now() - interval '30 days')
    + (SELECT count(*) FROM doc_comments WHERE deleted_at < now() - interval '30 days')";

async fn make_old(world: &World) {
    for table in [
        "UPDATE docs SET deleted_at = deleted_at - interval '31 days'
            WHERE deleted_at IS NOT NULL",
        "UPDATE doc_comments SET deleted_at = deleted_at - interval '31 days'
            WHERE deleted_at IS NOT NULL",
    ] {
        world.run(table).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everything_that_showed_it_lets_go(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    let home = in_project(rani.project("Gudang").await);
    let gone = rani.begin_doc(home, "Rahasia lama", "satu").await;
    let kept = rani.begin_doc(home, "Tetap", "satu\ndua").await;
    dewi.rewrites(gone, "satu dua").await;
    for doc in [gone, kept] {
        let said = dewi.remark(doc, Some(passage(0, "satu")), "@Rani").await;
        rani.act(responds(said, "@Dewi")).await;
    }
    let removed = dewi.remark(kept, Some(passage(1, "dua")), "@Rani").await;
    rani.act(responds(removed, "@Dewi")).await;
    let cards = [gone, gone, kept, kept].map(|it| shows(umum, it));
    let [shown, hidden, other, emptied] = [cards[0].id, cards[1].id, cards[2].id, cards[3].id];
    rani.do_all(cards.map(Command::SendMessage).into()).await;
    // A deleted message whose thread goes on is emptied after a while.
    dewi.reply(umum, emptied).await;
    rani.act(Command::DeleteMessage { message: emptied }).await;
    world
        .run(
            "UPDATE messages SET deleted_at = now() - interval '31 days'
            WHERE deleted_at IS NOT NULL",
        )
        .await;
    rani.act(Command::DeleteMessage { message: hidden }).await;
    dewi.act(Command::DeleteDocComment { comment: removed })
        .await;
    rani.act(deletes_doc(gone)).await;
    make_old(&world).await;
    // This one is not old enough.
    let recent = rani.begin_doc(home, "Baru saja", "").await;
    rani.act(deletes_doc(recent)).await;
    let (mut copy, live) = dewi.inbox().await;
    drop(live);
    let link = copy.message(shown).unwrap().doc.clone().unwrap();
    assert_eq!((link.doc, &*link.was), (gone, "Rahasia lama"));

    world.restart().await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    // Whoever is connected hears of it without anything else happening.
    let mut live = dewi.follow(&copy).await;
    world.until(OLD, 0).await;
    let last = rani.snapshot().await.seq;
    assert!(last > copy.cursor);
    copy.follow_to(&mut live, last).await;
    copy.must_match(dewi).await;
    let card = copy.message(shown).unwrap();
    assert!(card.doc.is_none() && card.shares_doc);
    assert_eq!(copy.message(other).unwrap().doc.as_ref().unwrap().doc, kept);
    for (sql, count) in [
        ("SELECT count(*) FROM docs", 2),
        ("SELECT count(*) FROM doc_versions", 0),
        ("SELECT count(*) FROM doc_comments", 1),
        ("SELECT count(*) FROM doc_answers", 1),
        ("SELECT count(doc_id) FROM inbox_items", 2),
        (
            "SELECT count(*) FROM messages WHERE shared_doc_title LIKE 'Rahasia%'",
            0,
        ),
    ] {
        assert_eq!(world.number(sql).await, count, "{sql}");
    }
    let empty = "SELECT count(*) FROM messages WHERE emptied_at IS NOT NULL AND NOT shares_doc";
    assert_eq!(world.number(empty).await, 1);
    world.counts_every_byte().await;
    // The message lives on without it.
    rani.act(Command::RestoreMessage { message: hidden }).await;
    let messages = vec![hidden];
    let page = dewi.look_up(Load::Messages { messages }).await;
    let back = page.records.iter().find_map(|it| match it {
        Record::Message(it) if it.id == hidden => Some(it),
        _ => None,
    });
    let back = back.unwrap();
    assert!(back.doc.is_none() && back.shares_doc);
    let pass = Command::SendMessage(passes_on(umum, shown));
    rani.refused(pass, UNAVAILABLE).await;
    for command in every_command(gone, removed) {
        rani.refused(command, UNAVAILABLE).await;
    }
    rani.act(Command::RestoreDoc { doc: recent }).await;
}

/// Restored in the moment it is removed.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_comes_back_first_stays(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let home = in_channel(rani.channel("umum").await);
    let mut docs = Vec::new();
    for name in ["Satu", "Dua"] {
        let id = rani.begin_doc(home, name, "").await;
        rani.remark(id, None, name).await;
        rani.act(deletes_doc(id)).await;
        docs.push(id);
    }
    world
        .run("UPDATE docs SET deleted_at = deleted_at - interval '31 days'")
        .await;
    let mut held = world.hold().await;
    world.restart().await;
    world.wait_for_blocked(1).await;
    let restore = "UPDATE docs SET deleted_at = NULL WHERE id = $1";
    let query = sqlx::query(restore).bind(i64::from(docs[0]));
    query.execute(&mut *held).await.unwrap();
    held.commit().await.unwrap();
    world.until(OLD, 0).await;
    let rani = &world.rani;
    let copy = rani.copy().await;
    assert_eq!((copy.docs().count(), copy.remarks().count()), (1, 1));
    assert!(copy.doc(docs[0]).is_some());
    let restore = rani.try_to(Command::RestoreDoc { doc: docs[1] }).await;
    assert_ne!(restore, Outcome::Accepted);
}
