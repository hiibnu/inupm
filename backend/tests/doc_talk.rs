//! What people say about documents, where that stands, whom it calls, and the
//! messages that show one. Sections 89, 90, and 92 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{
    approvals::{Everyone, LAST},
    docs::*,
    inbox::*,
    own::*,
    work::*,
    *,
};
use inupm_protocol::{
    Availability, Command, DocCommentId, DocId, InboxCount, InboxItemId, InboxReason, InboxSource,
    Load, MemberId, Message, MessageContent, MessageId, NewMessage, ProfileField, Record,
    RecordKey, Seq, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// What someone hears of a document goes from `body` to `next`.
async fn hears(
    world: &World,
    copy: &mut Copy,
    live: &mut Live,
    doc: DocId,
    next: &str,
) -> Vec<RecordKey> {
    world.rani.rewrites(doc, next).await;
    let delivery = live.delivery().await;
    assert_eq!(delivery.removed, []);
    let keys = delivery.records.iter().map(Record::key).collect();
    copy.apply(delivery);
    keys
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_comment_follows_its_line(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, "Rencana", "satu\ndua\ntiga").await;
    let said = dewi.remark(id, Some(passage(1, "dua")), "Kapan?").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let known = copy.remark(said).unwrap().clone();
    assert_eq!((known.author, known.doc, known.home), (dewi.id, id, home));
    assert_eq!(known.passage.as_deref(), Some("dua"));
    assert_eq!(copy.place(said), Some(1));
    let doc = RecordKey::Doc { id };
    let both = [doc, RecordKey::DocComment { id: said }];

    // While the line is there, whatever happens around it is about the document.
    for (next, place) in [
        ("nol\nsatu\ndua\ntiga", 2),
        ("dua\nnol\nsatu\ntiga", 0),
        ("# Awal\n\ndua\ntiga", 1),
        // The marks are not what a line says.
        ("# Awal\n\n- [ ] *dua*\ntiga", 1),
        // Another word where it stands is still that line.
        ("# Awal\n\n- [ ] dua hari\ntiga", 1),
    ] {
        assert_eq!(hears(&world, &mut copy, &mut live, id, next).await, [doc]);
        assert_eq!(copy.place(said), Some(place), "{next}");
        assert_eq!(copy.remark(said), Some(&known), "{next}");
    }
    // It goes, and leaves its last words. Then it comes back.
    let heard = hears(&world, &mut copy, &mut live, id, "# Awal\ntiga").await;
    assert_eq!(heard, both);
    assert_eq!(copy.place(said), None);
    let passage_of = |copy: &Copy| copy.remark(said).unwrap().passage.clone().unwrap();
    assert_eq!(passage_of(&copy), "dua hari");
    let next = "# Awal\ntiga\ndua";
    assert_eq!(hears(&world, &mut copy, &mut live, id, next).await, [doc]);
    assert_eq!(copy.place(said), None);
    hears(&world, &mut copy, &mut live, id, "# Awal\ntiga\n> dua hari").await;
    assert_eq!(copy.place(said), Some(2));
    copy.must_match(budi).await;

    // A deleted one follows as well, and nobody is told where.
    dewi.act(Command::DeleteDocComment { comment: said }).await;
    let delivery = live.delivery().await;
    assert_eq!(delivery.removed, [RecordKey::DocComment { id: said }]);
    assert!(delivery.records.iter().all(|it| it.key() == doc));
    copy.apply(delivery);
    assert_eq!(copy.doc(id).unwrap().places, []);
    let next = "dua hari\ntiga";
    assert_eq!(hears(&world, &mut copy, &mut live, id, next).await, [doc]);
    assert_eq!(copy.doc(id).unwrap().places, []);
    let last = dewi.act(Command::RestoreDocComment { comment: said }).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(copy.place(said), Some(0));
    copy.must_match(budi).await;

    // Of a long line it keeps as much as fits, and knows it again by that.
    let line = "é".repeat(limits::PASSAGE + 500);
    hears(&world, &mut copy, &mut live, id, &format!("awal\n{line}")).await;
    let long = dewi.remark(id, Some(passage(1, &line)), "Panjang").await;
    let kept = rani.reads_remark(long).await.passage.unwrap();
    assert_eq!(kept.chars().count(), limits::PASSAGE);
    rani.rewrites(id, "awal").await;
    rani.rewrites(id, &format!("{line}\nawal")).await;
    let copy = rani.copy().await;
    assert_eq!(copy.place(long), Some(0));
    assert_eq!(copy.remark(long).unwrap().passage, Some(kept));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_line_is_looked_for_by_what_it_says(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_project(rani.project("Gudang").await);
    let body = "satu\n- [x] *dua*\nsatu\n```\nx = 1\n\ny\n```";
    let id = rani.begin_doc(home, "", body).await;
    let mut copy = rani.copy().await;
    let mut live = rani.follow(&copy).await;
    for (part, words, place) in [
        (1, "dua", Some(1)),
        // The second of two that say the same.
        (2, "satu", Some(2)),
        // The line moved while they wrote.
        (0, "dua", Some(1)),
        (99, "dua", Some(1)),
        (u32::MAX, "satu", Some(0)),
        (3, "x = 1\n\ny", Some(3)),
        (1, "tidak ada", None),
    ] {
        let said = dewi.remark(id, Some(passage(part, words)), " Hai\n").await;
        let delivery = live.delivery().await;
        let tells = |key| delivery.records.iter().any(|it| it.key() == key);
        assert!(tells(RecordKey::DocComment { id: said }));
        assert_eq!(tells(RecordKey::Doc { id }), place.is_some());
        copy.apply(delivery);
        assert_eq!(copy.place(said), place, "{part} {words}");
        let known = copy.remark(said).unwrap();
        assert_eq!(known.passage.as_deref(), Some(words));
        assert_eq!(known.body, "Hai");
    }
    // About all of it.
    let whole = dewi.remark(id, None, "Bagus").await;
    let delivery = live.delivery().await;
    assert!(
        delivery
            .records
            .iter()
            .all(|it| it.key() != RecordKey::Doc { id })
    );
    copy.apply(delivery);
    assert_eq!(copy.remark(whole).unwrap().passage, None);
    copy.must_match(rani).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_answer_opens_it_again(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, "", "satu").await;
    let said = dewi.remark(id, None, "Kapan?").await;
    let last = rani.act(resolves(said, true)).await;
    // Whoever says it again changes nothing.
    assert_eq!(budi.act(resolves(said, true)).await, last);
    assert_eq!(rani.reads_remark(said).await.resolved, Some(rani.id));
    budi.act(responds(said, " Besok ")).await;
    let known = rani.reads_remark(said).await;
    assert_eq!((known.resolved, known.answers.len()), (None, 1));
    let last = dewi.act(responds(said, "Baik")).await;
    assert_eq!(dewi.act(resolves(said, false)).await, last);
    budi.act(resolves(said, true)).await;
    budi.act(resolves(said, false)).await;
    let known = rani.reads_remark(said).await;
    let answers: Vec<_> = known
        .answers
        .iter()
        .map(|it| (it.author, &*it.body))
        .collect();
    assert_eq!(answers, [(budi.id, "Besok"), (dewi.id, "Baik")]);
    assert_eq!(known.resolved, None);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_ones_own_can_be_deleted(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, "", "satu").await;
    let said = dewi.remark(id, Some(passage(0, "satu")), "Kapan?").await;
    rani.act(responds(said, "Besok")).await;
    let known = rani.copy().await;
    let delete = Command::DeleteDocComment { comment: said };
    let restore = Command::RestoreDocComment { comment: said };
    for person in [rani, budi] {
        person.refused(delete.clone(), UNAVAILABLE).await;
        person.refused(restore.clone(), UNAVAILABLE).await;
    }
    dewi.act(delete.clone()).await;
    let copy = rani.copy().await;
    assert!(copy.remark(said).is_none() && copy.doc(id).unwrap().places.is_empty());
    rani.refused(responds(said, "Hai"), UNAVAILABLE).await;
    dewi.refused(resolves(said, true), UNAVAILABLE).await;
    rani.refused(restore.clone(), UNAVAILABLE).await;
    // Its number stays taken.
    dewi.refused(remarks(said, id, None, "Lagi"), UNAVAILABLE)
        .await;
    dewi.act(restore.clone()).await;
    let copy = rani.copy().await;
    assert_eq!(copy.remark(said), known.remark(said));
    assert_eq!(copy.doc(id), known.doc(id));
    budi.refused(remarks(said, id, None, "Lagi"), UNAVAILABLE)
        .await;
    dewi.act(delete).await;
    world
        .run("UPDATE doc_comments SET deleted_at = deleted_at - interval '30 days 1 minute'")
        .await;
    dewi.refused(restore, UNAVAILABLE).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_to_talking(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, "", "satu").await;
    let said = dewi.remark(id, None, "Pertama").await;
    let was = [world.number(DOC_ROWS).await, world.number(LAST).await];
    for bad in ["", " \n\t", "a\0", &"é".repeat(limits::COMMENT + 1)] {
        dewi.refused(remarks(doc_comment_id(), id, None, bad), INVALID)
            .await;
        dewi.refused(responds(said, bad), INVALID).await;
        // It says nothing about what is there.
        world.sari.refused(responds(said, bad), INVALID).await;
    }
    let zero = Some(passage(0, "a\0"));
    dewi.refused(remarks(doc_comment_id(), id, zero, "Hai"), INVALID)
        .await;
    let now = [world.number(DOC_ROWS).await, world.number(LAST).await];
    assert_eq!(now, was);
    dewi.act(responds(said, &"é".repeat(limits::COMMENT))).await;

    let answers =
        "INSERT INTO doc_answers (workspace_id, comment_id, place, author_id, said_at, body)
        SELECT workspace_id, id, n, author_id, now(), 'Ya' FROM doc_comments,
            generate_series(2, 99) AS n";
    world.run(answers).await;
    dewi.act(responds(said, "Terakhir")).await;
    rani.act(resolves(said, true)).await;
    rani.refused(responds(said, "Lagi"), FULL).await;
    // What is refused does not open it either.
    let known = rani.reads_remark(said).await;
    assert_eq!(known.answers.len(), limits::DOC_ANSWERS);
    assert_eq!(known.resolved, Some(rani.id));

    let more = "INSERT INTO doc_comments (workspace_id, id, doc_id, author_id, said_at, body)
        SELECT workspace_id, n, id, author_id, now(), 'Ya' FROM docs,
            generate_series(1, 498) AS n";
    world.run(more).await;
    let last = dewi.remark(id, None, "Terakhir").await;
    let next = remarks(doc_comment_id(), id, None, "Lagi");
    dewi.refused(next.clone(), FULL).await;
    dewi.act(Command::DeleteDocComment { comment: last }).await;
    dewi.act(next).await;
    dewi.refused(Command::RestoreDocComment { comment: last }, FULL)
        .await;
    // The end is that of one document.
    let other = rani.begin_doc(home, "", "").await;
    dewi.remark(other, None, "Hai").await;
}

/// Why there is an item about a comment, and from whom.
fn told(all: &Everyone, person: &Person, comment: DocCommentId) -> Option<(InboxReason, MemberId)> {
    let is_about = |it: InboxSource| matches!(it, InboxSource::DocComment { comment: id, .. } if id == comment);
    let mut items = all.copy(person).items().filter(|it| is_about(it.source));
    let item = items.next();
    assert!(items.next().is_none(), "one item for one person");
    item.map(|it| (it.reason, it.from))
}

fn both(rows: u32, unread: u32) -> InboxCount {
    InboxCount { rows, unread }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_comment_tells_whom_it_concerns(pool: PgPool) {
    use InboxReason::{DocComment, Mention, Reply};
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let home = in_channel(rani.channel("umum").await);
    let mut all = Everyone::new(&world).await;
    // The text of a document calls nobody.
    let id = rani.begin_doc(home, "@Dewi", "@Budi @kanal").await;
    dewi.rewrites(id, "@Budi @kanal @Rani").await;
    all.now().await;
    for person in [rani, dewi, budi] {
        assert_eq!(all.copy(person).items().count(), 0);
    }
    let said = dewi.remark(id, None, "Kapan?").await;
    let own = rani.remark(id, None, "Untuk saya").await;
    let calls = budi.remark(id, None, "Lihat @Dewi").await;
    all.now().await;
    let table = |all: &Everyone, comment| [rani, dewi, budi].map(|it| told(all, it, comment));
    let from = |reason, by: &Person| Some((reason, by.id));
    assert_eq!(table(&all, said), [from(DocComment, dewi), None, None]);
    assert_eq!(table(&all, own), [None; 3]);
    assert_eq!(
        table(&all, calls),
        [from(DocComment, budi), from(Mention, budi), None]
    );
    // Everything about one document is one row.
    let copy = all.copy(rani);
    assert_eq!(copy.rows(LISTS[0]).len(), 1);
    assert_eq!(copy.rows(LISTS[0])[0].about, about_doc(id));
    let counts = copy.counts();
    assert_eq!((counts.all, counts.tasks), (both(1, 1), both(0, 0)));
    let counts = all.copy(dewi).counts();
    assert_eq!((counts.mentions, counts.tasks), (both(1, 1), both(0, 0)));
    // A badge on a conversation is about its messages.
    for record in all.copy(dewi).records.values() {
        assert!(!matches!(record, Record::ReadMark(it) if it.mentions > 0));
    }

    budi.act(responds(said, "Besok")).await;
    all.now().await;
    assert_eq!(
        table(&all, said),
        [from(DocComment, budi), from(Reply, budi), None]
    );
    // Whoever answered hears of the next one, also whoever began it.
    rani.act(responds(said, "Lusa")).await;
    all.now().await;
    assert_eq!(
        table(&all, said),
        [from(DocComment, budi), from(Reply, rani), from(Reply, rani)]
    );
    dewi.act(responds(said, "Baik @Budi")).await;
    all.now().await;
    assert_eq!(
        table(&all, said),
        [from(Reply, dewi), from(Reply, rani), from(Mention, dewi)]
    );
    // A mention that nobody read stays one, whoever answers then.
    let was = all.copy(budi).items_on(id)[0].to_owned();
    rani.act(responds(said, "Ya")).await;
    all.now().await;
    assert_eq!(table(&all, said)[2], from(Mention, rani));
    let now = all.copy(budi).items_on(id)[0].to_owned();
    assert_eq!(now.id, was.id);
    assert!(now.raised > was.raised && now.at >= was.at && now.at == now.shown_at);
    // Reading the messages of the channel reads nothing that was said here.
    let umum = rani.channel("umum").await;
    rani.say(umum, "Halo").await;
    let seen = budi.copy().await;
    let seen = seen.messages().iter().map(|it| it.position).max().unwrap();
    let mark = Command::MarkRead {
        conversation: umum,
        seen,
    };
    budi.act(mark).await;
    all.now().await;
    assert_eq!(all.copy(budi).counts().mentions, both(1, 1));
    // Once it is read, it is not one any more.
    budi.act(reads(about_doc(id), now.raised)).await;
    rani.act(responds(said, "Oke")).await;
    all.now().await;
    assert_eq!(table(&all, said)[2], from(Reply, rani));
    assert_eq!(all.copy(budi).counts().mentions, both(0, 0));

    // It comes up again out of every state.
    let item = all.copy(budi).items_on(id)[0].id;
    let ways: [fn(&[InboxItemId], Seq) -> Command; 3] = [
        |it, up_to| marks(it, true, up_to),
        |it, up_to| clears(it, true, up_to),
        |it, up_to| puts_off(it, Some(ahead(DAY)), up_to),
    ];
    for puts_away in ways {
        let up_to = all.copy(budi).cursor;
        budi.act(puts_away(&[item], up_to)).await;
        all.now().await;
        assert_eq!(all.copy(budi).counts().all.unread, 0);
        dewi.act(responds(said, "Lagi")).await;
        all.now().await;
        let known = all.copy(budi).item(item).unwrap();
        assert!(!known.is_read && !known.is_cleared && known.later.is_none());
        assert_eq!(all.copy(budi).counts().all, both(1, 1));
    }
    // What was put off comes back when its time has come.
    let up_to = all.copy(budi).cursor;
    let until = ahead(DAY);
    budi.act(puts_off(&[item], Some(until), up_to)).await;
    due_at(&world.pool, ahead(DAY + SECOND)).await;
    // Another worker did it, so the server hears of it with the next change.
    rani.say(umum, "Halo").await;
    all.now().await;
    let known = all.copy(budi).item(item).unwrap();
    assert_eq!((known.later, known.shown_at), (None, until));
    assert_eq!(all.copy(budi).counts().all, both(1, 1));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn it_calls_whoever_sees_the_home(pool: PgPool) {
    use InboxReason::{DocComment, Mention};
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let dalam = rani.make_channel("dalam", true, &[dewi.id]).await;
    let terbuka = dewi.make_channel("terbuka", false, &[]).await;
    rani.make_team("gudang", &[dewi.id, budi.id]).await;
    let word = Command::AddKeyword {
        word: "invoice".to_owned(),
        place: None,
    };
    budi.act(word).await;
    budi.act(Command::ChangeProfile {
        to: ProfileField::Availability {
            value: Availability::Away,
        },
    })
    .await;
    let mut all = Everyone::new(&world).await;
    let hidden = rani.begin_doc(in_channel(dalam), "", "").await;
    // Everybody sees this one, although only Dewi is in it.
    let open = dewi.begin_doc(in_channel(terbuka), "", "").await;
    for (doc, by, words, is_called) in [
        (hidden, rani, "@Budi @kanal invoice", [false, true, false]),
        (hidden, rani, "@gudang", [false, true, false]),
        (open, dewi, "@Budi", [false, false, true]),
        (open, dewi, "@kanal", [true, false, true]),
        (open, dewi, "@sini", [true, false, false]),
        (open, dewi, "@gudang", [false, false, true]),
        (open, dewi, "INVOICE itu", [false, false, true]),
        (open, dewi, "biasa", [false, false, false]),
    ] {
        let said = by.remark(doc, None, words).await;
        all.now().await;
        let told = [rani, dewi, budi].map(|it| told(&all, it, said).map(|it| it.0));
        let mention = is_called.map(|it| it.then_some(Mention));
        assert_eq!(told, mention, "{words}");
    }
    // Pribadi has only its keeper, who tells nobody.
    let own = in_project(rani.project("Pribadi").await);
    let id = rani.begin_doc(own, "", "").await;
    let said = rani.remark(id, None, "@Rani @Dewi @kanal").await;
    all.now().await;
    assert!(
        [rani, dewi, budi]
            .iter()
            .all(|it| told(&all, it, said).is_none())
    );
    // Whoever began it and does not see it any more hears nothing.
    let id = dewi.begin_doc(in_channel(dalam), "", "").await;
    let first = rani.remark(id, None, "Hai").await;
    rani.act(removes(dalam, dewi.id)).await;
    let second = rani.remark(id, None, "Hai").await;
    rani.act(responds(first, "@Dewi")).await;
    let items = "SELECT count(*) FROM inbox_items WHERE doc_id = $1";
    let query = sqlx::query_scalar::<_, i64>(items).bind(i64::from(id));
    assert_eq!(query.fetch_one(&world.pool).await.unwrap(), 1);
    rani.act(adds(dalam, dewi.id)).await;
    all.now().await;
    let news = dewi.news().await;
    let news = news.iter().filter(|it| subject(it.source) == about_doc(id));
    let news: Vec<_> = news.map(|it| it.reason).collect();
    assert_eq!(news, [DocComment]);
    assert_eq!(told(&all, dewi, second), None);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_item_is_there_as_long_as_what_it_is_about(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let home = in_project(rani.project("Gudang").await);
    let id = rani.begin_doc(home, "", "satu").await;
    let mut all = Everyone::new(&world).await;
    let one = dewi.remark(id, None, "@Rani satu").await;
    let two = budi.remark(id, None, "dua").await;
    all.now().await;
    let was: Vec<_> = all.copy(rani).items_on(id).into_iter().copied().collect();
    assert_eq!(was.len(), 2);
    assert_eq!(all.copy(rani).counts().all, both(1, 1));
    // Read up to the first one only.
    rani.act(reads(about_doc(id), was[0].raised)).await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().all, both(1, 1));
    assert_eq!(all.copy(rani).counts().mentions, both(1, 0));

    dewi.act(Command::DeleteDocComment { comment: one }).await;
    all.now().await;
    assert_eq!(told(&all, rani, one), None);
    assert_eq!(all.copy(rani).counts().mentions, both(0, 0));
    rani.act(deletes_doc(id)).await;
    all.now().await;
    assert_eq!(all.copy(rani).items().count(), 0);
    assert_eq!(all.copy(rani).counts().all, both(0, 0));
    // Nothing is read that is not there.
    let last = rani.snapshot().await.seq;
    assert_eq!(rani.act(reads(about_doc(id), last)).await, last);
    dewi.act(Command::RestoreDoc { doc: id }).await;
    dewi.act(Command::RestoreDocComment { comment: one }).await;
    all.now().await;
    let now = rani.news().await;
    let mut expected = was.clone();
    expected[0].is_read = true;
    assert_eq!(now, expected, "as they were, and not raised");
    assert!(told(&all, rani, two).is_some());

    // Reading the document reads all of it, also what waits or was cleared.
    let up_to = all.copy(rani).cursor;
    rani.act(clears(&[was[1].id], true, up_to)).await;
    dewi.act(responds(one, "@Rani")).await;
    all.now().await;
    let up_to = all.copy(rani).cursor;
    rani.act(puts_off(&[was[0].id], Some(ahead(DAY)), up_to))
        .await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().later, both(1, 1));
    rani.act(reads(about_doc(id), all.copy(rani).cursor)).await;
    all.now().await;
    let unread = "SELECT count(*) FROM inbox_items WHERE NOT is_read";
    assert_eq!(world.number(unread).await, 0);
    // Of others nothing is touched.
    dewi.act(responds(one, "@Budi")).await;
    let last = rani.snapshot().await.seq;
    rani.act(reads(about_doc(id), last)).await;
    all.now().await;
    assert_eq!(all.copy(rani).counts().all.unread, 0);
    assert_eq!(all.copy(budi).counts().all, both(1, 1));
}

async fn message(person: &Person, id: MessageId) -> Message {
    let page = person.look_up(Load::Messages { messages: vec![id] }).await;
    let mut found = page.records.into_iter().filter_map(|it| match it {
        Record::Message(it) if it.id == id => Some(it),
        _ => None,
    });
    found.next().expect("they see it")
}

fn edits_message(message: MessageId, body: &str) -> Command {
    Command::EditMessage {
        message,
        body: body.to_owned(),
    }
}

async fn sends(person: &Person, new: NewMessage) -> MessageId {
    let id = new.id;
    person.act(Command::SendMessage(new)).await;
    id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_document_is_shown_in_a_message(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let dalam = rani.make_channel("dalam", true, &[dewi.id]).await;
    let direct = rani.start(&[budi.id]).await;
    let id = rani
        .begin_doc(in_channel(dalam), "Hadiah besar", "satu")
        .await;
    let mut all = Everyone::new(&world).await;
    let in_open = sends(rani, shows(umum, id)).await;
    let root = budi.say(umum, "Halo").await;
    let mut places = vec![in_open, sends(rani, shows(direct, id)).await];
    let in_thread = NewMessage {
        thread: Some(root),
        echo: Some(message_id()),
        ..shows(umum, id)
    };
    places.push(sends(rani, in_thread).await);
    all.now().await;
    for shown in &places {
        let link = message(rani, *shown).await.doc.unwrap();
        assert_eq!((link.doc, link.home), (id, in_channel(dalam)));
        assert_eq!(link.was, "Hadiah besar");
        let bare = message(budi, *shown).await;
        assert!(bare.doc.is_none() && bare.shares_doc);
    }
    // Not even the search says more.
    for words in ["Hadiah", ""] {
        let search = inupm_protocol::MessageSearch {
            words: words.to_owned(),
            author: Some(rani.id),
            ..inupm_protocol::MessageSearch::default()
        };
        let path = inupm_protocol::search::search_messages(budi.workspace);
        let request = budi.request(reqwest::Method::POST, &path);
        let request = request.body(serde_json::to_string(&search).unwrap());
        let found = request.send().await.unwrap().text().await.unwrap();
        assert!(!found.contains("Hadiah") && !found.contains(&id.get().to_string()));
    }

    // What it was called when it was shared stays, also when it is gone.
    let now = text_of(&rani.reads_doc(id).await.now);
    rani.act(writes(id, &now, &text("Hadiah kecil", "satu")))
        .await;
    rani.act(deletes_doc(id)).await;
    all.now().await;
    let link = message(dewi, in_open).await.doc.unwrap();
    assert_eq!((link.doc, &*link.was), (id, "Hadiah besar"));
    dewi.refused(Command::SendMessage(shows(umum, id)), UNAVAILABLE)
        .await;
    dewi.refused(Command::SendMessage(passes_on(umum, in_open)), UNAVAILABLE)
        .await;
    rani.act(Command::RestoreDoc { doc: id }).await;
    // It comes and goes with its message.
    rani.act(Command::DeleteMessage { message: in_open }).await;
    all.now().await;
    rani.act(Command::RestoreMessage { message: in_open }).await;
    all.now().await;
    assert_eq!(message(dewi, in_open).await.doc.unwrap().doc, id);

    // Words can come and go. The document stays.
    rani.act(edits_message(in_open, "Lihat ini")).await;
    assert_eq!(message(dewi, in_open).await.doc.unwrap().doc, id);
    rani.act(edits_message(in_open, "")).await;
    let known = message(budi, in_open).await;
    assert!(known.shares_doc);
    let empty = MessageContent::Text {
        body: String::new(),
        is_edited: true,
    };
    assert_eq!(known.content, empty);

    // What cannot be shown.
    let own = in_project(rani.project("Pribadi").await);
    let private = rani.begin_doc(own, "Gaji", "").await;
    for person in [rani, dewi] {
        person
            .refused(Command::SendMessage(shows(umum, private)), UNAVAILABLE)
            .await;
    }
    budi.refused(Command::SendMessage(shows(umum, id)), UNAVAILABLE)
        .await;
    let task = rani.plan(rani.project("Gudang").await, "Rak").await;
    let two = NewMessage {
        shares: Some(task),
        ..shows(umum, id)
    };
    rani.refused(Command::SendMessage(two), INVALID).await;
    let waits = schedules(shows(umum, id), ahead(DAY));
    rani.refused(waits, INVALID).await;
    // By hand it can be about a task all the same.
    rani.act(links(in_open, Some(task))).await;
    let known = message(dewi, in_open).await;
    assert!(known.doc.is_some() && !known.shares_task);
    assert_eq!(known.task.unwrap().task, task);
    all.now().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_document_is_passed_on_by_whoever_sees_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let dalam = rani.make_channel("dalam", true, &[dewi.id]).await;
    let id = rani.begin_doc(in_channel(dalam), "Lama", "satu").await;
    let bare = sends(rani, shows(umum, id)).await;
    let spoken = NewMessage {
        body: "Lihat ini".to_owned(),
        ..shows(umum, id)
    };
    let spoken = sends(rani, spoken).await;
    rani.act(writes(id, &text("Lama", "satu"), &text("Baru", "satu")))
        .await;
    for from in [bare, spoken] {
        let passed = sends(dewi, passes_on(umum, from)).await;
        let link = message(rani, passed).await.doc.unwrap();
        assert_eq!((link.doc, &*link.was), (id, "Baru"));
        let hidden = message(budi, passed).await;
        assert!(hidden.doc.is_none() && hidden.shares_doc);
    }
    // Budi has only the words, and of the other one nothing.
    let nothing = Command::SendMessage(passes_on(umum, bare));
    budi.refused(nothing, UNAVAILABLE).await;
    let passed = message(rani, sends(budi, passes_on(umum, spoken)).await).await;
    assert!(!passed.shares_doc && passed.doc.is_none());
    assert_eq!(passed.quote.unwrap().body, "Lihat ini");
    // What the command shows wins over what the message shows.
    let gudang = rani.project("Gudang").await;
    let other = budi.begin_doc(in_project(gudang), "Lain", "").await;
    let both = NewMessage {
        shares_doc: Some(other),
        ..passes_on(umum, bare)
    };
    let passed = message(rani, sends(dewi, both).await).await;
    assert_eq!(passed.doc.unwrap().doc, other);
    let task = rani.plan(gudang, "Rak").await;
    let both = NewMessage {
        shares: Some(task),
        ..passes_on(umum, bare)
    };
    let passed = message(rani, sends(dewi, both).await).await;
    assert!(passed.shares_task && !passed.shares_doc && passed.doc.is_none());
    // Once it is deleted, there are only words for everybody.
    rani.act(deletes_doc(id)).await;
    let nothing = Command::SendMessage(passes_on(umum, bare));
    dewi.refused(nothing, UNAVAILABLE).await;
    let passed = message(rani, sends(dewi, passes_on(umum, spoken)).await).await;
    assert!(!passed.shares_doc && passed.doc.is_none());
}
