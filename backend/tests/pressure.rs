//! Someone who tries to use up what everyone needs, or to leave it broken.
#![cfg(debug_assertions)]

mod common;

use std::{
    io::{Read as _, Write as _},
    net::TcpStream,
    time::{Duration, Instant},
};

use common::{files::*, *};
use inupm_protocol::{
    Access, Command, CommandId, Emoji, ErrorCode, FileId, FilePurpose, Load, Membership,
    MessageSearch, NewFile, NewWorkspace, Outcome, PROTOCOL, RefusalReason, ServerFrame, files,
    http, search, workspaces,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;
use tokio::time::{sleep, timeout};

const TOO_MANY: (u16, ErrorCode) = (429, ErrorCode::TooMany);

async fn until(what: &str, is_done: impl AsyncFn() -> bool) {
    let wait = async {
        while !is_done().await {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, wait).await.expect(what);
}

/// A part on its way, of which only `bytes` arrive for now.
async fn begin_part(who: &Person, file: FileId, whole: &[u8], bytes: usize) -> TcpStream {
    let address = who.address();
    let path = files::part(who.workspace, file, 0);
    let head = format!(
        "PUT {path} HTTP/1.1\r\nhost: it\r\nauthorization: Bearer {}\r\n{}: {PROTOCOL}\r\n\
         {}: {}\r\ncontent-length: {}\r\n\r\n",
        who.token,
        http::PROTOCOL_HEADER,
        files::PART_HASH,
        hash(whole),
        whole.len(),
    );
    let sent = [head.as_bytes(), &whole[..bytes]].concat();
    let write = tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(&sent).unwrap();
        stream
    });
    write.await.unwrap()
}

/// The status of the answer.
async fn end_part(mut stream: TcpStream, rest: Vec<u8>) -> u16 {
    let read = tokio::task::spawn_blocking(move || {
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.write_all(&rest).unwrap();
        let mut head = [0; 12];
        stream.read_exact(&mut head).unwrap();
        String::from_utf8_lossy(&head[9..]).parse().unwrap()
    });
    read.await.unwrap()
}

/// The same person in one more workspace, which they founded.
async fn found(who: &Person, name: &str) -> Person {
    let mut key = [3; 16];
    key[..8].copy_from_slice(&fresh().to_be_bytes());
    let new = NewWorkspace {
        key: CommandId::from_bytes(key),
        name: name.to_owned(),
        channel: "umum".to_owned(),
        project: "Umum".to_owned(),
        person: "Pendiri".to_owned(),
    };
    let made: Membership = who.ask_json(workspaces::WORKSPACES, &new).await.unwrap();
    assert_eq!(made.access, Access::Owner);
    who.in_workspace(made.workspace, made.member)
}

/// Room is asked for under one size. Bytes that were on their way under
/// another one must not take more.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_part_counts_only_for_the_size_that_was_asked_for(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let bytes = some_bytes(PART);
    let large = new_file("a.bin", bytes.len());
    rani.begin(&large).await.unwrap();
    let sent = begin_part(rani, large.id, &bytes, PART - 1).await;
    sleep(Duration::from_millis(300)).await;
    rani.cancel(large.id).await.unwrap();
    let small = NewFile { size: 1, ..large };
    rani.begin(&small).await.unwrap();
    let status = end_part(sent, bytes[PART - 1..].to_vec()).await;
    assert_eq!(status, 404);
    assert_eq!(rani.state(small.id).await.unwrap().missing, [0]);
    assert_eq!(world.objects(), Vec::<String>::new());
    // The new one is whole with its own byte.
    assert_eq!(rani.put(small.id, 0, b"x").await.unwrap().missing, [0; 0]);
    assert_eq!(rani.fetch(small.id, &[]).await.bytes, b"x");
}

/// What counts for nobody any more must not fill the disk until the next hour.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_cancelled_upload_leaves_the_disk_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let whole = rani.upload_text("a.txt").await;
    let kept = rani.upload_text("b.txt").await;
    let umum = rani.channel("umum").await;
    rani.send_files(umum, "", &[kept]).await;
    let bytes = some_bytes(PART + 9);
    let new = new_file("c.bin", bytes.len());
    rani.begin(&new).await.unwrap();
    rani.put(new.id, 1, &bytes[PART..]).await.unwrap();
    assert_eq!(world.objects().len(), 3);
    for id in [whole, new.id, kept] {
        rani.cancel(id).await.unwrap();
    }
    assert_eq!(world.objects().len(), 1);
    assert_eq!(world.number("SELECT count(*) FROM blobs").await, 1);
    assert!(world.dewi.may_read(kept).await);

    // Nor does the same part, sent several times at once.
    rani.begin(&new).await.unwrap();
    let last = &bytes[PART..];
    let mut held = world.pool.begin().await.unwrap();
    let lock = "SELECT 1 FROM files WHERE workspace_id = $1 AND id = $2 FOR UPDATE";
    let query = sqlx::query(lock).bind(i64::from(rani.workspace));
    let query = query.bind(i64::from(new.id));
    query.execute(&mut *held).await.unwrap();
    let let_go = async {
        world.wait_for_blocked(3).await;
        held.commit().await.unwrap();
    };
    let put = || rani.put(new.id, 1, last);
    let (a, b, c, ()) = tokio::join!(put(), put(), put(), let_go);
    assert!(
        [a, b, c]
            .iter()
            .all(|it| it.as_ref().unwrap().missing == [0])
    );
    assert_eq!(world.objects().len(), 2);
}

/// Whoever hangs up right after the last byte must not leave bytes that nobody
/// counts.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_part_that_arrived_counts_even_if_nobody_waits(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let new = new_file("a.txt", 3);
    rani.begin(&new).await.unwrap();
    let mut held = world.pool.begin().await.unwrap();
    let lock = "SELECT 1 FROM files WHERE workspace_id = $1 AND id = $2 FOR UPDATE";
    let query = sqlx::query(lock).bind(i64::from(rani.workspace));
    let query = query.bind(i64::from(new.id));
    query.execute(&mut *held).await.unwrap();
    let sent = begin_part(rani, new.id, b"abc", 3).await;
    world.wait_for_blocked(1).await;
    drop(sent);
    sleep(Duration::from_millis(300)).await;
    held.commit().await.unwrap();
    until("the part counts", async || {
        rani.state(new.id).await.unwrap().missing.is_empty()
    })
    .await;
    assert_eq!(rani.fetch(new.id, &[]).await.bytes, b"abc");
}

/// The places for parts are for everyone on the server. Having many workspaces
/// does not give more of them.
#[sqlx::test(migrator = "MIGRATOR")]
async fn one_person_cannot_take_every_place_for_parts(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let other = found(rani, "Kedua").await;
    let bytes = some_bytes(10);
    let mut slow = Vec::new();
    for who in [rani, rani, &other, &other] {
        let new = new_file("a.bin", bytes.len());
        who.begin(&new).await.unwrap();
        slow.push(begin_part(who, new.id, &bytes, 9).await);
    }
    sleep(Duration::from_millis(500)).await;
    let new = new_file("b.bin", bytes.len());
    other.begin(&new).await.unwrap();
    assert_eq!(other.put(new.id, 0, &bytes).await, Err(TOO_MANY));
    // Someone else has their own.
    world.dewi.upload_text("c.txt").await;
    for stream in slow {
        assert_eq!(end_part(stream, bytes[9..].to_vec()).await, 200);
    }
    other.put(new.id, 0, &bytes).await.unwrap();
}

/// Slow searches in several workspaces leave connections to the database for
/// everything else.
#[sqlx::test(migrator = "MIGRATOR")]
async fn searches_leave_room_for_everything_else(pool: PgPool) {
    let world = World::new(pool).await;
    let sari = &world.sari;
    let mut people = vec![sari.clone()];
    for name in ["Kedua", "Ketiga"] {
        people.push(found(sari, name).await);
    }
    let mut lock = world.pool.begin().await.unwrap();
    let table = "LOCK TABLE messages IN ACCESS EXCLUSIVE MODE";
    sqlx::query(table).execute(&mut *lock).await.unwrap();
    let mut open = Vec::new();
    for who in people.iter().cycle().take(12).cloned() {
        open.push(tokio::spawn(async move {
            let wanted = MessageSearch {
                words: "halo".to_owned(),
                ..MessageSearch::default()
            };
            let path = search::search_messages(who.workspace);
            let body = serde_json::to_string(&wanted).unwrap();
            let request = who.request(reqwest::Method::POST, &path).body(body);
            request.send().await.unwrap().status().as_u16()
        }));
    }
    sleep(Duration::from_millis(500)).await;
    let began = Instant::now();
    let (status, _) = world.rani.get(http::SESSION).await;
    assert_eq!(status, 200);
    assert!(began.elapsed() < Duration::from_secs(2));
    lock.commit().await.unwrap();
    for it in open {
        it.await.unwrap();
    }
}

/// Someone whose question cannot be answered is sent away. Whoever asked at
/// the same moment still gets their answer.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_broken_history_silences_nobody_else(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let broken = rani.make_channel("rusak", false, &[]).await;
    rani.say(umum, "Halo").await;
    let mut first = rani.follow(&rani.copy().await).await;
    let mut second = dewi.follow(&dewi.copy().await).await;
    // Neither a text nor a line, which no command can leave.
    for change in [
        "ALTER TABLE messages DROP CONSTRAINT messages_check",
        "ALTER TABLE messages DROP CONSTRAINT a_message_says_something",
    ] {
        sqlx::query(change).execute(&world.pool).await.unwrap();
    }
    let ruin = "UPDATE messages SET line = NULL, body = NULL
        WHERE workspace_id = $1 AND conversation_id = $2";
    world.sql(ruin, broken).await;
    // Holds up a pass, so that the next one finds both questions.
    let mut lock = world.pool.begin().await.unwrap();
    let table = "LOCK TABLE sessions IN ACCESS EXCLUSIVE MODE";
    sqlx::query(table).execute(&mut *lock).await.unwrap();
    first.ask(Load::Latest {
        lane: timeline(umum),
    });
    world.wait_for_blocked(1).await;
    first.ask(Load::Latest {
        lane: timeline(broken),
    });
    sleep(Duration::from_millis(200)).await;
    second.ask(Load::Latest {
        lane: timeline(umum),
    });
    sleep(Duration::from_millis(200)).await;
    lock.commit().await.unwrap();
    match second.numbered().await {
        Some(ServerFrame::Page(page)) => assert_ne!(page.records, []),
        other => panic!("not a page: {other:?}"),
    }
}

/// One object that cannot be deleted must not keep all others on the disk.
#[sqlx::test(migrator = "MIGRATOR")]
async fn one_stubborn_object_does_not_stop_the_cleaning(pool: PgPool) {
    let mut world = World::new(pool).await;
    world.rani.copy().await;
    let names: Vec<_> = (0..20_u32).map(|it| format!("{it:032x}")).collect();
    for name in &names {
        let insert = "INSERT INTO blobs (name, workspace_id, size, made_at)
            VALUES ($1, $2, 1, now() - interval '2 hours')";
        let query = sqlx::query(insert).bind(name);
        let query = query.bind(i64::from(world.rani.workspace));
        query.execute(&world.pool).await.unwrap();
        let path = world.folder.join(name);
        if name == &names[0] {
            // A folder with something in it, which no store deletes.
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("it"), b"x").unwrap();
        } else {
            std::fs::write(path, b"x").unwrap();
        }
    }
    world.restart().await;
    until("the others go", async || {
        world.number("SELECT count(*) FROM blobs").await == 1
    })
    .await;
    assert_eq!(world.objects(), [names[0].clone()]);
}

/// Names are looked for in replies while everyone else waits for the lock.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_text_full_of_calls_holds_up_nobody(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let add = "
        WITH people AS (
            INSERT INTO accounts (email, name)
            SELECT 'a' || nth || '@many.test', 'Ani Orang' || nth
            FROM generate_series(1, 400) AS nth RETURNING id, name
        )
        INSERT INTO members (workspace_id, account_id, name, access)
        SELECT $1, id, name, 'member' FROM people
    ";
    let query = sqlx::query(add).bind(i64::from(rani.workspace));
    query.execute(&world.pool).await.unwrap();
    let calls = "@ani ".repeat(3_999);
    let root = rani.say(umum, &calls).await;
    let many = (0..20).map(|_| {
        let mut reply = replies(message_id(), umum, root);
        reply.body.clone_from(&calls);
        Command::SendMessage(reply)
    });
    let began = Instant::now();
    let answer = rani.send(&batch(many.collect())).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    let took = began.elapsed();
    println!("20 replies took {took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");

    // Whoever is called among the first is still found.
    let mut reply = replies(message_id(), umum, root);
    reply.body = format!("@budi {calls}");
    rani.act(Command::SendMessage(reply)).await;
    let follows = "SELECT count(*) FROM thread_marks t JOIN members m
        ON m.workspace_id = t.workspace_id AND m.id = t.member_id WHERE m.name = 'Budi'";
    assert_eq!(world.number(follows).await, 1);
}

/// Whoever makes and deletes emoji all day must not leave them to everyone for
/// good.
#[sqlx::test(migrator = "MIGRATOR")]
async fn deleted_emoji_do_not_pile_up(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let umum = rani.channel("umum").await;
    let message = rani.say(umum, "Halo").await;
    let add = async |name: &str| {
        let file = rani.upload("a.png", FilePurpose::Emoji, &png(9, 9)).await;
        let id = content().into();
        let name = name.to_owned();
        let done = rani.try_to(Command::AddEmoji { id, name, file }).await;
        (id, done)
    };
    let (used, _) = add("dipakai").await;
    let emoji = Emoji::Custom { id: used };
    let react = Command::React {
        message,
        emoji,
        is_on: true,
    };
    rani.act(react).await;
    let (unused, _) = add("tidak").await;
    for emoji in [used, unused] {
        rani.act(Command::DeleteEmoji { emoji }).await;
    }
    // As many more as someone could make and delete.
    let fill = "
        WITH made AS (
            INSERT INTO files (workspace_id, id, uploader_id, purpose, name, size, kind, format,
                width, height, finished_at)
            SELECT $1, nth, $2, 'emoji', 'a.png', 1, 'picture', 'png', 1, 1, now()
            FROM generate_series(1, 998) AS nth RETURNING id
        )
        SELECT count(*) FROM made
    ";
    let query = sqlx::query(fill).bind(i64::from(rani.workspace));
    let query = query.bind(i64::from(rani.id));
    query.execute(&world.pool).await.unwrap();
    let fill = "
        INSERT INTO emoji (workspace_id, id, name, file_id, added_by, deleted_at)
        SELECT $1, id, 'e' || id, id, $2, now() FROM files WHERE workspace_id = $1 AND id < 999
    ";
    let query = sqlx::query(fill).bind(i64::from(rani.workspace));
    let query = query.bind(i64::from(rani.id));
    query.execute(&world.pool).await.unwrap();
    assert_eq!(add("lagi").await.1, refused(RefusalReason::Full));

    world
        .run("UPDATE emoji SET deleted_at = now() - interval '31 days'")
        .await;
    world.restart().await;
    until("only the one that is seen stays", async || {
        world.number("SELECT count(*) FROM emoji").await == 1
    })
    .await;
    let rani = world.rani.clone();
    let file = rani.upload("a.png", FilePurpose::Emoji, &png(9, 9)).await;
    let id = content().into();
    let name = "lagi".to_owned();
    rani.act(Command::AddEmoji { id, name, file }).await;
    assert_eq!(world.number("SELECT count(*) FROM reactions").await, 1);
}

/// Pins of deleted messages do not count, so they must not come back on top.
#[sqlx::test(migrator = "MIGRATOR")]
async fn restoring_does_not_pin_without_end(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let all: Vec<_> = (0..201).map(|_| message_id()).collect();
    for some in all.chunks(100) {
        let say = some.iter().map(|id| says(*id, umum, "Halo"));
        rani.send(&batch(say.collect())).await;
    }
    let first = all[0];
    rani.act(Command::PinMessage { message: first }).await;
    rani.act(Command::DeleteMessage { message: first }).await;
    for some in all[1..].chunks(100) {
        let pin = some.iter().map(|id| Command::PinMessage { message: *id });
        let answer = rani.send(&batch(pin.collect())).await;
        assert_eq!(answer.outcome, Outcome::Accepted);
    }
    rani.act(Command::RestoreMessage { message: first }).await;
    let living = "SELECT count(*) FROM pins p JOIN messages m
        ON m.workspace_id = p.workspace_id AND m.id = p.message_id WHERE m.deleted_at IS NULL";
    assert_eq!(world.number(living).await, 200);
    // With room it comes back pinned.
    rani.act(Command::UnpinMessage { message: all[1] }).await;
    rani.act(Command::DeleteMessage { message: all[2] }).await;
    rani.act(Command::RestoreMessage { message: all[2] }).await;
    assert_eq!(world.number(living).await, 199);
}

/// The original goes for good, and the file stays with whoever got it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn cleaning_leaves_what_was_passed_on(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let [umum, keuangan] = [rani.channel("umum").await, rani.channel("keuangan").await];
    let file = rani.upload_text("a.txt").await;
    let secret = rani.send_files(keuangan, "", &[file]).await;
    assert!(!world.budi.may_read(file).await);
    let copy = passes_on(umum, secret);
    rani.act(Command::SendMessage(copy)).await;
    rani.act(Command::DeleteMessage { message: secret }).await;
    for old in [
        "UPDATE messages SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL",
        "UPDATE blobs SET made_at = now() - interval '2 days'",
    ] {
        world.run(old).await;
    }
    world.restart().await;
    until("the original is gone", async || {
        let left = "SELECT count(*) FROM messages WHERE deleted_at IS NOT NULL";
        world.number(left).await == 0
    })
    .await;
    // The files are cleaned after the messages, so that has to be over too.
    sleep(Duration::from_millis(500)).await;
    let unused = "SELECT count(*) FROM files WHERE unused_at IS NOT NULL";
    assert_eq!(world.number(unused).await, 0);
    assert_eq!(world.objects().len(), 1);
    assert!(world.budi.may_read(file).await);
}
