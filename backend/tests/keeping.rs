//! What stays, what goes for good, and how much there may be.
#![cfg(debug_assertions)]

mod common;

use std::time::Duration;

use common::{work::*, *};
use inupm_protocol::{
    Availability, ChatLine, Command, Contact, FoundMessages, Happened, Load, MessageContent,
    MessageId, MessageSearch, NewMessage, Outcome, Position, ProfileField, Record, RecordKey,
    RefusalReason, RelationKind, Status, TaskId, Timestamp, Zone, limits, search,
};
use inupm_server::{MIGRATOR, dev_seed};
use sqlx::{PgPool, migrate::Migrator};
use tokio::time::{sleep, timeout};

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_was_deleted_long_ago_goes_for_good(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    let source = dewi.say(umum, "Asal").await;
    // One that nobody answered, one that was, and one whose answers go too.
    let alone = rani.say(umum, "Rahasia sendiri").await;
    let mut asked = passes_on(umum, source);
    asked.body = "Rahasia ditanya".to_owned();
    let answered = asked.id;
    rani.act(Command::SendMessage(asked)).await;
    dewi.reply(umum, answered).await;
    let empty = rani.say(umum, "Rahasia kosong").await;
    let last_reply = rani.reply(umum, empty).await;
    let recent = rani.say(umum, "Baru saja").await;
    for message in [alone, answered, empty] {
        dewi.act(reacts(message, "🦀", true)).await;
        dewi.act(Command::PinMessage { message }).await;
        dewi.act(Command::SaveMessage { message }).await;
    }
    for message in [alone, last_reply, answered, empty, recent] {
        rani.act(Command::DeleteMessage { message }).await;
    }
    let old = [alone, last_reply, answered, empty].map(i64::from);
    sqlx::query("UPDATE messages SET deleted_at = now() - interval '31 days' WHERE id = ANY($1)")
        .bind(&old[..])
        .execute(&world.pool)
        .await
        .unwrap();
    // Too late by now, whether it was cleaned up or not.
    let restore = |message| Command::RestoreMessage { message };
    assert_eq!(rani.try_to(restore(alone)).await, refused(UNAVAILABLE));
    let before = dewi.copy().await;

    world.restart().await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let left = "SELECT count(*) FROM messages WHERE deleted_at IS NOT NULL";
    let cleaned = async {
        while world
            .number("SELECT count(*) FROM messages WHERE body LIKE 'Rahasia%'")
            .await
            > 0
        {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, cleaned).await.unwrap();
    assert_eq!(world.number(left).await, 2, "the place and the recent one");
    let rest = "SELECT (SELECT count(*) FROM reactions) + (SELECT count(*) FROM pins)
        + (SELECT count(*) FROM saved_messages)";
    assert_eq!(world.number(rest).await, 0);
    let quotes = "SELECT count(*) FROM messages WHERE quote_body IS NOT NULL";
    assert_eq!(world.number(quotes).await, 0);
    // Nobody notices, because nobody had any of it.
    let after = dewi.copy().await;
    assert_eq!(
        (after.cursor, &after.records),
        (before.cursor, &before.records)
    );
    let place = after.message(answered).unwrap();
    assert_eq!(place.content, MessageContent::Deleted);
    assert_eq!(place.replies.as_ref().unwrap().count, 1);
    assert_eq!(rani.try_to(restore(answered)).await, refused(UNAVAILABLE));
    rani.act(restore(recent)).await;
    // The thread goes on under it, and the place goes with the last answer.
    dewi.reply(umum, answered).await;
}

#[sqlx::test(migrations = false)]
async fn a_company_of_the_last_version_goes_on(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 3).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    let people = dev_seed(&pool).await.unwrap();
    // As the server of step 2 wrote it: words, a line, something deleted, how
    // far Dewi read, and events that nobody has heard yet.
    let old = "
        WITH place AS (
            SELECT c.workspace_id, c.id, w.r, w.d FROM conversations c JOIN (
                SELECT workspace_id, min(id) FILTER (WHERE name = 'Rani') AS r,
                    min(id) FILTER (WHERE name = 'Dewi') AS d
                FROM members GROUP BY workspace_id
            ) w USING (workspace_id)
            WHERE c.name = 'umum' AND w.r IS NOT NULL
        ), said AS (
            INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at,
                body, line, deleted_at)
            SELECT workspace_id, 1000 + n, id, n, r, now(),
                CASE WHEN n <> 2 THEN 'Lama ' || n END,
                CASE WHEN n = 2 THEN jsonb_build_object('line', 'left') END,
                CASE WHEN n = 3 THEN now() END
            FROM place, generate_series(1, 80) AS n
            RETURNING workspace_id, id, conversation_id
        ), counted AS (
            UPDATE conversations c SET last_position = 80 FROM place p
            WHERE c.workspace_id = p.workspace_id AND c.id = p.id
        ), seen AS (
            UPDATE conversation_members i SET seen_position = 60 FROM place p
            WHERE i.workspace_id = p.workspace_id AND i.conversation_id = p.id
                AND i.member_id = p.d
        ), told AS (
            INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind, after_id,
                happened_at)
            SELECT workspace_id, 1, id, 'message', id, 'conversation', conversation_id, now()
            FROM said
        )
        UPDATE workspace_counters w SET seq = 1 FROM place p WHERE w.workspace_id = p.workspace_id
    ";
    sqlx::query(old).execute(&pool).await.unwrap();
    MIGRATOR.run(&pool).await.unwrap();

    let world = World::over(pool, people, &[]).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = dewi.channel("umum").await;
    let mut copy = dewi.copy().await;
    let mark = &copy.records[&RecordKey::ReadMark { conversation: umum }];
    let Record::ReadMark(mark) = mark else {
        panic!("no mark");
    };
    assert_eq!(mark.unread.map(|it| (it.count, it.first.0)), Some((20, 61)));
    let mut live = dewi.follow(&copy).await;
    let lane = timeline(umum);
    let before = copy.tails[&lane];
    copy.load(&mut live, Load::Earlier { lane, before }).await;
    assert_eq!(
        (copy.tails[&lane], copy.messages().len()),
        (Position(1), 79)
    );
    let line = copy.messages()[1].content.clone();
    let left = ChatLine::Left;
    assert_eq!(line, MessageContent::Line { line: left });
    let root = copy.messages()[0].id;
    rani.reply(umum, root).await;
    let last = rani.act(reacts(root, "👍", true)).await;
    copy.follow_to(&mut live, last).await;
    let gone = MessageId::new(1003).unwrap();
    let last = rani.act(Command::RestoreMessage { message: gone }).await;
    copy.follow_to(&mut live, last).await;
    assert!(copy.message(gone).is_some());
    copy.must_match(dewi).await;
    // What was said before can be found, and passed on with a file.
    let wanted = MessageSearch {
        words: "lama 77".to_owned(),
        ..MessageSearch::default()
    };
    let path = search::search_messages(dewi.workspace);
    let found: FoundMessages = dewi.ask_json(&path, &wanted).await.unwrap();
    let old = MessageId::new(1077).unwrap();
    assert_eq!((found.count, found.messages[0].id), (1, old));
    let file = dewi.upload_text("baru.txt").await;
    let new = NewMessage {
        files: vec![file],
        ..passes_on(umum, old)
    };
    let last = dewi.act(Command::SendMessage(new)).await;
    copy.follow_to(&mut live, last).await;
    assert!(rani.may_read(file).await);

    // Someone who was away since before the change hears all of it.
    let mut late = copy.clone();
    late.cursor = inupm_protocol::Seq(0);
    late.follow_to(&mut dewi.follow(&late).await, last).await;
    assert_eq!(late.records, copy.records);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_to_what_one_person_does_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let seen = || Command::MarkRead {
        conversation: umum,
        seen: Position(1),
    };
    let many = |count| batch((0..count).map(|_| seen()).collect());
    let first = many(200);
    assert_eq!(rani.post(&first).await.0, 200);
    let mut last = (200, String::new());
    // What is sent again counts as well.
    for _ in 0..4 {
        last = rani.post(&first).await;
        if last.0 != 200 {
            break;
        }
    }
    assert_eq!(last.0, 429);
    let error: inupm_protocol::http::ErrorBody = serde_json::from_str(&last.1).unwrap();
    let wait = error.wait.unwrap();
    assert!((1..=20).contains(&wait), "{wait}");
    // Nobody else is held up.
    assert_eq!(dewi.post(&many(200)).await.0, 200);

    // Channels and conversations are fewer, and only those that were made count.
    let start = |members: &[_]| Command::StartChat {
        id: conversation_id(),
        members: members.to_vec(),
    };
    dewi.start(&[rani.id]).await;
    let again: Vec<_> = (0..30).map(|_| start(&[rani.id])).collect();
    assert_eq!(dewi.post(&batch(again)).await.0, 200);
    let make = |nth: usize| {
        let new = new_channel(&format!("kanal-{nth}"), false, &[]);
        batch(vec![Command::CreateChannel(new)])
    };
    let refused_ones = vec![
        Command::CreateChannel(new_channel("gagal", false, &[])),
        Command::Unknown,
    ];
    for _ in 0..3 {
        // Each time under another name.
        let answer = dewi.send(&batch(refused_ones.clone())).await;
        assert!(matches!(answer.outcome, Outcome::Refused(_)));
    }
    for nth in 0..19 {
        assert_eq!(dewi.post(&make(nth)).await.0, 200, "{nth}");
    }
    let over = make(19);
    let (status, body) = dewi.post(&over).await;
    assert_eq!(status, 429);
    let error: inupm_protocol::http::ErrorBody = serde_json::from_str(&body).unwrap();
    assert!((1..=180).contains(&error.wait.unwrap()));
    let known = "SELECT count(*) FROM conversations WHERE name = 'kanal-19'";
    assert_eq!(world.number(known).await, 0);
    // Not an answer that stays: the same batch can come later. Writing goes on.
    let stored = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM commands WHERE id = $1");
    let stored = stored.bind(over.id.as_bytes().as_slice());
    assert_eq!(stored.fetch_one(&world.pool).await.unwrap(), 0);
    dewi.say(umum, "Masih bisa").await;

    // Many tasks in one command count as many.
    let gudang = rani.project("Gudang").await;
    let mut last = 200;
    for _ in 0..12 {
        let tasks = (0..100).map(|_| new_task(gudang, "", dewi.id));
        let tasks = tasks.collect();
        let many = batch(vec![Command::CreateTasks { tasks }]);
        last = world.budi.post(&many).await.0;
        if last != 200 {
            break;
        }
    }
    assert_eq!(last, 429);
}

/// A company of step 3 with tasks, what one of its applications still had to
/// send, and what that one was not told yet.
#[sqlx::test(migrations = false)]
async fn a_company_goes_on_with_its_tasks(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 4).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    let people = dev_seed(&pool).await.unwrap();
    let old = "
        INSERT INTO tasks (workspace_id, id, project_id, number, title, stage_id, owner_id, rank,
            created_by, created_at, deleted_at)
        SELECT p.workspace_id, 100 + n, p.id, n, 'Lama ' || n, s.id, m.id, n * 1000, m.id, now(),
            CASE WHEN n = 3 THEN now() END
        FROM projects p
            JOIN members m ON m.workspace_id = p.workspace_id AND m.name = 'Rani'
            JOIN stages s ON s.workspace_id = p.workspace_id AND s.project_id = p.id
                AND s.place = 0,
            generate_series(1, 4) AS n
        WHERE p.name = 'Gudang'
    ";
    let done = sqlx::query(old).execute(&pool).await.unwrap();
    assert_eq!(done.rows_affected(), 4);
    let update = "UPDATE projects SET last_number = 4 WHERE name = 'Gudang'";
    sqlx::query(update).execute(&pool).await.unwrap();
    // Dewi sent this one, it was accepted, and the answer was lost.
    let answered = batch(vec![Command::DeleteTask {
        task: TaskId::new(103).unwrap(),
    }]);
    let stored = "INSERT INTO commands (workspace_id, member_id, id, seq, answered_at)
        SELECT workspace_id, id, $1, 0, now() FROM members WHERE name = 'Dewi'";
    let query = sqlx::query(stored).bind(answered.id.as_bytes().to_vec());
    query.execute(&pool).await.unwrap();
    MIGRATOR.run(&pool).await.unwrap();

    let world = World::over(pool, people, &[]).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    assert_eq!(dewi.send(&answered).await.outcome, Outcome::Accepted);
    // What it had not sent, in the words of step 3.
    let new = task_id();
    let stage = rani.sees_project(gudang).await.stages[1].id;
    let mut waiting = batch(Vec::new());
    let words = serde_json::json!([
        {
            "command": "create_task", "id": new, "project": gudang, "title": "Dari luring",
            "stage": stage, "owner": dewi.id,
        },
        {
            "command": "change_task", "task": 101, "to": { "field": "title", "value": "Baru" },
        },
    ]);
    waiting.commands = serde_json::from_value(words).unwrap();
    let answer = dewi.send(&waiting).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(dewi.send(&waiting).await, answer);
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let seen: Vec<_> = copy.tasks().iter().map(|it| it.number).collect();
    assert_eq!(seen.iter().sum::<u32>(), 1 + 2 + 4 + 5, "{seen:?}");
    // Everything new works on what is old.
    let [one, two, three, four] = [101, 102, 103, 104].map(|it| TaskId::new(it).unwrap());
    assert_eq!(copy.task(one).unwrap().title, "Baru");
    let toko = rani.make_project("Toko", "TK").await;
    let tag = rani.make_tag("Lama", None).await;
    let last = dewi.act(Command::RestoreTask { task: three }).await;
    copy.follow_to(&mut live, last).await;
    dewi.do_all(vec![
        joins(two, Some(one)),
        tags(two, tag, true),
        relates(three, four, Some(RelationKind::BlockedBy)),
        moves(one, gudang, toko),
        moves(one, toko, gudang),
    ])
    .await;
    let last = dewi.act(moves(four, gudang, toko)).await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(budi).await;
    assert_eq!(copy.task(two).unwrap().number, 2);
    // So does what came last: words and files, a series, a template, a message.
    let load = Load::Comments {
        task: two,
        before: None,
    };
    copy.load(&mut live, load).await;
    let file = dewi.task_file("lama.pdf").await;
    let template = new_template(gudang, "Lama", vec![plan_of("Lama", dewi.id)]);
    let umum = dewi.channel("umum").await;
    let said = dewi.say(umum, "Soal itu").await;
    dewi.do_all(vec![
        Command::AddComment(new_comment(two, "Masih ada", &[file])),
        Command::SaveTemplate(template),
        repeats(two, Some(inupm_protocol::Repeat::Week)),
        links(said, Some(two)),
        Command::SendMessage(shares(umum, three)),
    ])
    .await;
    dewi.finish(two).await;
    let next = dewi.next_of(two).await.unwrap();
    assert_eq!(dewi.see(next).await.number, 6);
    let last = dewi.act(sets(next, title("Berikutnya"))).await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(budi).await;
    assert_eq!(copy.comments(two).len(), 1);
    let load = Load::History {
        task: one,
        before: None,
    };
    let page = budi.look_up(load).await;
    assert_eq!(page.changes.last().unwrap().what, Happened::Created);
    let private = budi.copy().await;
    let private = private.projects().find(|it| it.is_private).unwrap().id;
    budi.plan(private, "Milikku").await;
    // The history of an old task begins with its creation, by whom it was.
    let entries = world.history(one).await;
    assert_eq!(entries[0], Happened::Created);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn people_say_how_they_are(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let sets = |to| Command::ChangeProfile { to };
    let contact = Contact {
        team: "  Gudang  utama ".to_owned(),
        phone: "0812 0000".to_owned(),
        email: "rani@rakit.test".to_owned(),
        zone: Zone::Eastern,
    };
    let until = Some(Timestamp::from_unix_millis(1_900_000_000_123));
    let status = Status {
        text: " Makan  siang ".to_owned(),
        until,
    };
    let contact = sets(ProfileField::Contact { value: contact });
    let away = sets(ProfileField::Availability {
        value: Availability::Away,
    });
    let status_of = |value| sets(ProfileField::Status { value });
    for command in [contact, away, status_of(Some(status.clone()))] {
        let last = rani.act(command.clone()).await;
        assert_eq!(rani.act(command).await, last, "the same is nothing");
        copy.follow_to(&mut live, last).await;
    }
    let profile = |copy: &Copy| match &copy.records[&RecordKey::Member { id: rani.id }] {
        Record::Member(it) => it.profile.clone(),
        other => panic!("{other:?}"),
    };
    let told = profile(&copy);
    assert_eq!(told.contact.unwrap().team, "Gudang utama");
    assert_eq!(told.availability, Availability::Away);
    let expected = Status {
        text: "Makan siang".to_owned(),
        until,
    };
    assert_eq!(told.status, Some(expected));
    copy.must_match(budi).await;
    let last = rani.act(status_of(None)).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(profile(&copy).status, None);
    for text in [String::new(), "x".repeat(101)] {
        let bad = Status { text, until: None };
        assert_eq!(rani.try_to(status_of(Some(bad))).await, refused(INVALID));
    }
    let long = Contact {
        phone: "1".repeat(121),
        ..Contact::default()
    };
    let long = sets(ProfileField::Contact { value: long });
    assert_eq!(rani.try_to(long).await, refused(INVALID));
    // A time that no calendar has is as far away as one can say.
    let far = Status {
        text: "Selamanya".to_owned(),
        until: Some(Timestamp::from_unix_millis(i64::MAX)),
    };
    rani.act(status_of(Some(far))).await;
    let kept = profile(&rani.copy().await).status.unwrap().until;
    assert_eq!(kept.unwrap().unix_millis(), 253_402_300_799_999);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_saves_without_end(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let message = rani.say(umum, "Satu lagi").await;
    let old = "
        WITH many AS (
            INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at,
                body)
            SELECT $1, n, $2, 1000 + n, $3, now(), 'Lama' FROM generate_series(1, $4) AS n
            RETURNING workspace_id, id, conversation_id
        )
        INSERT INTO saved_messages (workspace_id, member_id, message_id, conversation_id, at)
        SELECT workspace_id, $3, id, conversation_id, now() FROM many
    ";
    let query = sqlx::query(old).bind(i64::from(rani.workspace));
    let query = query.bind(i64::from(umum)).bind(i64::from(rani.id));
    let query = query.bind(i64::try_from(limits::SAVED).unwrap());
    query.execute(&world.pool).await.unwrap();
    let save = Command::SaveMessage { message };
    let full = refused(RefusalReason::Full);
    assert_eq!(rani.try_to(save.clone()).await, full);
    // It is a limit of one person, and there is room after one is let go.
    dewi.act(save.clone()).await;
    let first = MessageId::new(1).unwrap();
    rani.act(Command::UnsaveMessage { message: first }).await;
    rani.act(save).await;
}
