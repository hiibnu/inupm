//! That everyone who follows the deliveries ends with what the server has,
//! whatever happens at the same time.
#![cfg(debug_assertions)]

mod common;

use common::{docs::in_channel, *};
use inupm_protocol::{
    ClientFrame, Command, ConversationId, Epoch, Load, MemberId, MessageId, Outcome, PROTOCOL,
    Position, Priority, ProjectId, Record, RecordKey, Resume, Scope, Seq, ServerFrame, TaskField,
    TaskId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn add(conversation: ConversationId, member: MemberId) -> Command {
    Command::AddToChannel {
        conversation,
        members: vec![member],
    }
}

fn remove(conversation: ConversationId, member: MemberId) -> Command {
    Command::RemoveFromChannel {
        conversation,
        member,
    }
}

/// Something that a person could do with what they see, or with the places in
/// `known` if they see none.
fn anything(
    dice: &mut Dice,
    copy: &Copy,
    people: &[MemberId],
    known: (ConversationId, ProjectId),
) -> Command {
    let channels: Vec<_> = copy.conversations().map(|it| it.id).collect();
    let projects: Vec<_> = copy.projects().map(|it| it.id).collect();
    let messages: Vec<MessageId> = copy.messages().iter().map(|it| it.id).collect();
    let tasks: Vec<TaskId> = copy.tasks().iter().map(|it| it.id).collect();
    let channel = dice.pick(&channels).unwrap_or(known.0);
    let person = dice.pick(people).unwrap();
    let word = format!("kata {}", dice.roll(1000));
    let any_message = dice.pick(&messages).unwrap_or_else(message_id);
    let any_task = dice.pick(&tasks).unwrap_or_else(task_id);
    match dice.roll(20) {
        0..=2 => says(message_id(), channel, &word),
        3 => Command::EditMessage {
            message: any_message,
            body: word,
        },
        4 => Command::DeleteMessage {
            message: any_message,
        },
        5 => Command::MarkRead {
            conversation: channel,
            seen: Position(fresh() % 50),
        },
        6 | 7 => {
            let project = dice.pick(&projects).unwrap_or(known.1);
            let mut new = new_task(project, &word, person);
            new.after = dice.pick(&tasks);
            Command::CreateTask(new)
        }
        8 => sets(any_task, title(&word)),
        9 => sets(
            any_task,
            TaskField::Priority {
                value: [Priority::Normal, Priority::High, Priority::Urgent][dice.roll(3)],
            },
        ),
        10 => sets(any_task, TaskField::Owner { value: person }),
        11 | 12 => Command::PlaceTask {
            task: any_task,
            after: dice.pick(&tasks),
        },
        13 => Command::DeleteTask { task: any_task },
        14 | 15 => remove(channel, person),
        _ => add(channel, person),
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everyone_ends_with_the_same_whatever_they_do_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let people = [world.rani.id, world.dewi.id, world.budi.id];
    let gudang = world.rani.project("Gudang").await;
    let known = (world.rani.channel("umum").await, gudang);
    // A guest has the most to gain and to lose.
    world
        .sql(
            "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2",
            world.budi.id,
        )
        .await;
    world
        .sql(
            "UPDATE conversations SET project_id = $2 WHERE workspace_id = $1 AND name = 'keuangan'",
            gudang,
        )
        .await;
    // Three writers, each of whom loses the connection again and again, and
    // decides by what they see, which may be old.
    let live = async |person: &Person, seed: u64| {
        let mut dice = Dice(seed);
        let mut copy = person.copy().await;
        let mut accepted = 0;
        let mut missed = 0;
        for _ in 0..12 {
            let mut connection = person.follow(&copy).await;
            if person.id == world.rani.id {
                // Whoever was taken out of everything could do nothing more, and
                // the walk would say little about them.
                for other in [world.dewi.id, world.budi.id] {
                    person.send(&batch(vec![add(known.0, other)])).await;
                }
            }
            // Most of what a guest tries is refused, and rightly so.
            let tries = if person.id == world.budi.id { 24 } else { 8 };
            for turn in 1..=tries {
                let several =
                    (0..=dice.roll(6) / 4).map(|_| anything(&mut dice, &copy, &people, known));
                let sent = batch(several.collect());
                let answer = person.send(&sent).await;
                accepted += i32::from(answer.outcome == Outcome::Accepted);
                // The cable is cut before the last one arrives.
                if turn < tries && dice.roll(2) == 0 {
                    copy.follow_to(&mut connection, answer.seq).await;
                }
            }
            missed += i32::from(copy.cursor < person.snapshot().await.seq);
            // Whatever is on the way when the cable is cut comes again.
        }
        assert!(missed > 0, "a cable was cut too early at least once");
        (copy, accepted)
    };
    let (rani, dewi, budi) = tokio::join!(
        live(&world.rani, 1),
        live(&world.dewi, 2),
        live(&world.budi, 3)
    );
    let last = world.rani.snapshot().await.seq;
    assert!(last > Seq(60), "enough happened: {last:?}");
    for (person, (mut copy, accepted)) in [
        (&world.rani, rani),
        (&world.dewi, dewi),
        (&world.budi, budi),
    ] {
        // Budi is a guest, who may do less.
        let least = if person.id == world.budi.id { 5 } else { 15 };
        assert!(accepted > least, "{accepted} of {last:?}");
        let mut connection = person.follow(&copy).await;
        copy.follow_to(&mut connection, last).await;
        copy.must_match(person).await;
    }
    // One order and one version for everybody who sees a thing.
    let (rani, dewi) = (world.rani.copy().await, world.dewi.copy().await);
    for (key, record) in &dewi.records {
        if matches!(key, RecordKey::ReadMark { .. } | RecordKey::InboxCounts) {
            continue;
        }
        let Some(of_rani) = rani.records.get(key) else {
            continue;
        };
        // Only the one person who it names hears of it.
        let [one, other] = [(of_rani, rani.me), (record, dewi.me)].map(|(it, reader)| {
            let mut it = it.clone();
            if let Record::Task(it) = &mut it {
                let only = it.details.only.take();
                assert!(only.is_none_or(|it| it == reader));
            }
            it
        });
        assert_eq!(one, other);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_writers_of_one_field_leave_the_later_value(pool: PgPool) {
    let world = World::new(pool).await;
    let gudang = world.rani.project("Gudang").await;
    let task = world.rani.plan(gudang, "Pesan rak").await;
    let mut copy = world.budi.copy().await;
    let mut live = world.budi.follow(&copy).await;

    let lock = world.hold().await;
    let urgent = TaskField::Priority {
        value: Priority::Urgent,
    };
    let (rani, dewi, other, ()) = tokio::join!(
        world.rani.act(sets(task, title("Rani"))),
        async {
            world.wait_for_blocked(1).await;
            world.dewi.act(sets(task, title("Dewi"))).await
        },
        async {
            world.wait_for_blocked(2).await;
            world.dewi.act(sets(task, urgent)).await
        },
        async {
            world.wait_for_blocked(3).await;
            lock.commit().await.unwrap();
        }
    );
    let mut all = [rani, dewi, other];
    all.sort();
    assert_eq!(all, [Seq(2), Seq(3), Seq(4)]);
    copy.follow_to(&mut live, Seq(4)).await;
    let result = copy.task(task).unwrap();
    let expected = if rani > dewi { "Rani" } else { "Dewi" };
    assert_eq!(result.title, expected);
    assert_eq!(result.priority, Priority::Urgent);
    copy.must_match(&world.budi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_change_on_its_way_is_not_skipped(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let mut copy = world.dewi.copy().await;
    let mut live = world.dewi.follow(&copy).await;

    // Someone has their number but did not commit yet.
    let mut slow = world.hold().await;
    let workspace = i64::from(world.rani.workspace);
    for sql in [
        "UPDATE workspace_counters SET seq = seq + 1 WHERE workspace_id = $1",
        "UPDATE conversations SET description = 'Baru' WHERE workspace_id = $1 AND name = 'umum'",
        "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, before_kind, before_id,
            after_kind, after_id, happened_at)
        SELECT $1, 1, 0, 'conversation', id, 'conversation', id, 'conversation', id, now()
        FROM conversations WHERE workspace_id = $1 AND name = 'umum'",
    ] {
        let query = sqlx::query(sql).bind(workspace);
        query.execute(&mut *slow).await.unwrap();
    }
    let ((), second) = tokio::join!(
        async {
            world.wait_for_blocked(1).await;
            // Neither a snapshot nor a new connection waits, or sees half of it.
            assert_eq!(world.budi.snapshot().await.seq, Seq(0));
            world.budi.follow(&world.budi.copy().await).await;
            slow.commit().await.unwrap();
        },
        world.rani.act(says(message_id(), umum, "Dua"))
    );
    assert_eq!(second, Seq(2));
    copy.follow_to(&mut live, second).await;
    copy.must_match(&world.dewi).await;
    let channel = copy.conversations().find(|it| it.id == umum).unwrap();
    assert_eq!(channel.description, "Baru");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_snapshot_and_a_delivery_show_one_moment(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let gudang = world.rani.project("Gudang").await;
    world.rani.say(umum, "Satu").await;
    let old = world.rani.copy().await;
    let task = world.rani.plan(gudang, "Pesan rak").await;

    // Both have read the number and are stopped right before the tasks, while
    // a batch goes through.
    let mut writer = world.hold().await;
    sqlx::query("LOCK TABLE tasks IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *writer)
        .await
        .unwrap();
    let mut live = world.rani.open(old.epoch, old.cursor).await;
    assert_eq!(live.hello().await.resume, Resume::Continue);
    let (snapshot, ()) = tokio::join!(world.rani.snapshot(), async {
        world.wait_for_blocked(2).await;
        let workspace = i64::from(world.rani.workspace);
        for sql in [
            "UPDATE workspace_counters SET seq = seq + 1 WHERE workspace_id = $1",
            "UPDATE tasks SET title = 'Baru' WHERE workspace_id = $1",
            "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, before_kind,
                before_id, after_kind, after_id, happened_at)
            SELECT $1, 3, 0, 'task', id, 'project', project_id, 'project', project_id, now()
            FROM tasks WHERE workspace_id = $1",
        ] {
            let query = sqlx::query(sql).bind(workspace);
            query.execute(&mut *writer).await.unwrap();
        }
        writer.commit().await.unwrap();
    });
    let mut copy = Copy::new(snapshot);
    assert_eq!(copy.cursor, Seq(2));
    assert_eq!(copy.task(task).unwrap().title, "Pesan rak");
    let mut followed = old;
    followed.apply(live.delivery().await);
    assert_eq!(followed.cursor, Seq(2));
    assert_eq!(followed.records, copy.records);

    // The change that went through meanwhile is not lost for either.
    world.rani.say(umum, "Lagi").await;
    followed.follow_to(&mut live, Seq(4)).await;
    followed.must_match(&world.rani).await;
    let mut live = world.rani.follow(&copy).await;
    copy.follow_to(&mut live, Seq(4)).await;
    copy.must_match(&world.rani).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_message_does_not_pass_a_removal_that_came_first(pool: PgPool) {
    let world = World::new(pool).await;
    let keuangan = world.rani.channel("keuangan").await;
    let mut dewi = world.dewi.copy().await;
    let mut live = world.dewi.follow(&dewi).await;

    let lock = world.hold().await;
    let ((), late, ()) = tokio::join!(
        async {
            world.rani.act(remove(keuangan, world.dewi.id)).await;
        },
        async {
            world.wait_for_blocked(1).await;
            // The rights still held when this one was sent.
            world
                .dewi
                .try_to(says(message_id(), keuangan, "Terlambat"))
                .await
        },
        async {
            world.wait_for_blocked(2).await;
            lock.commit().await.unwrap();
        }
    );
    assert_eq!(late, refused(UNAVAILABLE));
    dewi.follow_to(&mut live, Seq(1)).await;
    assert!(!dewi.has(Scope::Conversation { id: keuangan }));
    dewi.must_match(&world.dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn hidden_changes_still_move_the_cursor(pool: PgPool) {
    let world = World::new(pool).await;
    let pribadi = world.rani.project("Pribadi").await;
    let copy = world.dewi.copy().await;
    let mut live = world.dewi.follow(&copy).await;
    for _ in 0..3 {
        world.rani.plan(pribadi, "Rahasia").await;
    }
    let mut cursor = copy.cursor;
    while cursor < Seq(3) {
        let delivery = live.delivery().await;
        assert_eq!(delivery.from, cursor);
        cursor = delivery.to;
        let empty = inupm_protocol::Delivery {
            from: delivery.from,
            to: delivery.to,
            ..Default::default()
        };
        assert_eq!(delivery, empty);
    }
    // In one piece for someone who was away.
    let mut late = world.dewi.follow(&copy).await;
    let delivery = late.delivery().await;
    assert_eq!((delivery.from, delivery.to), (Seq(0), Seq(3)));
    assert!(delivery.records.is_empty() && delivery.removed.is_empty());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn access_comes_and_goes_with_everything_in_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let keuangan = rani.channel("keuangan").await;
    let scope = Scope::Conversation { id: keuangan };
    let old = rani.say(keuangan, "Lama").await;
    let gone = rani.say(keuangan, "Dihapus").await;
    rani.act(Command::DeleteMessage { message: gone }).await;
    let away = budi.copy().await;
    assert!(!away.has(scope));

    let mut copy = away.clone();
    let mut live = budi.follow(&copy).await;
    let seq = rani.act(add(keuangan, budi.id)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.records.contains_key(&RecordKey::Message { id: old }));
    assert!(!copy.records.contains_key(&RecordKey::Message { id: gone }));
    let mark = RecordKey::ReadMark {
        conversation: keuangan,
    };
    assert!(copy.records.contains_key(&mark));
    copy.must_match(budi).await;
    let inside = copy.clone();

    let seq = rani.act(remove(keuangan, budi.id)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(!copy.has(scope));
    copy.must_match(budi).await;

    // Written and changed while Budi could not see it.
    rani.say(keuangan, "Tanpa Budi").await;
    rani.act(Command::EditMessage {
        message: old,
        body: "Lebih baru".to_owned(),
    })
    .await;
    // Away since before all of it, or since Budi was inside: out both times.
    // Rights can take items along, so the counts come, whatever they say.
    let counts = [Record::InboxCounts(inupm_protocol::InboxCounts::default())];
    for since in [&away, &inside] {
        let mut late = since.clone();
        let mut live = budi.follow(&late).await;
        let delivery = live.delivery().await;
        assert_eq!(delivery.lost, [scope]);
        assert_eq!(delivery.gained, []);
        assert_eq!(delivery.records, counts);
        late.apply(delivery);
        late.must_match(budi).await;
    }
    // Back in, for someone who never noticed being out.
    let seq = rani.act(add(keuangan, budi.id)).await;
    for since in [&away, &inside, &copy] {
        let mut late = since.clone();
        let mut live = budi.follow(&late).await;
        let delivery = live.delivery().await;
        assert_eq!(delivery.gained.len(), 1);
        assert_eq!(delivery.lost, []);
        assert_eq!(delivery.records, counts);
        late.apply(delivery);
        assert_eq!(late.cursor, seq);
        late.must_match(budi).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_guest_sees_a_project_through_its_channels(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let gudang = rani.project("Gudang").await;
    let [umum, keuangan] = [rani.channel("umum").await, rani.channel("keuangan").await];
    let task = rani.plan(gudang, "Pesan rak").await;
    world
        .sql(
            "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2",
            budi.id,
        )
        .await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    assert!(copy.task(task).is_none());
    world
        .sql(
            "UPDATE conversations SET project_id = $2 WHERE workspace_id = $1 AND is_private",
            gudang,
        )
        .await;
    let seq = rani.act(add(keuangan, budi.id)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.task(task).is_some());
    copy.must_match(budi).await;

    // Out of one and into another in the same batch: the project stays.
    world
        .sql(
            "UPDATE conversations SET project_id = $2 WHERE workspace_id = $1 AND name = 'umum'",
            gudang,
        )
        .await;
    rani.act(remove(umum, budi.id)).await;
    let swap = batch(vec![remove(keuangan, budi.id), add(umum, budi.id)]);
    let answer = rani.send(&swap).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    let mut swapped = None;
    while copy.cursor < answer.seq {
        let delivery = live.delivery().await;
        copy.apply(delivery.clone());
        swapped = Some(delivery);
    }
    let swapped = swapped.unwrap();
    assert!(swapped.lost.contains(&Scope::Conversation { id: keuangan }));
    assert!(!swapped.lost.contains(&Scope::Project { id: gudang }));
    copy.must_match(budi).await;

    let seq = rani.act(remove(umum, budi.id)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(!copy.has(Scope::Project { id: gudang }));
    copy.must_match(budi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_that_moves_out_of_sight_is_removed(pool: PgPool) {
    let world = World::new(pool).await;
    let gudang = world.rani.project("Gudang").await;
    let pribadi = world.rani.project("Pribadi").await;
    let task = world.rani.plan(gudang, "Pesan rak").await;
    let mut copy = world.dewi.copy().await;
    // Step 1 has no command for this, but the events are made for it.
    let mut tx = world.hold().await;
    let workspace = i64::from(world.rani.workspace);
    let steps = [
        "UPDATE workspace_counters SET seq = seq + 1 WHERE workspace_id = $1 AND $2 > 0 AND $3 > 0",
        "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, before_kind, before_id,
            after_kind, after_id, happened_at)
        SELECT $1, 2, 0, 'task', id, 'project', $3, 'project', $2, now() FROM tasks",
        "UPDATE tasks SET project_id = $2, stage_id = $2 * 10 WHERE workspace_id = $1 AND $3 > 0",
    ];
    for sql in steps {
        let query = sqlx::query(sql).bind(workspace);
        let query = query.bind(i64::from(pribadi)).bind(i64::from(gudang));
        query.execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    let mut live = world.dewi.follow(&copy).await;
    let delivery = live.delivery().await;
    assert_eq!(delivery.removed, [RecordKey::Task { id: task }]);
    copy.apply(delivery);
    copy.must_match(&world.dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn another_history_means_loading_again(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    world.rani.say(umum, "Satu").await;
    let copy = world.rani.copy().await;
    let reload = async |epoch, cursor| {
        let mut live = world.rani.open(epoch, cursor).await;
        let hello = live.hello().await;
        if hello.resume == Resume::Reload {
            assert!(live.is_closed().await);
        }
        (hello.resume, hello.seq, hello.epoch)
    };
    let known = |resume| (resume, Seq(1), copy.epoch);
    let other = Epoch::from_bytes([1; 16]);
    assert_eq!(reload(copy.epoch, Seq(1)).await, known(Resume::Continue));
    assert_eq!(reload(other, Seq(1)).await, known(Resume::Reload));
    assert_eq!(reload(copy.epoch, Seq(2)).await, known(Resume::Reload));
    assert_eq!(
        reload(copy.epoch, Seq(u64::MAX)).await,
        known(Resume::Reload)
    );

    // What a restored backup looks like: the same numbers for other things.
    sqlx::raw_sql(
        "UPDATE server_state SET epoch = decode(replace(gen_random_uuid()::text, '-', ''), 'hex')",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    let (resume, _, epoch) = reload(copy.epoch, Seq(1)).await;
    assert_eq!(resume, Resume::Reload);
    assert_ne!(epoch, copy.epoch);
    assert_eq!(world.rani.snapshot().await.epoch, epoch);
    let sent = batch(vec![says(message_id(), umum, "Dua")]);
    assert_eq!(world.rani.send(&sent).await.epoch, epoch);
    assert_eq!(reload(epoch, Seq(2)).await.0, Resume::Continue);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn too_far_behind_means_loading_again(pool: PgPool) {
    let mut world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let start = world.rani.copy().await;
    for _ in 0..3 {
        world.rani.say(umum, "Halo").await;
    }
    world
        .sql(
            "UPDATE events SET happened_at = now() - interval '31 days'
            WHERE workspace_id = $1 AND seq <= $2",
            2_i64,
        )
        .await;
    // Old ones are deleted when a server starts.
    world.stop().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut rani = world.rani.clone();
    rani.move_to(listener.local_addr().unwrap());
    let server = inupm_server::serve(
        listener,
        world.pool.clone(),
        accounts(&[]),
        world.storage(),
        std::future::pending(),
    );
    let server = tokio::spawn(server);
    let forgotten = async {
        let query = "SELECT count(*) FROM events";
        while sqlx::query_scalar::<_, i64>(query)
            .fetch_one(&world.pool)
            .await
            .unwrap()
            > 1
        {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(PATIENCE, forgotten).await.unwrap();
    let resume = async |cursor| {
        let mut live = rani.open(start.epoch, cursor).await;
        live.hello().await.resume
    };
    assert_eq!(resume(Seq(1)).await, Resume::Reload);
    assert_eq!(resume(Seq(2)).await, Resume::Continue);

    // More than is worth catching up on.
    world
        .sql(
            "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, before_kind,
                before_id, happened_at)
            SELECT $1, 3, nth, 'message', nth, 'conversation', $2, now()
            FROM generate_series(1, 5000) AS nth",
            umum,
        )
        .await;
    assert_eq!(resume(Seq(2)).await, Resume::Reload);
    assert_eq!(resume(Seq(3)).await, Resume::Continue);
    server.abort();
}

/// Everyone gains the same documents at once. Only some may take memory for
/// them at a time, and the others neither lose anything nor hold up anyone.
#[sqlx::test(migrator = "MIGRATOR")]
async fn large_deliveries_wait_for_each_other(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let arsip = rani.make_channel("arsip", true, &[]).await;
    let first = rani.begin_doc(in_channel(arsip), "", "a").await;
    let more = "INSERT INTO docs (workspace_id, id, conversation_id, author_id, title, body,
            written_by, from_at, written_at)
        SELECT workspace_id, id + n, conversation_id, author_id, title, repeat('a', 100000),
            written_by, from_at, written_at
        FROM docs, generate_series(1, 110) AS n WHERE id = $1";
    let query = sqlx::query(more).bind(i64::from(first));
    query.execute(&world.pool).await.unwrap();

    let mut copy = dewi.copy().await;
    let mut news = budi.copy().await;
    // They never read, and hold what is on its way to them.
    let mut idle = Vec::new();
    for _ in 0..3 {
        let (go, wait) = std::sync::mpsc::channel();
        let mut live = Live::open_after(dewi, String::new(), wait).await;
        live.say(&ClientFrame::Start {
            protocol: PROTOCOL,
            epoch: copy.epoch,
            cursor: copy.cursor,
        });
        idle.push((go, live));
    }
    rani.act(add(arsip, dewi.id)).await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let mut late = dewi.follow(&copy).await;
    let lane = timeline(umum);
    let request = late.ask(Load::Latest { lane });
    // Whoever needs no place does not wait.
    let mut live = budi.follow(&news).await;
    rani.say(umum, "Halo").await;
    let last = rani.snapshot().await.seq;
    news.follow_to(&mut live, last).await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    // Only who is there.
    while let Ok(frame) = late.frames.try_recv() {
        assert!(frame.len() < 10_000, "a fourth one came");
    }

    for (go, live) in idle {
        drop(go);
        drop(live);
    }
    copy.follow_to(&mut late, last).await;
    copy.must_match(dewi).await;
    assert_eq!(copy.docs().count(), 111);
    match late.numbered().await {
        Some(ServerFrame::Page(page)) => assert_eq!(page.request, request),
        other => panic!("not a page: {other:?}"),
    }
}
