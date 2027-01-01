//! How much room goals take, and that they go for good. Sections 45, 62, and 95
//! of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{goals::*, work::*, *};
use inupm_protocol::{
    CheckIn, Command, Goal, GoalChange, GoalStatus, KeyResult, Measure, Quarter, Record,
    ResultValue, Scope, TaskId, Timestamp, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// What is longest over the wire for its number of characters.
const WORST: [&str; 4] = ["\"", "\u{1}", "🙂", "\\"];
const SHARED: &str = "SELECT coalesce(sum(used_bytes), 0)::bigint FROM held_bytes
    WHERE keeper_id = 0";

fn length(it: &Record) -> i64 {
    // The comma between two of them.
    i64::try_from(serde_json::to_string(it).unwrap().len() + 1).unwrap()
}

macro_rules! last {
    ($id:ident) => {
        inupm_protocol::$id::new(inupm_protocol::$id::LIMIT - 1).unwrap()
    };
}

/// As many of everything as there can be, with the longest texts.
fn largest(one: &str) -> Goal {
    let results = (0..limits::GOAL_RESULTS).map(|_| KeyResult {
        id: last!(ResultId),
        title: one.repeat(limits::GOAL_TITLE),
        measure: Measure::Number {
            from: i64::MIN,
            to: i64::MIN + 1,
            unit: one.repeat(limits::GOAL_UNIT),
        },
    });
    Goal {
        id: last!(GoalId),
        title: one.repeat(limits::GOAL_TITLE),
        owner: last!(MemberId),
        quarter: Quarter {
            year: 2999,
            number: 4,
        },
        results: results.collect(),
        projects: vec![last!(ProjectId); limits::GOAL_PROJECTS],
        tasks: vec![last!(TaskId); limits::GOAL_TASKS],
    }
}

/// With the largest numbers there are, which nobody gets to see in a test.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_is_larger_than_it_is_counted(pool: PgPool) {
    for one in WORST {
        let goal = largest(one);
        let counted = "SELECT 400 + wire_bytes($1) + 5 * result_bytes(ROW(
                1, 1, 1, $1, 1, 2, $2, false)::goal_results) + 250 * 20";
        let query = sqlx::query_scalar::<_, i64>(counted).bind(&goal.title);
        let query = query.bind(one.repeat(limits::GOAL_UNIT));
        let counted = query.fetch_one(&pool).await.unwrap();
        let sent = length(&Record::Goal(goal));
        assert!(sent <= counted, "{sent} {counted}");

        for note in [one.repeat(limits::CHECK_IN_NOTE), String::new()] {
            let value = ResultValue {
                result: last!(ResultId),
                value: i64::MIN,
            };
            let counted = "SELECT check_in_bytes(ROW(
                1, 1, 1, 1, now(), 'on_track', $1, NULL)::check_ins)";
            let query = sqlx::query_scalar::<_, i64>(counted).bind(&note);
            let counted = query.fetch_one(&pool).await.unwrap();
            let sent = length(&Record::CheckIn(CheckIn {
                id: last!(CheckInId),
                goal: last!(GoalId),
                by: last!(MemberId),
                at: Timestamp::from_unix_millis(100_000_000_000_000),
                status: GoalStatus::OnTrack,
                note,
                values: vec![value; limits::GOAL_RESULTS],
            }));
            assert!(sent <= counted, "{sent} {counted}");
        }
    }
}

/// What all goals need on the wire.
async fn size(person: &Person) -> i64 {
    let scopes = person.snapshot().await.scopes;
    let goals = scopes.into_iter().find(|it| it.scope == Scope::Goals);
    goals.expect("they see it").records.iter().map(length).sum()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_byte_is_counted(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Rak").await;
    let before = world.number(SHARED).await;
    let mut all = Vec::new();
    for one in WORST {
        let mut new = plan_goal(rani.id, &[]);
        let full = largest(one);
        new.title = full.title;
        new.projects = vec![gudang];
        new.results = full.results;
        for result in &mut new.results {
            result.id = result_id();
        }
        let goal = new.id;
        rani.act(creates_goal(&new)).await;
        world.counts_every_byte().await;
        let values: Vec<_> = new.results.iter().map(|it| (it.id, i64::MIN)).collect();
        let (said, unsaid) = (check_in_id(), check_in_id());
        for id in [said, unsaid] {
            let mut says = checks_in(id, goal, &values);
            if let Command::CheckInGoal { note, .. } = &mut says {
                *note = one.repeat(limits::CHECK_IN_NOTE);
            }
            dewi.act(says).await;
        }
        let small = KeyResult {
            title: "a".to_owned(),
            ..new.results[4].clone()
        };
        let to = GoalChange {
            title: Some("b".to_owned()),
            without_projects: vec![gudang],
            ..GoalChange::default()
        };
        for command in [
            unsays(unsaid),
            links_task(goal, task, true),
            takes_out(goal, &[new.results[0].id, new.results[1].id]),
            writes_results(goal, &new.results[..1]),
            writes_results(goal, &[small]),
            deletes_goal(goal),
            restores_goal(goal),
            says_again(unsaid),
            links_task(goal, task, false),
            changes_goal(goal, to),
            names_goal(goal, &new.title),
            links_task(goal, task, true),
        ] {
            dewi_or_rani(&world, command).await;
            world.counts_every_byte().await;
        }
        all.push(goal);
    }
    let counted = world.number(SHARED).await - before;
    let sent = size(rani).await;
    assert!(sent > 60_000 && sent <= counted, "{sent} {counted}");
    println!("{sent} of {counted}");
    // Deleted counts no longer, and restored it does again.
    for goal in &all {
        rani.act(deletes_goal(*goal)).await;
    }
    assert_eq!(world.number(SHARED).await, before);
    for goal in all {
        rani.act(restores_goal(goal)).await;
    }
    assert_eq!(world.number(SHARED).await, before + counted);
    world.counts_every_byte().await;
}

/// Dewi said all of it, so she is the one who takes it back.
async fn dewi_or_rani(world: &World, command: Command) {
    let is_own = matches!(
        command,
        Command::DeleteCheckIn { .. } | Command::RestoreCheckIn { .. }
    );
    let person = if is_own { &world.dewi } else { &world.rani };
    person.act(command).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn above_the_ceiling_only_less_is_possible(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let [task, other] = [
        rani.plan(gudang, "Rak").await,
        rani.plan(gudang, "Meja").await,
    ];
    let results = [counted("Satu"), counted("Dua")];
    let goal = rani.begin_goal(rani.id, &results).await;
    rani.act(links_task(goal, task, true)).await;
    let gone = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
    rani.act(deletes_goal(gone)).await;
    let unsaid = rani.check_in(goal, &[]).await;
    rani.act(unsays(unsaid)).await;
    let said = rani.check_in(goal, &[]).await;
    // As if the rest were held by others.
    let leaves = async |room: i64| {
        let update = "UPDATE held_bytes SET used_bytes = $1 WHERE workspace_id = $2
            AND keeper_id = 0";
        let query = sqlx::query(update).bind(limits::SHARED_BYTES - room);
        let query = query.bind(i64::from(rani.workspace));
        let done = query.execute(&world.pool).await.unwrap();
        assert_eq!(done.rows_affected(), 1);
    };
    let title = rani.reads_goal(goal).await.title;
    let project = GoalChange {
        projects: vec![kantor],
        ..GoalChange::default()
    };
    for room in [0, -5_000_000] {
        leaves(room).await;
        let was = world.goal_rows().await;
        for command in [
            creates_goal(&plan_goal(rani.id, &[counted("Hasil")])),
            names_goal(goal, &format!("{title}a")),
            writes_results(goal, &[counted("Tiga")]),
            changes_goal(goal, project.clone()),
            links_task(goal, other, true),
            restores_goal(gone),
            checks_in(check_in_id(), goal, &[]),
            says_again(unsaid),
        ] {
            rani.refused(command, FULL).await;
        }
        assert_eq!(world.goal_rows().await, was);
        // As long as before, and shorter.
        rani.act(names_goal(goal, &title.replace('R', "B"))).await;
        rani.act(owned_by(goal, world.dewi.id)).await;
        rani.act(takes_out(goal, &[results[1].id])).await;
        leaves(1_000_000).await;
        rani.act(writes_results(goal, &results[1..])).await;
        rani.act(names_goal(goal, &title)).await;
    }
    // Room for exactly one more letter, and for exactly one link.
    leaves(1).await;
    rani.refused(names_goal(goal, &format!("{title}ab")), FULL)
        .await;
    rani.act(names_goal(goal, &format!("{title}a"))).await;
    leaves(19).await;
    rani.refused(links_task(goal, other, true), FULL).await;
    leaves(20).await;
    rani.act(links_task(goal, other, true)).await;
    // All that makes it less.
    leaves(-5_000_000).await;
    for command in [
        links_task(goal, other, false),
        unsays(said),
        deletes_goal(goal),
    ] {
        rani.act(command).await;
    }
}

const OLD: &str =
    "SELECT (SELECT count(*) FROM goals WHERE deleted_at < now() - interval '30 days')
    + (SELECT count(*) FROM check_ins WHERE deleted_at < now() - interval '30 days')
    + (SELECT count(*) FROM tasks WHERE deleted_at < now() - interval '30 days')";

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_was_deleted_long_ago_goes(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let gudang = rani.project("Gudang").await;
    let kept_task = rani.plan(gudang, "Tetap").await;
    let result = counted("Hasil");
    let results = std::slice::from_ref(&result);
    let kept = rani.begin_goal(rani.id, results).await;
    let gone = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
    let recent = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
    let mut lost: Vec<TaskId> = Vec::new();
    for goal in [kept, kept, gone, recent] {
        let task = rani.plan(gudang, "Hilang").await;
        rani.act(links_task(goal, task, true)).await;
        rani.act(links_task(goal, kept_task, true)).await;
        lost.push(task);
    }
    // One that two goals count.
    rani.act(links_task(gone, lost[0], true)).await;
    let said = dewi.check_in(kept, &[(result.id, 1)]).await;
    let unsaid = dewi.check_in(kept, &[(result.id, 2)]).await;
    dewi.check_in(gone, &[]).await;
    dewi.check_in(recent, &[]).await;
    dewi.act(unsays(unsaid)).await;
    for task in lost {
        rani.act(Command::DeleteTask { task }).await;
    }
    rani.act(deletes_goal(gone)).await;
    for table in [
        "UPDATE goals SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL",
        "UPDATE check_ins SET deleted_at = now() - interval '31 days'
            WHERE deleted_at IS NOT NULL",
        "UPDATE tasks SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL",
    ] {
        world.run(table).await;
    }
    rani.act(deletes_goal(recent)).await;
    let (mut copy, live) = dewi.inbox().await;
    drop(live);
    assert_eq!(copy.goal(kept).unwrap().tasks.len(), 3);

    world.restart().await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    // Whoever is connected hears of it without anything else happening.
    let mut live = dewi.follow(&copy).await;
    world.until(OLD, 0).await;
    let last = rani.snapshot().await.seq;
    copy.follow_to(&mut live, last).await;
    copy.must_match(dewi).await;
    assert_eq!(copy.goal(kept).unwrap().tasks, [kept_task]);
    assert_eq!(copy.stands(kept, result.id), Some(1));
    // Of a goal that nobody sees nobody hears, neither that it went.
    for id in [gone, recent] {
        let id = id.get().to_string();
        assert!(!live.heard.contains(&id), "{id} in {}", live.heard);
    }
    for (sql, count) in [
        ("SELECT count(*) FROM goals", 2),
        ("SELECT count(*) FROM goal_results", 2),
        ("SELECT count(*) FROM goal_tasks", 2),
        ("SELECT count(*) FROM check_ins", 2),
        ("SELECT count(*) FROM check_in_values", 1),
        ("SELECT count(check_in_id) FROM inbox_items", 2),
    ] {
        assert_eq!(world.number(sql).await, count, "{sql}");
    }
    world.counts_every_byte().await;
    let again = every_goal_command(gone, result.id, unsaid, kept_task);
    for command in again {
        dewi.refused(command, UNAVAILABLE).await;
    }
    dewi.act(unsays(said)).await;
    // The other comes back, without the number of the task that went.
    rani.act(restores_goal(recent)).await;
    assert_eq!(dewi.reads_goal(recent).await.tasks, [kept_task]);
}

/// Restored in the moment it is removed.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_comes_back_first_stays(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let mut goals = Vec::new();
    for _ in 0..2 {
        let goal = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
        rani.check_in(goal, &[]).await;
        rani.act(deletes_goal(goal)).await;
        goals.push(goal);
    }
    world
        .run("UPDATE goals SET deleted_at = deleted_at - interval '31 days'")
        .await;
    let mut held = world.hold().await;
    world.restart().await;
    world.wait_for_blocked(1).await;
    let restore = "UPDATE goals SET deleted_at = NULL WHERE id = $1";
    let query = sqlx::query(restore).bind(i64::from(goals[0]));
    query.execute(&mut *held).await.unwrap();
    held.commit().await.unwrap();
    world.until(OLD, 0).await;
    let rani = &world.rani;
    let copy = rani.copy().await;
    assert_eq!(
        (copy.goals().count(), copy.check_ins(goals[0]).len()),
        (1, 1)
    );
    assert!(copy.goal(goals[0]).is_some());
    rani.refused(restores_goal(goals[1]), UNAVAILABLE).await;
}
