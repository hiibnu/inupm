//! Reading what happened to tasks. Section 40 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    ChannelField, Command, Happened, KeyIn, Load, NewDetails, Origin, Page, RelationKind, TaskId,
    limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

async fn read(person: &Person, task: TaskId) -> Page {
    person.look_up(Load::History { task, before: None }).await
}

async fn told(person: &Person, task: TaskId) -> Vec<Happened> {
    let page = read(person, task).await;
    assert_eq!(page.count.unwrap() as usize, page.changes.len());
    page.changes.into_iter().map(|it| it.what).collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everyone_reads_what_they_may_know(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    world.make_guest(budi).await;
    let other = rani.plan(toko, "Kasir").await;
    let number = rani.see(other).await.number;
    let there = |number| {
        Some(KeyIn {
            project: toko,
            number,
        })
    };
    let details = NewDetails {
        origin: Some(Origin::Task { task: other }),
        ..NewDetails::default()
    };
    let new = with(gudang, "Rak", rani.id, details);
    let task = new.id;
    rani.act(Command::CreateTask(new)).await;
    assert!(read(budi, task).await.count.is_none());
    rani.act(sets_channel(
        umum,
        ChannelField::Project {
            value: Some(gudang),
        },
    ))
    .await;
    dewi.act(relates(task, other, Some(RelationKind::Related)))
        .await;
    // A relation to what Budi does not see is no line, and not counted.
    let all = told(dewi, task).await;
    assert_eq!(all.len(), 2);
    assert!(matches!(all[0], Happened::Relation { .. }));
    assert_eq!(all[1], Happened::Copied { of: there(number) });
    assert_eq!(told(budi, task).await, [Happened::Copied { of: None }]);
    // Now it goes to where he sees it, but its key was elsewhere.
    rani.act(moves(other, toko, gudang)).await;
    assert_eq!(told(budi, task).await.len(), 1);
    // The task itself went somewhere and came back.
    world.let_time_pass().await;
    rani.act(moves(task, gudang, toko)).await;
    assert_eq!(read(budi, task).await.changes, []);
    assert!(read(budi, task).await.count.is_none());
    rani.act(moves(task, toko, gudang)).await;
    world.let_time_pass().await;
    let moved: Vec<_> = told(budi, task).await;
    let keys = moved.iter().filter_map(|it| match it {
        Happened::Project { from, to } => Some([*from, *to]),
        _ => None,
    });
    for key in keys.flatten().flatten() {
        assert_eq!(key.project, gudang);
    }

    // What was private stays so after it came out. That it came from
    // somewhere is said.
    let hidden = rani.plan(own, "rahasia satu").await;
    rani.act(sets(hidden, title("rahasia dua"))).await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let load = Load::History {
        task: hidden,
        before: None,
    };
    assert_eq!(copy.load(&mut live, load.clone()).await.changes, []);
    rani.act(sets(hidden, title("Terbuka"))).await;
    rani.act(moves(hidden, own, gudang)).await;
    let page = copy.load(&mut live, load).await;
    assert_eq!((page.changes.len(), page.count), (1, Some(1)));
    let what = &page.changes[0].what;
    assert!(
        matches!(
            what,
            Happened::Project {
                from: None,
                to: Some(_)
            }
        ),
        "{what:?}"
    );
    assert!(!live.heard.contains("rahasia"));
    // What only the server needs is never sent.
    assert!(!live.heard.contains("\"was\":\""));
    let latest = Load::LatestChanges { project: gudang };
    let page = copy.load(&mut live, latest).await;
    assert!(!live.heard.contains("rahasia"));
    assert!(page.changes.iter().any(|it| it.task == hidden));
    assert!(told(rani, hidden).await.len() >= 3);
    let foreign = read(&world.sari, task).await;
    assert!(foreign.changes.is_empty() && foreign.count.is_none());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn history_comes_page_by_page(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Kata 0").await;
    let many = r"INSERT INTO task_changes
            (workspace_id, task_id, number, changed_by, changed_at, what)
        SELECT workspace_id, id, n, owner_id, now() - (200 - n) * interval '10 minutes',
            jsonb_build_object('what', 'description', 'had_some', true, 'has_some', true)
        FROM tasks, generate_series(2, 120) AS n WHERE id = $1";
    let query = sqlx::query(many).bind(i64::from(task));
    query.execute(&world.pool).await.unwrap();
    world
        .sql(
            "UPDATE tasks SET last_change = 120 WHERE workspace_id = $1 AND id = $2",
            task,
        )
        .await;
    let first = read(dewi, task).await;
    assert_eq!(
        (first.changes.len(), first.count),
        (limits::HISTORY_PAGE, Some(120))
    );
    assert_eq!(first.changes[0].number, 120);
    // The last one is joined between two pages: the next page goes on where the
    // first one ended.
    rani.act(sets(task, title("Kata 1"))).await;
    rani.act(sets(task, title("Kata 2"))).await;
    let mut seen: Vec<_> = first.changes.iter().map(|it| it.number).collect();
    while seen.last() != Some(&1) {
        let before = seen.last().copied();
        let page = dewi.look_up(Load::History { task, before }).await;
        assert!(page.count.is_none() && !page.changes.is_empty());
        seen.extend(page.changes.iter().map(|it| it.number));
    }
    assert_eq!(seen, (1..=120).rev().collect::<Vec<_>>());
    let again = read(dewi, task).await;
    assert_eq!(again.changes[0].number, 122, "one entry for both");
    assert_eq!(again.count, Some(121));

    // The latest of all tasks that are there.
    let other = rani.plan(gudang, "Lain").await;
    let gone = rani.plan(gudang, "Hilang").await;
    rani.act(Command::DeleteTask { task: gone }).await;
    let page = dewi.look_up(Load::LatestChanges { project: gudang }).await;
    assert_eq!(page.changes.len(), limits::LATEST_CHANGES);
    assert_eq!(page.changes[0].task, other);
    assert_eq!((page.changes[1].task, page.changes[1].number), (task, 122));
    assert!(page.changes.iter().all(|it| it.task != gone));
    assert!(page.changes.is_sorted_by(|a, b| a.at >= b.at));
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    rani.plan(own, "rahasia").await;
    let page = dewi.look_up(Load::LatestChanges { project: own }).await;
    assert_eq!(page.changes, []);
}
