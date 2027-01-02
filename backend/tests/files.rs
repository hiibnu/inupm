//! How the bytes of a file come to the server, stay there, and go back.
#![cfg(debug_assertions)]

mod common;

use std::{io::Write as _, net::TcpStream, time::Duration};

use common::{
    device::{MALFORMED, NOT_THERE, TOO_MANY},
    files::*,
    *,
};
use inupm_protocol::{ErrorCode, FilePurpose, NewFile, PROTOCOL, files, http};
use inupm_server::{ConfigError, Error, MIGRATOR};
use sqlx::PgPool;
use tokio::time::{sleep, timeout};

const CHANGED: (u16, ErrorCode) = (409, ErrorCode::Changed);
const OVER_QUOTA: (u16, ErrorCode) = (507, ErrorCode::OverQuota);
const NO_ROOM: (u16, ErrorCode) = (507, ErrorCode::NoRoom);

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_upload_goes_on_after_a_break(pool: PgPool) {
    let mut world = World::new(pool).await;
    let bytes = some_bytes(2 * PART + 5);
    let new = new_file("laporan akhir.pdf", bytes.len());
    let state = world.rani.begin(&new).await.unwrap();
    assert_eq!(state.missing, [0, 1, 2]);
    // The last one first.
    let state = world.rani.put(new.id, 2, &bytes[2 * PART..]).await.unwrap();
    assert_eq!(state.missing, [0, 1]);

    // The cable is cut in the middle of a part.
    let path = files::part(world.rani.workspace, new.id, 0);
    let token = &world.rani.token;
    let head = format!(
        "PUT {path} HTTP/1.1\r\nhost: it\r\nauthorization: Bearer {token}\r\n{}: {PROTOCOL}\r\n\
        {}: {}\r\ncontent-length: {PART}\r\n\r\n",
        http::PROTOCOL_HEADER,
        files::PART_HASH,
        hash(&bytes[..PART]),
    );
    let sent = [head.as_bytes(), &bytes[..PART / 2]].concat();
    let address = world.address;
    let cut = tokio::task::spawn_blocking(move || {
        let mut line = TcpStream::connect(address).unwrap();
        line.write_all(&sent).unwrap();
    });
    cut.await.unwrap();
    world.restart().await;
    let rani = &world.rani;
    assert_eq!(rani.state(new.id).await.unwrap().missing, [0, 1]);
    assert!(!rani.may_read(new.id).await, "it is not whole");
    assert_eq!(rani.begin(&new).await.unwrap().missing, [0, 1]);
    rani.put(new.id, 1, &bytes[PART..2 * PART]).await.unwrap();
    let state = rani.put(new.id, 0, &bytes[..PART]).await.unwrap();
    assert_eq!(state.missing, [0; 0]);
    // Sent once more, because the answer was lost.
    let again = rani.put(new.id, 0, &bytes[..PART]).await.unwrap();
    assert_eq!(again.missing, [0; 0]);
    assert_eq!(rani.begin(&new).await.unwrap().missing, [0; 0]);
    assert_eq!(world.objects().len(), 3);
    assert_eq!(world.number("SELECT count(*) FROM blobs").await, 3);
    let whole = rani.fetch(new.id, &[]).await;
    assert_eq!(whole.status, 200);
    assert!(whole.bytes == bytes, "all of it came back");
    assert_eq!(whole.header("content-length"), bytes.len().to_string());

    // Ranges, also over the edge of a part.
    let (last, size) = (bytes.len() - 1, bytes.len());
    for (first, end) in [
        (0, 1),
        (PART - 3, PART + 3),
        (PART, 2 * PART),
        (PART - 1, 2 * PART + 1),
        (last, size),
        (0, size),
    ] {
        let range = format!("bytes={first}-{}", end - 1);
        let got = rani.fetch(new.id, &[("range", &range)]).await;
        assert_eq!(got.status, 206, "{range}");
        assert!(got.bytes == bytes[first..end], "{range}");
        let told = format!("bytes {first}-{}/{size}", end - 1);
        assert_eq!(got.header("content-range"), told);
    }
    let end = rani.fetch(new.id, &[("range", "bytes=-7")]).await;
    assert!(end.status == 206 && end.bytes == bytes[size - 7..]);
    let past = format!("bytes={size}-");
    let outside = rani.fetch(new.id, &[("range", &past)]).await;
    assert_eq!(outside.status, 416);
    assert_eq!(outside.header("content-range"), format!("bytes */{size}"));
    let several = rani.fetch(new.id, &[("range", "bytes=0-1,4-5")]).await;
    assert!(several.status == 200 && several.bytes.len() == size);
    let etag = whole.header("etag").to_owned();
    let known = rani.fetch(new.id, &[("if-none-match", &etag)]).await;
    assert!(known.status == 304 && known.bytes.is_empty());
    let stale = [("range", "bytes=0-1"), ("if-range", "\"1\"")];
    assert_eq!(rani.fetch(new.id, &stale).await.status, 200);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_wrong_part_changes_nothing(pool: PgPool) {
    use FilePurpose::{Emoji, Message, Photo, Unknown};
    let world = World::new(pool).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let bytes = some_bytes(PART + 100);
    let new = new_file("a.bin", bytes.len());
    rani.begin(&new).await.unwrap();
    let first = &bytes[..PART];
    let good = hash(first);
    for (number, part, said) in [
        (0, first, hash(b"other")),
        (0, first, good.to_uppercase()),
        (0, first, good[1..].to_owned()),
        (0, first, String::new()),
        (0, &first[1..], hash(&first[1..])),
        (1, first, good.clone()),
        (1, &bytes[PART..PART + 99], hash(&bytes[PART..PART + 99])),
        (2, b"".as_slice(), hash(b"")),
        (2, b"x", hash(b"x")),
        (u32::MAX, b"x", hash(b"x")),
    ] {
        let answer = rani.put_as(new.id, number, part, &said).await;
        assert_eq!(answer, Err(MALFORMED), "{number} {said}");
    }
    let path = format!("{}x", files::part(rani.workspace, new.id, 0));
    let odd = rani.request(reqwest::Method::PUT, &path).send().await;
    assert_eq!(odd.unwrap().status(), 400);
    assert_eq!(rani.state(new.id).await.unwrap().missing, [0, 1]);
    assert_eq!(world.number("SELECT count(*) FROM blobs").await, 0);
    assert_eq!(world.objects(), Vec::<String>::new());

    rani.put(new.id, 0, first).await.unwrap();
    let mut other = first.to_vec();
    other[7] ^= 1;
    assert_eq!(rani.put(new.id, 0, &other).await, Err(CHANGED));
    // Another file under the same name, and other people.
    for wrong in [
        NewFile {
            name: "b.bin".to_owned(),
            ..new.clone()
        },
        NewFile {
            size: new.size + 1,
            ..new.clone()
        },
        NewFile {
            purpose: FilePurpose::Photo,
            size: 9,
            ..new.clone()
        },
    ] {
        assert_eq!(rani.begin(&wrong).await, Err(CHANGED));
    }
    let missing = content().into();
    for (person, id) in [(dewi, new.id), (sari, new.id), (rani, missing)] {
        assert_eq!(person.state(id).await, Err(NOT_THERE));
        assert_eq!(person.put(id, 1, &bytes[PART..]).await, Err(NOT_THERE));
        assert!(!person.may_read(id).await);
        person.cancel(id).await.unwrap();
    }
    assert_eq!(dewi.begin(&new).await, Err(NOT_THERE));
    // In another company the same number is free, and another file.
    assert_eq!(sari.begin(&new).await.unwrap().missing, [0, 1]);
    assert_eq!(rani.state(new.id).await.unwrap().missing, [1]);

    let is_wrong = |name: &str, size: u64, purpose| NewFile {
        size,
        purpose,
        ..new_file(name, 1)
    };
    let long = "a".repeat(256);
    for wrong in [
        is_wrong("", 1, Message),
        is_wrong("../a", 1, Message),
        is_wrong("a/b", 1, Message),
        is_wrong("a\\b", 1, Message),
        is_wrong("a\nb", 1, Message),
        is_wrong("gambar\u{202e}gnp.exe", 1, Message),
        is_wrong("..", 1, Message),
        is_wrong(" a", 1, Message),
        is_wrong(&long, 1, Message),
        is_wrong("a", 0, Message),
        is_wrong("a", 500 * 1024 * 1024 + 1, Message),
        is_wrong("a", u64::MAX, Message),
        is_wrong("a", 512 * 1024 + 1, Photo),
        is_wrong("a", 512 * 1024 + 1, Emoji),
        is_wrong("a", 1, Unknown),
    ] {
        assert_eq!(rani.begin(&wrong).await, Err(MALFORMED), "{wrong:?}");
    }
    rani.begin(&is_wrong("a", 500 * 1024 * 1024, Message))
        .await
        .unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_devices_end_one_upload(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    for _ in 0..4 {
        let bytes = some_bytes(PART + 9);
        let new = new_file("a.bin", bytes.len());
        rani.begin(&new).await.unwrap();
        let (first, last) = bytes.split_at(PART);
        // All of them wait for the row of the file once their bytes are there.
        let mut held = world.pool.begin().await.unwrap();
        let lock = "SELECT 1 FROM files WHERE workspace_id = $1 AND id = $2 FOR UPDATE";
        let query = sqlx::query(lock).bind(i64::from(rani.workspace));
        let query = query.bind(i64::from(new.id));
        query.execute(&mut *held).await.unwrap();
        let let_go = async {
            world.wait_for_blocked(4).await;
            held.commit().await.unwrap();
        };
        let (a, b, c, d, ()) = tokio::join!(
            rani.put(new.id, 0, first),
            rani.put(new.id, 1, last),
            rani.put(new.id, 0, first),
            rani.put(new.id, 1, last),
            let_go,
        );
        let states = [a, b, c, d].map(|it| it.unwrap().missing);
        assert!(states.iter().any(Vec::is_empty), "{states:?}");
        assert_eq!(rani.state(new.id).await.unwrap().missing, [0; 0]);
        assert!(rani.fetch(new.id, &[]).await.bytes == bytes);
    }
    assert_eq!(world.number("SELECT count(*) FROM file_parts").await, 8);
    // Those that came second belong to nothing, and are gone already.
    assert_eq!(world.number("SELECT count(*) FROM blobs").await, 8);
    assert_eq!(world.objects().len(), 8);
}

/// Waits for something that happens by itself.
async fn until(is_done: impl AsyncFn() -> bool) {
    let wait = async {
        while !is_done().await {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, wait).await.expect("it happens");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_to_room(pool: PgPool) {
    let quota = [("INUPM_FILES_QUOTA_GB", "1")];
    let world = World::with(pool, &quota).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let large = |mb: usize| new_file("a.bin", mb * 1024 * 1024);
    rani.begin(&large(500)).await.unwrap();
    // Room for one of both.
    let (one, two) = (large(300), large(300));
    let held = world.hold().await;
    let let_go = async {
        world.wait_for_blocked(2).await;
        held.commit().await.unwrap();
    };
    let (first, second, ()) = tokio::join!(rani.begin(&one), dewi.begin(&two), let_go);
    let taken = [&first, &second].iter().filter(|it| it.is_ok()).count();
    assert_eq!(taken, 1, "{first:?} {second:?}");
    assert!([&first, &second].contains(&&Err(OVER_QUOTA)));
    let rest = large(224);
    rani.begin(&rest).await.unwrap();
    assert_eq!(dewi.begin(&new_file("a", 1)).await, Err(OVER_QUOTA));
    // What has room already goes on, and another company has its own.
    rani.begin(&rest).await.unwrap();
    sari.begin(&large(500)).await.unwrap();
    rani.cancel(rest.id).await.unwrap();
    dewi.begin(&new_file("a", 1)).await.unwrap();

    // Not more than twenty that never end.
    for _ in 0..20 {
        sari.begin(&new_file("a", 1)).await.ok();
    }
    assert_eq!(sari.begin(&new_file("a", 1)).await, Err(TOO_MANY));
    let open = "SELECT count(*) FROM files f JOIN workspaces w ON w.id = f.workspace_id
        WHERE w.name = 'Lain'";
    assert_eq!(world.number(open).await, 20);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_nearly_full_disk_takes_nothing_more(pool: PgPool) {
    let mut world = World::new(pool).await;
    let new = new_file("a.bin", 3);
    world.rani.begin(&new).await.unwrap();
    let whole = world.rani.upload_text("b.txt").await;
    world.stop().await;
    // More than any disk has.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut rani = world.rani.clone();
    rani.move_to(listener.local_addr().unwrap());
    let full = [("INUPM_FILES_KEEP_FREE_GB", "4000000000")];
    let server = tokio::spawn(inupm_server::serve(
        listener,
        world.pool.clone(),
        accounts(&[]),
        storage(&world.folder, &full),
        std::future::pending(),
    ));
    assert_eq!(rani.begin(&new_file("c", 1)).await, Err(NO_ROOM));
    assert_eq!(rani.put(new.id, 0, b"abc").await, Err(NO_ROOM));
    assert_eq!(rani.state(new.id).await.unwrap().missing, [0]);
    assert!(rani.may_read(whole).await);
    let umum = rani.channel("umum").await;
    rani.send_files(umum, "Masih bisa", &[whole]).await;
    server.abort();
}

/// Needs a folder on a disk of a few megabytes, which it fills.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "needs a small disk in TEST_SMALL_DISK"]
async fn a_write_that_does_not_fit_leaves_nothing(pool: PgPool) {
    let disk = std::env::var("TEST_SMALL_DISK").expect("a small disk");
    let folder = std::path::Path::new(&disk).join("files");
    // As on a system without `df`: only the write finds out. The disk looks
    // large, because what is kept free is nothing and the parts are asked for
    // within the same half minute.
    let folder_text = folder.to_str().unwrap().to_owned();
    let world = World::with(pool, &[("INUPM_FILES", &folder_text)]).await;
    let rani = &world.rani;
    let small = rani.upload_text("a.txt").await;
    // Behind the back of the server.
    let fill = std::path::Path::new(&disk).join("fill");
    let mut file = std::fs::File::create(&fill).unwrap();
    while file.write_all(&[7; 8 * 1024]).is_ok() {}
    let bytes = some_bytes(PART);
    let new = new_file("b.bin", bytes.len());
    rani.begin(&new).await.unwrap();
    assert_eq!(rani.put(new.id, 0, &bytes).await, Err(NO_ROOM));
    assert_eq!(rani.state(new.id).await.unwrap().missing, [0]);
    assert_eq!(world.number("SELECT count(*) FROM blobs").await, 1);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    assert!(rani.may_read(small).await);
    drop(file);
    std::fs::remove_file(fill).unwrap();
    assert_eq!(rani.put(new.id, 0, &bytes).await.unwrap().missing, [0; 0]);
    assert!(rani.fetch(new.id, &[]).await.bytes == bytes);
    std::fs::remove_dir_all(folder).unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_crash_between_disk_and_database_loses_nothing(pool: PgPool) {
    let mut world = World::new(pool).await;
    let bytes = some_bytes(PART + 9);
    let new = new_file("a.bin", bytes.len());
    let rani = world.rani.clone();
    rani.begin(&new).await.unwrap();
    rani.put(new.id, 1, &bytes[PART..]).await.unwrap();
    // The object is written, and then the database goes away.
    let mut held = world.pool.begin().await.unwrap();
    let lock = "SELECT 1 FROM files WHERE workspace_id = $1 AND id = $2 FOR UPDATE";
    let query = sqlx::query(lock).bind(i64::from(rani.workspace));
    let query = query.bind(i64::from(new.id));
    query.execute(&mut *held).await.unwrap();
    let cut = async {
        // Only the part: the first cleaning can wait for the same row.
        let end = "
            SELECT count(pg_terminate_backend(pid)) FROM pg_stat_activity
            WHERE datname = current_database() AND wait_event_type = 'Lock'
                AND query LIKE 'SELECT 1 FROM files %FOR UPDATE'
        ";
        until(async || world.number(end).await == 1).await;
    };
    let (answer, ()) = tokio::join!(rani.put(new.id, 0, &bytes[..PART]), cut);
    assert_eq!(answer, Err((503, ErrorCode::Failed)));
    held.commit().await.unwrap();
    assert_eq!(world.objects().len(), 2, "nobody knows whether it counts");
    assert_eq!(rani.state(new.id).await.unwrap().missing, [0]);
    let state = rani.put(new.id, 0, &bytes[..PART]).await.unwrap();
    assert_eq!(state.missing, [0; 0]);

    // What every other moment leaves: a row alone, half an object, a whole one,
    // a condemned one with and without its object. And one that is on its way.
    let kept = world.objects().len();
    let names = ["a", "b", "c", "d", "e", "f"].map(|it| it.repeat(32));
    for (nth, name) in names.iter().enumerate() {
        let insert = "
            INSERT INTO blobs (name, workspace_id, size, made_at, condemned_at)
            VALUES ($1, $2, 1, now() - $3 * interval '1 minute', CASE WHEN $4 THEN now() END)
        ";
        let query = sqlx::query(insert).bind(name);
        let query = query.bind(i64::from(rani.workspace));
        let query = query.bind(if nth == 5 { 50 } else { 70 });
        let query = query.bind(nth == 3 || nth == 4);
        query.execute(&world.pool).await.unwrap();
    }
    let write = |name: &str| std::fs::write(world.folder.join(name), b"x").unwrap();
    write(&format!("{}#1", names[1]));
    for whole in [&names[2], &names[3], &names[5]] {
        write(whole);
    }
    // Not ours: it stays, however old it is.
    write("notes.txt");
    let orphan = "
        UPDATE blobs b SET made_at = now() - interval '2 hours'
        WHERE size > 1 AND NOT EXISTS (SELECT 1 FROM file_parts WHERE blob = b.name)
    ";
    world.run(orphan).await;
    world.restart().await;
    until(async || world.number("SELECT count(*) FROM blobs").await == 3).await;
    let left = world.objects();
    // Two parts, the one on its way, and the notes.
    assert_eq!(left.len(), kept - 1 + 2, "{left:?}");
    assert!(left.contains(&names[5]) && left.contains(&"notes.txt".to_owned()));
    assert!(world.rani.fetch(new.id, &[]).await.bytes == bytes);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_picture_is_what_its_bytes_are(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let web = [
        ("bahaya.svg", b"<svg onload='alert(1)'/>".to_vec()),
        ("halaman.html", b"<script>alert(1)</script>".to_vec()),
        ("palsu.png", b"<html>not a picture</html>".to_vec()),
        ("lagu.mp3", b"ID3".to_vec()),
    ];
    for (name, bytes) in web {
        let id = rani.upload(name, FilePurpose::Message, &bytes).await;
        let got = rani.fetch(id, &[]).await;
        assert_eq!(got.header("content-type"), "application/octet-stream");
        let way = format!("attachment; filename=\"{name}\"; filename*=UTF-8''{name}");
        assert_eq!(got.header("content-disposition"), way);
        for (header, value) in [
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", "default-src 'none'; sandbox"),
            ("cross-origin-resource-policy", "same-origin"),
            ("cache-control", "no-store"),
        ] {
            assert_eq!(got.header(header), value);
        }
    }
    let odd = "Rapat \"1\"; filename=é%.html";
    let id = rani.upload(odd, FilePurpose::Message, &png(40, 30)).await;
    let got = rani.fetch(id, &[]).await;
    assert_eq!(got.header("content-type"), "image/png");
    assert_eq!(
        got.header("content-disposition"),
        "inline; filename=\"Rapat__1___filename___.html\"; \
        filename*=UTF-8''Rapat%20%221%22%3B%20filename%3D%C3%A9%25.html"
    );
    // The first part tells, also if another one came last.
    let mut large = png(4000, 3000);
    large.resize(PART + 1, 0);
    let new = new_file("besar.png", large.len());
    rani.begin(&new).await.unwrap();
    rani.put(new.id, 0, &large[..PART]).await.unwrap();
    rani.put(new.id, 1, &large[PART..]).await.unwrap();
    assert_eq!(
        rani.fetch(new.id, &[]).await.header("content-type"),
        "image/png"
    );

    // A photo and an emoji must be small pictures.
    for purpose in [FilePurpose::Photo, FilePurpose::Emoji] {
        for wrong in [png(1025, 10), png(10, 1025), b"<svg/>".to_vec()] {
            let new = NewFile {
                purpose,
                ..new_file("a.png", wrong.len())
            };
            rani.begin(&new).await.unwrap();
            assert_eq!(rani.put(new.id, 0, &wrong).await, Err(MALFORMED));
            assert_eq!(rani.state(new.id).await.unwrap().missing, [0]);
        }
        rani.upload("a.png", purpose, &png(1024, 1024)).await;
    }
    assert_eq!(world.objects().len(), 4 + 1 + 2 + 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_nobody_needs_goes_after_a_day(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let umum = rani.channel("umum").await;
    let open = new_file("setengah.bin", PART + 1);
    rani.begin(&open).await.unwrap();
    rani.put(open.id, 1, b"x").await.unwrap();
    let never_sent = rani.upload_text("lupa.txt").await;
    let renewed = new_file("lagi.txt", 1);
    rani.begin(&renewed).await.unwrap();
    rani.put(renewed.id, 0, b"x").await.unwrap();
    let sent = rani.upload_text("kirim.txt").await;
    rani.send_files(umum, "", &[sent]).await;
    let [taken_out, kept] = [
        rani.upload_text("keluar.txt").await,
        rani.upload_text("tetap.txt").await,
    ];
    let message = rani.send_files(umum, "", &[taken_out, kept]).await;
    let deleted = rani.upload_text("hapus.txt").await;
    let gone = rani.send_files(umum, "", &[deleted]).await;
    let remove = inupm_protocol::Command::RemoveFile {
        message,
        file: taken_out,
    };
    rani.act(remove).await;
    rani.act(inupm_protocol::Command::DeleteMessage { message: gone })
        .await;

    // The cleaning marks files, deletes old ones, and then takes this away. A
    // date that changes before that would count for the same round.
    let last = "
        INSERT INTO blobs (name, workspace_id, size, made_at)
        SELECT repeat('0', 32), workspace_id, 1, now() - interval '2 hours' FROM file_storage
        WHERE used_bytes > 0
    ";
    world.run(last).await;
    world.restart().await;
    let last = "SELECT count(*) FROM blobs WHERE name = repeat('0', 32)";
    until(async || world.number(last).await == 0).await;
    let marked = "SELECT count(*) FROM files WHERE unused_at IS NOT NULL";
    assert_eq!(world.number(marked).await, 3);
    let day = "UPDATE files SET unused_at = now() - interval '25 hours'
        WHERE unused_at IS NOT NULL";
    world.run(day).await;
    // Asked for again, so it gets another day. This one is sent just in time.
    world.rani.begin(&renewed).await.unwrap();
    let late = world.rani.send_files(umum, "", &[never_sent]).await;
    world
        .run("UPDATE blobs SET made_at = now() - interval '2 hours'")
        .await;
    world.restart().await;
    until(async || world.number("SELECT count(*) FROM blobs").await == 6).await;
    let rani = &world.rani;
    assert_eq!(rani.state(open.id).await, Err(NOT_THERE));
    assert!(rani.may_read(renewed.id).await && rani.may_read(sent).await);
    assert!(rani.may_read(never_sent).await);
    assert!(rani.copy().await.message(late).is_some());
    assert_eq!(world.objects().len(), 6);

    // Thirty days later nobody can take anything back, so the files go too.
    world
        .run("UPDATE message_files SET removed_at = now() - interval '31 days' WHERE removed_at IS NOT NULL")
        .await;
    world
        .run("UPDATE messages SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL")
        .await;
    world.restart().await;
    // And the one that was renewed, which nothing holds.
    until(async || world.number(marked).await == 3).await;
    world.run(day).await;
    world.restart().await;
    until(async || world.number("SELECT count(*) FROM blobs").await == 3).await;
    assert_eq!(world.objects().len(), 3);
    assert!(world.rani.may_read(kept).await);
    let used = "SELECT used_bytes - (SELECT sum(size)::bigint FROM files) FROM file_storage";
    assert_eq!(world.number(used).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_reads_without_end(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    // More than any buffer on the way holds.
    let bytes = some_bytes(3 * PART);
    let id = rani.upload("a.bin", FilePurpose::Message, &bytes).await;
    let path = files::file(rani.workspace, id);
    let mut open = Vec::new();
    for _ in 0..8 {
        let answer = rani.request(reqwest::Method::GET, &path).send().await;
        let answer = answer.unwrap();
        assert_eq!(answer.status(), 200);
        open.push(answer);
    }
    let over = rani.fetch(id, &[]).await;
    assert_eq!(over.status, 429);
    let error: inupm_protocol::ErrorBody = serde_json::from_slice(&over.bytes).unwrap();
    assert_eq!(error.wait, Some(2));
    // Whoever goes away gives the place back.
    drop(open);
    until(async || rani.fetch(id, &[("range", "bytes=0-0")]).await.status == 206).await;
}

#[cfg(unix)]
#[sqlx::test(migrator = "MIGRATOR")]
async fn others_on_the_computer_read_nothing(pool: PgPool) {
    use std::os::unix::fs::PermissionsExt as _;
    let world = World::new(pool).await;
    let mode = |path: &std::path::Path| {
        let mode = std::fs::metadata(path).unwrap().permissions().mode();
        mode & 0o777
    };
    // By now the server has begun.
    world.rani.copy().await;
    assert_eq!(mode(&world.folder), 0o700);

    let start = async |folder: &std::path::Path| {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let settings = storage(folder, &[]);
        let ended = async {};
        inupm_server::serve(listener, world.pool.clone(), accounts(&[]), settings, ended).await
    };
    let folder = new_folder();
    std::fs::create_dir(&folder).unwrap();
    for wrong in [0o755, 0o710, 0o500] {
        let permissions = std::fs::Permissions::from_mode(wrong);
        std::fs::set_permissions(&folder, permissions).unwrap();
        let refused = start(&folder).await;
        let is_told = matches!(
            refused,
            Err(Error::Config(ConfigError::Folder("INUPM_FILES", _)))
        );
        assert!(is_told, "{wrong:o} {refused:?}");
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    start(&folder).await.unwrap();
    std::fs::remove_dir(&folder).unwrap();
}
