//! What people may do with a goal, and what stays of it when two do it at once.
//! Section 96 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{goals::*, work::*, *};
use inupm_protocol::{
    Access, CheckInId, Command, Goal, GoalChange, GoalId, GoalStatus, KeyResult, Measure, MemberId,
    Outcome, ProjectId, Quarter, ResultId, ResultValue, TaskId, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

type Spoil = fn(&mut Goal);

fn number(from: i64, to: i64, unit: &str) -> Measure {
    Measure::Number {
        from,
        to,
        unit: unit.to_owned(),
    }
}

fn change() -> GoalChange {
    GoalChange::default()
}

fn says(id: CheckInId, goal: GoalId, note: &str, values: Vec<ResultValue>) -> Command {
    Command::CheckInGoal {
        id,
        goal,
        status: GoalStatus::Behind,
        note: note.to_owned(),
        values,
    }
}

fn ids(results: &[KeyResult]) -> Vec<ResultId> {
    results.iter().map(|it| it.id).collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_goal_from_beginning_to_end(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let task = rani.plan(gudang, "Rak").await;
    // The lowest ID first, in whatever order they come.
    let results = [counted("Satu"), shared("Dua"), counted("Tiga")];
    let mut goal = plan_goal(dewi.id, &results);
    goal.projects = vec![gudang, kantor];
    goal.projects.sort();
    let mut sent = goal.clone();
    sent.title = " \tRahasia\n  sasaran ".to_owned();
    sent.results.reverse();
    sent.projects.reverse();
    sent.results[2].title = " Satu ".to_owned();
    sent.results[2].measure = number(0, 10_000, "  Rahasia-satuan\n");
    goal.title = "Rahasia sasaran".to_owned();
    let mut all = approvals::Everyone::new(&world).await;
    rani.act(creates_goal(&sent)).await;
    all.now().await;
    assert_eq!(all.copy(budi).goal(goal.id), Some(&goal));

    // Anyone else changes all of it in one go.
    let later = Quarter {
        year: 2999,
        number: 4,
    };
    let fourth = shared("Empat");
    let mut third = results[2].clone();
    (third.title, third.measure) = ("Tiga lagi".to_owned(), Measure::Tasks);
    let to = GoalChange {
        title: Some("Lain".to_owned()),
        owner: Some(budi.id),
        quarter: Some(later),
        results: vec![fourth.clone(), third.clone()],
        without_results: vec![results[0].id],
        projects: vec![],
        without_projects: vec![kantor],
    };
    budi.act(changes_goal(goal.id, to)).await;
    dewi.act(links_task(goal.id, task, true)).await;
    goal = Goal {
        id: goal.id,
        title: "Lain".to_owned(),
        owner: budi.id,
        quarter: later,
        results: vec![results[1].clone(), third, fourth],
        projects: vec![gudang],
        tasks: vec![task],
    };
    all.now().await;
    assert_eq!(all.copy(rani).goal(goal.id), Some(&goal));

    // All of a batch or nothing.
    let was = world.goal_rows().await;
    let both = batch(vec![
        names_goal(goal.id, "Baru"),
        links_task(goal.id, task_id(), true),
    ]);
    let answer = budi.send(&both).await;
    assert!(matches!(answer.outcome, Outcome::Refused(it) if it.command == 1));
    assert_eq!(world.goal_rows().await, was);

    let said = dewi.check_in(goal.id, &[]).await;
    all.now().await;
    budi.act(deletes_goal(goal.id)).await;
    all.now().await;
    assert!(all.copy(rani).goal(goal.id).is_none() && all.copy(rani).check_in(said).is_none());
    rani.act(restores_goal(goal.id)).await;
    all.now().await;
    assert_eq!(all.copy(dewi).goal(goal.id), Some(&goal));
    assert!(all.copy(dewi).check_in(said).is_some());
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_makes_no_sense_is_refused(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let result = counted("Hasil");
    let goal = rani
        .begin_goal(rani.id, std::slice::from_ref(&result))
        .await;
    let was = world.goal_rows().await;
    let wrong: [Spoil; 20] = [
        |it| it.title = String::new(),
        |it| it.title = " \n\t\u{a0} ".to_owned(),
        |it| it.title = "é".repeat(limits::GOAL_TITLE + 1),
        |it| it.title = "a\0".to_owned(),
        |it| it.quarter.number = 0,
        |it| it.quarter.number = 5,
        |it| it.quarter.number = u8::MAX,
        |it| it.quarter.year = 1999,
        |it| it.quarter.year = 3000,
        |it| it.quarter.year = u16::MAX,
        |it| it.results[0].title = " ".to_owned(),
        |it| it.results[0].title = "é".repeat(limits::GOAL_TITLE + 1),
        |it| it.results[0].title = "a\0".to_owned(),
        |it| it.results[0].measure = number(3, 3, "kg"),
        |it| it.results[0].measure = number(0, 1, &"é".repeat(limits::GOAL_UNIT + 1)),
        |it| it.results[0].measure = number(0, 1, "a\0"),
        |it| it.results[0].measure = Measure::Unknown,
        |it| it.results.push(it.results[0].clone()),
        |it| it.results = (0..6).map(|_| counted("Hasil")).collect(),
        |it| it.projects = vec![it.projects[0]; 2],
    ];
    for (nth, spoil) in wrong.into_iter().enumerate() {
        let mut new = plan_goal(rani.id, &[counted("Hasil")]);
        new.projects = vec![gudang];
        spoil(&mut new);
        assert_eq!(
            rani.try_to(creates_goal(&new)).await,
            refused(INVALID),
            "{nth}"
        );
        let same = GoalChange {
            title: Some(new.title),
            owner: None,
            quarter: Some(new.quarter),
            results: new.results,
            projects: new.projects,
            ..change()
        };
        let outcome = rani.try_to(changes_goal(goal, same)).await;
        assert_eq!(outcome, refused(INVALID), "{nth}");
    }
    let many = || (1..52).map(|it| ProjectId::new(it).unwrap()).collect();
    let twice = [result.id; 2];
    for change in [
        GoalChange {
            without_results: twice.to_vec(),
            ..change()
        },
        GoalChange {
            results: vec![result.clone()],
            without_results: vec![result.id],
            ..change()
        },
        GoalChange {
            without_results: (0..6).map(|_| result_id()).collect(),
            ..change()
        },
        GoalChange {
            without_projects: vec![gudang; 2],
            ..change()
        },
        GoalChange {
            projects: vec![gudang],
            without_projects: vec![gudang],
            ..change()
        },
        GoalChange {
            projects: many(),
            ..change()
        },
        GoalChange {
            without_projects: many(),
            ..change()
        },
    ] {
        rani.refused(changes_goal(goal, change), INVALID).await;
    }
    let mut new = plan_goal(rani.id, &[counted("Hasil")]);
    new.projects = many();
    rani.refused(creates_goal(&new), INVALID).await;

    let value = |result| ResultValue { result, value: 1 };
    for command in [
        says(
            check_in_id(),
            goal,
            &"é".repeat(limits::CHECK_IN_NOTE + 1),
            vec![],
        ),
        says(check_in_id(), goal, "a\0", vec![]),
        says(check_in_id(), goal, "", vec![value(result.id); 2]),
        // Also those that would be left out.
        says(check_in_id(), goal, "", vec![value(result_id()); 2]),
        says(
            check_in_id(),
            goal,
            "",
            (0..6).map(|_| value(result_id())).collect(),
        ),
        Command::CheckInGoal {
            id: check_in_id(),
            goal,
            status: GoalStatus::Unknown,
            note: String::new(),
            values: vec![],
        },
    ] {
        rani.refused(command, INVALID).await;
    }
    assert_eq!(world.goal_rows().await, was);
    nothing_is_too_long(&world).await;
}

/// Exactly as much as there may be, with the largest numbers.
async fn nothing_is_too_long(world: &World) {
    let rani = &world.rani;
    let results: Vec<_> = (0..limits::GOAL_RESULTS)
        .map(|nth| KeyResult {
            id: result_id(),
            title: "é".repeat(limits::GOAL_TITLE),
            measure: match nth {
                0 => number(i64::MIN, i64::MAX, &"é".repeat(limits::GOAL_UNIT)),
                1 => number(i64::MAX, i64::MIN, ""),
                _ => number(1, 0, "é"),
            },
        })
        .collect();
    let mut new = plan_goal(rani.id, &results);
    new.title = "é".repeat(limits::GOAL_TITLE);
    new.quarter = Quarter {
        year: 2000,
        number: 4,
    };
    rani.act(creates_goal(&new)).await;
    let said = check_in_id();
    let note = "é".repeat(limits::CHECK_IN_NOTE);
    let values = results.iter().zip([i64::MIN, i64::MAX, 0, -1, 1]);
    let values = values.map(|(it, value)| ResultValue {
        result: it.id,
        value,
    });
    let values: Vec<_> = values.collect();
    let spaced = format!(" \n{note}\n ");
    rani.act(says(
        said,
        new.id,
        &spaced,
        values.iter().rev().copied().collect(),
    ))
    .await;
    let copy = rani.copy().await;
    assert_eq!(copy.goal(new.id), Some(&new));
    let found = copy.check_in(said).unwrap();
    assert_eq!((&found.note, &found.values), (&note, &values));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_owner_is_someone_who_sees_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let goal = rani.begin_goal(dewi.id, &[counted("Hasil")]).await;
    rani.act(gives(budi.id, Access::Guest)).await;
    let nobody = MemberId::new(999_999).unwrap();
    let refuses = async |people: &[MemberId]| {
        let was = world.goal_rows().await;
        for owner in people {
            let new = plan_goal(*owner, &[counted("Hasil")]);
            rani.refused(creates_goal(&new), UNAVAILABLE).await;
            rani.refused(owned_by(goal, *owner), UNAVAILABLE).await;
        }
        assert_eq!(world.goal_rows().await, was);
    };
    refuses(&[budi.id, nobody]).await;
    // A number of another company counts for nothing here.
    if ![rani.id, dewi.id, budi.id].contains(&sari.id) {
        refuses(&[sari.id]).await;
    }

    // Whoever owned it before stays until somebody names another.
    for leaves in [
        gives(dewi.id, Access::Guest),
        Command::DeactivateMember { member: dewi.id },
    ] {
        rani.act(leaves).await;
        refuses(&[dewi.id, budi.id]).await;
        let title = fresh().to_string();
        rani.act(names_goal(goal, &title)).await;
        let found = rani.reads_goal(goal).await;
        assert_eq!((found.owner, found.title), (dewi.id, title));
        rani.act(deletes_goal(goal)).await;
        rani.act(restores_goal(goal)).await;
        assert_eq!(rani.reads_goal(goal).await.owner, dewi.id);
    }
    rani.act(owned_by(goal, rani.id)).await;
    assert_eq!(rani.reads_goal(goal).await.owner, rani.id);
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_what_is_shared_is_linked(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let gudang = rani.project("Gudang").await;
    let own = rani.project("Pribadi").await;
    let hers = dewi.project("Pribadi").await;
    let theirs = sari.make_project("Jauh", "JH").await;
    let old = rani.make_project("Lama", "LM").await;
    let old_task = rani.plan(old, "Lama").await;
    rani.act(archives(old, true)).await;
    let goal = rani.begin_goal(rani.id, &[shared("Hasil")]).await;
    let plans = |projects: &[ProjectId]| {
        let to = GoalChange {
            projects: projects.to_vec(),
            ..change()
        };
        changes_goal(goal, to)
    };
    let task = rani.plan(gudang, "Rak").await;
    let private = rani.plan(own, "Rahasia").await;
    let hidden = dewi.plan(hers, "Rahasia").await;
    let far = sari.plan(theirs, "Jauh").await;
    let gone = rani.plan(gudang, "Hilang").await;
    rani.act(Command::DeleteTask { task: gone }).await;

    let was = world.goal_rows().await;
    for project in [own, hers, theirs, project_id()] {
        rani.refused(plans(&[project]), UNAVAILABLE).await;
        rani.refused(plans(&[gudang, project]), UNAVAILABLE).await;
        let mut new = plan_goal(rani.id, &[shared("Hasil")]);
        new.projects = vec![project];
        rani.refused(creates_goal(&new), UNAVAILABLE).await;
    }
    for task in [private, hidden, far, gone, task_id()] {
        rani.refused(links_task(goal, task, true), UNAVAILABLE)
            .await;
        // To take out what is not there does nothing, and says nothing.
        rani.act(links_task(goal, task, false)).await;
    }
    let to = GoalChange {
        without_projects: vec![own, theirs, gudang],
        without_results: vec![result_id()],
        ..change()
    };
    rani.act(changes_goal(goal, to)).await;
    assert_eq!(world.goal_rows().await, was);

    rani.act(plans(&[old, gudang])).await;
    rani.act(links_task(goal, old_task, true)).await;
    rani.act(links_task(goal, task, true)).await;
    let linked = async || {
        let goal = dewi.reads_goal(goal).await;
        (goal.projects, goal.tasks)
    };
    let mut projects = vec![old, gudang];
    projects.sort();
    let all = (projects, vec![old_task, task]);
    assert_eq!(linked().await, all);
    // It stays in the list whatever becomes of it, as a number only.
    for command in [
        Command::DeleteTask { task },
        Command::RestoreTask { task },
        moves(task, gudang, own),
        moves(task, own, gudang),
        moves(task, gudang, own),
    ] {
        rani.act(command).await;
        assert_eq!(linked().await, all);
    }
    let text = serde_json::to_string(&dewi.snapshot().await).unwrap();
    assert!(!text.contains("\"Rak\""));
    // Anyone may let go of it, without learning what it is.
    dewi.act(links_task(goal, task, false)).await;
    assert_eq!(linked().await.1, [old_task]);
    rani.refused(links_task(goal, task, true), UNAVAILABLE)
        .await;
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_changes_nothing_is_no_news(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Rak").await;
    let results = [counted("Satu"), counted("Dua"), shared("Tiga")];
    let mut new = plan_goal(rani.id, &results);
    new.projects = vec![gudang];
    let first = batch(vec![creates_goal(&new)]);
    let answer = rani.send(&first).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    let goal = new.id;
    rani.act(links_task(goal, task, true)).await;
    rani.act(takes_out(goal, &[results[1].id])).await;
    let said = batch(vec![checks_in(check_in_id(), goal, &[(results[0].id, 1)])]);
    rani.send(&said).await;
    let was = world.goal_rows().await;
    // The same batch again is the same answer, and happens once.
    assert_eq!(rani.send(&first).await, answer);
    rani.send(&said).await;
    let same = GoalChange {
        title: Some(format!("  {} ", new.title)),
        owner: Some(rani.id),
        quarter: Some(QUARTER),
        results: vec![results[2].clone(), results[0].clone()],
        without_results: vec![results[1].id, result_id()],
        projects: vec![gudang],
        without_projects: vec![project_id()],
    };
    let unsaid = rani.copy().await.check_ins(goal)[0].id;
    for command in [
        changes_goal(goal, same),
        changes_goal(goal, change()),
        links_task(goal, task, true),
        restores_goal(goal),
        says_again(unsaid),
    ] {
        rani.act(command).await;
    }
    assert_eq!(world.goal_rows().await, was);
    rani.do_all(vec![unsays(unsaid), deletes_goal(goal)]).await;
    let was = world.goal_rows().await;
    rani.act(deletes_goal(goal)).await;
    assert_eq!(world.goal_rows().await, was);
    rani.act(restores_goal(goal)).await;
    let was = world.goal_rows().await;
    rani.act(unsays(unsaid)).await;
    assert_eq!(world.goal_rows().await, was);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn results_go_and_come_back(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let results = [counted("Satu"), counted("Dua")];
    let [one, two] = [results[0].id, results[1].id];
    let goal = rani.begin_goal(rani.id, &results).await;
    let other = [counted("Lain"), counted("Jauh")];
    let elsewhere = rani.begin_goal(rani.id, &other).await;
    let said = dewi.check_in(goal, &[(one, 1_000), (two, 2_000)]).await;
    let values = async || dewi.reads_check_in(said).await.values;
    let was = values().await;
    assert_eq!(was.len(), 2);

    rani.act(takes_out(goal, &[two])).await;
    // It is in no record, but what was said stays as it was said.
    assert_eq!(rani.reads_goal(goal).await.results, results[..1]);
    assert_eq!(values().await, was);
    rani.refused(takes_out(goal, &[one]), UNAVAILABLE).await;
    rani.act(writes_results(goal, &results[1..])).await;
    assert_eq!(rani.reads_goal(goal).await.results, results);
    assert_eq!(rani.copy().await.stands(goal, two), Some(2_000));
    // One for the other in one command, and all of them gone in one.
    rani.refused(takes_out(goal, &[one, two]), UNAVAILABLE)
        .await;
    let third = shared("Tiga");
    let to = GoalChange {
        results: vec![third.clone()],
        without_results: vec![one, two],
        ..change()
    };
    rani.act(changes_goal(goal, to)).await;
    assert_eq!(rani.reads_goal(goal).await.results, [third]);
    // Back with other words, as a whole, and no number any more.
    let back = KeyResult {
        measure: Measure::Tasks,
        ..results[1].clone()
    };
    rani.act(writes_results(goal, std::slice::from_ref(&back)))
        .await;
    assert_eq!(rani.reads_goal(goal).await.results[0], back);
    assert_eq!(values().await, was);

    // That of another goal is not theirs, also when it is gone there.
    let was = world.goal_rows().await;
    rani.refused(writes_results(goal, &other[..1]), UNAVAILABLE)
        .await;
    let new = plan_goal(rani.id, &other[..1]);
    rani.refused(creates_goal(&new), UNAVAILABLE).await;
    assert_eq!(world.goal_rows().await, was);
    rani.act(takes_out(goal, &ids(&other[..1]))).await;
    rani.act(takes_out(elsewhere, &[other[0].id])).await;
    rani.act(deletes_goal(elsewhere)).await;
    for one in &other {
        rani.refused(writes_results(goal, std::slice::from_ref(one)), UNAVAILABLE)
            .await;
    }
    // None at all is no goal.
    let empty = plan_goal(rani.id, &[]);
    rani.refused(creates_goal(&empty), UNAVAILABLE).await;
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_goal_has_room_for_so_much(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let results: Vec<_> = (0..5).map(|_| counted("Hasil")).collect();
    let goal = rani.begin_goal(rani.id, &results).await;
    let id = i64::from(goal);
    let more = [counted("Lebih")];

    // Five are there, whatever the order in one command.
    rani.refused(writes_results(goal, &more), FULL).await;
    let to = GoalChange {
        results: more.to_vec(),
        without_results: vec![results[0].id],
        ..change()
    };
    rani.act(changes_goal(goal, to)).await;
    rani.refused(writes_results(goal, &results[..1]), FULL)
        .await;
    // Six are known, and fifty can be.
    let gone = "INSERT INTO goal_results (workspace_id, goal_id, id, title, is_gone)
        SELECT workspace_id, id, n, 'Dulu', true FROM goals, generate_series(1, 43) AS n
        WHERE workspace_id = $1 AND id = $2";
    world.sql(gone, id).await;
    let swap = |into: &KeyResult, out: ResultId| {
        let to = GoalChange {
            results: vec![into.clone()],
            without_results: vec![out],
            ..change()
        };
        changes_goal(goal, to)
    };
    let fiftieth = counted("Kelima puluh");
    rani.act(swap(&fiftieth, more[0].id)).await;
    rani.refused(swap(&counted("Lagi"), fiftieth.id), FULL)
        .await;
    // Those that are known already can still come back.
    rani.act(swap(&more[0], fiftieth.id)).await;
    let ever = "SELECT count(*) FROM goal_results";
    assert_eq!(world.number(ever).await, 50);

    let projects = "INSERT INTO projects (workspace_id, id, name, prefix)
        SELECT workspace_id, 5000 + n, 'Banyak ' || n, 'Q' || chr(64 + n / 26 + 1) || chr(65 + n % 26) FROM goals,
            generate_series(1, 51) AS n
        WHERE workspace_id = $1 AND id = $2";
    world.sql(projects, id).await;
    let nth = |it: u64| ProjectId::new(5_000 + it).unwrap();
    let to = |with: Vec<ProjectId>, without: Vec<ProjectId>| {
        let to = GoalChange {
            projects: with,
            without_projects: without,
            ..change()
        };
        changes_goal(goal, to)
    };
    rani.act(to((1..=50).map(nth).collect(), vec![])).await;
    rani.refused(to(vec![nth(51)], vec![]), FULL).await;
    rani.act(to(vec![nth(51)], vec![nth(1)])).await;
    assert_eq!(rani.reads_goal(goal).await.projects.len(), 50);

    for nth in 0..2 {
        let create = new_task(gudang, &format!("Tugas {nth}"), rani.id);
        rani.act(Command::CreateTask(create)).await;
    }
    let tasks = "INSERT INTO tasks (workspace_id, id, project_id, number, title, description,
            stage_id, owner_id, rank, created_by, created_at)
        SELECT t.workspace_id, 7000 + n, t.project_id, 7000 + n, 'Banyak', '', t.stage_id,
            t.owner_id, 7000 + n, t.owner_id, now()
        FROM tasks t, generate_series(1, 201) AS n
        WHERE t.workspace_id = $1 AND t.project_id = $2 AND t.title = 'Tugas 0'";
    world.sql(tasks, gudang).await;
    let links = "INSERT INTO goal_tasks SELECT workspace_id, $2, id FROM tasks
        WHERE workspace_id = $1 AND id BETWEEN 7001 AND 7199";
    world.sql(links, id).await;
    let nth = |it: u64| TaskId::new(7_000 + it).unwrap();
    rani.act(links_task(goal, nth(200), true)).await;
    rani.refused(links_task(goal, nth(201), true), FULL).await;
    rani.act(links_task(goal, nth(200), true)).await;
    rani.act(links_task(goal, nth(3), false)).await;
    rani.act(links_task(goal, nth(201), true)).await;
    assert_eq!(rani.reads_goal(goal).await.tasks.len(), 200);
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_company_has_room_for_so_many(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let first = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
    let gone = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
    rani.act(deletes_goal(gone)).await;
    world.fill_goals(998).await;
    let last = dewi.begin_goal(dewi.id, &[counted("Hasil")]).await;
    let new = plan_goal(dewi.id, &[counted("Hasil")]);
    dewi.refused(creates_goal(&new), FULL).await;
    rani.refused(restores_goal(gone), FULL).await;
    rani.act(restores_goal(first)).await;
    rani.act(names_goal(first, "Masih bisa")).await;
    rani.act(deletes_goal(last)).await;
    rani.act(restores_goal(gone)).await;
    dewi.refused(creates_goal(&new), FULL).await;

    let many = "INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
        SELECT workspace_id, n, id, owner_id, now(), 'on_track', ''
        FROM goals, generate_series(1, 498) AS n WHERE workspace_id = $1 AND id = $2";
    world.sql(many, first).await;
    let gone = rani.check_in(first, &[]).await;
    rani.act(unsays(gone)).await;
    rani.check_in(first, &[]).await;
    let last = rani.check_in(first, &[]).await;
    rani.refused(checks_in(check_in_id(), first, &[]), FULL)
        .await;
    rani.refused(says_again(gone), FULL).await;
    rani.act(says_again(last)).await;
    rani.act(unsays(last)).await;
    rani.act(says_again(gone)).await;
    // The others have their own room.
    dewi.check_in(new_first(&world).await, &[]).await;
    world.counts_every_byte().await;
}

/// Any goal that nobody said something about.
async fn new_first(world: &World) -> GoalId {
    let goals = world.rani.copy().await;
    let goal = goals.goals().find(|it| it.title == "Banyak 1");
    goal.unwrap().id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn two_people_change_one_goal(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let results = [counted("Satu"), counted("Dua"), counted("Tiga")];
    let goal = rani.begin_goal(rani.id, &results).await;
    let mut all = approvals::Everyone::new(&world).await;
    let renamed = |nth: usize, title: &str| KeyResult {
        title: title.to_owned(),
        ..results[nth].clone()
    };
    let write = |nth, title| writes_results(goal, &[renamed(nth, title)]);

    // Different things are both there.
    let answers = at_once(
        &world,
        (rani, names_goal(goal, "Nama baru")),
        (dewi, owned_by(goal, budi.id)),
    );
    assert_eq!(accepted(&answers.await), 2);
    let answers = at_once(&world, (rani, write(0, "A")), (dewi, write(1, "B")));
    assert_eq!(accepted(&answers.await), 2);
    all.now().await;
    let now = all.copy(rani).goal(goal).unwrap().clone();
    assert_eq!((&*now.title, now.owner), ("Nama baru", budi.id));
    let titles: Vec<_> = now.results.iter().map(|it| &*it.title).collect();
    assert_eq!(titles, ["A", "B", "Tiga"]);

    // Of the same thing the later one stays, whole.
    for is_title in [true, false] {
        let [first, second] = ["Satu", "Dua"].map(|title| {
            if is_title {
                names_goal(goal, title)
            } else {
                write(0, title)
            }
        });
        let answers = at_once(&world, (rani, first), (dewi, second)).await;
        let is_rani_last = answers[0].seq > answers[1].seq;
        all.now().await;
        let now = all.copy(budi).goal(goal).unwrap();
        let title = if is_title {
            &now.title
        } else {
            &now.results[0].title
        };
        assert_eq!(title, if is_rani_last { "Satu" } else { "Dua" });
    }

    // Whoever still changes what the other took out brings it back.
    let batch = dewi.act(takes_out(goal, &[results[1].id])).await;
    all.now().await;
    assert!(rani.act(write(1, "Tetap")).await > batch);
    all.now().await;
    assert_eq!(all.copy(dewi).goal(goal).unwrap().results[1].title, "Tetap");

    // Both add beyond five: there is room for one of them.
    rani.act(writes_results(goal, &[counted("Empat")])).await;
    let answers = at_once(
        &world,
        (rani, writes_results(goal, &[counted("Lima")])),
        (dewi, writes_results(goal, &[counted("Enam")])),
    )
    .await;
    assert_eq!(accepted(&answers), 1);
    assert!(answers.iter().any(|it| it.outcome == refused(FULL)));
    // And both take out until nothing is left.
    let held = rani.reads_goal(goal).await.results;
    assert_eq!(held.len(), 5);
    rani.act(takes_out(goal, &ids(&held[2..]))).await;
    let answers = at_once(
        &world,
        (rani, takes_out(goal, &ids(&held[..1]))),
        (dewi, takes_out(goal, &ids(&held[1..2]))),
    )
    .await;
    assert_eq!(accepted(&answers), 1);

    // Deleted while the other says something about it: either way it is gone.
    let said = check_in_id();
    let answers = at_once(
        &world,
        (rani, deletes_goal(goal)),
        (dewi, checks_in(said, goal, &[])),
    )
    .await;
    assert_eq!(answers[0].outcome, Outcome::Accepted);
    all.now().await;
    assert!(all.copy(budi).goal(goal).is_none() && all.copy(budi).check_in(said).is_none());
    // Two of the same number.
    let same = plan_goal(rani.id, &[counted("Hasil")]);
    let commands = (creates_goal(&same), creates_goal(&same));
    let answers = at_once(&world, (rani, commands.0), (dewi, commands.1)).await;
    assert_eq!(accepted(&answers), 1);
    all.now().await;
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_people_say_about_a_goal(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let results = [counted("Satu"), shared("Dua"), counted("Tiga")];
    let [number, share, gone] = [results[0].id, results[1].id, results[2].id];
    let goal = rani.begin_goal(rani.id, &results).await;
    let other = [counted("Lain")];
    rani.begin_goal(rani.id, &other).await;
    rani.act(takes_out(goal, &[gone])).await;
    let mut all = approvals::Everyone::new(&world).await;

    // What is no number, not there, or of another goal is left out.
    let values = [
        (gone, 1),
        (share, 2),
        (other[0].id, 3),
        (result_id(), 4),
        (number, 5),
    ];
    let first = dewi.check_in(goal, &values).await;
    let nothing = dewi.check_in(goal, &values[..2]).await;
    all.now().await;
    let copy = all.copy(rani);
    let said = copy.check_in(first).unwrap();
    let kept = ResultValue {
        result: number,
        value: 5,
    };
    assert_eq!((said.by, &*said.values), (dewi.id, &[kept][..]));
    assert_eq!(said.status, GoalStatus::AtRisk);
    assert_eq!(copy.check_in(nothing).unwrap().values, []);
    // What was not kept does not come back with the result.
    rani.act(writes_results(goal, &results[2..])).await;
    assert_eq!(dewi.copy().await.stands(goal, gone), None);

    // Said in the same moment: the higher ID counts, in whatever order.
    let [low, high] = [check_in_id(), check_in_id()];
    let both = batch(vec![
        checks_in(high, goal, &[(number, 20)]),
        checks_in(low, goal, &[(number, 10)]),
    ]);
    assert_eq!(rani.send(&both).await.outcome, Outcome::Accepted);
    all.now().await;
    let copy = all.copy(dewi);
    let [at, other] = [low, high].map(|it| copy.check_in(it).unwrap().at);
    assert_eq!(at, other);
    assert_eq!(copy.stands(goal, number), Some(20));
    // Taking one back puts the numbers back to what was said before, and the
    // time does not change when it comes again.
    for (command, stands) in [
        (unsays(high), Some(10)),
        (unsays(low), Some(5)),
        (says_again(high), Some(20)),
        (unsays(high), Some(5)),
        (says_again(low), Some(10)),
    ] {
        rani.act(command).await;
        all.now().await;
        assert_eq!(all.copy(dewi).stands(goal, number), stands);
    }
    assert_eq!(all.copy(dewi).check_in(low).unwrap().at, at);

    // One that waited in a queue is the latest when it arrives, and one whose
    // ID is lower too.
    let early = CheckInId::new(5).unwrap();
    dewi.act(checks_in(early, goal, &[(number, 30)])).await;
    assert_eq!(rani.copy().await.stands(goal, number), Some(30));

    // That of a deleted goal is out of reach until the goal is back.
    rani.act(deletes_goal(goal)).await;
    for command in [
        checks_in(check_in_id(), goal, &[]),
        unsays(low),
        says_again(high),
    ] {
        rani.refused(command, UNAVAILABLE).await;
    }
    rani.act(restores_goal(goal)).await;
    all.now().await;
    let copy = all.copy(dewi);
    assert!(copy.check_in(high).is_none() && copy.check_in(low).is_some());
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn it_comes_back_for_thirty_days(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let goal = rani.begin_goal(rani.id, &[counted("Hasil")]).await;
    let said = rani.check_in(goal, &[]).await;
    for (command, back, older) in [
        (
            unsays(said),
            says_again(said),
            "UPDATE check_ins SET deleted_at = now() - $2 * interval '1 hour'
                WHERE workspace_id = $1",
        ),
        (
            deletes_goal(goal),
            restores_goal(goal),
            "UPDATE goals SET deleted_at = now() - $2 * interval '1 hour'
                WHERE workspace_id = $1",
        ),
    ] {
        for (hours, is_there) in [(30 * 24 + 1, false), (30 * 24 - 1, true)] {
            rani.act(command.clone()).await;
            world.sql(older, hours).await;
            if is_there {
                rani.act(back.clone()).await;
            } else {
                rani.refused(back.clone(), UNAVAILABLE).await;
            }
        }
    }
    let copy = rani.copy().await;
    assert!(copy.goal(goal).is_some() && copy.check_in(said).is_some());
}
