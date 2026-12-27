//! Messages that wait for their time, and the worker that sends them.
#![cfg(debug_assertions)]

mod common;

use common::{files::with_files, own::*, work::*, *};
use inupm_protocol::{
    ChannelField, Command, MessageId, NewMessage, Outcome, Posting, RecordKey, SendProblem, limits,
};
use inupm_server::{MIGRATOR, dev_seed, run_due};
use sqlx::{PgPool, migrate::Migrator};

const SENT: &str = "SELECT count(*) FROM messages WHERE body LIKE 'Nanti%'";
const WAITING: &str = "SELECT count(*) FROM scheduled_messages";
const JOBS: &str = "SELECT count(*) FROM jobs WHERE kind = 'send'";

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_message_waits_unseen_and_goes_out_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let root = dewi.say(umum, "Siapa ke gudang?").await;
    let file = rani.upload_text("daftar.txt").await;
    let new = NewMessage {
        thread: Some(root),
        echo: Some(message_id()),
        shares: Some(task),
        ..with_files(umum, " Nanti saya, @budi ", &[file])
    };
    let mut phone = rani.copy().await;
    let mut on_phone = rani.follow(&phone).await;
    let mut other = dewi.copy().await;
    let mut to_dewi = dewi.follow(&other).await;
    let at = ahead(DAY);
    let sent = batch(vec![schedules(new.clone(), at)]);
    let answer = rani.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    // The answer was lost.
    assert_eq!(rani.send(&sent).await, answer);
    assert_eq!(world.number(WAITING).await, 1);
    phone.follow_to(&mut on_phone, answer.seq).await;
    let waiting = phone.waiting(new.id).unwrap().clone();
    assert_eq!(waiting.body, "Nanti saya, @budi");
    assert_eq!((waiting.at, waiting.problem), (at, None));
    assert_eq!((waiting.thread, waiting.echo), (new.thread, new.echo));
    assert_eq!(waiting.shares, Some(task));
    assert_eq!(waiting.files[0].id, file);
    phone.must_match(rani).await;

    let heard = to_dewi.delivery().await;
    assert!(heard.records.is_empty() && heard.removed.is_empty());
    other.apply(heard);
    assert!(rani.may_read(file).await && !dewi.may_read(file).await);

    // The second line of the worker of a server: nothing before its time.
    due_at(&world.pool, ahead(DAY - 60 * SECOND)).await;
    assert_eq!(world.number(SENT).await, 0);
    let then = ahead(DAY + SECOND);
    due_at(&world.pool, then).await;
    due_at(&world.pool, ahead(2 * DAY)).await;
    assert_eq!(world.number(SENT).await, 1);
    let seq = dewi.say_seq(umum).await;
    other.follow_to(&mut to_dewi, seq).await;
    let message = other.message(new.id).unwrap();
    assert_eq!((message.author, message.at), (rani.id, then));
    assert_eq!(message.files[0].id, file);
    assert!(message.is_in_timeline() && message.shares_task);
    assert!(dewi.may_read(file).await);
    phone.follow_to(&mut on_phone, seq).await;
    assert!(phone.waiting(new.id).is_none());
    phone.must_match(rani).await;
    other.must_match(dewi).await;
    // Whoever was called by it follows the thread, judged at that moment.
    let follows = "SELECT count(*) FROM thread_marks WHERE is_involved";
    assert_eq!(world.number(follows).await, 3);
    // Sending it now is what happened, but nothing else is possible.
    rani.act(sends_now(new.id)).await;
    dewi.refused(sends_now(new.id), UNAVAILABLE).await;
    for command in on(new.id) {
        rani.refused(command, UNAVAILABLE).await;
    }
    for table in [WAITING, JOBS] {
        assert_eq!(world.number(table).await, 0);
    }
}

/// Everything but sending.
fn on(message: MessageId) -> [Command; 4] {
    let body = "Lain".to_owned();
    let at = ahead(DAY);
    [
        Command::EditScheduled { message, body },
        Command::MoveScheduled { message, at },
        Command::DeleteScheduled { message },
        Command::RestoreScheduled { message },
    ]
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_worker_wakes_up_in_time(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let umum = rani.channel("umum").await;
    let mut copy = world.dewi.copy().await;
    let mut live = world.dewi.follow(&copy).await;
    // It sleeps for the first one, and hears of an earlier one, of one that is
    // moved, and of one that comes back.
    let [late, moved, deleted] =
        [1, 2, 3].map(|it| NewMessage::text(message_id(), umum, format!("Nanti {it}")));
    for new in [&late, &moved, &deleted] {
        rani.act(schedules(new.clone(), ahead(DAY))).await;
    }
    let message = deleted.id;
    rani.act(Command::DeleteScheduled { message }).await;
    let soon = NewMessage::text(message_id(), umum, "Nanti 0");
    rani.act(schedules(soon.clone(), ahead(400))).await;
    let message = moved.id;
    let at = ahead(500);
    rani.act(Command::MoveScheduled { message, at }).await;
    while copy.message(moved.id).is_none() {
        let delivery = live.delivery().await;
        copy.apply(delivery);
    }
    let sent = copy.message(moved.id).unwrap().at;
    assert!(sent >= at && sent.unix_millis() < at.unix_millis() + 5000);
    assert!(copy.message(soon.id).is_some());
    let message = deleted.id;
    let past = "UPDATE scheduled_messages SET send_at = now() - interval '1 day'
        WHERE workspace_id = $1 AND id = $2";
    world.sql(past, message).await;
    rani.act(Command::RestoreScheduled { message }).await;
    world.until(SENT, 3).await;

    // Off while one is due.
    world.stop().await;
    world.sql(past, late.id).await;
    let (address, rani) = (world.address, world.rani.clone());
    world.server_again().await;
    assert_ne!(world.address, address);
    drop(rani);
    world.until(SENT, 4).await;
    assert_eq!(world.number(JOBS).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_plans_what_they_could_not_send(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    world.make_guest(budi).await;
    let umum = rani.channel("umum").await;
    let private = rani.make_channel("rahasia", true, &[]).await;
    let gudang = rani.project("Gudang").await;
    let hidden = rani.plan(gudang, "Rak").await;
    let in_private = rani.say(private, "Halo").await;
    let said = dewi.say(umum, "Halo").await;
    let text = |to| NewMessage::text(message_id(), to, "Nanti");
    let tomorrow = |new| schedules(new, ahead(DAY));

    let missing = conversation_id();
    for person in [dewi, budi, sari] {
        for conversation in [private, missing] {
            person
                .refused(tomorrow(text(conversation)), UNAVAILABLE)
                .await;
        }
    }
    sari.refused(tomorrow(text(umum)), UNAVAILABLE).await;
    let with = |change: &dyn Fn(&mut NewMessage)| {
        let mut new = text(umum);
        change(&mut new);
        tomorrow(new)
    };
    let mine = rani.upload_text("milik-rani.txt").await;
    let used = dewi.upload_text("terpakai.txt").await;
    dewi.send_files(umum, "", &[used]).await;
    for command in [
        with(&|it| it.thread = Some(in_private)),
        with(&|it| it.thread = Some(message_id())),
        with(&|it| it.shares = Some(task_id())),
        with(&|it| it.files = vec![mine]),
        with(&|it| it.files = vec![used]),
        with(&|it| it.id = said),
        with(&|it| (it.thread, it.echo) = (Some(said), Some(said))),
    ] {
        dewi.refused(command, UNAVAILABLE).await;
    }
    // A guest does not see the project.
    budi.refused(with(&|it| it.shares = Some(hidden)), UNAVAILABLE)
        .await;
    for command in [
        with(&|it| it.body = " ".to_owned()),
        with(&|it| it.body = "a".repeat(limits::MESSAGE + 1)),
        with(&|it| it.echo = Some(message_id())),
        with(&|it| it.forwards = Some(said)),
        schedules(text(umum), ahead((limits::LATER_DAYS + 1) * DAY)),
    ] {
        dewi.refused(command, INVALID).await;
    }
    dewi.act(schedules(text(umum), ahead((limits::LATER_DAYS - 1) * DAY)))
        .await;
    rani.act(sets_channel(
        umum,
        ChannelField::Posting {
            value: Posting::Managers,
        },
    ))
    .await;
    dewi.refused(tomorrow(text(umum)), UNAVAILABLE).await;
    // A reply is still possible.
    dewi.act(with(&|it| it.thread = Some(said))).await;

    // What waits has its IDs and its files, and is only for its author.
    let file = rani.upload_text("satu.txt").await;
    let new = NewMessage {
        thread: Some(said),
        echo: Some(message_id()),
        ..with_files(umum, "Nanti", &[file])
    };
    rani.act(tomorrow(new.clone())).await;
    for id in [Some(new.id), new.echo].into_iter().flatten() {
        rani.refused(says(id, umum, "Halo"), UNAVAILABLE).await;
        rani.refused(with(&|it| it.id = id), UNAVAILABLE).await;
        rani.refused(
            with(&|it| (it.thread, it.echo) = (Some(said), Some(id))),
            UNAVAILABLE,
        )
        .await;
    }
    let again = with_files(umum, "", &[file]);
    rani.refused(tomorrow(again.clone()), UNAVAILABLE).await;
    rani.refused(Command::SendMessage(again), UNAVAILABLE).await;
    for (person, message) in [(dewi, new.id), (budi, new.id), (sari, new.id), (rani, said)] {
        for command in on(message).into_iter().chain([sends_now(message)]) {
            person.refused(command, UNAVAILABLE).await;
        }
    }
    let message = new.id;
    let edit = |body: &str| Command::EditScheduled {
        message,
        body: body.to_owned(),
    };
    rani.refused(edit(&"a".repeat(limits::MESSAGE + 1)), INVALID)
        .await;
    rani.act(edit("")).await;
    let seq = rani.act(edit(" ")).await;
    let at = rani.copy().await.waiting(message).unwrap().at;
    // The same again is nothing.
    assert_eq!(rani.act(Command::MoveScheduled { message, at }).await, seq);
    let too_far = ahead((limits::LATER_DAYS + 1) * DAY);
    let later = Command::MoveScheduled {
        message,
        at: too_far,
    };
    rani.refused(later, INVALID).await;

    // Deleted for a while, and then too long.
    rani.act(Command::DeleteScheduled { message }).await;
    assert!(rani.copy().await.waiting(message).is_none());
    let seq = rani.act(Command::DeleteScheduled { message }).await;
    assert_eq!(rani.snapshot().await.seq, seq);
    rani.refused(sends_now(message), UNAVAILABLE).await;
    rani.act(Command::RestoreScheduled { message }).await;
    assert_eq!(
        rani.copy().await.waiting(message).unwrap().files[0].id,
        file
    );
    rani.act(Command::DeleteScheduled { message }).await;
    world
        .sql(
            "UPDATE scheduled_messages SET deleted_at = now() - interval '31 days'
            WHERE workspace_id = $1 AND id = $2",
            message,
        )
        .await;
    rani.refused(Command::RestoreScheduled { message }, UNAVAILABLE)
        .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_to_what_waits(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let new = || schedules(NewMessage::text(message_id(), umum, "Nanti"), ahead(DAY));
    let first = NewMessage::text(message_id(), umum, "Nanti");
    let mut all = vec![schedules(first.clone(), ahead(DAY))];
    all.extend((1..limits::SCHEDULED).map(|_| new()));
    let answer = rani.send(&batch(all)).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    rani.refused(new(), FULL).await;
    let message = first.id;
    rani.act(Command::DeleteScheduled { message }).await;
    rani.act(new()).await;
    rani.refused(Command::RestoreScheduled { message }, FULL)
        .await;
    // Of someone else it says nothing.
    world.dewi.act(new()).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_cannot_go_out_says_why_and_waits_for_its_author(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let everyone = [dewi.id, budi.id];
    let mut channels = Vec::new();
    for (name, is_private) in [
        ("arsip", false),
        ("keluar", false),
        ("dalam", true),
        ("pengurus", false),
        ("utas", false),
        ("kartu", false),
    ] {
        channels.push(rani.make_channel(name, is_private, &everyone).await);
    }
    let [archive, left, private, managers, threads, cards] = channels.try_into().unwrap();
    let root = rani.say(threads, "Tanya").await;
    let task = rani.plan(gudang, "Rak").await;
    let mut planned = Vec::new();
    for conversation in [archive, left, private, managers] {
        planned.push(dewi.plan_words(conversation, "Nanti").await);
    }
    let reply = NewMessage {
        thread: Some(root),
        ..NewMessage::text(message_id(), threads, "Nanti")
    };
    let card = NewMessage {
        shares: Some(task),
        ..with_files(cards, "", &[dewi.upload_text("a.txt").await])
    };
    for new in [reply, card] {
        planned.push(new.id);
        dewi.act(schedules(new, ahead(DAY))).await;
    }
    let of_budi = budi.plan_words(cards, "Nanti").await;

    rani.act(Command::DeleteMessage { message: root }).await;
    rani.act(Command::DeleteTask { task }).await;
    rani.act(removes(left, dewi.id)).await;
    rani.act(removes(private, dewi.id)).await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    let archives = |is_archived| {
        let to = ChannelField::Archived { is_archived };
        sets_channel(archive, to)
    };
    rani.act(archives(true)).await;
    let value = Posting::Managers;
    rani.act(sets_channel(managers, ChannelField::Posting { value }))
        .await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let last = rani.snapshot().await.seq;
    due_at(&world.pool, ahead(DAY + SECOND)).await;
    assert_eq!(world.number(SENT).await, 0);
    let next = world
        .number("SELECT max(seq) FROM workspace_counters")
        .await;
    assert_eq!(
        u64::try_from(next).unwrap(),
        last.0 + 1,
        "one number for all"
    );
    // The own worker of the server has nothing left to do.
    assert_eq!(world.number(JOBS).await, 0);
    let seq = dewi.say_seq(threads).await;
    copy.follow_to(&mut live, seq).await;
    let (closed, gone) = (Some(SendProblem::Closed), Some(SendProblem::Gone));
    let why: Vec<_> = planned
        .iter()
        .map(|it| copy.waiting(*it).unwrap().problem)
        .collect();
    assert_eq!(why, [closed, closed, gone, closed, gone, gone]);
    copy.must_match(dewi).await;
    let held = "SELECT count(*) FROM scheduled_files";
    assert_eq!(world.number(held).await, 1);

    // Nothing goes out by itself when it could again.
    rani.act(archives(false)).await;
    rani.act(Command::RestoreMember { member: budi.id }).await;
    due_at(&world.pool, ahead(3 * DAY)).await;
    assert_eq!(world.number(SENT).await, 0);
    let problem = budi.copy().await.waiting(of_budi).unwrap().problem;
    assert_eq!(problem, closed);
    // A new time tries again, also the same one.
    let message = planned[0];
    let at = copy.waiting(message).unwrap().at;
    dewi.act(Command::MoveScheduled { message, at }).await;
    assert_eq!(dewi.copy().await.waiting(message).unwrap().problem, None);
    due_at(&world.pool, ahead(3 * DAY)).await;
    assert_eq!(world.number(SENT).await, 1);
    // So does sending it now, which says the same as `SendMessage`.
    dewi.refused(sends_now(planned[1]), UNAVAILABLE).await;
    budi.refused(sends_now(of_budi), UNAVAILABLE).await;
    rani.act(adds(cards, budi.id)).await;
    budi.act(sends_now(of_budi)).await;
    assert_eq!(world.number(SENT).await, 2);
}

/// The first of both gets the lock first.
async fn against_the_job(world: &World, command: Command, is_job_first: bool) -> Outcome {
    let held = world.hold().await;
    let (rani, pool) = (world.rani.clone(), world.pool.clone());
    let sent = batch(vec![command]);
    let run = async move {
        run_due(&pool, moment(ahead(DAY + SECOND))).await.unwrap();
        None
    };
    let ask = async move { Some(rani.send(&sent).await.outcome) };
    let (first, second): (Racer, Racer) = if is_job_first {
        (Box::pin(run), Box::pin(ask))
    } else {
        (Box::pin(ask), Box::pin(run))
    };
    let first = tokio::spawn(first);
    world.wait_for_blocked(1).await;
    let second = tokio::spawn(second);
    world.wait_for_blocked(2).await;
    held.commit().await.unwrap();
    let ends = [first.await.unwrap(), second.await.unwrap()];
    ends.into_iter().flatten().next().unwrap()
}

type Racer = std::pin::Pin<Box<dyn Future<Output = Option<Outcome>> + Send>>;

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_comes_first_wins_against_the_job(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let dalam = rani.make_channel("dalam", true, &[world.dewi.id]).await;
    let body = |id: MessageId| {
        let find = "SELECT body FROM messages WHERE id = $1 AND deleted_at IS NULL";
        let query = sqlx::query_scalar::<_, String>(find).bind(i64::from(id));
        query.fetch_optional(&world.pool)
    };
    for round in 0..10 {
        let is_job_first = round % 2 == 0;

        let now = rani.plan_words(umum, "Nanti").await;
        let outcome = against_the_job(&world, sends_now(now), is_job_first).await;
        assert_eq!(outcome, Outcome::Accepted);
        assert_eq!(body(now).await.unwrap().unwrap(), "Nanti");

        let message = rani.plan_words(umum, "Nanti lama").await;
        let edit = Command::EditScheduled {
            message,
            body: "Nanti baru".to_owned(),
        };
        let outcome = against_the_job(&world, edit, is_job_first).await;
        let words = body(message).await.unwrap().unwrap();
        let expected = if outcome == Outcome::Accepted {
            "Nanti baru"
        } else {
            assert_eq!(outcome, refused(UNAVAILABLE));
            "Nanti lama"
        };
        assert_eq!(words, expected);

        let message = rani.plan_words(umum, "Nanti").await;
        let delete = Command::DeleteScheduled { message };
        let outcome = against_the_job(&world, delete, is_job_first).await;
        let was_sent = body(message).await.unwrap().is_some();
        assert_eq!(outcome == Outcome::Accepted, !was_sent);

        // Dewi goes in the moment her own message is due.
        let hers = world.dewi.plan_words(dalam, "Nanti").await;
        let leave = removes(dalam, world.dewi.id);
        let outcome = against_the_job(&world, leave, is_job_first).await;
        assert_eq!(outcome, Outcome::Accepted);
        let waiting = world.dewi.copy().await.waiting(hers).cloned();
        match waiting {
            Some(it) => assert_eq!(it.problem, Some(SendProblem::Gone)),
            None => assert!(body(hers).await.unwrap().is_some()),
        }
        rani.act(adds(dalam, world.dewi.id)).await;
    }
    let twice = "SELECT count(*) FROM jobs WHERE kind = 'send'";
    assert_eq!(world.number(twice).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_devices_and_two_workers_change_one_thing_each(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let message = rani.plan_words(umum, "Nanti").await;
    let to = |millis| Command::MoveScheduled {
        message,
        at: ahead(millis),
    };
    // The later one wins, whichever that is.
    let [first, second] = at_once(&world, (rani, to(DAY)), (rani, to(2 * DAY))).await;
    let at = rani.copy().await.waiting(message).unwrap().at;
    let is_second_later = second.seq > first.seq;
    assert_eq!(at > ahead(DAY + DAY / 2), is_second_later);
    for _ in 0..10 {
        for nth in 0..30 {
            rani.plan_words(umum, &format!("Nanti {nth}")).await;
        }
        let then = moment(ahead(3 * DAY));
        let (one, other) = tokio::join!(run_due(&world.pool, then), run_due(&world.pool, then));
        one.unwrap();
        other.unwrap();
    }
    assert_eq!(world.number(SENT).await, 301);
    let gaps = "SELECT count(*) FROM (SELECT position, row_number() OVER (ORDER BY position) AS nth
        FROM messages WHERE body LIKE 'Nanti%') m WHERE position - nth <> (
        SELECT min(position) - 1 FROM messages WHERE body LIKE 'Nanti%')";
    assert_eq!(world.number(gaps).await, 0);
}

/// Ends the connection that waits for a lock, as if its server had died.
async fn cut(world: &World) {
    world.wait_for_blocked(1).await;
    let end = "SELECT count(*) FROM (SELECT pg_terminate_backend(pid) FROM pg_stat_activity
        WHERE datname = current_database() AND wait_event_type = 'Lock') it";
    assert_eq!(world.number(end).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_server_that_dies_anywhere_sends_everything_once(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let umum = rani.channel("umum").await;
    let mut all = Vec::new();
    for nth in 0..3 {
        all.push(rani.plan_words(umum, &format!("Nanti {nth}")).await);
    }
    let copy = world.dewi.copy().await;
    // Only this test works from here on.
    world.stop().await;
    let then = moment(ahead(DAY + SECOND));
    // Before it has the lock, while it takes the first place in the
    // conversation, while it writes what happened, and while it counts that.
    let places = [
        "SELECT 1 FROM workspace_counters FOR UPDATE",
        "SELECT 1 FROM conversations FOR UPDATE",
        "LOCK TABLE message_files, messages IN SHARE MODE",
        "LOCK TABLE events IN SHARE MODE",
    ];
    for place in places {
        let mut held = world.pool.begin().await.unwrap();
        sqlx::query(place).execute(&mut *held).await.unwrap();
        let pool = world.pool.clone();
        let dying = tokio::spawn(async move { run_due(&pool, then).await });
        cut(&world).await;
        assert!(dying.await.unwrap().is_err(), "{place}");
        held.rollback().await.unwrap();
        for (count, there) in [(SENT, 0), (WAITING, 3), (JOBS, 3)] {
            assert_eq!(world.number(count).await, there, "{place}");
        }
        let tried = "SELECT count(*) FROM jobs WHERE tries > 0";
        assert_eq!(world.number(tried).await, 0);
    }
    // It dies after the commit, before it tells anyone.
    run_due(&world.pool, then).await.unwrap();
    assert_eq!(world.number(SENT).await, 3);
    world.server_again().await;
    let mut copy = copy;
    let mut live = world.dewi.follow(&copy).await;
    let seq = world.rani.say_seq(umum).await;
    copy.follow_to(&mut live, seq).await;
    let sent: Vec<_> = copy.messages().iter().map(|it| it.id).collect();
    assert_eq!(sent[sent.len() - 4..sent.len() - 1], all);
    copy.must_match(&world.dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn after_days_without_a_server_everything_goes_out_in_order(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi, sari) = (world.rani.clone(), world.dewi.clone(), world.sari.clone());
    let umum = rani.channel("umum").await;
    let elsewhere = sari.channel("umum").await;
    let same = ahead(4 * DAY);
    let [low, high] = [message_id(), message_id()];
    let mut sent = Vec::new();
    for (person, to, id, at) in [
        (&rani, umum, message_id(), ahead(5 * DAY)),
        (&dewi, umum, high, same),
        (&rani, umum, low, same),
        (&dewi, umum, message_id(), ahead(DAY)),
        (&sari, elsewhere, message_id(), ahead(2 * DAY)),
        (&rani, umum, message_id(), ahead(40 * DAY)),
    ] {
        person
            .act(schedules(NewMessage::text(id, to, "Nanti"), at))
            .await;
        sent.push(id);
    }
    // More than one round.
    for _ in 0..120 {
        let new = NewMessage::text(message_id(), umum, "Isi");
        rani.act(schedules(new, ahead(6 * DAY))).await;
    }
    world.stop().await;
    due_at(&world.pool, ahead(10 * DAY)).await;
    let order = "SELECT id FROM messages WHERE body = 'Nanti' AND conversation_id = $1
        ORDER BY position";
    let query = sqlx::query_scalar::<_, i64>(order).bind(i64::from(umum));
    let order = query.fetch_all(&world.pool).await.unwrap();
    assert_eq!(order, [sent[3], low, high, sent[0]].map(i64::from));
    assert_eq!(world.number(SENT).await, 5);
    assert_eq!(world.number(JOBS).await, 1);
    let filled = "SELECT count(*) FROM messages WHERE body = 'Isi'";
    assert_eq!(world.number(filled).await, 120);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_company_with_much_to_send_lets_the_others_in(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi, sari) = (world.rani.clone(), world.dewi.clone(), world.sari.clone());
    let umum = rani.channel("umum").await;
    let elsewhere = sari.channel("umum").await;
    for person in [&rani, &dewi] {
        let many = (0..limits::SCHEDULED).map(|_| {
            let new = NewMessage::text(message_id(), umum, "Nanti");
            schedules(new, ahead(DAY))
        });
        let answer = person.send(&batch(many.collect())).await;
        assert_eq!(answer.outcome, Outcome::Accepted);
    }
    // Later than all of those.
    let new = NewMessage::text(message_id(), elsewhere, "Nanti lain");
    sari.act(schedules(new, ahead(DAY + 60 * SECOND))).await;
    world.stop().await;
    // A morning would take the other company there first.
    world
        .run(
            "UPDATE jobs SET next_at = next_at + interval '9 days', tries = 1
            WHERE kind = 'dates'",
        )
        .await;
    due_at(&world.pool, ahead(2 * DAY)).await;
    let after = "SELECT count(*) FROM messages WHERE body = 'Nanti' AND xmin::text::bigint > (
        SELECT xmin::text::bigint FROM messages WHERE body = 'Nanti lain')";
    // It waited for one round, not for all four.
    assert!(world.number(after).await >= 200);
    assert_eq!(world.number(SENT).await, 401);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_company_that_is_busy_keeps_no_other_waiting(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, sari) = (&world.rani, &world.sari);
    let umum = rani.channel("umum").await;
    let elsewhere = sari.channel("umum").await;
    let plan = |to, body: &str, at| schedules(NewMessage::text(message_id(), to, body), ahead(at));
    // The lock is taken before anything is due.
    rani.act(plan(umum, "Nanti sibuk", 1500)).await;
    let held = world.hold().await;
    let others = "SELECT count(*) FROM messages WHERE body = 'Nanti lain'";
    for nth in 1..=3 {
        sari.act(plan(elsewhere, "Nanti lain", 2000)).await;
        let began = std::time::Instant::now();
        world.until(others, nth).await;
        // Two seconds to its time, and two for the company that is busy.
        assert!(began.elapsed().as_millis() < 6500, "{nth}: {began:?}");
    }
    let busy = "SELECT count(*) FROM messages WHERE body = 'Nanti sibuk'";
    assert_eq!(world.number(busy).await, 0);
    held.commit().await.unwrap();
    world.until(busy, 1).await;
    // It was busy, and nothing about it failed.
    assert_eq!(world.number(JOBS).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_job_that_fails_keeps_nobody_else_and_tells_no_words(pool: PgPool) {
    logs::listen();
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let umum = rani.channel("umum").await;
    let bad = rani.plan_words(umum, "Nanti rahasia-besar").await;
    rani.plan_words(umum, "Nanti baik").await;
    world.stop().await;
    let broken = "
        CREATE FUNCTION fail() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN RAISE EXCEPTION 'broken: %', NEW.body; END $$;
        CREATE TRIGGER fail BEFORE INSERT ON messages FOR EACH ROW
            WHEN (NEW.body LIKE '%rahasia%') EXECUTE FUNCTION fail()";
    sqlx::raw_sql(broken).execute(&world.pool).await.unwrap();
    let then = ahead(DAY + SECOND);
    due_at(&world.pool, then).await;
    assert_eq!(world.number(SENT).await, 1);
    let later = "SELECT count(*) FROM jobs WHERE kind = 'send' AND tries = 1
        AND next_at > due_at + interval '2 minutes' AND next_at < due_at + interval '3 minutes'";
    assert_eq!(world.number(later).await, 1);
    assert_eq!(world.number(WAITING).await, 1);
    // Longer with every try, but never more than an hour.
    for nth in 1..12 {
        due_at(&world.pool, ahead(DAY * (nth + 1))).await;
    }
    let waits = "SELECT count(*) FROM jobs WHERE tries = 12
        AND next_at BETWEEN due_at + interval '10 days' AND due_at + interval '12 days'";
    assert_eq!(world.number(waits).await, 1);
    sqlx::raw_sql("DROP TRIGGER fail ON messages")
        .execute(&world.pool)
        .await
        .unwrap();
    due_at(&world.pool, ahead(DAY * 20)).await;
    assert_eq!(world.number(SENT).await, 2);
    assert_eq!(world.number(JOBS).await, 0);
    let id = i64::from(bad).to_string();
    let log = logs::all();
    assert!(log.contains("a job failed") && log.contains("P0001"));
    for line in log.lines().filter(|it| it.contains("inupm_server")) {
        assert!(
            !line.contains("rahasia-besar") && !line.contains(&id),
            "{line}"
        );
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_waited_with_a_deleted_message_goes_with_it(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let umum = rani.channel("umum").await;
    let file = rani.upload_text("satu.txt").await;
    let new = with_files(umum, "Nanti", &[file]);
    rani.act(schedules(new.clone(), ahead(DAY))).await;
    let message = new.id;
    rani.act(Command::DeleteScheduled { message }).await;
    // Without the message the file would be gone.
    let unused = "UPDATE files SET unused_at = now() - interval '2 days'";
    world.run(unused).await;
    world.restart().await;
    let used = "SELECT count(*) FROM files WHERE unused_at IS NULL";
    world.until(used, 1).await;
    world
        .run("UPDATE scheduled_messages SET deleted_at = now() - interval '31 days'")
        .await;
    world.restart().await;
    world.until(WAITING, 0).await;
    world.until(used, 0).await;
    world.run(unused).await;
    world.restart().await;
    world.until("SELECT count(*) FROM files", 0).await;
}

/// A database that the server of step 4 worked with.
#[sqlx::test(migrations = false)]
async fn a_company_of_step_4_plans_its_first_message(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 5).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    let people = dev_seed(&pool).await.unwrap();
    let before = "
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
        SELECT c.workspace_id, 1000 + n, c.id, n, m.id, now(), 'Lama ' || n
        FROM conversations c JOIN members m ON m.workspace_id = c.workspace_id AND m.name = 'Rani',
            generate_series(1, 5) AS n
        WHERE c.name = 'umum';
        UPDATE conversations SET last_position = 5 WHERE name = 'umum' AND EXISTS (
            SELECT 1 FROM messages m WHERE m.workspace_id = conversations.workspace_id
                AND m.conversation_id = conversations.id);
        INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind, after_id,
            happened_at)
        SELECT workspace_id, 1, position, 'message', id, 'conversation', conversation_id, now()
        FROM messages;
        UPDATE workspace_counters w SET seq = 1
        WHERE EXISTS (SELECT 1 FROM messages m WHERE m.workspace_id = w.workspace_id);
        INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            priority, owner_id, rank, created_by, created_at)
        SELECT p.workspace_id, 5000, p.id, 90, 'Lama', 'Isi', p.id * 10, 'normal', m.id, 77, m.id,
            now()
        FROM projects p JOIN members m ON m.workspace_id = p.workspace_id AND m.name = 'Rani'
        WHERE p.name = 'Gudang'";
    sqlx::raw_sql(before).execute(&pool).await.unwrap();
    MIGRATOR.run(&pool).await.unwrap();
    let world = World::over(pool, people, &[]).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let mut copy = rani.copy().await;
    let mut live = rani.follow(&copy).await;
    let root = MessageId::new(1003).unwrap();
    let new = replies(message_id(), umum, root);
    rani.act(schedules(new.clone(), ahead(DAY))).await;
    rani.act(stars(umum, true)).await;
    rani.act(Command::CreateTeam(new_team(
        "tim-gudang",
        &[world.dewi.id],
    )))
    .await;
    rani.act(drafts(
        inupm_protocol::DraftPlace::Task {
            id: inupm_protocol::TaskId::new(5000).unwrap(),
        },
        "Tolong",
        None,
    ))
    .await;
    due_at(&world.pool, ahead(DAY + SECOND)).await;
    let seq = rani.say_seq(umum).await;
    copy.follow_to(&mut live, seq).await;
    assert!(
        !copy
            .records
            .contains_key(&RecordKey::Scheduled { message: new.id })
    );
    assert_eq!(
        copy.message(root).unwrap().replies.as_ref().unwrap().count,
        1
    );
    copy.must_match(rani).await;
}
