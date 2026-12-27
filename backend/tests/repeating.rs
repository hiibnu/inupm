//! Tasks that come back. Section 39 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    Command, Day, FieldKind, FieldValue, Happened, NewDetails, Outcome, Repeat, StageKind,
    StepField, TaskId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

async fn today(world: &World) -> i32 {
    let today = "SELECT (now() AT TIME ZONE 'UTC' + utc_offset_minutes * interval '1 minute')::date
        - date '1970-01-01' + 0::bigint FROM workspaces ORDER BY id LIMIT 1";
    world.number(today).await.try_into().unwrap()
}

fn deletes(task: TaskId) -> Command {
    Command::DeleteTask { task }
}

fn restores(task: TaskId) -> Command {
    Command::RestoreTask { task }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_next_one_has_what_the_finished_one_had(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let today = today(&world).await;
    let field = new_field(gudang, FieldKind::Choice, "Ukuran", &["Besar", "Kecil"]);
    let (size, big, small) = (field.id, field.options[0].id, field.options[1].id);
    rani.act(Command::AddField(field)).await;
    let tag = rani.make_tag("Rutin", None).await;
    let gone = rani.make_tag("Lama", None).await;
    let whole = rani.plan(gudang, "Rutin").await;
    let task = rani.part(gudang, whole, "Hitung stok").await;
    let step = rani.step(task, "Rak A").await;
    let file = rani.task_file("daftar.pdf").await;
    rani.do_all(vec![
        repeats(task, Some(Repeat::Week)),
        is_due(task, Some(today - 1), Some(today)),
        tags(task, tag, true),
        tags(task, gone, true),
        helps(task, budi.id, true),
        fills(task, size, Some(FieldValue::Choice { option: big })),
        sets_step(step, StepField::Done { is_done: true }),
        Command::AddTaskFiles {
            task,
            files: vec![file],
        },
        Command::DeleteTag { tag: gone },
    ])
    .await;
    rani.comment(task, "Yang ini saja").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    dewi.finish(task).await;
    let next = dewi.next_of(task).await.unwrap();
    let [old, new] = [dewi.see(task).await, dewi.see(next).await];
    assert_eq!(
        (old.details.repeat, new.details.repeat),
        (None, Some(Repeat::Week))
    );
    assert_eq!((new.title.as_str(), new.owner), ("Hitung stok", rani.id));
    assert_eq!(new.dates.start.unwrap().get(), today + 6);
    assert_eq!(new.dates.due.unwrap().day.get(), today + 7);
    assert_eq!(new.number, old.number + 1);
    let details = &new.details;
    assert_eq!(
        (&details.tags, &details.helpers),
        (&vec![tag], &vec![budi.id])
    );
    assert_eq!(details.values, old.details.values);
    assert_eq!((details.steps.len(), details.steps[0].is_done), (1, false));
    assert_ne!(details.steps[0].id, step);
    assert_eq!(
        (details.files[0].file.id, details.files[0].by),
        (file, dewi.id)
    );
    assert_eq!((details.whole, details.comments), (Some(whole), 0));
    assert!(details.finished_at.is_none());
    let project = dewi.sees_project(gudang).await;
    assert_eq!(new.stage, project.stages[0].id);
    let after = inupm_protocol::KeyIn {
        project: gudang,
        number: old.number,
    };
    let after = Some(after);
    assert_eq!(world.history(next).await, [Happened::Repeated { after }]);
    let order: Vec<_> = dewi.copy().await.tasks().iter().map(|it| it.id).collect();
    let place = order.iter().position(|it| *it == task).unwrap();
    assert_eq!(order[place + 1], next);
    let last = dewi.act(repeats(next, Some(Repeat::Day))).await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(budi).await;

    // Once it is done it handed that on.
    dewi.refused(repeats(task, Some(Repeat::Day)), UNAVAILABLE)
        .await;
    dewi.act(repeats(task, None)).await;
    dewi.refused(repeats(next, Some(Repeat::Unknown)), UNSUPPORTED)
        .await;
    for wrong in [Repeat::Month { day: 32 }, Repeat::Weekdays { days: 0 }] {
        dewi.refused(repeats(next, Some(wrong)), INVALID).await;
    }

    // Whoever left is not made to work again, and an option that is gone stays
    // gone. Without a day it starts to have one.
    let task = budi.plan(gudang, "Sapu").await;
    dewi.do_all(vec![
        repeats(task, Some(Repeat::Day)),
        fills(task, size, Some(FieldValue::Choice { option: small })),
        Command::DeleteOption { option: small },
    ])
    .await;
    let update = "UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2";
    world.sql(update, budi.id).await;
    dewi.finish(task).await;
    let next = dewi.see(dewi.next_of(task).await.unwrap()).await;
    assert_eq!(next.owner, dewi.id);
    assert_eq!(next.details.values, []);
    assert_eq!(next.dates.due.unwrap().day.get(), today + 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_series_goes_on_in_one_place(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let done = stage(gudang, 4);
    let series = async |title: &str| {
        let task = rani.plan(gudang, title).await;
        rani.act(repeats(task, Some(Repeat::Day))).await;
        task
    };
    // Two finish it at once: one next task.
    let task = series("Berdua").await;
    let project = rani.sees_project(gudang).await;
    let done_now = project.stages.iter().find(|it| it.kind == StageKind::Done);
    assert_eq!(done_now.unwrap().id, done);
    let finish = || to_stage(task, done);
    let answers = at_once(&world, (rani, finish()), (dewi, finish())).await;
    assert_eq!(accepted(&answers), 2);
    let titled = "SELECT count(*) FROM tasks WHERE title = 'Berdua'";
    assert_eq!(world.number(titled).await, 2);

    // The batch arrives twice, and in it the task is opened again.
    let sent = batch(vec![repeats(task, None), finish()]);
    let answer = rani.send(&sent).await;
    assert_eq!(rani.send(&sent).await, answer);
    let task = series("Sekali").await;
    let sent = batch(vec![to_stage(task, done)]);
    let answer = rani.send(&sent).await;
    assert_eq!(rani.send(&sent).await, answer);
    let titled = "SELECT count(*) FROM tasks WHERE title = 'Sekali'";
    assert_eq!(world.number(titled).await, 2);
    let task = series("Bolak-balik").await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let both = batch(vec![to_stage(task, done), to_stage(task, stage(gudang, 0))]);
    let answer = rani.send(&both).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    copy.follow_to(&mut live, answer.seq).await;
    copy.must_match(dewi).await;
    assert_eq!(
        copy.tasks()
            .iter()
            .filter(|it| it.title == "Bolak-balik")
            .count(),
        1
    );
    assert_eq!(rani.see(task).await.details.repeat, Some(Repeat::Day));

    // To another status for finished work: nothing follows.
    rani.finish(task).await;
    let next = rani.next_of(task).await.unwrap();
    let other = new_stage(gudang, StageKind::Done, "Batal");
    let other_id = other.id;
    rani.act(Command::AddStage(other)).await;
    rani.act(to_stage(task, other_id)).await;
    assert_eq!(rani.next_of(task).await, Some(next));

    // Opened again: an untouched next one goes. When that comes back, it does
    // not repeat as well.
    rani.reopen(task).await;
    assert!(!rani.sees_task(next).await);
    assert_eq!(rani.see(task).await.details.repeat, Some(Repeat::Day));
    dewi.act(restores(next)).await;
    let [old, new] = [rani.see(task).await, rani.see(next).await];
    assert_eq!(
        (old.details.repeat, new.details.repeat),
        (None, Some(Repeat::Day))
    );
    assert_eq!(old.details.next, Some(next));
    // With another one after it, the restored one is only a task.
    rani.act(deletes(next)).await;
    assert_eq!(rani.next_of(task).await, None);
    rani.finish(task).await;
    assert_eq!(rani.next_of(task).await, None, "it repeats no more");
    let task = series("Dua kali").await;
    rani.finish(task).await;
    let first = rani.next_of(task).await.unwrap();
    rani.reopen(task).await;
    rani.finish(task).await;
    let second = rani.next_of(task).await.unwrap();
    assert_ne!(first, second);
    rani.act(restores(first)).await;
    assert_eq!(rani.see(first).await.details.repeat, None);
    assert_eq!(rani.next_of(task).await, Some(second));

    // Somebody has to do with it: it stays, and the series with it.
    let file = dewi.task_file("a.pdf").await;
    let umum = rani.channel("umum").await;
    for nth in 0..6 {
        let task = series(&format!("Tersentuh {nth}")).await;
        rani.finish(task).await;
        let next = rani.next_of(task).await.unwrap();
        let said = dewi.say(umum, "Soal itu").await;
        let touch = match nth {
            0 => sets(next, title("Lain")),
            1 => Command::AddComment(new_comment(next, "Aku mulai", &[])),
            2 => relates(next, second, Some(inupm_protocol::RelationKind::Related)),
            3 => links(said, Some(next)),
            4 => Command::AddTaskFiles {
                task: next,
                files: vec![file],
            },
            _ => moves(next, gudang, toko),
        };
        dewi.act(touch).await;
        rani.reopen(task).await;
        assert!(rani.sees_task(next).await, "{nth}");
        assert_eq!(rani.see(next).await.details.repeat, Some(Repeat::Day));
        assert_eq!(rani.see(task).await.details.repeat, None);
        // Elsewhere it is not said which one it is.
        let told = (nth < 5).then_some(next);
        assert_eq!(rani.next_of(task).await, told);
    }

    // Opened while someone writes on the next one.
    for is_first in [true, false] {
        let task = series("Balapan").await;
        rani.finish(task).await;
        let next = rani.next_of(task).await.unwrap();
        let opens = (rani, to_stage(task, stage(gudang, 0)));
        let says = Command::AddComment(new_comment(next, "Aku mulai", &[]));
        let says = (dewi, says);
        if is_first {
            let answers = at_once(&world, says, opens).await;
            assert_eq!(accepted(&answers), 2);
        } else {
            let answers = at_once(&world, opens, says).await;
            assert_eq!(answers[1].outcome, refused(UNAVAILABLE));
        }
        assert_eq!(dewi.sees_task(next).await, is_first);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn parts_and_statuses_come_along(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Tutup buku").await;
    let [one, two] = [
        rani.part(gudang, task, "Kas").await,
        rani.part(gudang, task, "Bank").await,
    ];
    rani.act(repeats(task, Some(Repeat::Month { day: 31 })))
        .await;
    rani.finish(one).await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    // By a status that goes, whose tasks land in one for finished work.
    let middle = stage(gudang, 1);
    rani.act(to_stage(task, middle)).await;
    let last = dewi
        .act(Command::DeleteStage {
            stage: middle,
            into: stage(gudang, 4),
        })
        .await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(dewi).await;
    let next = dewi.next_of(task).await.unwrap();
    let parts = |copy: &Copy| -> Vec<_> {
        let tasks = copy.tasks().into_iter();
        let parts = tasks.filter(|it| it.details.whole == Some(next));
        parts
            .map(|it| (it.id, it.title.clone(), it.stage))
            .collect()
    };
    let made = parts(&copy);
    let names: Vec<_> = made.iter().map(|it| it.1.as_str()).collect();
    assert_eq!(names, ["Bank", "Kas"], "in their order");
    assert!(made.iter().all(|it| it.2 == stage(gudang, 0)));
    let key = |number| inupm_protocol::KeyIn {
        project: gudang,
        number,
    };
    let of = Some(key(copy.task(one).unwrap().number));
    assert_eq!(world.history(made[1].0).await, [Happened::Copied { of }]);
    assert!(copy.task(two).is_some());

    // The status comes back, and with it the task is open again.
    let last = dewi.act(Command::RestoreStage { stage: middle }).await;
    copy.follow_to(&mut live, last).await;
    copy.must_match(dewi).await;
    assert_eq!(copy.task(task).unwrap().stage, middle);
    assert!(copy.task(next).is_none() && parts(&copy).is_empty());
    let repeat = copy.task(task).unwrap().details.repeat;
    assert_eq!(repeat, Some(Repeat::Month { day: 31 }));

    // A part that someone worked on keeps the rest.
    rani.finish(task).await;
    let next = rani.next_of(task).await.unwrap();
    let tasks = rani.copy().await;
    let part = tasks
        .tasks()
        .into_iter()
        .find(|it| it.details.whole == Some(next));
    dewi.comment(part.unwrap().id, "Mulai").await;
    rani.reopen(task).await;
    assert!(rani.sees_task(next).await);

    // The first status goes while the task lands in one for finished work: the
    // next one gets one that stays.
    let first = stage(gudang, 0);
    let spare = new_stage(gudang, StageKind::NotStarted, "Baru");
    let spare_id = spare.id;
    rani.act(Command::AddStage(spare)).await;
    let task = rani.plan(gudang, "Awal").await;
    rani.act(repeats(task, Some(Repeat::Day))).await;
    let into = stage(gudang, 4);
    rani.act(Command::DeleteStage { stage: first, into }).await;
    let next = rani.see(rani.next_of(task).await.unwrap()).await;
    assert_eq!(next.stage, spare_id);
}

/// A task that is made with a repeat, in Pribadi and at the end of the numbers.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_private_series_stays_private(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let details = NewDetails {
        repeat: Some(Repeat::WorkDay),
        ..NewDetails::default()
    };
    let new = with(own, "rahasia", rani.id, details);
    let task = new.id;
    rani.act(Command::CreateTask(new.clone())).await;
    rani.act(is_due(task, None, Some(Day::LAST.get()))).await;
    rani.finish(task).await;
    let next = rani.see(rani.next_of(task).await.unwrap()).await;
    assert_eq!(
        next.dates.due.unwrap().day.get(),
        Day::LAST.get(),
        "no later day"
    );
    let umum = rani.channel("umum").await;
    let last = rani.say_seq(umum).await;
    copy.follow_to(&mut live, last).await;
    assert!(!live.heard.contains("rahasia"));
    for id in [task, next.id] {
        dewi.refused(repeats(id, None), UNAVAILABLE).await;
        assert!(!live.heard.contains(&id.get().to_string()));
    }
    // One that is made as finished has nothing to hand on.
    let mut done = new;
    done.id = task_id();
    let stages = rani.sees_project(own).await.stages;
    let is_done = stages.iter().find(|it| it.kind == StageKind::Done);
    done.stage = is_done.unwrap().id;
    let id = done.id;
    rani.act(Command::CreateTask(done)).await;
    assert_eq!(rani.see(id).await.details.repeat, None);
}
