//! What it costs with many tasks. Section 43 of the contract. Run by hand:
//! `cargo test --test task_load -- --ignored --nocapture`.
#![cfg(debug_assertions)]

mod common;

use std::time::Instant;

use common::{work::*, *};
use inupm_protocol::{Command, CommentSearch, FoundComments, Load, Repeat, TaskId, search};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

async fn fill(world: &World) {
    let statements = [
        "CREATE TEMP TABLE place AS SELECT p.workspace_id, p.id AS project, m.id AS rani,
                (SELECT min(id) FROM stages s WHERE s.workspace_id = p.workspace_id
                    AND s.project_id = p.id AND s.kind = 'not_started') AS stage,
                (SELECT array_agg(id) FROM members o WHERE o.workspace_id = p.workspace_id) AS people
            FROM projects p JOIN members m
                ON m.workspace_id = p.workspace_id AND m.name = 'Rani'
            WHERE p.name = 'Gudang'",
        "INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
                owner_id, rank, created_by, created_at, due_on, last_comment, last_change)
            SELECT workspace_id, 100000 + n, project, 1000 + n, 'Periksa rak nomor ' || n,
                repeat('Isi rak dihitung ulang. ', 4), stage, people[1 + n % 3], n * 1000000::bigint, rani,
                now(), current_date + n % 90, 6, 12
            FROM place, generate_series(1, 5000) AS n",
        "UPDATE projects SET last_number = 6000 WHERE id = (SELECT project FROM place)",
        "INSERT INTO task_steps (workspace_id, id, task_id, text, rank)
            SELECT workspace_id, n * 10 + s, 100000 + n, 'Langkah ' || s, s * 1000
            FROM place, generate_series(1, 5000) AS n, generate_series(1, 3) AS s",
        "INSERT INTO tags (workspace_id, id, name, color)
            SELECT workspace_id, 500 + n, 'tag ' || n, 1 FROM place, generate_series(0, 19) AS n",
        "INSERT INTO task_tags (workspace_id, task_id, tag_id, rank)
            SELECT workspace_id, 100000 + n, 500 + (n + s * 7) % 20, s * 1000
            FROM place, generate_series(1, 5000) AS n, generate_series(1, 2) AS s",
        "INSERT INTO task_helpers (workspace_id, task_id, member_id)
            SELECT workspace_id, 100000 + n, people[1 + (n + 1) % 3]
            FROM place, generate_series(1, 5000) AS n",
        "INSERT INTO comments (workspace_id, id, task_id, position, author_id, sent_at, body)
            SELECT workspace_id, n * 10 + s, 100000 + n, s, people[1 + (n + s) % 3],
                now() - (n * 6 + s) * interval '1 minute',
                'Rak ' || n || ' sudah dihitung, sisanya ' || md5((n * s)::text)
                    || CASE WHEN n % 1000 = 7 THEN ' zamrud' ELSE '' END
            FROM place, generate_series(1, 5000) AS n, generate_series(1, 6) AS s",
        "INSERT INTO task_changes (workspace_id, task_id, number, changed_by, changed_at, what)
            SELECT workspace_id, 100000 + n, s, people[1 + (n + s) % 3],
                now() - (n * 12 - s) * interval '1 minute',
                jsonb_build_object('what', 'title', 'from', 'Rak ' || s, 'to', 'Rak ' || s + 1)
            FROM place, generate_series(1, 5000) AS n, generate_series(1, 12) AS s",
        "ANALYZE",
    ];
    // One connection, because of the table that only it knows.
    let mut conn = world.pool.acquire().await.unwrap();
    for statement in statements {
        let done = sqlx::query(statement).execute(&mut *conn).await;
        done.unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
}

/// Bytes of this process, server included.
fn memory() -> u64 {
    let id = std::process::id().to_string();
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &id])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.trim().parse::<u64>().unwrap() / 1024
}

fn middle(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    let last = times.len() - 1;
    format!("{:.1} ms, worst {:.1} ms", times[last / 2], times[last])
}

#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "only measures"]
async fn how_much_five_thousand_tasks_cost(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let empty = memory();
    fill(&world).await;
    let path = format!("/v1/workspaces/{}/snapshot", rani.workspace);
    let mut times = Vec::new();
    let mut size = 0;
    for _ in 0..7 {
        let began = Instant::now();
        let (status, body) = rani.get(&path).await;
        times.push(began.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(status, 200);
        size = body.len();
    }
    println!("snapshot: {size} bytes, {}", middle(times));
    println!("memory: {empty} MB before, {} MB after", memory());

    let task = TaskId::new(102_500).unwrap();
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let mut times = Vec::new();
    for nth in 0..40 {
        let began = Instant::now();
        let last = rani.act(sets(task, title(&format!("Judul {nth}")))).await;
        copy.follow_to(&mut live, last).await;
        times.push(began.elapsed().as_secs_f64() * 1000.0);
    }
    println!("one change, sent and heard: {}", middle(times));
    let mut times = Vec::new();
    for nth in 0..40 {
        let began = Instant::now();
        let new = new_comment(task, &format!("Kata {nth}"), &[]);
        let last = rani.act(Command::AddComment(new)).await;
        copy.follow_to(&mut live, last).await;
        times.push(began.elapsed().as_secs_f64() * 1000.0);
    }
    println!("one comment, sent and heard: {}", middle(times));
    let mut times = Vec::new();
    for nth in 1..=20 {
        let task = TaskId::new(102_600 + nth).unwrap();
        rani.act(repeats(task, Some(Repeat::Week))).await;
        let began = Instant::now();
        let last = rani.act(to_stage(task, stage(gudang, 4))).await;
        times.push(began.elapsed().as_secs_f64() * 1000.0);
        copy.follow_to(&mut live, last).await;
    }
    println!("a task that repeats is finished: {}", middle(times));

    let loads = [
        ("comments", Load::Comments { task, before: None }),
        ("history", Load::History { task, before: None }),
        ("latest", Load::LatestChanges { project: gudang }),
        ("talk", Load::Talk { task, before: None }),
    ];
    for (name, load) in loads {
        let mut times = Vec::new();
        for _ in 0..12 {
            let began = Instant::now();
            copy.load(&mut live, load.clone()).await;
            times.push(began.elapsed().as_secs_f64() * 1000.0);
        }
        println!("load {name}: {}", middle(times));
    }
    let path = search::search_comments(rani.workspace);
    for words in ["rak", "zamrud", "rak zamrud", "tidakada"] {
        let wanted = CommentSearch {
            words: words.to_owned(),
            ..CommentSearch::default()
        };
        let mut times = Vec::new();
        let mut count = 0;
        for _ in 0..5 {
            let began = Instant::now();
            let found: FoundComments = rani.ask_json(&path, &wanted).await.unwrap();
            times.push(began.elapsed().as_secs_f64() * 1000.0);
            count = found.count;
        }
        println!("search '{words}': {count} found, {}", middle(times));
    }
}
