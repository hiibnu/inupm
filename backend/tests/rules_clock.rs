//! Rules that wait for a time, or for tasks that become late. Section 102 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{goals::gives, inbox::*, own::*, rules::*, work::*, *};
use inupm_protocol::{
    Access, ChannelField, Command, Dates, Day, Due, MinuteOfDay, RuleId, RuleTrigger, RunSubject,
    TaskField, TaskId, Timestamp,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const MINUTE: i64 = 60 * SECOND;

/// A minute of a day, counted from 1970, as the clock in the workspace says.
async fn clock(world: &World, day: i32, minute: u16) -> Timestamp {
    let morning = morning_of(world, day).await.unix_millis();
    Timestamp::from_unix_millis(morning + (i64::from(minute) - 480) * MINUTE)
}

fn before(at: Timestamp) -> Timestamp {
    Timestamp::from_unix_millis(at.unix_millis() - 1)
}

/// Bit 0 of a plan is Monday, and so was the fourth day after 1970-01-01.
fn bit_of(day: i32) -> u8 {
    1 << (day + 3).rem_euclid(7)
}

fn is_due_at(task: TaskId, day: i32, minute: Option<u16>) -> Command {
    let due = Due {
        day: Day::try_from(day).unwrap(),
        minute: minute.map(|it| MinuteOfDay::try_from(it).unwrap()),
    };
    let value = Dates {
        start: None,
        due: Some(due),
    };
    sets(task, TaskField::Dates { value })
}

/// Rules whose clock would look later than every task of the project says. Looking too early costs nothing.
const TOO_LATE: &str = "
    SELECT count(*) FROM rules r WHERE event = 'late' AND is_awake
        AND coalesce(next_at, 'infinity') > (
            SELECT min(at) FROM (
                SELECT t.id, ((t.due_on + CASE WHEN t.due_minute IS NULL THEN 1 ELSE 0 END)::timestamp
                    + (coalesce(t.due_minute, 0) - w.utc_offset_minutes) * interval '1 minute')
                    AT TIME ZONE 'UTC' AS at
                FROM tasks t JOIN workspaces w ON w.id = t.workspace_id
                WHERE t.project_id = r.project_id AND t.deleted_at IS NULL
                    AND t.finished_at IS NULL AND t.due_on IS NOT NULL
            ) AS dated WHERE at > now() OR NOT EXISTS (
                SELECT 1 FROM known_late k WHERE k.rule_id = r.id AND k.task_id = dated.id
            )
        )";

async fn count(world: &World, rule: RuleId) -> usize {
    world.rani.runs(rule).await.len()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_keeps_to_days_and_minutes(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let day = told_day(&world).await + 2;
    let plan = |days, minute| {
        rule_plan(
            in_chat_home(umum),
            at_time(days, minute),
            vec![posts(umum, "Pagi {tempat}")],
        )
    };
    // In UTC the first minute of a day there is on the day before.
    let early = rani.makes_rule(&plan(bit_of(day), 0)).await;
    let late = rani.makes_rule(&plan(bit_of(day), 1439)).await;
    let other = rule_plan(
        in_project_home(gudang),
        at_time(bit_of(day + 1) | bit_of(day + 3), 540),
        vec![tells(rani.id, "a")],
    );
    let other = rani.makes_rule(&other).await;
    macro_rules! at {
        ($day:expr, $minute:expr, $counts:expr) => {
            let at = clock(&world, $day, $minute).await;
            let was = [
                count(&world, early).await,
                count(&world, late).await,
                count(&world, other).await,
            ];
            due_at(&world.pool, before(at)).await;
            let now = [
                count(&world, early).await,
                count(&world, late).await,
                count(&world, other).await,
            ];
            assert_eq!(now, was, "not yet: {} {}", $day, $minute);
            for _ in 0..2 {
                due_at(&world.pool, at).await;
                let now = [
                    count(&world, early).await,
                    count(&world, late).await,
                    count(&world, other).await,
                ];
                assert_eq!(now, $counts, "{} {}", $day, $minute);
            }
        };
    }
    at!(day, 0, [1, 0, 0]);
    at!(day, 1439, [1, 1, 0]);
    at!(day + 1, 540, [1, 1, 1]);
    at!(day + 3, 540, [1, 1, 2]);
    // A week later it is the same day once more.
    at!(day + 7, 0, [2, 1, 2]);
    let subject = rani.heard(early).await[0];
    let at = clock(&world, day, 0).await;
    assert_eq!(subject, RunSubject::Clock { at });
    let said = rani.by_rule(early).await;
    assert_eq!(said.len(), 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_today_is_made_up_for(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let day = told_day(&world).await + 1;
    let plan = |days| {
        let deeds = vec![tells(rani.id, "a")];
        rule_plan(in_chat_home(umum), at_time(days, 540), deeds)
    };
    let daily = rani.makes_rule(&plan(127)).await;
    let once = rani.makes_rule(&plan(bit_of(day))).await;
    // Off until the evening of the same day.
    due_at(&world.pool, clock(&world, day, 1_200).await).await;
    assert_eq!(
        [count(&world, daily).await, count(&world, once).await],
        [1, 1]
    );
    // Off for days, and back in the evening, and once more before the time.
    due_at(&world.pool, clock(&world, day + 4, 1_200).await).await;
    assert_eq!(
        [count(&world, daily).await, count(&world, once).await],
        [2, 1]
    );
    let at = clock(&world, day + 4, 540).await;
    assert_eq!(rani.heard(daily).await[1], RunSubject::Clock { at });
    due_at(&world.pool, clock(&world, day + 8, 539).await).await;
    assert_eq!(
        [count(&world, daily).await, count(&world, once).await],
        [2, 1]
    );
    due_at(&world.pool, clock(&world, day + 8, 540).await).await;
    assert_eq!(
        [count(&world, daily).await, count(&world, once).await],
        [3, 1]
    );
    // Its own day passed unseen.
    due_at(&world.pool, clock(&world, day + 15, 10).await).await;
    assert_eq!(count(&world, once).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_clock_stops_while_the_rule_sleeps(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let place = rani.make_channel("kerja", false, &[dewi.id]).await;
    let plan = rule_plan(
        in_chat_home(place),
        at_time(127, 540),
        vec![tells(rani.id, "a")],
    );
    let rule = dewi.makes_rule(&plan).await;
    let mut day = told_day(&world).await;
    let mut expected = 0;
    let archive = |is_archived| sets_channel(place, ChannelField::Archived { is_archived });
    // Each of them lets a day pass, and the next one is heard again.
    for (off, on) in [
        (switches(rule, false), switches(rule, true)),
        (deletes_rule(rule), restores_rule(rule)),
        (archive(true), archive(false)),
        (
            gives(dewi.id, Access::Guest),
            gives(dewi.id, Access::Member),
        ),
        (removes(place, dewi.id), adds(place, dewi.id)),
    ] {
        day += 1;
        rani.act(off.clone()).await;
        due_at(&world.pool, clock(&world, day, 540).await).await;
        rani.act(on).await;
        // What is past in the evening stays past.
        due_at(&world.pool, clock(&world, day, 1_300).await).await;
        world.answered().await;
        // Switching begins at the real time, so this day comes for it still.
        let begins = matches!(off, Command::SwitchRule { .. } | Command::DeleteRule { .. });
        expected += usize::from(begins);
        assert_eq!(count(&world, rule).await, expected, "{off:?}");
        day += 1;
        due_at(&world.pool, clock(&world, day, 540).await).await;
        expected += 1;
        assert_eq!(count(&world, rule).await, expected, "{off:?}");
    }
    // Another time, in the same minute, is another one.
    let mut other = plan.clone();
    other.trigger = at_time(127, 541);
    rani.act(changes_rule(rule, &other)).await;
    let jobs = "SELECT count(*) FROM jobs WHERE kind = 'clock'";
    assert_eq!(world.number(jobs).await, 1);
    other.trigger = RuleTrigger::Joined;
    rani.act(changes_rule(rule, &other)).await;
    assert_eq!(world.number(jobs).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_is_late_once_for_each_date(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let day = told_day(&world).await + 1;
    let plan = |project| {
        rule_plan(
            in_project_home(project),
            RuleTrigger::Late,
            vec![tells(rani.id, "{tugas}")],
        )
    };
    let old = rani.plan(gudang, "Lama").await;
    rani.act(is_due_at(old, day - 9, None)).await;
    let rule = rani.makes_rule(&plan(gudang)).await;
    let there = rani.makes_rule(&plan(kantor)).await;
    let task = async |title, minute| {
        let task = rani.plan(gudang, title).await;
        dewi.act(is_due_at(task, day, minute)).await;
        task
    };
    let timed = task("Jam", Some(600)).await;
    let whole = task("Hari", None).await;
    let gone = task("Hapus", Some(601)).await;
    let done = task("Selesai", Some(601)).await;
    let later = task("Nanti", Some(601)).await;
    let moved = task("Pindah", Some(601)).await;
    rani.do_all(vec![
        Command::DeleteTask { task: gone },
        is_due_at(later, day + 1, Some(601)),
        moves(moved, gudang, kantor),
    ])
    .await;
    rani.finish(done).await;

    let at = clock(&world, day, 600).await;
    due_at(&world.pool, before(at)).await;
    assert_eq!(count(&world, rule).await, 0);
    due_at(&world.pool, at).await;
    assert_eq!(rani.heard(rule).await, [of_task(timed)]);
    due_at(&world.pool, clock(&world, day, 601).await).await;
    assert_eq!(rani.heard(rule).await, [of_task(timed)]);
    assert_eq!(rani.heard(there).await, [of_task(moved)]);
    // The whole day is over at midnight.
    let midnight = clock(&world, day + 1, 0).await;
    due_at(&world.pool, before(midnight)).await;
    assert_eq!(count(&world, rule).await, 1);
    due_at(&world.pool, midnight).await;
    assert_eq!(rani.heard(rule).await, [of_task(timed), of_task(whole)]);
    due_at(&world.pool, clock(&world, day + 1, 601).await).await;
    let heard = vec![of_task(timed), of_task(whole), of_task(later)];
    assert_eq!(rani.heard(rule).await, heard);

    assert_eq!(count(&world, there).await, 1);
    let steps = rani.steps(rule).await;
    assert_eq!(steps, [told(rani.id, "GD-6 Nanti")]);
}

/// All of it with dates that are past, because commands have no other time than
/// that of the database.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_was_heard_is_no_news(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let day = told_day(&world).await;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Late,
        vec![tells(rani.id, "a")],
    );
    let rule = rani.makes_rule(&plan).await;
    let task = rani.plan(gudang, "Rak").await;
    rani.act(is_due_at(task, day - 9, None)).await;
    settled(&world, rule, 1).await;
    let reckoned = async || assert_eq!(world.number(TOO_LATE).await, 0);
    for commands in [
        vec![Command::DeleteTask { task }, Command::RestoreTask { task }],
        vec![
            to_stage(
                task,
                rani.sees_project(gudang).await.stages.last().unwrap().id,
            ),
            to_stage(task, stage(gudang, 0)),
        ],
        // Another date, and that is past as well.
        vec![is_due_at(task, day - 5, Some(1))],
    ] {
        for command in commands {
            rani.act(command).await;
            reckoned().await;
            due_at(&world.pool, ahead(SECOND)).await;
            reckoned().await;
        }
        assert_eq!(count(&world, rule).await, 1);
    }
    for (nth, more) in [is_due_at(task, day + 20, None), is_due(task, None, None)]
        .into_iter()
        .enumerate()
    {
        rani.act(more).await;
        reckoned().await;
        due_at(&world.pool, ahead(SECOND)).await;
        assert_eq!(count(&world, rule).await, nth + 1);
        rani.act(is_due_at(task, day - 5, None)).await;
        settled(&world, rule, nth + 2).await;
    }
    // One that became late while it was deleted or finished is news.
    let other = rani.plan(gudang, "Meja").await;
    let sent = batch(vec![
        is_due_at(other, day - 5, None),
        Command::DeleteTask { task: other },
    ]);
    rani.send(&sent).await;
    due_at(&world.pool, ahead(SECOND)).await;
    assert_eq!(count(&world, rule).await, 3);
    rani.act(Command::RestoreTask { task: other }).await;
    settled(&world, rule, 4).await;
}

/// The date changes while the task is somewhere else.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_comes_back_with_more_time(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let day = told_day(&world).await + 1;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Late,
        vec![tells(rani.id, "a")],
    );
    let rule = rani.makes_rule(&plan).await;
    let task = rani.plan(gudang, "Rak").await;
    rani.act(is_due_at(task, day - 9, None)).await;
    settled(&world, rule, 1).await;
    rani.act(moves(task, gudang, kantor)).await;
    rani.act(is_due_at(task, day + 9, None)).await;
    // Late there, and only then it is back.
    rani.act(is_due_at(task, day - 9, None)).await;
    rani.act(moves(task, kantor, gudang)).await;
    settled(&world, rule, 2).await;
}

/// What is late when a rule wakes is no news, and what becomes late while it
/// rests neither.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_wakes_with_late_tasks(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    // The last one cannot be archived.
    rani.make_project("Lain", "LA").await;
    let old = told_day(&world).await - 20;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Late,
        vec![tells(rani.id, "a")],
    );
    let rule = dewi.makes_rule(&plan).await;
    let mut expected = 0;
    for (off, on) in [
        (switches(rule, false), switches(rule, true)),
        (deletes_rule(rule), restores_rule(rule)),
        (archives(gudang, true), archives(gudang, false)),
        (
            gives(dewi.id, Access::Guest),
            gives(dewi.id, Access::Member),
        ),
    ] {
        let task = rani.plan(gudang, "Rak").await;
        rani.act(is_due_at(task, old, None)).await;
        world.answered().await;
        world.until(WAITING_CALLS, 0).await;
        // It got a date that is past, which is news to a rule that is awake.
        expected += 1;
        settled(&world, rule, expected).await;
        let waiting = rani.plan(gudang, "Meja").await;
        let is_archive = matches!(off, Command::ChangeProject { .. });
        if is_archive {
            // Nobody changes a task in there, so time passes instead.
            rani.act(is_due_at(waiting, told_day(&world).await + 3, None))
                .await;
            rani.act(off).await;
            due_at(
                &world.pool,
                clock(&world, told_day(&world).await + 5, 0).await,
            )
            .await;
        } else {
            rani.act(off).await;
            rani.act(is_due_at(waiting, old, None)).await;
            due_at(&world.pool, ahead(SECOND)).await;
        }
        rani.act(on).await;
        due_at(&world.pool, ahead(SECOND)).await;
        assert_eq!(count(&world, rule).await, expected);
    }
    // Saved again, it begins anew as well.
    rani.act(changes_rule(rule, &plan)).await;
    world.answered().await;
    assert_eq!(count(&world, rule).await, expected);
}

async fn settled(world: &World, rule: RuleId, expected: usize) {
    for _ in 0..50 {
        due_at(&world.pool, ahead(0)).await;
        if count(world, rule).await == expected {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(count(world, rule).await, expected);
}

/// The next date of a project, as its tasks get other dates and go.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_clock_follows_the_next_date(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let today = told_day(&world).await;
    let mut tasks = Vec::new();
    for (day, minute) in [
        (1, None),
        (1, Some(5)),
        (0, None),
        (1, Some(1_439)),
        (9, None),
    ] {
        let task = rani.plan(gudang, "Rak").await;
        rani.act(is_due_at(task, today + 1 + day, minute)).await;
        tasks.push(task);
    }
    for project in [gudang, kantor] {
        let late = RuleTrigger::Late;
        let plan = rule_plan(in_project_home(project), late, vec![tells(rani.id, "a")]);
        rani.makes_rule(&plan).await;
        rani.makes_rule(&plan).await;
    }
    let nowhere = "SELECT count(*) FROM rules WHERE next_at IS NULL";
    assert_eq!(world.number(nowhere).await, 2);
    for command in [
        is_due_at(tasks[2], today + 3, Some(1)),
        Command::DeleteTask { task: tasks[1] },
        moves(tasks[0], gudang, kantor),
        is_due_at(tasks[3], today + 30, None),
        is_due_at(tasks[0], today + 31, None),
        Command::RestoreTask { task: tasks[1] },
        moves(tasks[0], kantor, gudang),
        is_due_at(tasks[1], today + 40, None),
    ] {
        rani.act(command.clone()).await;
        assert_eq!(world.number(TOO_LATE).await, 0, "{command:?}");
    }
    // And no earlier than the next one, in ten days.
    let last = is_due_at(tasks[2], today + 50, None);
    rani.act(last).await;
    let next = "
        SELECT count(*) FROM rules JOIN projects p ON p.id = project_id
        WHERE p.name = 'Gudang' AND next_at BETWEEN now() + interval '8 days'
            AND now() + interval '11 days'
    ";
    assert_eq!(world.number(next).await, 2);
}

/// Changing one date in a large project, with as many rules as there can be.
#[sqlx::test(migrator = "MIGRATOR")]
async fn many_late_rules_do_not_slow_a_date(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let day = told_day(&world).await + 1;
    let task = rani.plan(gudang, "Rak").await;
    rani.act(is_due_at(task, day + 5, None)).await;
    let fill = "
        ALTER TABLE tasks DISABLE TRIGGER USER;
        INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            owner_id, rank, created_by, created_at, due_on)
        SELECT workspace_id, 7000 + n, project_id, 7000 + n, 'Banyak', '', stage_id, owner_id,
            7000 + n, owner_id, now(), due_on + n % 300
        FROM tasks, generate_series(1, 20000) AS n;
        ALTER TABLE tasks ENABLE TRIGGER USER;
        ANALYZE tasks;
    ";
    sqlx::raw_sql(fill).execute(&world.pool).await.unwrap();
    let change = async |day| {
        let began = std::time::Instant::now();
        rani.act(is_due_at(task, day, None)).await;
        began.elapsed()
    };
    change(day + 1).await;
    let without = change(day + 2).await;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Late,
        vec![tells(rani.id, "a")],
    );
    let many = (0..inupm_protocol::limits::RULES).map(|_| creates_rule(rule_id(), &plan));
    let began = std::time::Instant::now();
    rani.do_all(many.collect()).await;
    println!("200 rules saved in {:?}", began.elapsed());
    change(day + 3).await;
    let with = change(day + 1).await;
    println!("a date: {without:?} without, {with:?} with 200");
    // A second, if each of them looked through the project.
    assert!(with < without * 4 + std::time::Duration::from_millis(300));
    println!("a later one: {:?}", change(day + 90).await);
    assert_eq!(world.number(TOO_LATE).await, 0);
}
