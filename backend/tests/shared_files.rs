//! Files in messages, photos, and the emoji of a workspace: who gives, who
//! sees, and what is left when something goes.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{MALFORMED, NOT_THERE},
    files::*,
    *,
};
use inupm_protocol::{
    Access, Command, CustomEmoji, Emoji, EmojiId, FileId, FilePurpose, Hair, Look, Message,
    MessageId, NewFile, NewMessage, Outcome, ProfileField, Record, RecordKey, RefusalReason,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const TAKEN: RefusalReason = RefusalReason::Taken;

fn names(message: &Message) -> [Vec<&str>; 2] {
    let quoted = message.quote.iter().flat_map(|it| &it.files);
    [
        message.files.iter().map(|it| it.name.as_str()).collect(),
        quoted.map(|it| it.name.as_str()).collect(),
    ]
}

fn sends(new: NewMessage) -> Command {
    Command::SendMessage(new)
}

fn out(message: MessageId, file: FileId) -> Command {
    Command::RemoveFile { message, file }
}

fn back(message: MessageId, file: FileId) -> Command {
    Command::RestoreFile { message, file }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_message_brings_files(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let picture = rani
        .upload("b.png", FilePurpose::Message, &png(40, 30))
        .await;
    let text = rani.upload_text("a.txt").await;
    for person in [dewi, budi, sari] {
        assert!(!person.may_read(picture).await, "it is not sent yet");
    }
    // The order is the one of whoever sends them.
    let both = with_files(umum, "", &[picture, text]);
    let id = both.id;
    let sent = batch(vec![sends(both)]);
    let first = rani.send(&sent).await;
    assert_eq!(first.outcome, Outcome::Accepted);
    assert_eq!(rani.send(&sent).await, first, "it counts once");
    copy.follow_to(&mut live, first.seq).await;
    let message = copy.message(id).unwrap();
    assert_eq!(names(message), [vec!["b.png", "a.txt"], vec![]]);
    let size = message.files[0].picture.unwrap();
    assert_eq!((size.width, size.height), (40, 30));
    assert_eq!(message.files[1].picture, None);
    assert!(budi.may_read(picture).await && dewi.may_read(text).await);
    assert!(!sari.may_read(picture).await);

    // What cannot be sent: used, foreign, half, for something else, missing.
    let half = new_file("c", 1);
    rani.begin(&half).await.unwrap();
    let photo = rani.upload("p.png", FilePurpose::Photo, &png(9, 9)).await;
    let of_dewi = dewi.upload_text("d.txt").await;
    let of_sari = sari.upload_text("e.txt").await;
    let fresh = rani.upload_text("f.txt").await;
    let missing = content().into();
    for wrong in [picture, half.id, photo, of_dewi, of_sari, missing] {
        let new = with_files(umum, "Halo", &[fresh, wrong]);
        assert_eq!(rani.try_to(sends(new)).await, refused(UNAVAILABLE));
    }
    let many: Vec<FileId> = (0..11).map(|_| content().into()).collect();
    for wrong in [&[fresh, fresh][..], &many] {
        let new = with_files(umum, "Halo", wrong);
        assert_eq!(rani.try_to(sends(new)).await, refused(INVALID));
    }
    // One that did not go through left the file free, and what a place that is
    // not there refuses tells nothing about files.
    for command in [
        sends(with_files(conversation_id(), "", &[missing])),
        out(message_id(), picture),
    ] {
        assert_eq!(rani.try_to(command).await, refused(UNAVAILABLE));
    }
    let secret = rani.send_files(keuangan, "", &[fresh]).await;
    assert!(dewi.may_read(fresh).await && !budi.may_read(fresh).await);
    for command in [
        sends(passes_on(umum, secret)),
        out(secret, fresh),
        back(secret, fresh),
        out(id, picture),
    ] {
        assert_eq!(budi.try_to(command).await, refused(UNAVAILABLE));
    }

    // The right ends with the place.
    dewi.act(removes(keuangan, dewi.id)).await;
    assert!(!dewi.may_read(fresh).await && rani.may_read(fresh).await);
    rani.act(Command::DeleteMessage { message: id }).await;
    for person in [rani, budi] {
        assert!(!person.may_read(picture).await);
    }
    assert_eq!(rani.try_to(out(id, text)).await, refused(UNAVAILABLE));
    let last = rani.act(Command::RestoreMessage { message: id }).await;
    assert!(budi.may_read(picture).await);
    copy.follow_to(&mut live, last).await;
    assert_eq!(copy.message(id).unwrap().files.len(), 2);
    copy.must_match(budi).await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    assert_ne!(budi.fetch(picture, &[]).await.status, 200);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_file_is_taken_out_and_put_back(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let [a, b] = [rani.upload_text("a").await, rani.upload_text("b").await];
    let id = rani.send_files(umum, "", &[a, b]).await;
    // Only by whoever sent it.
    assert_eq!(dewi.try_to(out(id, a)).await, refused(UNAVAILABLE));
    let sent = batch(vec![out(id, a)]);
    let once = rani.send(&sent).await;
    assert_eq!(rani.send(&sent).await, once);
    assert_eq!(rani.act(out(id, a)).await, once.seq, "nothing changed");
    copy.follow_to(&mut live, once.seq).await;
    assert_eq!(names(copy.message(id).unwrap()), [vec!["b"], vec![]]);
    assert!(!dewi.may_read(a).await && dewi.may_read(b).await);
    // A message without anything is none.
    assert_eq!(rani.try_to(out(id, b)).await, refused(UNAVAILABLE));
    let new = with_files(umum, "", &[a]);
    assert_eq!(rani.try_to(sends(new)).await, refused(UNAVAILABLE));
    let last = rani.act(back(id, a)).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(names(copy.message(id).unwrap()), [vec!["a", "b"], vec![]]);
    assert!(dewi.may_read(a).await);

    let c = rani.upload_text("c").await;
    let worded = rani.send_files(umum, "Halo", &[c]).await;
    let edit = |body: &str| Command::EditMessage {
        message: worded,
        body: body.to_owned(),
    };
    // The file is enough, or the words are, but one of them stays.
    rani.act(edit("")).await;
    assert_eq!(rani.try_to(out(worded, c)).await, refused(UNAVAILABLE));
    rani.act(edit("Halo lagi")).await;
    rani.act(out(worded, c)).await;
    assert_eq!(rani.try_to(edit("")).await, refused(INVALID));
    let old = "UPDATE message_files SET removed_at = now() - interval '31 days'
        WHERE removed_at IS NOT NULL";
    world.run(old).await;
    assert_eq!(rani.try_to(back(worded, c)).await, refused(UNAVAILABLE));
    let last = rani.say_seq(umum).await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn files_go_along_when_something_is_passed_on(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let [a, b, own] = [
        rani.upload_text("a").await,
        rani.upload_text("b").await,
        dewi.upload_text("sendiri").await,
    ];
    let source = rani.send_files(keuangan, "", &[a, b]).await;
    rani.act(out(source, b)).await;
    let passed = NewMessage {
        files: vec![own],
        ..passes_on(umum, source)
    };
    let id = passed.id;
    dewi.act(sends(passed)).await;
    let copy = budi.copy().await;
    let message = copy.message(id).unwrap();
    assert_eq!(names(message), [vec!["sendiri"], vec!["a"]]);
    let quote = message.quote.as_ref().unwrap();
    assert_eq!((quote.source, quote.body.as_str()), (None, ""));
    // Seen there now, but not what was taken out before.
    assert!(budi.may_read(a).await && !budi.may_read(b).await);
    // On from there: what was quoted, and not what came with it.
    let further = passes_on(umum, id);
    let further_id = further.id;
    budi.act(sends(further)).await;
    let copy = budi.copy().await;
    let further = copy.message(further_id).unwrap();
    assert_eq!(names(further), [vec![], vec!["a"]]);
    assert_eq!(world.number("SELECT count(*) FROM files").await, 3);
    // What only the quote holds is not theirs to take out.
    assert_eq!(dewi.try_to(out(id, a)).await, refused(UNAVAILABLE));
    // Their own can go, because the quote still says something.
    dewi.act(out(id, own)).await;

    // The copies stay when the original goes.
    rani.act(Command::DeleteMessage { message: source }).await;
    assert!(budi.may_read(a).await);
    let gone = sends(passes_on(umum, source));
    assert_eq!(dewi.try_to(gone).await, refused(UNAVAILABLE));
    for (person, message) in [(dewi, id), (budi, further_id)] {
        person.act(Command::DeleteMessage { message }).await;
    }
    assert!(!budi.may_read(a).await);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_want_a_file_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let at_once = async |first: (&Person, Command), second: (&Person, Command)| {
        let held = world.hold().await;
        let let_go = async {
            world.wait_for_blocked(2).await;
            held.commit().await.unwrap();
        };
        let (first, second, ()) =
            tokio::join!(first.0.try_to(first.1), second.0.try_to(second.1), let_go);
        [first, second]
    };
    for _ in 0..3 {
        let file = rani.upload_text("a").await;
        let send = || sends(with_files(umum, "", &[file]));
        let mut outcomes = at_once((rani, send()), (rani, send())).await;
        outcomes.sort_by_key(|it| *it != Outcome::Accepted);
        assert_eq!(outcomes, [Outcome::Accepted, refused(UNAVAILABLE)]);

        // Passed on while it is deleted: one copy with the file, or none.
        let source = rani
            .send_files(umum, "", &[rani.upload_text("b").await])
            .await;
        let passed = passes_on(umum, source);
        let id = passed.id;
        let delete = Command::DeleteMessage { message: source };
        let [passed, deleted] = at_once((dewi, sends(passed)), (rani, delete)).await;
        assert_eq!(deleted, Outcome::Accepted);
        let copy = dewi.copy().await;
        match passed {
            Outcome::Accepted => {
                let quote = copy.message(id).unwrap().quote.as_ref().unwrap();
                assert!(dewi.may_read(quote.files[0].id).await);
            }
            other @ Outcome::Refused(_) => assert_eq!(other, refused(UNAVAILABLE)),
        }
    }
}

const LOOK: Look = Look {
    skin: 3,
    hair: Hair::Headscarf,
    hair_color: 5,
    outfit: 7,
    glasses: true,
};

#[sqlx::test(migrator = "MIGRATOR")]
async fn people_have_a_face(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let set_guest = "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2";
    world.sql(set_guest, budi.id).await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let sets = |to| Command::ChangeProfile { to };
    let look = |value| sets(ProfileField::Look { value });
    let photo = |file| sets(ProfileField::Photo { file });
    let sent = batch(vec![look(LOOK)]);
    let first = rani.send(&sent).await;
    assert_eq!(rani.send(&sent).await, first);
    assert_eq!(rani.act(look(LOOK)).await, first.seq, "nothing changed");
    for wrong in [
        Look { skin: 4, ..LOOK },
        Look {
            hair: Hair::Unknown,
            ..LOOK
        },
    ] {
        assert_eq!(rani.try_to(look(wrong)).await, refused(INVALID));
    }
    let face = rani
        .upload("r.png", FilePurpose::Photo, &png(256, 256))
        .await;
    assert!(!budi.may_read(face).await, "it is no photo yet");
    let in_message = rani.upload("m.png", FilePurpose::Message, &png(9, 9)).await;
    let of_sari = sari.upload("s.png", FilePurpose::Photo, &png(9, 9)).await;
    let half = NewFile {
        purpose: FilePurpose::Photo,
        ..new_file("h.png", 9)
    };
    rani.begin(&half).await.unwrap();
    for wrong in [in_message, of_sari, half.id, content().into()] {
        assert_eq!(rani.try_to(photo(Some(wrong))).await, refused(UNAVAILABLE));
    }
    assert_eq!(dewi.try_to(photo(Some(face))).await, refused(UNAVAILABLE));
    let last = rani.act(photo(Some(face))).await;
    assert_eq!(rani.act(photo(Some(face))).await, last, "nothing changed");
    copy.follow_to(&mut live, last).await;
    let key = RecordKey::Member { id: rani.id };
    let Record::Member(member) = &copy.records[&key] else {
        panic!("not a member");
    };
    assert_eq!(member.profile.look, Some(LOOK));
    assert_eq!(member.profile.photo, Some(face));
    assert!(budi.may_read(face).await && !sari.may_read(face).await);
    copy.must_match(budi).await;
    // A guest has one too, and an old one is nobody's.
    let of_budi = budi.upload("b.png", FilePurpose::Photo, &png(9, 9)).await;
    budi.act(photo(Some(of_budi))).await;
    rani.act(photo(None)).await;
    assert!(!budi.may_read(face).await && rani.may_read(of_budi).await);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_workspace_makes_its_own_emoji(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let upload = async |person: &Person| {
        let bytes = png(64, 64);
        person.upload("e.png", FilePurpose::Emoji, &bytes).await
    };
    let adds = |id, name: &str, file| Command::AddEmoji {
        id,
        name: name.to_owned(),
        file,
    };
    let new_id = || EmojiId::from(content());
    let (crab, file) = (new_id(), upload(dewi).await);
    assert!(!budi.may_read(file).await, "it is no emoji yet");
    let sent = batch(vec![adds(crab, "kepiting", file)]);
    let first = dewi.send(&sent).await;
    assert_eq!(first.outcome, Outcome::Accepted);
    assert_eq!(dewi.send(&sent).await, first);
    copy.follow_to(&mut live, first.seq).await;
    let made = CustomEmoji {
        id: crab,
        name: "kepiting".to_owned(),
        file,
        by: dewi.id,
        is_deleted: false,
    };
    let key = RecordKey::Emoji { id: crab };
    assert_eq!(copy.records[&key], Record::Emoji(made.clone()));
    assert!(budi.may_read(file).await && !sari.may_read(file).await);

    let other = upload(rani).await;
    for wrong in ["", "Kepiting", "dua kata", ":a:", "a_", &"a".repeat(200)] {
        let outcome = rani.try_to(adds(new_id(), wrong, other)).await;
        assert_eq!(outcome, refused(INVALID), "{wrong}");
    }
    let photo = rani.upload("p.png", FilePurpose::Photo, &png(9, 9)).await;
    let of_sari = upload(sari).await;
    for (id, wrong) in [
        (new_id(), file),
        (new_id(), photo),
        (new_id(), of_sari),
        (new_id(), content().into()),
        (crab, other),
    ] {
        let outcome = rani.try_to(adds(id, "lain", wrong)).await;
        assert_eq!(outcome, refused(UNAVAILABLE));
    }
    let same_name = adds(new_id(), "kepiting", other);
    assert_eq!(rani.try_to(same_name.clone()).await, refused(TAKEN));

    // In a reaction, here and nowhere else.
    let message = rani.say(umum, "Halo").await;
    let reacts = |id, is_on| Command::React {
        message,
        emoji: Emoji::Custom { id },
        is_on,
    };
    let given = batch(vec![reacts(crab, true)]);
    let once = budi.send(&given).await;
    assert_eq!(budi.send(&given).await, once);
    rani.act(reacts(crab, true)).await;
    assert_eq!(
        budi.try_to(reacts(new_id(), true)).await,
        refused(UNAVAILABLE)
    );
    let there = sari.say(sari.channel("umum").await, "Halo").await;
    let foreign = Command::React {
        message: there,
        emoji: Emoji::Custom { id: crab },
        is_on: true,
    };
    assert_eq!(sari.try_to(foreign).await, refused(UNAVAILABLE));

    // Deleted, it still shows in old reactions, and its name is free.
    let delete = Command::DeleteEmoji { emoji: crab };
    let restore = Command::RestoreEmoji { emoji: crab };
    assert_eq!(sari.try_to(delete.clone()).await, refused(UNAVAILABLE));
    let last = rani.act(delete.clone()).await;
    assert_eq!(rani.act(delete.clone()).await, last, "nothing changed");
    copy.follow_to(&mut live, last).await;
    let deleted = CustomEmoji {
        is_deleted: true,
        ..made.clone()
    };
    assert_eq!(copy.records[&key], Record::Emoji(deleted));
    let reactions = &copy.message(message).unwrap().reactions;
    assert_eq!(reactions[0].emoji, Emoji::Custom { id: crab });
    assert_eq!(reactions[0].by, [budi.id, rani.id]);
    assert!(budi.may_read(file).await);
    assert_eq!(dewi.try_to(reacts(crab, true)).await, refused(UNAVAILABLE));
    budi.act(reacts(crab, false)).await;
    rani.act(same_name).await;
    assert_eq!(dewi.try_to(restore.clone()).await, refused(TAKEN));
    world
        .run("DELETE FROM emoji WHERE deleted_at IS NULL")
        .await;
    let last = dewi.act(restore.clone()).await;
    assert_eq!(dewi.act(restore.clone()).await, last, "nothing changed");
    dewi.act(delete.clone()).await;
    world
        .run("UPDATE emoji SET deleted_at = now() - interval '31 days'")
        .await;
    assert_eq!(dewi.try_to(restore.clone()).await, refused(UNAVAILABLE));

    // Not by guests, who learn nothing from it.
    let set_guest = "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2";
    world.sql(set_guest, budi.id).await;
    let new = NewFile {
        purpose: FilePurpose::Emoji,
        ..new_file("e.png", 9)
    };
    assert_eq!(budi.begin(&new).await, Err(NOT_THERE));
    let new = NewFile { size: 0, ..new };
    assert_eq!(budi.begin(&new).await, Err(MALFORMED));
    let missing = EmojiId::from(content());
    for command in [
        adds(new_id(), "tamu", other),
        delete,
        restore,
        Command::DeleteEmoji { emoji: missing },
        Command::RestoreEmoji { emoji: missing },
    ] {
        assert_eq!(budi.try_to(command).await, refused(UNAVAILABLE));
    }
    assert_eq!(rani.copy().await.access(budi.id), Some(Access::Guest));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_to_emoji(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let file = rani.upload("e.png", FilePurpose::Emoji, &png(9, 9)).await;
    let last = rani.upload("e.png", FilePurpose::Emoji, &png(9, 9)).await;
    let many = "
        WITH made AS (
            INSERT INTO files (workspace_id, id, uploader_id, name, size, kind, purpose, made_at,
                finished_at, format, width, height)
            SELECT f.workspace_id, n, f.uploader_id, f.name, f.size, f.kind, f.purpose,
                f.made_at, f.finished_at, f.format, f.width, f.height
            FROM files f, generate_series(1, 499) AS n
            WHERE f.workspace_id = $1 AND f.id = $2
            RETURNING workspace_id, id, uploader_id
        )
        INSERT INTO emoji (workspace_id, id, name, file_id, added_by)
        SELECT workspace_id, id, 'e' || id, id, uploader_id FROM made
    ";
    let query = sqlx::query(many).bind(i64::from(rani.workspace));
    query
        .bind(i64::from(file))
        .execute(&world.pool)
        .await
        .unwrap();
    let adds = |name: &str, file| Command::AddEmoji {
        id: content().into(),
        name: name.to_owned(),
        file,
    };
    rani.act(adds("terakhir", file)).await;
    let full = refused(RefusalReason::Full);
    assert_eq!(rani.try_to(adds("lebih", last)).await, full);
    let first = EmojiId::new(1).unwrap();
    rani.act(Command::DeleteEmoji { emoji: first }).await;
    rani.act(adds("lebih", last)).await;
    let restore = Command::RestoreEmoji { emoji: first };
    assert_eq!(rani.try_to(restore).await, full);
}
