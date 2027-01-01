//! What comes at a time: items that were put off, pauses that end, and the
//! mornings that tell about dates. Sections 50, 53, 54, and 57 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{inbox::*, own::*, work::*, *};
use inupm_protocol::{
    Command, InboxFilter, InboxItem, InboxReason, MemberId, MessageId, MinuteOfDay, Outcome,
    QuietHours, Seq, TaskField, TaskId, Timestamp, limits,
};
use inupm_server::{MIGRATOR, dev_seed, run_due};
use sqlx::{PgPool, migrate::Migrator};

fn owns(task: TaskId, value: MemberId) -> Command {
    sets(task, TaskField::Owner { value })
}

/// Everything that is due at `at`, and then something that wakes the sender:
/// the server of the test does not know of the other worker.
async fn passes(world: &World, at: Timestamp) -> Seq {
    due_at(&world.pool, at).await;
    let umum = world.rani.channel("umum").await;
    world.rani.say_seq(umum).await
}

/// The date item of a task that someone holds.
fn date(copy: &Copy, task: TaskId) -> Option<InboxItem> {
    let is_date = |it: &&InboxItem| matches!(it.reason, InboxReason::Due | InboxReason::Overdue);
    let mut items = copy.items().filter(is_date);
    items
        .find(|it| subject(it.source) == about_task(task))
        .cloned()
}

fn quiet(until: Option<Timestamp>) -> Command {
    Command::SetQuiet {
        until,
        skipped_until: None,
    }
}

const ITEMS: &str = "SELECT count(*) FROM inbox_items WHERE class = 'date'";
const EVENTS: &str = "SELECT count(*) FROM events WHERE kind = 'inbox_item'";
const TRIED: &str = "SELECT count(*) FROM jobs WHERE tries > 0";

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_morning_tells_each_owner_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let shelf = rani.make_project("Lama", "LM").await;
    let day = told_day(&world).await;
    let mut tasks = Vec::new();
    for (project, owner, due) in [
        (gudang, dewi, 1),
        (gudang, dewi, 2),
        (gudang, dewi, 1), // finished
        (gudang, dewi, 1), // deleted
        (shelf, dewi, 1),  // in an archived project
        (gudang, budi, 1), // of someone who left
    ] {
        let new = new_task(project, "Rak", owner.id);
        tasks.push(new.id);
        dewi.act(Command::CreateTask(new)).await;
        dewi.act(is_due(*tasks.last().unwrap(), None, Some(day + due)))
            .await;
    }
    dewi.finish(tasks[2]).await;
    dewi.act(Command::DeleteTask { task: tasks[3] }).await;
    rani.act(archives(shelf, true)).await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    assert_eq!(world.number(ITEMS).await, 0);

    let (mut copy, mut live) = dewi.inbox().await;
    let first = morning_of(&world, day + 1).await;
    let early = Timestamp::from_unix_millis(first.unix_millis() - 1);
    due_at(&world.pool, early).await;
    assert_eq!(world.number(ITEMS).await, 0);
    let raised = Seq(dewi.snapshot().await.seq.0 + 1);
    for _ in 0..2 {
        let seq = passes(&world, first).await;
        copy.follow_to(&mut live, seq).await;
        let item = date(&copy, tasks[0]).unwrap();
        assert_eq!((item.reason, item.at), (InboxReason::Due, first));
        assert_eq!((item.shown_at, item.from), (first, dewi.id));
        assert_eq!((item.raised, item.is_read), (raised, false));
        assert_eq!(world.number(ITEMS).await, 1);
        assert_eq!(told_day(&world).await, day + 1);
        copy.must_match(dewi).await;
    }
    let up_to = copy.cursor;
    let id = date(&copy, tasks[0]).unwrap().id;
    dewi.act(marks(&[id], true, up_to)).await;

    let second = morning_of(&world, day + 2).await;
    let seq = passes(&world, second).await;
    copy.follow_to(&mut live, seq).await;
    let late = date(&copy, tasks[0]).unwrap();
    assert_eq!((late.id, late.reason), (id, InboxReason::Overdue));
    assert_eq!((late.at, late.is_read), (second, false));
    assert_eq!(date(&copy, tasks[1]).unwrap().reason, InboxReason::Due);
    dewi.act(marks(&[id], true, copy.cursor)).await;
    // Late is told once and not every day.
    let seq = passes(&world, morning_of(&world, day + 3).await).await;
    copy.follow_to(&mut live, seq).await;
    assert!(date(&copy, tasks[0]).unwrap().is_read);
    assert_eq!(world.number(ITEMS).await, 2);
    assert_eq!(world.number(TRIED).await, 0);
    copy.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_date_item_is_there_as_long_as_it_is_true(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    // The last one cannot be archived.
    rani.make_project("Lain", "LA").await;
    let day = told_day(&world).await;
    let task = dewi.plan(gudang, "Rak").await;
    let (mut copy, mut live) = dewi.inbox().await;
    macro_rules! after {
        ($person:expr, $command:expr) => {{
            let seq = $person.act($command).await;
            copy.follow_to(&mut live, seq).await;
            copy.must_match(dewi).await;
            date(&copy, task)
        }};
    }
    let today = morning_of(&world, day).await;
    let due = after!(dewi, is_due(task, None, Some(day))).unwrap();
    assert_eq!((due.reason, due.at), (InboxReason::Due, today));
    let late = after!(dewi, is_due(task, None, Some(day - 3))).unwrap();
    let since = morning_of(&world, day - 2).await;
    assert_eq!((late.id, late.reason), (due.id, InboxReason::Overdue));
    assert_eq!((late.at, late.shown_at), (since, since));
    let up_to = copy.cursor;
    let read = after!(dewi, marks(&[due.id], true, up_to)).unwrap();
    // Every way in which it is not true any more, and back.
    for (gone, back) in [
        (
            is_due(task, None, Some(day + 1)),
            is_due(task, None, Some(day - 3)),
        ),
        (is_due(task, None, None), is_due(task, None, Some(day - 3))),
        (owns(task, budi.id), owns(task, dewi.id)),
        (Command::DeleteTask { task }, Command::RestoreTask { task }),
        (archives(gudang, true), archives(gudang, false)),
    ] {
        assert_eq!(after!(rani, gone.clone()), None, "{gone:?}");
        assert_eq!(after!(rani, back.clone()), Some(read.clone()), "{back:?}");
    }
    dewi.finish(task).await;
    copy.follow_to(&mut live, dewi.snapshot().await.seq).await;
    assert_eq!(date(&copy, task), None);
    dewi.reopen(task).await;
    copy.follow_to(&mut live, dewi.snapshot().await.seq).await;
    assert_eq!(date(&copy, task), Some(read));
    // Whoever had it for a moment has none now, and had one.
    assert_eq!(world.number(ITEMS).await, 2);
    let of_budi = budi.news().await;
    assert!(of_budi.iter().all(|it| it.reason == InboxReason::Assigned));

    // What nobody was told before counts as soon as it can.
    let new = new_task(gudang, "Baru", budi.id);
    let other = new.id;
    rani.act(Command::CreateTask(new)).await;
    rani.act(archives(gudang, true)).await;
    world
        .sql(
            "UPDATE tasks SET due_on = (SELECT dates_told_on FROM workspaces WHERE id = $1)
            WHERE workspace_id = $1 AND id = $2",
            other,
        )
        .await;
    rani.act(archives(gudang, false)).await;
    let (theirs, _live) = budi.inbox().await;
    assert_eq!(date(&theirs, other).unwrap().reason, InboxReason::Due);
    // One of Dewi, and one from the moment that Budi had her task.
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    rani.act(is_due(other, None, Some(day - 1))).await;
    let is_late = "SELECT count(*) FROM inbox_items WHERE reason = 'overdue'";
    assert_eq!(world.number(is_late).await, 2);
    rani.act(Command::RestoreMember { member: budi.id }).await;
    assert_eq!(world.number(is_late).await, 3);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn after_days_off_nothing_floods_anyone(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let gudang = rani.project("Gudang").await;
    let umum = rani.channel("umum").await;
    let day = told_day(&world).await;
    let mut tasks = Vec::new();
    for due in -30..=6 {
        let new = new_task(gudang, "Rak", dewi.id);
        tasks.push((due, new.id));
        dewi.act(Command::CreateTask(new)).await;
        // From before the server knew of dates.
        sqlx::query("UPDATE tasks SET due_on = DATE '1970-01-01' + $2 WHERE id = $1")
            .bind(i64::from(tasks.last().unwrap().1))
            .bind(day + due)
            .execute(&world.pool)
            .await
            .unwrap();
    }
    for nth in 0..3 {
        rani.say(umum, &format!("@Dewi {nth}")).await;
    }
    let items = dewi.news().await;
    let up_to = dewi.snapshot().await.seq;
    let hour = SECOND * 3600;
    for (nth, item) in items.iter().enumerate() {
        let until = ahead((i64::try_from(nth).unwrap() + 1) * hour);
        dewi.act(puts_off(&[item.id], Some(until), up_to)).await;
    }
    let waiting = dewi.news().await;
    dewi.act(quiet(Some(ahead(hour)))).await;
    world.stop().await;
    let then = morning_of(&world, day + 4).await;
    let then = Timestamp::from_unix_millis(then.unix_millis() + 5 * hour);
    due_at(&world.pool, then).await;
    let done = world.number(EVENTS).await;
    due_at(&world.pool, then).await;
    assert_eq!(world.number(EVENTS).await, done);
    world.server_again().await;
    let dewi = &world.dewi;
    let (copy, _live) = dewi.inbox().await;
    for (due, task) in tasks {
        let reason = date(&copy, task).map(|it| it.reason);
        let expected = match due {
            0..=3 => Some(InboxReason::Overdue),
            4 => Some(InboxReason::Due),
            _ => None,
        };
        assert_eq!(reason, expected, "{due}");
    }
    // Everything that waited came back at the time it was put off to.
    for was in waiting {
        let now = copy.item(was.id).unwrap();
        assert_eq!((now.later, Some(now.shown_at)), (None, was.later));
        assert!(now.raised > was.raised && !now.is_read && now.at == was.at);
    }
    assert_eq!(copy.settings().quiet_until, None);
    copy.must_match(dewi).await;
}

const LAST: &str = "SELECT 1 FROM workspaces WHERE name = 'Rakit' FOR NO KEY UPDATE";

const MANY: &str = "
    INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
        priority, owner_id, rank, created_by, created_at, due_on)
    SELECT p.workspace_id, 500000 + n, p.id, 5000 + n, 'Banyak', '', p.id * 10, 'normal', m.id, n,
        m.id, now(), w.dates_told_on + 1
    FROM projects p JOIN workspaces w ON w.id = p.workspace_id, generate_series(1, 2500) AS n
        JOIN members m ON m.name = (ARRAY['Rani', 'Dewi', 'Budi'])[1 + n % 3]
    WHERE p.name = 'Gudang'
";

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_server_that_dies_in_the_morning_tells_everyone_once(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    rani.say(umum, "@Dewi tolong").await;
    let item = dewi.news().await.remove(0);
    let up_to = dewi.snapshot().await.seq;
    dewi.act(puts_off(&[item.id], Some(ahead(SECOND * 60)), up_to))
        .await;
    dewi.act(quiet(Some(ahead(SECOND * 60)))).await;
    world.run(MANY).await;
    let copy = dewi.copy().await;
    let others = rani.copy().await;
    let day = told_day(&world).await;
    world.stop().await;
    let then = morning_of(&world, day + 1).await;
    let before = world.dump(&["inbox_items", "member_settings"]).await;
    let events = world.number(EVENTS).await;
    // Before it has the lock, while it brings the item back or ends the pause,
    // while it reads the tasks, while it writes what happened, and in the last
    // of three steps.
    for place in [
        "SELECT 1 FROM workspace_counters FOR UPDATE",
        "SELECT 1 FROM inbox_items FOR UPDATE",
        "SELECT 1 FROM member_settings FOR UPDATE",
        "LOCK TABLE tasks IN ACCESS EXCLUSIVE MODE",
        "LOCK TABLE events IN SHARE MODE",
        LAST,
    ] {
        let mut held = world.pool.begin().await.unwrap();
        sqlx::query(place).execute(&mut *held).await.unwrap();
        let pool = world.pool.clone();
        let dying = tokio::spawn(async move { run_due(&pool, moment(then)).await });
        cut(&world).await;
        assert!(dying.await.unwrap().is_err(), "{place}");
        held.rollback().await.unwrap();
        // Rounds that ended before it stay: the first step of the morning.
        if place == LAST {
            assert_eq!(world.number(ITEMS).await, 2000);
        } else {
            let now = world.dump(&["inbox_items", "member_settings"]).await;
            assert_eq!(now, before, "{place}");
        }
        assert_eq!(told_day(&world).await, day);
        assert_eq!(world.number(TRIED).await, 0);
    }
    // Two servers do the rest together.
    let then = moment(then);
    let (one, other) = tokio::join!(run_due(&world.pool, then), run_due(&world.pool, then));
    one.unwrap();
    other.unwrap();
    assert_eq!(world.number(ITEMS).await, 2500);
    // Each one was told once, and what waited as well.
    assert_eq!(world.number(EVENTS).await, events + 2500 + 1);
    assert_eq!(told_day(&world).await, day + 1);
    world.server_again().await;
    for (person, mut copy) in [(&world.dewi, copy), (&world.rani, others)] {
        let mut live = person.follow(&copy).await;
        let seq = world.rani.say_seq(umum).await;
        copy.follow_to(&mut live, seq).await;
        copy.must_match(person).await;
    }
    let (copy, _live) = world.dewi.inbox().await;
    assert_eq!(copy.counts().tasks.rows, 834);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_was_put_off_comes_back_wherever_it_is(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let dalam = rani.make_channel("dalam", true, &[dewi.id, budi.id]).await;
    let mut said = Vec::new();
    for body in ["@kanal satu", "@kanal dua", "@kanal tiga"] {
        said.push(rani.say(dalam, body).await);
    }
    let until = ahead(DAY);
    for person in [dewi, budi] {
        let items: Vec<_> = person.news().await.iter().map(|it| it.id).collect();
        let up_to = person.snapshot().await.seq;
        person.act(puts_off(&items, Some(until), up_to)).await;
        person.act(clears(&items[..1], true, up_to)).await;
        person.act(quiet(Some(until))).await;
    }
    let count = dewi.copy().await.counts();
    assert_eq!((count.all.rows, count.later.rows), (0, 2));
    // Out of sight, deleted, and at someone who left.
    rani.act(Command::DeleteMessage { message: said[1] }).await;
    rani.act(removes(dalam, dewi.id)).await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    due_at(&world.pool, until).await;
    let waits = "SELECT count(*) FROM jobs WHERE kind <> 'dates'";
    assert_eq!(world.number(waits).await, 0);
    assert_eq!(world.number(TRIED).await, 0);
    assert_eq!(dewi.news().await, []);
    rani.act(adds(dalam, dewi.id)).await;
    rani.act(Command::RestoreMessage { message: said[1] }).await;
    let (copy, _live) = dewi.inbox().await;
    let rows = copy.rows(InboxFilter::All);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|it| it.place.at == until));
    // The one that was cleared stays so, and can be put back.
    let cleared = "SELECT count(*) FROM inbox_items WHERE is_cleared AND shown_at > now()";
    assert_eq!(world.number(cleared).await, 2);
    copy.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_pause_ends_for_everyone_when_it_is_over(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let is_quiet =
        |copy: &Copy| match &copy.records[&inupm_protocol::RecordKey::Member { id: rani.id }] {
            inupm_protocol::Record::Member(it) => it.profile.is_quiet,
            _ => unreachable!(),
        };
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    assert!(!is_quiet(&copy));
    let until = ahead(DAY);
    let seq = rani.act(quiet(Some(until))).await;
    copy.follow_to(&mut live, seq).await;
    assert!(is_quiet(&copy));
    assert_eq!(rani.act(quiet(Some(until))).await, seq);
    // Longer: the others hear nothing new.
    let seq = rani.act(quiet(Some(ahead(2 * DAY)))).await;
    copy.follow_to(&mut live, seq).await;
    due_at(&world.pool, until).await;
    assert_eq!(dewi.snapshot().await.seq, seq);
    let seq = passes(&world, ahead(2 * DAY)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(!is_quiet(&copy));
    copy.must_match(dewi).await;
    assert_eq!(rani.copy().await.settings().quiet_until, None);

    // One that is over is none, and the hours of a week need no job.
    let seq = dewi.snapshot().await.seq;
    assert_eq!(rani.act(quiet(Some(ahead(-SECOND)))).await, seq);
    let hours = |days| QuietHours {
        days,
        from: MinuteOfDay::new(1320).unwrap(),
        to: MinuteOfDay::new(360).unwrap(),
    };
    let set = |hours| Command::SetQuietHours { hours };
    rani.act(Command::SetQuiet {
        until: None,
        skipped_until: Some(until),
    })
    .await;
    assert_eq!(rani.copy().await.settings().skipped_until, Some(until));
    rani.act(set(Some(hours(31)))).await;
    let settings = rani.copy().await.settings();
    assert_eq!(
        (settings.quiet_hours, settings.skipped_until),
        (Some(hours(31)), None)
    );
    rani.act(quiet(None)).await;
    assert_eq!(rani.copy().await.settings().quiet_hours, Some(hours(31)));
    let far = ahead((limits::LATER_DAYS + 1) * DAY);
    for command in [
        quiet(Some(far)),
        Command::SetQuiet {
            until: None,
            skipped_until: Some(far),
        },
        set(Some(hours(0))),
        set(Some(hours(128))),
    ] {
        rani.refused(command, INVALID).await;
    }
    rani.act(set(None)).await;
    assert_eq!(rani.copy().await.settings().quiet_hours, None);
    let jobs = "SELECT count(*) FROM jobs WHERE kind = 'quiet'";
    assert_eq!(world.number(jobs).await, 0);

    // In time, without anyone asking.
    rani.act(quiet(Some(ahead(700)))).await;
    world.until(jobs, 0).await;
    copy.follow_to(&mut live, dewi.snapshot().await.seq).await;
    assert!(!is_quiet(&copy));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_comes_first_wins_against_the_clock(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let umum = rani.channel("umum").await;
    let mut now = told_day(&world).await;
    for round in 0..12 {
        let is_job_first = round % 2 == 0;
        // The date, the owner, and the end of a task in its morning.
        now += 1;
        let then = morning_of(&world, now).await;
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let task = dewi.plan(gudang, "Rak").await;
            dewi.act(is_due(task, None, Some(now))).await;
            tasks.push(task);
        }
        let [moved, given, gone, late] = tasks.try_into().unwrap();
        dewi.act(is_due(late, None, Some(now + 5))).await;
        let command = match round / 2 % 4 {
            0 => is_due(moved, None, Some(now + 1)),
            1 => owns(given, budi.id),
            2 => Command::DeleteTask { task: gone },
            _ => is_due(late, None, Some(now - 1)),
        };
        let outcome = against(&world, rani, command.clone(), then, is_job_first).await;
        assert_eq!(outcome, Outcome::Accepted);
        let (copy, _live) = dewi.inbox().await;
        let (theirs, _live) = budi.inbox().await;
        let reasons = [moved, given, gone, late].map(|it| {
            let reason = |copy: &Copy| date(copy, it).map(|it| it.reason);
            (reason(&copy), reason(&theirs))
        });
        let due = Some(InboxReason::Due);
        let mut expected = [(due, None), (due, None), (due, None), (None, None)];
        match round / 2 % 4 {
            0 => expected[0] = (None, None),
            1 => expected[1] = (None, due),
            2 => expected[2] = (None, None),
            _ => expected[3] = (Some(InboxReason::Overdue), None),
        }
        assert_eq!(reasons, expected, "{command:?}, {is_job_first}");
        copy.must_match(dewi).await;

        // Put off again in the moment it comes back.
        let said = rani.say(umum, "@Dewi").await;
        let find = |copy: &Copy| {
            let mut items = copy.items();
            items
                .find(|it| subject(it.source) == about_thread(said))
                .unwrap()
                .clone()
        };
        let (copy, _live) = dewi.inbox().await;
        let id = find(&copy).id;
        let first = Timestamp::from_unix_millis(then.unix_millis() + SECOND);
        dewi.act(puts_off(&[id], Some(first), copy.cursor)).await;
        let up_to = dewi.snapshot().await.seq;
        let longer = Timestamp::from_unix_millis(then.unix_millis() + 100 * DAY);
        let again = puts_off(&[id], Some(longer), up_to);
        against(&world, dewi, again, first, is_job_first).await;
        let (copy, _live) = dewi.inbox().await;
        let (is_back, item) = (find(&copy).later.is_none(), find(&copy));
        assert_eq!(is_back, is_job_first);
        assert_eq!(item.raised > up_to, is_job_first);
        assert_eq!(item.later, (!is_job_first).then_some(longer));

        // A longer pause in the moment that the old one ends.
        rani.act(quiet(Some(first))).await;
        against(&world, rani, quiet(Some(longer)), first, is_job_first).await;
        assert_eq!(rani.copy().await.settings().quiet_until, Some(longer));
        rani.act(quiet(None)).await;
    }
}

/// A database that the server of step 4 worked with.
#[sqlx::test(migrations = false)]
async fn a_company_of_step_4_gets_an_inbox(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 5).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    let people = dev_seed(&pool).await.unwrap();
    let before = "
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
        SELECT c.workspace_id, 1000 + n, c.id, n, m.id, now(), 'Lama @Dewi'
        FROM conversations c JOIN members m ON m.workspace_id = c.workspace_id AND m.name = 'Rani',
            generate_series(1, 5) AS n
        WHERE c.name = 'umum';
        UPDATE conversations SET last_position = 5 WHERE name = 'umum' AND EXISTS (
            SELECT 1 FROM messages m WHERE m.workspace_id = conversations.workspace_id
                AND m.conversation_id = conversations.id);
        INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            priority, owner_id, rank, created_by, created_at, due_on)
        SELECT p.workspace_id, 5000 + n, p.id, 90 + n, 'Lama', 'Isi', p.id * 10, 'normal', d.id,
            77 + n, m.id, now(), (now() AT TIME ZONE 'UTC')::date + n - 30
        FROM projects p JOIN members m ON m.workspace_id = p.workspace_id AND m.name = 'Rani'
            JOIN members d ON d.workspace_id = p.workspace_id AND d.name = 'Dewi',
            generate_series(1, 60) AS n
        WHERE p.name = 'Gudang'";
    sqlx::raw_sql(before).execute(&pool).await.unwrap();
    MIGRATOR.run(&pool).await.unwrap();
    let world = World::over(pool, people, &[]).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let (mut copy, mut live) = dewi.inbox().await;
    // At most what is due since yesterday, and nothing from before.
    let old = copy.items().count();
    assert!(old <= 2, "{old}");
    let known = dewi.copy().await;
    let task = known.tasks()[0].id;
    let root = MessageId::new(1003).unwrap();
    dewi.act(reacts(root, "👍", true)).await;
    rani.comment(task, "Sudah?").await;
    let words = Command::EditMessage {
        message: root,
        body: "Lama @Dewi dan @Budi".to_owned(),
    };
    let seq = rani.act(words).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    assert!(
        copy.items()
            .any(|it| subject(it.source) == about_thread(root))
    );
    assert!(copy.items().any(|it| it.reason == InboxReason::Comment));
    assert_eq!(rani.news().await[0].reason, InboxReason::Reaction);
    let day = told_day(&world).await;
    let seq = passes(&world, morning_of(&world, day + 1).await).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    let dates = copy.items().filter(|it| it.reason == InboxReason::Due);
    assert_eq!(dates.count(), 1);
    assert!(world.number(ITEMS).await <= 3);
}
