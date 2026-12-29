//! Documents: who learns of one, who may do what with it, and the pages of its
//! older versions. Sections 89, 90, and 93 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{
    approvals::{Everyone, LAST},
    docs::*,
    inbox::*,
    work::*,
    *,
};
use inupm_protocol::{
    ChannelField, Command, ConversationId, DocCommentId, DocHome, DocId, InboxItem, Load, Message,
    MessageContent, MessageId, MessageSearch, Outcome, ProjectField, http, limits, search,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const TITLE: &str = "Rahasia-judul";
const BODY: &str = "Rahasia-satu\nRahasia-dua";

/// Whatever somebody finds in the messages, as it is written.
async fn found_by(person: &Person, words: &str) -> String {
    let search = MessageSearch {
        words: words.to_owned(),
        ..MessageSearch::default()
    };
    let path = search::search_messages(person.workspace);
    let request = person.request(reqwest::Method::POST, &path);
    let request = request.body(serde_json::to_string(&search).unwrap());
    let answer = request.send().await.unwrap();
    assert_eq!(answer.status(), 200);
    answer.text().await.unwrap()
}

/// What was made where somebody does not see it.
struct Hidden {
    home: DocHome,
    /// Documents, each with a comment. The second one is deleted.
    docs: [(DocId, DocCommentId); 2],
    shown: MessageId,
    is_shared: bool,
}

/// `writer` does everything there is to do with documents.
async fn everything(writer: &Person, home: DocHome, umum: ConversationId) -> Hidden {
    let id = writer.begin_doc(home, TITLE, BODY).await;
    let shares = shows(umum, id);
    let shown = shares.id;
    let answer = writer.try_to(Command::SendMessage(shares)).await;
    let call = "Rahasia @Rani @Dewi @Budi @kanal";
    let line = Some(passage(1, "Rahasia-dua"));
    let on_line = writer.remark(id, line, call).await;
    writer.rewrites(id, "Rahasia-nol\nRahasia-dua").await;
    writer
        .do_all(vec![
            responds(on_line, call),
            resolves(on_line, true),
            Command::DeleteDocComment { comment: on_line },
            Command::RestoreDocComment { comment: on_line },
        ])
        .await;
    writer.rewrites(id, "Rahasia-nol").await;
    let gone = writer.begin_doc(home, TITLE, BODY).await;
    let gone_too = writer.remark(gone, None, call).await;
    writer.act(deletes_doc(gone)).await;
    writer.act(deletes_doc(id)).await;
    writer.act(Command::RestoreDoc { doc: id }).await;
    Hidden {
        home,
        docs: [(id, on_line), (gone, gone_too)],
        shown,
        is_shared: answer == Outcome::Accepted,
    }
}

/// The same answer to everything, whether it is there or not.
async fn can_do_nothing(world: &World, outsider: &Person, hidden: &Hidden) {
    let was = [world.number(DOC_ROWS).await, world.number(LAST).await];
    let [one, other] = hidden.docs;
    let up_to = outsider.snapshot().await.seq;
    for person in [outsider, &world.sari] {
        let umum = person.channel("umum").await;
        for (doc, comment) in [one, other, (doc_id(), doc_comment_id())] {
            for command in every_command(doc, comment) {
                person.refused(command, UNAVAILABLE).await;
            }
            let shares = Command::SendMessage(shows(umum, doc));
            person.refused(shares, UNAVAILABLE).await;
            let command = creates_doc(doc, hidden.home, "Baru", "");
            person.refused(command, UNAVAILABLE).await;
            person.act(reads(about_doc(doc), up_to)).await;
        }
    }
    let now = [world.number(DOC_ROWS).await, world.number(LAST).await];
    assert_eq!(now, was, "nothing is left behind");
    let stranger = world.sari.in_workspace(outsider.workspace, world.sari.id);
    let delete = batch(vec![deletes_doc(one.0)]);
    assert_eq!(stranger.post(&delete).await.0, 404);
}

/// Nothing of what `writer` does in `home` reaches `outsider`, who does not see
/// it. Returns whether a message could show it.
async fn nothing_leaks(world: &World, writer: &Person, home: DocHome, outsider: &Person) -> bool {
    let sari = &world.sari;
    let umum = writer.channel("umum").await;
    let (mut copy, mut live) = outsider.inbox().await;
    let (mut other, mut elsewhere) = sari.inbox().await;
    let (before, was) = (copy.clone(), copy.counts());
    let hidden = everything(writer, home, umum).await;
    let shown = hidden.shown;
    let seq = writer.say_seq(umum).await;
    copy.follow_to(&mut live, seq).await;
    let seq = sari.say_seq(sari.channel("umum").await).await;
    other.follow_to(&mut elsewhere, seq).await;

    // Live, after an absence, anew, and by asking.
    copy.must_match(outsider).await;
    let mut late = before.clone();
    let mut again = outsider.follow(&before).await;
    late.follow_to(&mut again, copy.cursor).await;
    assert_eq!(late.records, copy.records);
    let (_, snapshot) = outsider.get(&http::snapshot(outsider.workspace)).await;
    let mut anew = outsider.copy().await;
    let mut loading = outsider.follow(&anew).await;
    let messages = vec![shown];
    anew.load(&mut loading, Load::Messages { messages }).await;
    for doc in [hidden.docs[0].0, hidden.docs[1].0, doc_id()] {
        let page = anew.load(&mut loading, Load::DocVersions { doc, before: None });
        let page = page.await;
        assert_eq!((page.versions, page.has_older), (Vec::new(), false));
    }
    for filter in LISTS {
        assert_eq!(whole(&mut anew, &mut loading, filter).await, []);
    }
    let secrets = hidden.docs.iter();
    let secrets = secrets.flat_map(|it| [it.0.get().to_string(), it.1.get().to_string()]);
    let mut secrets: Vec<_> = secrets.collect();
    let place = match home {
        DocHome::Channel { conversation } => conversation.get(),
        DocHome::Project { project } => project.get(),
        DocHome::Unknown => 0,
    };
    // A small number can stand for anything.
    if place > 1_000_000 {
        secrets.push(place.to_string());
    }
    let mut texts = vec![
        live.heard.clone(),
        again.heard.clone(),
        loading.heard.clone(),
    ];
    texts.extend([elsewhere.heard.clone(), snapshot]);
    texts.push(found_by(outsider, "Rahasia-judul").await);
    texts.push(found_by(outsider, "Halo").await);
    for text in &texts {
        assert!(!text.to_lowercase().contains("rahasia"), "{text}");
        for secret in &secrets {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
    assert_eq!(copy.counts(), was);
    assert_eq!(copy.docs().count() + copy.remarks().count(), 0);
    let told = "SELECT count(*) FROM inbox_items WHERE workspace_id = $1 AND member_id = $2";
    let query = sqlx::query_scalar::<_, i64>(told).bind(i64::from(outsider.workspace));
    let told = query.bind(i64::from(outsider.id)).fetch_one(&world.pool);
    assert_eq!(told.await.unwrap(), 0);
    if hidden.is_shared {
        let card = copy.message(shown).unwrap();
        let content = MessageContent::Text {
            body: String::new(),
            is_edited: false,
        };
        let mut bare = Message::new(shown, umum, card.position, writer.id, card.at, content);
        bare.shares_doc = true;
        assert_eq!(*card, bare);
    }
    can_do_nothing(world, outsider, &hidden).await;
    hidden.is_shared
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_private_channel_keeps_its_documents(pool: PgPool) {
    let world = World::new(pool).await;
    let (dewi, budi) = (&world.dewi, &world.budi);
    let dalam = dewi.make_channel("dalam", true, &[]).await;
    assert!(nothing_leaks(&world, dewi, in_channel(dalam), budi).await);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_owner_sees_no_private_channel_either(pool: PgPool) {
    let world = World::new(pool).await;
    let dalam = world.budi.make_channel("dalam", true, &[]).await;
    let (rani, budi) = (&world.rani, &world.budi);
    assert!(nothing_leaks(&world, budi, in_channel(dalam), rani).await);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_private_project_keeps_its_documents(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let own = rani.project("Pribadi").await;
    let is_shown = nothing_leaks(&world, rani, in_project(own), dewi).await;
    assert!(!is_shown, "a private one is never shown");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_guest_sees_only_what_they_are_in(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let kantor = rani.make_project("Kantor", "KT").await;
    let terbuka = rani.make_channel("terbuka", false, &[]).await;
    world.make_guest(budi).await;
    assert!(nothing_leaks(&world, rani, in_project(kantor), budi).await);
    assert!(nothing_leaks(&world, rani, in_channel(terbuka), budi).await);
    // Where they are, they write like everyone else.
    let umum = rani.channel("umum").await;
    let id = budi.begin_doc(in_channel(umum), "Tamu", "satu").await;
    rani.rewrites(id, "satu dua").await;
    budi.act(deletes_doc(id)).await;
}

/// Everybody sees an open channel, but only those in it write there.
#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_only_reads_cannot_write(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let terbuka = rani.make_channel("terbuka", false, &[]).await;
    let id = rani.begin_doc(in_channel(terbuka), "Rencana", "satu").await;
    let said = rani.remark(id, None, "Hai").await;
    assert_eq!(budi.reads_doc(id).await, rani.reads_doc(id).await);
    assert_eq!(budi.versions(id, None).await.0.len(), 1);
    let was = [world.number(DOC_ROWS).await, world.number(LAST).await];
    for command in every_command(id, said) {
        budi.refused(command, UNAVAILABLE).await;
    }
    let new = creates_doc(doc_id(), in_channel(terbuka), "", "");
    budi.refused(new, UNAVAILABLE).await;
    let now = [world.number(DOC_ROWS).await, world.number(LAST).await];
    assert_eq!(now, was);
    // Whoever may read it may show it.
    let umum = budi.channel("umum").await;
    budi.act(Command::SendMessage(shows(umum, id))).await;
    // Where only some may post, everyone in it still writes.
    let only_managers = ChannelField::Posting {
        value: inupm_protocol::Posting::Managers,
    };
    rani.act(adds(terbuka, budi.id)).await;
    rani.act(sets_channel(terbuka, only_managers)).await;
    budi.rewrites(id, "satu dua").await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_archived_home_is_only_read(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let kanal = rani.make_channel("arsip", false, &[dewi.id]).await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let shut = |is_archived| {
        [
            sets_channel(kanal, ChannelField::Archived { is_archived }),
            Command::ChangeProject {
                project: kantor,
                to: ProjectField::Archived { is_archived },
                only_if: None,
            },
        ]
    };
    for (nth, home) in [in_channel(kanal), in_project(kantor)]
        .into_iter()
        .enumerate()
    {
        let id = dewi.begin_doc(home, "Rencana", "satu").await;
        let said = dewi.remark(id, Some(passage(0, "satu")), "Hai").await;
        rani.act(shut(true)[nth].clone()).await;
        assert_eq!(dewi.reads_doc(id).await.now.body, "satu");
        assert_eq!(dewi.versions(id, None).await.0.len(), 1);
        for command in every_command(id, said) {
            dewi.refused(command, UNAVAILABLE).await;
        }
        dewi.refused(creates_doc(doc_id(), home, "", ""), UNAVAILABLE)
            .await;
        rani.act(shut(false)[nth].clone()).await;
        dewi.rewrites(id, "satu dua").await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_channels_and_projects_have_documents(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let two = rani.start(&[dewi.id]).await;
    let three = rani.start(&[dewi.id, budi.id]).await;
    let lain = world.sari.channel("umum").await;
    let foreign = world.sari.project("Lain").await;
    let was = [world.number(DOC_ROWS).await, world.number(LAST).await];
    for home in [
        in_channel(two),
        in_channel(three),
        in_channel(conversation_id()),
        in_channel(lain),
        in_project(project_id()),
        in_project(foreign),
    ] {
        rani.refused(creates_doc(doc_id(), home, "Rencana", ""), UNAVAILABLE)
            .await;
    }
    // Homes that a newer application may know, and those that are none.
    let known = batch(vec![creates_doc(doc_id(), in_channel(umum), "Rencana", "")]);
    let known = serde_json::to_string(&known).unwrap();
    let path = http::commands(rani.workspace);
    let send = async |body: String| {
        let request = rani.request(reqwest::Method::POST, &path).body(body);
        let answer = request.send().await.unwrap();
        (answer.status().as_u16(), answer.text().await.unwrap())
    };
    let unknown = known.replace("\"home\":\"channel\"", "\"home\":\"planet\"");
    assert_ne!(unknown, known);
    let (status, answer) = send(unknown).await;
    assert_eq!(status, 200);
    let answer: inupm_protocol::Answer = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer.outcome, refused(INVALID));
    let now = [world.number(DOC_ROWS).await, world.number(LAST).await];
    assert_eq!(now, was);
    // A number is taken wherever it was used, also after it was deleted.
    let id = rani.begin_doc(in_channel(umum), "Rencana", "").await;
    let gudang = in_project(rani.project("Gudang").await);
    dewi.refused(creates_doc(id, gudang, "Lain", ""), UNAVAILABLE)
        .await;
    rani.act(deletes_doc(id)).await;
    rani.refused(creates_doc(id, in_channel(umum), "Lagi", ""), UNAVAILABLE)
        .await;
    // Another company has its own numbers.
    let sari = &world.sari;
    sari.act(creates_doc(id, in_channel(lain), "Lain", ""))
        .await;
    rani.act(Command::RestoreDoc { doc: id }).await;
    assert_eq!(rani.reads_doc(id).await.now.title, "Rencana");
    assert_eq!(sari.reads_doc(id).await.now.title, "Lain");
}

/// Everything goes with the sight of its home, and comes back with it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_loses_the_home_loses_everything(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let dalam = rani.make_channel("dalam", true, &[dewi.id, budi.id]).await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let jalan = rani.make_channel("jalan", true, &[budi.id]).await;
    world.link(jalan, kantor).await;
    world.make_guest(budi).await;
    let mut all = Everyone::new(&world).await;
    let mut both = Vec::new();
    for home in [in_channel(dalam), in_project(kantor)] {
        let id = rani.begin_doc(home, "Rencana", "satu\ndua").await;
        let said = rani.remark(id, Some(passage(1, "dua")), "Hai @Budi").await;
        let card = shows(umum, id);
        let shown = card.id;
        rani.act(Command::SendMessage(card)).await;
        both.push((id, said, shown));
    }
    all.now().await;
    assert_eq!(all.copy(budi).counts().all.rows, 2);
    let places = [dalam, jalan];
    for (nth, (id, said, shown)) in both.iter().copied().enumerate() {
        assert!(all.copy(budi).message(shown).unwrap().doc.is_some());
        rani.act(removes(places[nth], budi.id)).await;
        // While they are away, all of it changes.
        rani.rewrites(id, "nol\nsatu\ndua").await;
        rani.act(responds(said, "Lagi @Budi")).await;
        all.now().await;
        let copy = all.copy(budi);
        assert!(copy.doc(id).is_none() && copy.remark(said).is_none());
        assert_eq!(copy.items_on(id), [] as [&InboxItem; 0]);
        assert_eq!(copy.counts().all.rows, 1);
        let card = copy.message(shown).unwrap();
        assert!(card.doc.is_none() && card.shares_doc);
        assert_eq!(budi.versions(id, None).await, (Vec::new(), false));
        rani.act(adds(places[nth], budi.id)).await;
        all.now().await;
        let copy = all.copy(budi);
        assert_eq!(copy.doc(id).unwrap().now.body, "nol\nsatu\ndua");
        assert_eq!(copy.remark(said).unwrap().answers.len(), 1);
        assert_eq!(copy.place(said), Some(2));
        assert_eq!(copy.counts().all.rows, 2);
        // They come up again in the list, which the application asks for.
        let news = budi.news().await;
        assert!(news.iter().any(|it| subject(it.source) == about_doc(id)));
    }
}

/// A document that somebody began and left without a word.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_blank_one_goes_only_while_it_is_blank(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let blank = rani.begin_doc(home, "", "").await;
    dewi.act(drops_if_blank(blank)).await;
    assert!(rani.copy().await.doc(blank).is_none());
    // Nothing but empty lines is no word either.
    let blank = rani.begin_doc(home, "", " \n\n").await;
    rani.act(drops_if_blank(blank)).await;
    assert!(rani.copy().await.doc(blank).is_none());

    let titled = rani.begin_doc(home, "Judul", "").await;
    let written = rani.begin_doc(home, "", "kata").await;
    // Two people wrote, although nothing is left of it.
    let older = rani.begin_doc(home, "", "kata").await;
    dewi.rewrites(older, "").await;
    let said = rani.begin_doc(home, "", "").await;
    let comment = dewi.remark(said, None, "Kapan?").await;
    let seq = rani.snapshot().await.seq;
    for doc in [titled, written, older, said] {
        assert_eq!(rani.act(drops_if_blank(doc)).await, seq);
        assert!(rani.copy().await.doc(doc).is_some());
    }
    dewi.act(Command::DeleteDocComment { comment }).await;
    rani.act(drops_if_blank(said)).await;
    assert!(rani.copy().await.doc(said).is_none());
    // Of one that has words, the plain command removes them.
    rani.act(deletes_doc(written)).await;
    rani.act(Command::RestoreDoc { doc: written }).await;
    assert_eq!(rani.reads_doc(written).await.now.body, "kata");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_home_has_only_so_many(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = in_channel(rani.channel("umum").await);
    let gudang = in_project(rani.project("Gudang").await);
    let first = rani.begin_doc(umum, "Pertama", "").await;
    rani.begin_doc(gudang, "Lain", "").await;
    let more = "INSERT INTO docs (workspace_id, id, conversation_id, author_id, title, body,
            written_by, from_at, written_at)
        SELECT workspace_id, n, conversation_id, author_id, 'Isi', '', author_id, now(), now()
        FROM docs, generate_series(1, 998) AS n WHERE title = 'Pertama'";
    world.run(more).await;
    let last = rani.begin_doc(umum, "Terakhir", "").await;
    rani.refused(creates_doc(doc_id(), umum, "", ""), FULL)
        .await;
    // Each home has its own, and what is deleted does not count.
    rani.begin_doc(gudang, "Masih", "").await;
    rani.act(deletes_doc(first)).await;
    rani.begin_doc(umum, "Ganti", "").await;
    rani.refused(Command::RestoreDoc { doc: first }, FULL).await;
    rani.act(deletes_doc(last)).await;
    rani.act(Command::RestoreDoc { doc: first }).await;
    let count = "SELECT count(*) FROM docs WHERE deleted_at IS NULL AND conversation_id > 0";
    assert_eq!(
        world.number(count).await,
        i64::try_from(limits::DOCS).unwrap()
    );
}

/// Older versions as SQL writes them, each one letter repeated so many times.
async fn fill(world: &World, doc: DocId, count: i32, letter: &str, length: i32) {
    let more = "INSERT INTO doc_versions (workspace_id, doc_id, number, title, body, written_by,
            from_at, written_at)
        SELECT workspace_id, id, n, 'Versi ' || n, repeat($3, $4), author_id, from_at, written_at
        FROM docs, generate_series(1, $2) AS n WHERE id = $1";
    let query = sqlx::query(more).bind(i64::from(doc)).bind(count);
    let query = query.bind(letter).bind(length);
    query.execute(&world.pool).await.unwrap();
    let number = "UPDATE docs SET number = $2 WHERE id = $1";
    let query = sqlx::query(number).bind(i64::from(doc)).bind(count + 1);
    query.execute(&world.pool).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn older_versions_come_page_by_page(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let home = in_channel(rani.channel("umum").await);
    let id = rani.begin_doc(home, "Rencana", "satu").await;
    let numbers = async |doc, before| {
        let (versions, has_older) = dewi.versions(doc, before).await;
        let numbers: Vec<_> = versions.iter().map(|it| it.number).collect();
        (numbers, has_older)
    };
    assert_eq!(numbers(id, None).await, (vec![1], false));
    dewi.rewrites(id, "satu dua").await;
    let (versions, _) = dewi.versions(id, None).await;
    let texts: Vec<_> = versions.iter().map(|it| &*it.body).collect();
    assert_eq!(texts, ["satu dua", "satu"]);
    assert_eq!([versions[0].by, versions[1].by], [dewi.id, rani.id]);
    // The first is the one that the document has.
    assert_eq!(versions[0], dewi.reads_doc(id).await.now);

    let many = rani.begin_doc(home, "Banyak", "").await;
    fill(&world, many, 120, "a", 5).await;
    let down = |from: u32, to: u32| (to..=from).rev().collect::<Vec<_>>();
    assert_eq!(numbers(many, None).await, (down(121, 72), true));
    assert_eq!(numbers(many, Some(72)).await, (down(71, 22), true));
    assert_eq!(numbers(many, Some(51)).await, (down(50, 1), false));
    assert_eq!(numbers(many, Some(22)).await, (down(21, 1), false));
    for before in [0, 1] {
        assert_eq!(numbers(many, Some(before)).await, (vec![], false));
    }
    assert_eq!(numbers(many, Some(u32::MAX)).await.0[0], 121);
    // One that went leaves a hole.
    world
        .run("DELETE FROM doc_versions WHERE number = 70")
        .await;
    let (page, _) = numbers(many, Some(72)).await;
    assert_eq!(page[..2], [71, 69]);

    // 400,000 bytes each: the second goes above the end of the page.
    let large = rani.begin_doc(home, "Besar", "").await;
    fill(&world, large, 5, "🙂", 100_000).await;
    assert_eq!(numbers(large, None).await, (vec![6, 5, 4], true));
    assert_eq!(numbers(large, Some(4)).await, (vec![3, 2], true));
    assert_eq!(numbers(large, Some(2)).await, (vec![1], false));

    // Nobody turns the pages of one that is deleted, or in another company.
    rani.act(deletes_doc(many)).await;
    assert_eq!(numbers(many, None).await, (vec![], false));
    let sari = &world.sari;
    assert_eq!(sari.versions(id, None).await, (Vec::new(), false));
}
