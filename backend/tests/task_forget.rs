//! What was deleted long ago goes for good, and whoever holds something that
//! named it hears of it. Section 45 of the contract.
#![cfg(debug_assertions)]

mod common;

use std::time::Duration;

use common::{work::*, *};
use inupm_protocol::{Command, FieldKind, FieldValue, Load, RelationKind, Repeat, TaskId};
use inupm_server::MIGRATOR;
use sqlx::PgPool;
use tokio::time::{sleep, timeout};

const OLD: &str =
    "SELECT (SELECT count(*) FROM tasks WHERE deleted_at < now() - interval '30 days')
    + (SELECT count(*) FROM comments WHERE deleted_at < now() - interval '30 days')
    + (SELECT count(*) FROM task_steps WHERE deleted_at < now() - interval '30 days')
    + (SELECT count(*) FROM fields WHERE deleted_at < now() - interval '30 days')
    + (SELECT count(*) FROM templates WHERE deleted_at < now() - interval '30 days')
    + (SELECT count(*) FROM task_files WHERE removed_at < now() - interval '30 days')";

async fn none_left(world: &World, count: &'static str) {
    let all = async {
        while world.number(count).await > 0 {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(PATIENCE, all).await.unwrap();
}

async fn cleaned(world: &World) {
    none_left(world, OLD).await;
}

async fn make_old(world: &World) {
    for table in [
        "UPDATE tasks SET deleted_at = deleted_at - interval '31 days'",
        "UPDATE comments SET deleted_at = deleted_at - interval '31 days'",
        "UPDATE task_steps SET deleted_at = deleted_at - interval '31 days'",
        "UPDATE fields SET deleted_at = deleted_at - interval '31 days'",
        "UPDATE templates SET deleted_at = deleted_at - interval '31 days'",
        "UPDATE task_files SET removed_at = removed_at - interval '31 days'",
    ] {
        sqlx::query(table).execute(&world.pool).await.unwrap();
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everything_that_named_it_lets_go(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let gone = rani.plan(gudang, "Lama").await;
    let part = rani.part(gudang, gone, "Bagian").await;
    let near = rani.plan(gudang, "Dekat").await;
    let kept = rani.plan(gudang, "Tetap").await;
    let said = dewi.say(umum, "Soal itu").await;
    let card = shares(umum, gone);
    let shown = card.id;
    let file = rani.task_file("a.pdf").await;
    let extra = rani.task_file("b.pdf").await;
    let field = new_field(gudang, FieldKind::Text, "Merek", &[]);
    let (field, add) = (field.id, Command::AddField(field));
    let step = rani.step(kept, "Lama").await;
    let first = rani.comment(kept, "Pertama").await;
    let mut answer = new_comment(kept, "Jawaban", &[]);
    answer.answers = Some(first);
    let answer_id = answer.id;
    let template = new_template(gudang, "Lama", vec![plan_of("", rani.id)]);
    let template_id = template.id;
    let value = FieldValue::Text {
        value: "Paus".to_owned(),
    };
    rani.do_all(vec![
        relates(gone, near, Some(RelationKind::Related)),
        links(said, Some(gone)),
        Command::SendMessage(card),
        Command::AddTaskFiles {
            task: gone,
            files: vec![file],
        },
        Command::AddTaskFiles {
            task: kept,
            files: vec![extra],
        },
        add,
        fills(kept, field, Some(value)),
        Command::AddComment(answer),
        Command::SaveTemplate(template),
        repeats(near, Some(Repeat::Day)),
    ])
    .await;
    rani.comment(gone, "Ikut hilang").await;
    rani.finish(near).await;
    let next = rani.next_of(near).await.unwrap();
    // The part stays when what it is a part of goes.
    rani.do_all(vec![
        Command::DeleteTask { task: gone },
        Command::DeleteTask { task: next },
        Command::DeleteStep { step },
        Command::DeleteComment { comment: first },
        Command::RemoveTaskFile {
            task: kept,
            file: extra,
        },
        Command::DeleteField { field },
        Command::DeleteTemplate {
            template: template_id,
        },
    ])
    .await;
    make_old(&world).await;
    rani.refused(Command::RestoreTask { task: gone }, UNAVAILABLE)
        .await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let load = Load::Comments {
        task: kept,
        before: None,
    };
    copy.load(&mut live, load).await;
    assert_eq!(copy.comment(answer_id).unwrap().answers, Some(first));
    assert!(copy.message(shown).unwrap().task.is_some());
    drop(live);

    world.restart().await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    // Whoever is connected hears of it without anything else happening.
    let mut live = dewi.follow(&copy).await;
    cleaned(&world).await;
    let last = rani.snapshot().await.seq;
    assert!(last > copy.cursor);
    copy.follow_to(&mut live, last).await;
    copy.must_match(dewi).await;
    assert_eq!(copy.comment(answer_id).unwrap().answers, None);
    let card = copy.message(shown).unwrap();
    assert!(card.task.is_none() && card.shares_task);
    assert!(copy.message(said).unwrap().task.is_none());
    assert_eq!(copy.task(part).unwrap().details.whole, None);
    assert_eq!(copy.task(near).unwrap().details.relations, []);
    let left = "SELECT (SELECT count(*) FROM task_values) + (SELECT count(*) FROM task_relations)
        + (SELECT count(*) FROM follow_ups) + (SELECT count(*) FROM task_files)
        + (SELECT count(*) FROM messages WHERE shared_title IS NOT NULL)";
    assert_eq!(world.number(left).await, 0);
    let numbers = "SELECT last_number::bigint FROM projects WHERE name = 'Gudang'";
    assert_eq!(
        world.number(numbers).await,
        5,
        "a number is never given again"
    );
    // Everything goes on: the next key, the message, and the words of others.
    rani.refused(links(shown, None), UNAVAILABLE).await;
    rani.act(links(said, Some(kept))).await;
    rani.act(joins(part, Some(kept))).await;
    let again = rani.plan(gudang, "Baru").await;
    assert_eq!(rani.see(again).await.number, 6);

    // The bytes go a day after nothing held them any more.
    let held = "SELECT count(*) FROM files WHERE unused_at IS NULL";
    none_left(&world, held).await;
    world
        .run("UPDATE files SET unused_at = unused_at - interval '2 days'")
        .await;
    world
        .run("UPDATE blobs SET made_at = made_at - interval '2 days'")
        .await;
    world.restart().await;
    none_left(&world, "SELECT count(*) FROM blobs").await;
    assert_eq!(world.objects().len(), 0);
}

/// Restored in the moment it is removed.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_comes_back_first_stays(pool: PgPool) {
    let mut world = World::new(pool).await;
    let rani = world.rani.clone();
    let gudang = rani.project("Gudang").await;
    let mut tasks = Vec::<TaskId>::new();
    for name in ["Satu", "Dua"] {
        let task = rani.plan(gudang, name).await;
        rani.comment(task, name).await;
        rani.act(Command::DeleteTask { task }).await;
        tasks.push(task);
    }
    make_old(&world).await;
    let mut held = world.hold().await;
    world.restart().await;
    world.wait_for_blocked(1).await;
    let restore = "UPDATE tasks SET deleted_at = NULL WHERE id = $1";
    let query = sqlx::query(restore).bind(i64::from(tasks[0]));
    query.execute(&mut *held).await.unwrap();
    held.commit().await.unwrap();
    cleaned(&world).await;
    let rani = &world.rani;
    assert_eq!(rani.comments(tasks[0]).await.len(), 1);
    assert!(!rani.sees_task(tasks[1]).await);
    let restore = Command::RestoreTask { task: tasks[1] };
    rani.refused(restore, UNAVAILABLE).await;
}
