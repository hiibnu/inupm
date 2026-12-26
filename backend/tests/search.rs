//! Looking for messages and files: what is found, and what nobody may hear of.
#![cfg(debug_assertions)]

mod common;

use std::time::Duration;

use common::{
    device::{MALFORMED, NOT_THERE, Refusal, TOO_MANY},
    files::*,
    *,
};
use inupm_protocol::{
    Command, FileKind, FilePurpose, FileSearch, FoundFiles, FoundMessages, Has, MessageId,
    MessageSearch, NewMessage, Timestamp, search,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;
use tokio::time::sleep;

impl Person {
    async fn try_find(&self, wanted: &MessageSearch) -> Result<FoundMessages, Refusal> {
        let path = search::search_messages(self.workspace);
        loop {
            match self.ask_json(&path, wanted).await {
                Err(TOO_MANY) => sleep(Duration::from_millis(500)).await,
                answer => return answer,
            }
        }
    }

    async fn find(&self, wanted: &MessageSearch) -> Vec<MessageId> {
        let found = self.try_find(wanted).await.unwrap();
        let ids: Vec<_> = found.messages.iter().map(|it| it.id).collect();
        if wanted.before.is_none() && found.next.is_none() {
            assert_eq!(usize::try_from(found.count).unwrap(), ids.len());
        }
        ids
    }

    async fn find_words(&self, words: &str) -> Vec<MessageId> {
        self.find(&words_of(words)).await
    }

    async fn try_find_files(&self, wanted: &FileSearch) -> Result<FoundFiles, Refusal> {
        let path = search::search_files(self.workspace);
        loop {
            match self.ask_json(&path, wanted).await {
                Err(TOO_MANY) => sleep(Duration::from_millis(500)).await,
                answer => return answer,
            }
        }
    }

    async fn find_files(&self, wanted: &FileSearch) -> Vec<String> {
        let found = self.try_find_files(wanted).await.unwrap();
        assert_eq!(usize::try_from(found.count).unwrap(), found.files.len());
        found.files.into_iter().map(|it| it.file.name).collect()
    }
}

fn words_of(words: &str) -> MessageSearch {
    MessageSearch {
        words: words.to_owned(),
        ..MessageSearch::default()
    }
}

const NOTHING: [MessageId; 0] = [];

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_finds_what_they_do_not_see(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let open = rani.make_channel("terbuka", false, &[dewi.id]).await;
    let direct = rani.start(&[dewi.id]).await;
    let foreign = sari.channel("umum").await;
    let mut hidden = Vec::new();
    for place in [keuangan, direct] {
        let file = rani.upload_text("Rahasia gaji.xlsx").await;
        hidden.push(rani.send_files(place, "Rahasia gaji", &[file]).await);
    }
    let shown = rani.say(umum, "Bukan rahasia").await;
    let open_one = rani.say(open, "Rahasia terbuka").await;
    let there = sari.say(foreign, "Rahasia dagang").await;
    let everything = [&[open_one, shown], &hidden[..]].concat();
    let mut found = rani.find_words("rahasia").await;
    found.sort();
    let mut expected = everything.clone();
    expected.sort();
    assert_eq!(found, expected);
    // A place, an author, or a project out of sight is as good as missing.
    let of_budi = budi.find_words("rahasia").await;
    assert!(of_budi.contains(&shown));
    assert!(!hidden.iter().any(|it| of_budi.contains(it)));
    assert_eq!(sari.find_words("rahasia").await, [there]);
    for place in [keuangan, direct, foreign, conversation_id()] {
        let there = MessageSearch {
            place: Some(place),
            ..words_of("rahasia")
        };
        assert_eq!(budi.find(&there).await, NOTHING);
        let blank = MessageSearch {
            place: Some(place),
            ..MessageSearch::default()
        };
        assert_eq!(budi.find(&blank).await, NOTHING);
        let files = FileSearch {
            place: Some(place),
            ..FileSearch::default()
        };
        assert_eq!(budi.find_files(&files).await, [""; 0]);
    }
    let by = |author| MessageSearch {
        author: Some(author),
        ..words_of("gaji")
    };
    assert_eq!(budi.find(&by(rani.id)).await, NOTHING);
    assert_eq!(budi.find(&by(sari.id)).await, NOTHING);
    assert_eq!(budi.find_files(&FileSearch::default()).await, [""; 0]);
    assert_eq!(dewi.find_files(&FileSearch::default()).await.len(), 2);

    // The records are what this reader would be sent.
    let passed = passes_on(umum, hidden[0]);
    let passed_id = passed.id;
    dewi.act(Command::SendMessage(passed)).await;
    let copy = budi.copy().await;
    let found = budi.try_find(&words_of("gaji")).await.unwrap();
    assert_eq!(found.messages.len(), 1);
    assert_eq!(Some(&found.messages[0]), copy.message(passed_id));
    assert_eq!(found.messages[0].quote.as_ref().unwrap().source, None);
    let of_dewi = dewi.try_find(&words_of("gaji")).await.unwrap();
    let passed = of_dewi.messages.iter().find(|it| it.id == passed_id);
    let source = passed.unwrap().quote.as_ref().unwrap().source.unwrap();
    assert_eq!(source.message, hidden[0]);

    // Gone with the right, and with the message.
    dewi.act(removes(keuangan, dewi.id)).await;
    assert!(!dewi.find_words("gaji").await.contains(&hidden[0]));
    rani.act(Command::DeleteMessage { message: hidden[1] })
        .await;
    assert!(!rani.find_words("gaji").await.contains(&hidden[1]));
    let set_guest = "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2";
    world.sql(set_guest, budi.id).await;
    assert!(!budi.find_words("terbuka").await.contains(&open_one));
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    let gone = budi.try_find(&words_of("rahasia")).await;
    assert!(matches!(gone, Err((401 | 404, _))), "{gone:?}");
    // Someone of another company asks here.
    let mut other = sari.clone();
    other.workspace = rani.workspace;
    let refused = other.try_find(&words_of("rahasia")).await;
    assert_eq!(refused, Err(NOT_THERE));
    let refused = other.try_find_files(&FileSearch::default()).await;
    assert_eq!(refused, Err(NOT_THERE));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn words_are_found_as_people_write_them(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let mut said = Vec::new();
    for body in [
        "Pertanggungjawaban keuangan Jum'at ini",
        "Diskon 100% untuk pembeli_baru di C:\\data",
        "KAFÉ İSTANBUL Straße ΟΔΟΣ",
        "Lihat https://inupm.example/a?b=1",
        "a b c ku",
        "*te*bal dan `kode`",
        "会議は明日です",
    ] {
        said.push(rani.say(umum, body).await);
    }
    for (typed, nth) in [
        ("pertanggung", 0),
        ("JAWABAN keuangan", 0),
        ("ini jum", 0),
        ("jum'at", 0),
        ("100%", 1),
        ("pembeli_baru", 1),
        ("c:\\data", 1),
        ("kafé", 2),
        ("istanbul", 2),
        ("straße", 2),
        ("οδος", 2),
        ("ΟΔΟΣ", 2),
        ("inupm.example", 3),
        ("ku", 4),
        ("tebal", usize::MAX),
        ("kode", 5),
        ("会議", 6),
        ("明", usize::MAX),
        ("会", 6),
        ("keuangan diskon", usize::MAX),
        ("tidak", usize::MAX),
        ("u_angan", usize::MAX),
        ("100_", 1),
    ] {
        let found = rani.find_words(typed).await;
        let expected: Vec<_> = said.get(nth).copied().into_iter().collect();
        assert_eq!(found, expected, "{typed}");
    }
    // One letter counts where a word begins.
    assert_eq!(rani.find_words("c k").await, [said[4]]);
    assert_eq!(rani.find_words("u").await, [said[1]]);

    for wrong in [
        words_of("%"),
        words_of("' _ \\"),
        words_of(&"a".repeat(201)),
        MessageSearch::default(),
        words_of("  "),
        MessageSearch {
            has: Some(Has::Unknown),
            ..words_of("a")
        },
        MessageSearch {
            from: Some(Timestamp::from_unix_millis(5)),
            until: Some(Timestamp::from_unix_millis(5)),
            ..words_of("a")
        },
    ] {
        assert_eq!(rani.try_find(&wrong).await, Err(MALFORMED), "{wrong:?}");
    }
    let wrong = FileSearch {
        words: "%".to_owned(),
        ..FileSearch::default()
    };
    assert_eq!(rani.try_find_files(&wrong).await, Err(MALFORMED));
    // A message says whether it was found by its files or its quote as well.
    let file = rani.upload_text("Anggaran_2026.pdf").await;
    let with_file = rani.send_files(umum, "", &[file]).await;
    let passed = passes_on(umum, with_file);
    let passed_id = passed.id;
    rani.act(Command::SendMessage(passed)).await;
    assert_eq!(
        rani.find_words("anggaran 2026").await,
        [passed_id, with_file]
    );
    let has = |has| MessageSearch {
        has: Some(has),
        ..MessageSearch::default()
    };
    assert_eq!(rani.find(&has(Has::File)).await, [passed_id, with_file]);
    assert_eq!(rani.find(&has(Has::Link)).await, [said[3]]);
    // Taken out, it is not found any more, and put back it is.
    rani.act(Command::EditMessage {
        message: with_file,
        body: "Lihat".to_owned(),
    })
    .await;
    let message = with_file;
    rani.act(Command::RemoveFile { message, file }).await;
    assert_eq!(rani.find_words("anggaran").await, [passed_id]);
    rani.act(Command::RestoreFile { message, file }).await;
    assert_eq!(rani.find_words("anggaran").await.len(), 2);
    rani.act(Command::EditMessage {
        message: said[0],
        body: "Lain".to_owned(),
    })
    .await;
    assert_eq!(rani.find_words("pertanggung").await, NOTHING);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn pages_go_on_from_a_place(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let root = rani.say(umum, "Mulai").await;
    // Many at the same moment, and more than anyone counts.
    let many = "
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
        SELECT m.workspace_id, n, m.conversation_id, 100000 + n, m.author_id,
            timestamptz '2026-01-01' + n / 7 * interval '1 minute', 'kata ' || n
        FROM messages m, generate_series(1, 1205) AS n
        WHERE m.workspace_id = $1 AND m.id = $2
    ";
    world.sql(many, root).await;
    let mut wanted = words_of("kata");
    let mut found = Vec::new();
    let mut pages = 0;
    loop {
        let page = rani.try_find(&wanted).await.unwrap();
        assert_eq!(page.count, if pages == 0 { 1_000 } else { 0 });
        found.extend(page.messages.iter().map(|it| i64::from(it.id)));
        pages += 1;
        if pages == 2 {
            // Something goes and something comes between two pages.
            let delete = "UPDATE messages SET deleted_at = now()
                WHERE workspace_id = $1 AND conversation_id = $2 AND id IN (1200, 1000)";
            world.sql(delete, umum).await;
            rani.say(umum, "kata baru").await;
        }
        if page.next.is_none() || pages == 5 {
            break;
        }
        wanted.before = page.next;
    }
    let expected: Vec<_> = (1..=1205).rev().take(150).map(i64::from).collect();
    assert_eq!(found, expected);

    // Days: the first one counts, the last one does not.
    let start = 1_767_225_600_000;
    let days = MessageSearch {
        from: Some(Timestamp::from_unix_millis(start)),
        until: Some(Timestamp::from_unix_millis(start + 2 * 60_000)),
        ..MessageSearch::default()
    };
    let ids = rani.find(&days).await;
    let ids: Vec<_> = ids.iter().map(|it| it.get()).collect();
    assert_eq!(ids, (1..=13).rev().collect::<Vec<_>>());

    // Answers only where they are asked for, and echoes everywhere.
    let quiet = dewi.reply(umum, root).await;
    let loud = NewMessage {
        echo: Some(message_id()),
        ..replies(message_id(), umum, root)
    };
    let loud_id = loud.id;
    dewi.act(Command::SendMessage(loud)).await;
    assert_eq!(rani.find_words("balasan").await, [loud_id, quiet]);
    let timeline = MessageSearch {
        is_timeline_only: true,
        place: Some(umum),
        ..words_of("balasan")
    };
    assert_eq!(rani.find(&timeline).await, [loud_id]);
    let of_dewi = MessageSearch {
        author: Some(dewi.id),
        ..MessageSearch::default()
    };
    assert_eq!(rani.find(&of_dewi).await, [loud_id, quiet]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn files_are_found_by_name_and_by_sender(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let gudang = rani.project("Gudang").await;
    let pribadi = rani.project("Pribadi").await;
    let [plan, sheet, photo] = [
        rani.upload_text("Rencana_100%.pdf").await,
        dewi.upload_text("Stok.xlsx").await,
        rani.upload("Gedung.PNG", FilePurpose::Message, &png(9, 9))
            .await,
    ];
    let source = rani.send_files(umum, "", &[plan, photo]).await;
    dewi.send_files(keuangan, "", &[sheet]).await;
    rani.act(Command::SendMessage(passes_on(keuangan, source)))
        .await;
    let words = |words: &str| FileSearch {
        words: words.to_owned(),
        ..FileSearch::default()
    };
    let all = ["Stok.xlsx", "Gedung.PNG", "Rencana_100%.pdf"];
    let mut found = rani.find_files(&FileSearch::default()).await;
    found.sort();
    let mut expected = all;
    expected.sort_unstable();
    assert_eq!(found, expected, "what was passed on is there once");
    assert_eq!(rani.find_files(&words("100%")).await, ["Rencana_100%.pdf"]);
    assert_eq!(rani.find_files(&words("dewi")).await, ["Stok.xlsx"]);
    assert_eq!(rani.find_files(&words("rani gedung")).await, ["Gedung.PNG"]);
    assert_eq!(budi.find_files(&words("dewi")).await, [""; 0]);
    let of_kind = |kind| FileSearch {
        kind: Some(kind),
        ..FileSearch::default()
    };
    for (kind, name) in [
        (FileKind::Picture, "Gedung.PNG"),
        (FileKind::Document, "Rencana_100%.pdf"),
        (FileKind::Sheet, "Stok.xlsx"),
    ] {
        assert_eq!(rani.find_files(&of_kind(kind)).await, [name]);
    }
    assert_eq!(rani.find_files(&of_kind(FileKind::Media)).await, [""; 0]);
    let by = FileSearch {
        by: Some(dewi.id),
        ..FileSearch::default()
    };
    assert_eq!(rani.find_files(&by).await, ["Stok.xlsx"]);
    // The list beside a conversation has what was passed on to it.
    let beside = FileSearch {
        place: Some(keuangan),
        ..FileSearch::default()
    };
    assert_eq!(rani.find_files(&beside).await.len(), 3);
    assert_eq!(budi.find_files(&beside).await, [""; 0]);

    let link = "UPDATE conversations SET project_id = $2 WHERE workspace_id = $1 AND name = $3";
    for (project, name) in [(gudang, "umum"), (pribadi, "keuangan")] {
        let query = sqlx::query(link).bind(i64::from(rani.workspace));
        let query = query.bind(i64::from(project)).bind(name);
        query.execute(&world.pool).await.unwrap();
    }
    let of = |project| FileSearch {
        project: Some(project),
        ..FileSearch::default()
    };
    assert_eq!(budi.find_files(&of(gudang)).await.len(), 2);
    assert_eq!(rani.find_files(&of(pribadi)).await, ["Stok.xlsx"]);
    // Dewi sees the channel, but not that it belongs to a project.
    assert_eq!(dewi.find_files(&of(pribadi)).await, [""; 0]);

    // In pages, with several files in one message.
    for nth in 0..5 {
        let mut files = Vec::new();
        for of_ten in 0..10 {
            files.push(budi.upload_text(&format!("lembar-{nth}{of_ten}")).await);
        }
        budi.send_files(umum, "", &files).await;
    }
    let mut wanted = words("lembar");
    let first = rani.try_find_files(&wanted).await.unwrap();
    assert_eq!((first.files.len(), first.count), (30, 50));
    wanted.before = first.next;
    let second = rani.try_find_files(&wanted).await.unwrap();
    assert_eq!((second.files.len(), second.count), (20, 0));
    assert_eq!(second.next, None);
    let mut names: Vec<_> = [first.files, second.files]
        .concat()
        .into_iter()
        .map(|it| it.file.name)
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 50);
    // Deleted with the message.
    rani.act(Command::DeleteMessage { message: source }).await;
    assert_eq!(rani.find_files(&words("gedung")).await, [""; 0]);
    assert_eq!(rani.find_files(&beside).await.len(), 3);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_to_searching(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let path = search::search_messages(rani.workspace);
    let ask = async |person: &Person, words: &str| {
        let answer: Result<FoundMessages, _> = person.ask_json(&path, &words_of(words)).await;
        answer
    };
    let mut refused = 0;
    for _ in 0..30 {
        refused += usize::from(ask(rani, "a").await == Err(TOO_MANY));
    }
    assert!((1..=10).contains(&refused), "{refused}");
    ask(dewi, "a").await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_log_tells_nothing_of_files_and_searches(pool: PgPool) {
    logs::listen();
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let umum = rani.channel("umum").await;
    let file = rani.upload_text("berkasnaga.pdf").await;
    rani.send_files(umum, "kalimatnaga", &[file]).await;
    rani.find_words("katanaga").await;
    let files = FileSearch {
        words: "carinaga".to_owned(),
        ..FileSearch::default()
    };
    rani.find_files(&files).await;
    rani.try_find(&words_of(&"naga".repeat(99)))
        .await
        .unwrap_err();
    // Also when something goes wrong: the bytes are not where they should be.
    for name in world.objects() {
        std::fs::remove_file(world.folder.join(name)).unwrap();
    }
    let path = inupm_protocol::files::file(rani.workspace, file);
    let answer = rani.request(reqwest::Method::GET, &path).send().await;
    let broken = answer.unwrap().bytes().await;
    assert!(broken.is_err() || broken.unwrap().is_empty());
    world.restart().await;
    world.stop().await;
    let log = logs::all();
    let said = log.lines().filter(|it| it.contains(" inupm_server"));
    let said: Vec<_> = said.collect();
    assert_ne!(said.len(), 0);
    let folder = world.folder.to_str().unwrap();
    for word in ["naga", folder, &rani.token] {
        let told = said.iter().find(|it| it.contains(word));
        assert_eq!(told, None, "{word}");
    }
}

/// Prints how long a search takes from the question to the last byte of the
/// answer, in a workspace where much was said.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "a measurement, about half a minute"]
async fn how_long_it_takes_with_much_to_look_through(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let umum = rani.channel("umum").await;
    for nth in 0..18 {
        rani.make_channel(&format!("kanal-{nth}"), nth % 2 == 0, &[world.dewi.id])
            .await;
    }
    // Words of three to nine letters. A few of them are in nearly everything,
    // and most are rare, as in what people write.
    let words = "
        CREATE UNLOGGED TABLE words AS
        SELECT n, (
            SELECT string_agg(substr('kmtpsbdrlngjhwyc', 1 + abs(hashint8(n * 31 + at)) % 16, 1)
                || substr('aiueoaiaeu', 1 + abs(hashint8(n * 37 + at)) % 10, 1), '')
            FROM generate_series(1, 2 + n % 3) AS at
        ) AS word
        FROM generate_series(1::bigint, 20000) AS n
    ";
    sqlx::query(words).execute(&world.pool).await.unwrap();
    let index = "CREATE UNIQUE INDEX ON words (n)";
    sqlx::query(index).execute(&world.pool).await.unwrap();
    let messages = "
        WITH places AS (
            SELECT id, row_number() OVER (ORDER BY id) - 1 AS nth, count(*) OVER () AS count
            FROM conversations WHERE workspace_id = $1
        ), people AS (
            SELECT id, row_number() OVER (ORDER BY id) - 1 AS nth FROM members
            WHERE workspace_id = $1
        )
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
        SELECT $1, n, places.id, 1000 + n, people.id, now() - (200000 - n) * interval '3 minutes', (
            SELECT string_agg(word, ' ') FROM (
                SELECT 1 + floor(19999 * power(random(), 4))::bigint AS at
                FROM generate_series(1, 4 + n % 20)
            ) picked JOIN words ON words.n = picked.at
        ) || CASE WHEN n % 50000 = 7 THEN ' zamrud khatulistiwa' ELSE '' END
        FROM generate_series(1::bigint, 200000) AS n
        JOIN places ON places.nth = n % places.count
        JOIN people ON people.nth = n / 7 % 3
    ";
    let began = std::time::Instant::now();
    let workspace = i64::from(rani.workspace);
    let query = sqlx::query(messages).bind(workspace);
    query.execute(&world.pool).await.unwrap();
    println!("200,000 messages written in {:.1?}", began.elapsed());
    let files = "
        WITH made AS (
            INSERT INTO files (workspace_id, id, uploader_id, name, size, kind, purpose, finished_at)
            SELECT workspace_id, id, author_id,
                split_part(body, ' ', 1) || '_' || split_part(body, ' ', 2) || '.pdf', 1000,
                'document', 'message', now()
            FROM messages WHERE workspace_id = $1 AND id <= 200000 AND id % 10 = 0
            RETURNING workspace_id, id
        )
        INSERT INTO message_files (workspace_id, message_id, file_id, place, is_quoted)
        SELECT workspace_id, id, id, 0, false FROM made
    ";
    let query = sqlx::query(files).bind(workspace);
    query.execute(&world.pool).await.unwrap();
    let names = "UPDATE messages m SET file_names = f.name FROM files f
        WHERE m.workspace_id = $1 AND f.workspace_id = $1 AND f.id = m.id";
    let query = sqlx::query(names).bind(workspace);
    query.execute(&world.pool).await.unwrap();
    sqlx::query("ANALYZE").execute(&world.pool).await.unwrap();
    let word = async |n: i64| {
        let word = "SELECT word FROM words WHERE n = $1";
        let query = sqlx::query_scalar::<_, String>(word).bind(n);
        query.fetch_one(&world.pool).await.unwrap()
    };
    let (common, usual, rare) = (word(1).await, word(300).await, word(19_000).await);
    let both = format!("{common} {usual}");
    let shapes = [
        ("four of all", "khatulistiwa"),
        ("rare", &rare),
        ("usual", &usual),
        ("common", &common),
        ("common and usual", &both),
        ("not there", "xqzxqz"),
        ("three letters, not there", "xqz"),
        ("two letters, common", "ka"),
        ("two letters, not there", "qx"),
        ("one letter, common", "k"),
        ("one letter, not there", "q"),
        ("common and not there", &format!("{common} qx")),
    ];
    let mut wanted: Vec<_> = shapes
        .iter()
        .map(|(name, words)| (*name, words_of(words)))
        .collect();
    let in_umum = Some(umum);
    wanted.push((
        "in one place, two letters, not there",
        MessageSearch {
            place: in_umum,
            ..words_of("qx")
        },
    ));
    wanted.push((
        "in one place, common",
        MessageSearch {
            place: in_umum,
            ..words_of(&common)
        },
    ));
    wanted.push((
        "links",
        MessageSearch {
            has: Some(Has::Link),
            ..MessageSearch::default()
        },
    ));
    wanted.push((
        "files of one person",
        MessageSearch {
            has: Some(Has::File),
            author: Some(rani.id),
            ..MessageSearch::default()
        },
    ));
    for person in [rani, budi] {
        println!(
            "{} sees more or less:",
            if person.id == rani.id { "Rani" } else { "Budi" }
        );
        for (name, wanted) in &wanted {
            let mut times = Vec::new();
            let mut count = 0;
            for _ in 0..3 {
                sleep(Duration::from_millis(510)).await;
                let began = std::time::Instant::now();
                count = person.try_find(wanted).await.unwrap().count;
                times.push(began.elapsed().as_millis());
            }
            println!("  {name}: {count} found, {times:?} ms");
        }
    }
    for (name, words) in [
        ("all files", ""),
        ("a name", &rare),
        ("a common name", &common),
        ("a person", "dewi"),
        ("not there", "xqzxqz"),
        ("two letters, not there", "qx"),
    ] {
        let wanted = FileSearch {
            words: words.to_owned(),
            ..FileSearch::default()
        };
        sleep(Duration::from_millis(510)).await;
        let began = std::time::Instant::now();
        let count = rani.try_find_files(&wanted).await.unwrap().count;
        let took = began.elapsed().as_millis();
        println!("  files, {name}: {count} found, {took} ms");
    }
    // What a message costs with the index there.
    let began = std::time::Instant::now();
    for _ in 0..50 {
        rani.say(umum, "Rapat besok pagi jam sembilan di gudang")
            .await;
    }
    println!("  one message sent: {:.1?}", began.elapsed() / 50);
    let size = "SELECT pg_total_relation_size('messages') / 1048576";
    println!("  messages with indexes: {} MiB", world.number(size).await);
}
