//! What hangs on a task, and what is written down about it. Sections 35 to 37
//! and 40 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    Command, Dates, Day, Due, FieldKind, FieldValue, Happened, KeyIn, MemberId, MinuteOfDay,
    NewDetails, NewStep, Outcome, Priority, Relation, RelationIs, RelationKind, StepField, StepId,
    TaskField, TaskId, ValueIn, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn due(day: i32, minute: Option<u16>) -> Due {
    Due {
        day: Day::try_from(day).unwrap(),
        minute: minute.map(|it| MinuteOfDay::try_from(it).unwrap()),
    }
}

async fn steps_of(person: &Person, task: TaskId) -> Vec<StepId> {
    let steps = person.see(task).await.details.steps;
    steps.into_iter().map(|it| it.id).collect()
}

/// Makes something wrong, given someone of another company.
type Spoil = fn(&mut NewDetails, MemberId);

fn last(history: &[Happened]) -> &Happened {
    history.last().unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_new_task_has_everything_from_the_start(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let field = new_field(gudang, FieldKind::Text, "Merek", &[]);
    let (merek, command) = (field.id, Command::AddField(field));
    rani.act(command).await;
    let rak = rani.make_tag("Rak", None).await;
    let whole = rani.plan(gudang, "Buka gudang").await;
    let value = ValueIn {
        field: merek,
        value: FieldValue::Text {
            value: " Ikan  Paus ".to_owned(),
        },
    };
    let steps = vec![
        NewStep {
            owner: Some(budi.id),
            due: Some(due(20_800, Some(600))),
            ..new_step("  Ukur  ruang ")
        },
        new_step("Pesan"),
    ];
    let details = NewDetails {
        whole: Some(whole),
        helpers: vec![budi.id, rani.id, budi.id],
        tags: vec![rak, rak],
        steps: steps.clone(),
        values: vec![value],
        ..NewDetails::default()
    };
    let new = with(gudang, "Pesan rak", dewi.id, details);
    let sent = batch(vec![Command::CreateTask(new.clone())]);
    let answer = rani.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(rani.send(&sent).await, answer);
    let seen = dewi.see(new.id).await;
    let found = &seen.details;
    assert_eq!(found.whole, Some(whole));
    assert_eq!(found.helpers, [budi.id, rani.id]);
    assert_eq!(found.tags, [rak]);
    let texts: Vec<_> = found.steps.iter().map(|it| it.text.as_str()).collect();
    assert_eq!(texts, ["Ukur ruang", "Pesan"]);
    assert_eq!(found.steps[0].due, steps[0].due);
    assert_eq!(found.steps[0].owner, Some(budi.id));
    let FieldValue::Text { value } = &found.values[0].value else {
        panic!("no text");
    };
    assert_eq!(value, "Ikan Paus");
    assert_eq!(world.history(new.id).await, [Happened::Created]);
    let key = KeyIn {
        project: gudang,
        number: seen.number,
    };
    let part = Happened::PartAdded { part: Some(key) };
    assert_eq!(world.history(whole).await, [Happened::Created, part]);

    // One wrong thing, and nothing of it is there.
    let wrong: [(Spoil, _); 9] = [
        (
            |it, _| it.helpers.push(MemberId::new(9_999).unwrap()),
            UNAVAILABLE,
        ),
        (|it, sari| it.steps[0].owner = Some(sari), UNAVAILABLE),
        (|it, _| it.steps[0].text = " ".to_owned(), INVALID),
        (|it, _| it.steps.push(it.steps[1].clone()), INVALID),
        (|it, _| it.tags.push(tag_id()), UNAVAILABLE),
        (|it, _| it.values.push(it.values[0].clone()), INVALID),
        (|it, _| it.values[0].value = FieldValue::Checked, INVALID),
        (|it, _| it.whole = Some(task_id()), UNAVAILABLE),
        (
            |it, _| {
                let more = (0..limits::STEPS).map(|_| new_step("Lagi"));
                it.steps.extend(more);
            },
            FULL,
        ),
    ];
    for (nth, (change, reason)) in wrong.into_iter().enumerate() {
        let mut new = new.clone();
        new.id = task_id();
        for step in &mut new.details.steps {
            step.id = step_id();
        }
        change(&mut new.details, world.sari.id);
        let id = new.id;
        let answer = rani.try_to(Command::CreateTask(new)).await;
        assert_eq!(answer, refused(reason), "{nth}");
        assert!(!rani.sees_task(id).await);
    }
    // An ID of a step that is used on another task.
    let mut twice = new.clone();
    twice.id = task_id();
    rani.refused(Command::CreateTask(twice), UNAVAILABLE).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn several_tasks_are_all_or_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let mut tasks = Vec::new();
    for nth in 0..4 {
        let mut new = new_task(gudang, &format!("Tugas {nth}"), dewi.id);
        new.after = tasks.last().map(|it: &inupm_protocol::NewTask| it.id);
        new.details.whole = tasks.first().map(|it: &inupm_protocol::NewTask| it.id);
        tasks.push(new);
    }
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let create = Command::CreateTasks {
        tasks: tasks.clone(),
    };
    let seq = rani.act(create).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    let seen: Vec<_> = copy.tasks().iter().map(|it| (it.id, it.number)).collect();
    let known: Vec<_> = tasks.iter().map(|it| it.id).zip(1..).collect();
    assert_eq!(seen, known);

    for it in &mut tasks {
        it.id = task_id();
        it.after = None;
        it.details.whole = None;
    }
    tasks[3].title = String::new();
    rani.refused(Command::CreateTasks { tasks }, INVALID).await;
    rani.refused(Command::CreateTasks { tasks: vec![] }, INVALID)
        .await;
    let many = (0..=limits::TASKS_AT_ONCE).map(|_| new_task(gudang, "x", rani.id));
    let tasks = many.collect();
    rani.refused(Command::CreateTasks { tasks }, INVALID).await;
    assert_eq!(rani.copy().await.tasks().len(), 4);
    let next = rani.plan(gudang, "Berikutnya").await;
    assert_eq!(rani.see(next).await.number, 5, "no number is lost");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn steps_change_one_by_one(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let [c, b, a] = [
        rani.step(task, "C").await,
        rani.step(task, "B").await,
        rani.step(task, "A").await,
    ];
    let place = |step, after| Command::PlaceStep { step, after };
    rani.act(place(a, Some(c))).await;
    dewi.act(place(a, Some(c))).await;
    assert_eq!(steps_of(dewi, task).await, [b, c, a]);
    // A neighbour that is deleted still has its place.
    dewi.act(Command::DeleteStep { step: c }).await;
    let new = new_step("D");
    let d = new.id;
    rani.act(adds_step(task, new.clone(), Some(c))).await;
    dewi.act(Command::RestoreStep { step: c }).await;
    dewi.act(Command::RestoreStep { step: c }).await;
    assert_eq!(steps_of(dewi, task).await, [b, c, d, a]);
    rani.refused(adds_step(task, new.clone(), None), UNAVAILABLE)
        .await;
    rani.refused(place(a, Some(a)), INVALID).await;
    rani.refused(place(a, Some(step_id())), UNAVAILABLE).await;
    let other = rani.plan(gudang, "Lain").await;
    let elsewhere = rani.step(other, "Lain").await;
    rani.refused(place(a, Some(elsewhere)), UNAVAILABLE).await;

    let done = |is_done| sets_step(a, StepField::Done { is_done });
    rani.act(done(true)).await;
    // The second tick changes nothing.
    let before = world.history(task).await;
    dewi.act(done(true)).await;
    assert_eq!(world.history(task).await, before);
    let owner = |value| StepField::Owner { value };
    dewi.act(sets_step(b, owner(Some(budi.id)))).await;
    dewi.refused(sets_step(b, owner(Some(world.sari.id))), UNAVAILABLE)
        .await;
    let day = Some(due(20_801, None));
    dewi.act(sets_step(b, StepField::Due { value: day })).await;
    let text = |it: &str| StepField::Text {
        value: it.to_owned(),
    };
    dewi.act(sets_step(b, text(" Bayar "))).await;
    dewi.refused(sets_step(b, text("")), INVALID).await;
    dewi.refused(sets_step(b, StepField::Unknown), UNSUPPORTED)
        .await;
    // Undo after someone else wrote something newer.
    let undo = Command::ChangeStep {
        step: b,
        to: text("B"),
        only_if: Some(text("Bukan ini")),
    };
    let seq = rani.act(undo).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;
    let steps = &copy.task(task).unwrap().details.steps;
    let step = &steps[0];
    let seen = (step.text.as_str(), step.owner, step.due);
    assert_eq!(seen, ("Bayar", Some(budi.id), day));
    assert!(steps[3].is_done);

    world
        .run("UPDATE task_steps SET deleted_at = now() - interval '31 days' WHERE text = 'C'")
        .await;
    rani.refused(Command::RestoreStep { step: c }, UNAVAILABLE)
        .await;
    rani.act(Command::DeleteTask { task }).await;
    for command in [
        done(false),
        place(a, None),
        Command::DeleteStep { step: a },
        Command::RestoreStep { step: c },
        adds_step(task, new_step("x"), None),
        helps(task, budi.id, true),
        tags(task, tag_id(), true),
    ] {
        rani.refused(command, UNAVAILABLE).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn helpers_come_and_go(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    dewi.act(helps(task, budi.id, true)).await;
    dewi.act(helps(task, dewi.id, true)).await;
    dewi.act(helps(task, dewi.id, true)).await;
    let helpers = async || rani.see(task).await.details.helpers;
    assert_eq!(helpers().await, [budi.id, dewi.id]);
    let from_to = |from: &[MemberId], to: &[MemberId]| Happened::Helpers {
        from: from.to_vec(),
        to: to.to_vec(),
    };
    let known = from_to(&[], &[budi.id, dewi.id]);
    assert_eq!(world.history(task).await[1..], [known]);
    // Whoever owns it stays among them, and counts again afterwards.
    rani.act(sets(task, TaskField::Owner { value: dewi.id }))
        .await;
    let count = world.history(task).await.len();
    rani.act(helps(task, dewi.id, false)).await;
    rani.act(helps(task, dewi.id, false)).await;
    assert_eq!(world.history(task).await.len(), count);
    assert_eq!(helpers().await, [budi.id]);
    rani.refused(helps(task, world.sari.id, true), UNAVAILABLE)
        .await;
    world
        .sql(
            "UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2",
            budi.id,
        )
        .await;
    rani.refused(helps(task, budi.id, true), UNAVAILABLE).await;
    rani.act(helps(task, budi.id, false)).await;
    assert_eq!(helpers().await.len(), 0);
    let pribadi = rani.project("Pribadi").await;
    let own = rani.plan(pribadi, "Milikku").await;
    rani.refused(helps(own, dewi.id, true), UNAVAILABLE).await;
    rani.act(helps(own, rani.id, true)).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn second_thoughts_leave_one_entry_or_none(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Satu").await;
    let history = async || world.history(task).await.split_off(1);
    let named = |from: &str, to: &str| Happened::Title {
        from: from.to_owned(),
        to: to.to_owned(),
    };
    rani.act(sets(task, title("Dua"))).await;
    rani.act(sets(task, title("Tiga"))).await;
    assert_eq!(history().await, [named("Satu", "Tiga")]);
    rani.act(sets(task, title("Satu"))).await;
    assert_eq!(history().await, []);
    // Of someone else, or later, it is another one.
    rani.act(sets(task, title("Dua"))).await;
    dewi.act(sets(task, title("Satu"))).await;
    assert_eq!(history().await.len(), 2);
    world.let_time_pass().await;
    dewi.act(sets(task, title("Dua"))).await;
    assert_eq!(history().await.len(), 3);

    // The words of a description are nowhere, but taking them back is seen.
    let describes = |it: &str| {
        let value = it.to_owned();
        sets(task, TaskField::Description { value })
    };
    rani.act(describes("Panjang sekali")).await;
    let has = |had_some, has_some| Happened::Description { had_some, has_some };
    assert_eq!(history().await[3..], [has(false, true)]);
    rani.act(describes("Lebih panjang")).await;
    rani.act(describes("")).await;
    assert_eq!(history().await.len(), 3);
    rani.act(describes("Lama")).await;
    world.let_time_pass().await;
    rani.act(describes("Baru")).await;
    rani.act(describes("Baru lagi")).await;
    assert_eq!(history().await[4..], [has(true, true)]);
    rani.act(describes("Lama")).await;
    assert_eq!(history().await.len(), 4);
    let dump = world.dump(&["task_changes"]).await;
    assert!(!dump.contains("anjang") && !dump.contains("Lama"));

    // Handing over, and taking it back at once.
    let owned = |value| sets(task, TaskField::Owner { value });
    let handoff = async || {
        let handoff = rani.see(task).await.details.handoff;
        handoff.map(|it| (it.from, it.to))
    };
    rani.act(owned(dewi.id)).await;
    assert_eq!(handoff().await, Some((rani.id, dewi.id)));
    rani.act(owned(rani.id)).await;
    assert_eq!(handoff().await, None);
    rani.act(owned(dewi.id)).await;
    world.let_time_pass().await;
    dewi.act(owned(world.budi.id)).await;
    dewi.act(owned(dewi.id)).await;
    assert_eq!(handoff().await, Some((rani.id, dewi.id)));

    // One of each kind that is left.
    world.let_time_pass().await;
    let step = rani.step(task, "Ukur").await;
    let named = StepField::Text {
        value: "Hitung".to_owned(),
    };
    rani.act(sets_step(step, named)).await;
    let text = || "Hitung".to_owned();
    let added = Happened::StepAdded { step, text: text() };
    assert_eq!(last(&world.history(task).await), &added);
    let done = |is_done| sets_step(step, StepField::Done { is_done });
    rani.act(done(true)).await;
    let ticked = Happened::StepDone { step, text: text() };
    assert_eq!(last(&world.history(task).await), &ticked);
    rani.act(done(false)).await;
    assert_eq!(last(&world.history(task).await), &added);
    let owner = StepField::Owner {
        value: Some(dewi.id),
    };
    rani.act(sets_step(step, owner)).await;
    let on = Some(due(20_800, None));
    let day = |value| sets_step(step, StepField::Due { value });
    rani.act(day(on)).await;
    let said = Happened::StepDue {
        step,
        text: text(),
        from: None,
        to: on,
    };
    assert_eq!(last(&world.history(task).await), &said);
    rani.act(day(None)).await;
    rani.act(sets_step(step, StepField::Owner { value: None }))
        .await;
    assert_eq!(last(&world.history(task).await), &added);
    rani.act(Command::DeleteStep { step }).await;
    assert_ne!(last(&world.history(task).await), &added);
    let dates = Dates {
        start: None,
        due: on,
    };
    let to = TaskField::Dates { value: dates };
    rani.act(sets(task, to)).await;
    let high = TaskField::Priority {
        value: Priority::High,
    };
    rani.act(sets(task, high)).await;
    rani.act(to_stage(task, stage(gudang, 1))).await;
    rani.act(to_stage(task, stage(gudang, 2))).await;
    let entries = world.history(task).await;
    let Happened::Stage { from, to } = last(&entries) else {
        panic!("not a status");
    };
    assert_eq!((from.id, to.id), (stage(gudang, 0), stage(gudang, 2)));
    // An own number for each, and never one twice.
    let numbers = "SELECT count(*) FROM tasks t JOIN task_changes c ON c.task_id = t.id
        WHERE c.number > t.last_change OR c.changed_at > now()";
    assert_eq!(world.number(numbers).await, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn parts_are_one_level_deep(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let whole = rani.plan(gudang, "Buka gudang").await;
    let part = dewi.part(gudang, whole, "Pesan rak").await;
    let alone = rani.plan(gudang, "Sendiri").await;
    let elsewhere = rani.plan(toko, "Di toko").await;
    for (task, to, reason) in [
        (whole, Some(whole), INVALID),
        (whole, Some(alone), UNAVAILABLE),
        (alone, Some(part), UNAVAILABLE),
        (alone, Some(elsewhere), UNAVAILABLE),
        (alone, Some(task_id()), UNAVAILABLE),
    ] {
        rani.refused(joins(task, to), reason).await;
    }
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let second = rani.plan(gudang, "Kedua").await;
    rani.act(joins(alone, Some(whole))).await;
    rani.act(joins(alone, Some(second))).await;
    let seq = rani.act(joins(alone, Some(second))).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    // Joining and leaving again at once is nothing for the first whole.
    let added = |it: &Happened| matches!(it, Happened::PartAdded { .. });
    let entries = world.history(whole).await;
    assert_eq!(entries.iter().filter(|it| added(it)).count(), 1);
    let entries = world.history(alone).await;
    let Happened::Whole {
        was_part: false,
        is_part: true,
        from: None,
        to: Some(to),
    } = last(&entries)
    else {
        panic!("{entries:?}");
    };
    assert_eq!(to.number, rani.see(second).await.number);

    // A whole that is deleted counts as none, and comes back with its parts.
    rani.act(Command::DeleteTask { task: second }).await;
    assert_eq!(rani.see(alone).await.details.whole, Some(second));
    let below = rani.part(gudang, alone, "Bawah").await;
    assert_eq!(rani.see(alone).await.details.whole, None);
    rani.act(Command::RestoreTask { task: second }).await;
    // Its own deleted part does not stand in the way.
    rani.act(Command::DeleteTask { task: below }).await;
    rani.act(joins(alone, Some(second))).await;
    rani.act(Command::RestoreTask { task: below }).await;
    assert_eq!(rani.see(below).await.details.whole, None);
    // Undo, with what the record named while the whole was gone.
    rani.act(Command::DeleteTask { task: second }).await;
    let leave = Command::ChangeTask {
        task: alone,
        to: TaskField::Whole { value: Some(whole) },
        only_if: Some(TaskField::Whole {
            value: Some(second),
        }),
    };
    rani.act(leave).await;
    assert_eq!(rani.see(alone).await.details.whole, Some(whole));
    let undo = Command::ChangeTask {
        task: alone,
        to: TaskField::Whole { value: None },
        only_if: Some(TaskField::Whole {
            value: Some(second),
        }),
    };
    dewi.act(undo).await;
    assert_eq!(rani.see(alone).await.details.whole, Some(whole));

    // Full, also for one that comes back.
    let many = 2..limits::PARTS;
    let tasks = many.map(|nth| {
        let details = NewDetails {
            whole: Some(whole),
            ..NewDetails::default()
        };
        with(gudang, &format!("Bagian {nth}"), rani.id, details)
    });
    let tasks = tasks.collect();
    rani.act(Command::CreateTasks { tasks }).await;
    rani.refused(joins(below, Some(whole)), FULL).await;
    rani.act(Command::DeleteTask { task: part }).await;
    rani.act(joins(below, Some(whole))).await;
    rani.refused(Command::RestoreTask { task: part }, FULL)
        .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn tasks_wait_for_each_other_in_no_circle(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let pribadi = rani.project("Pribadi").await;
    let a = rani.plan(gudang, "A").await;
    let b = rani.plan(gudang, "B").await;
    let c = rani.plan(toko, "C").await;
    let waits = Some(RelationKind::BlockedBy);
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    rani.act(relates(a, b, waits)).await;
    rani.act(relates(b, c, waits)).await;
    rani.act(relates(b, c, waits)).await;
    let relation = |other, project, kind| Relation {
        other,
        project,
        kind,
    };
    let seen = rani.see(b).await.details.relations;
    let known = [
        relation(a, gudang, RelationKind::Blocks),
        relation(c, toko, RelationKind::BlockedBy),
    ];
    assert_eq!(seen, known);
    rani.refused(relates(c, a, waits), UNAVAILABLE).await;
    rani.refused(relates(a, c, Some(RelationKind::Blocks)), UNAVAILABLE)
        .await;
    rani.refused(relates(a, a, waits), INVALID).await;
    rani.refused(relates(a, b, Some(RelationKind::Unknown)), UNSUPPORTED)
        .await;
    rani.act(relates(a, c, Some(RelationKind::Related))).await;
    // The pair may turn around, because its own row does not count.
    rani.act(relates(a, b, Some(RelationKind::Blocks))).await;
    rani.act(relates(a, b, waits)).await;
    let own = rani.plan(pribadi, "Rahasia").await;
    rani.refused(relates(a, own, waits), UNAVAILABLE).await;
    rani.refused(relates(own, a, None), UNAVAILABLE).await;

    // What was decided while a task was gone is newer.
    rani.act(Command::DeleteTask { task: b }).await;
    assert_eq!(rani.see(a).await.details.relations.len(), 2);
    dewi.act(relates(c, a, waits)).await;
    let seq = rani.act(Command::RestoreTask { task: b }).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    let left = &copy.task(b).unwrap().details.relations;
    assert_eq!(left.len(), 1, "one of the two that would close it");

    // Undo leaves what someone else said since.
    let undo = |only_if| Command::Relate {
        task: c,
        other: a,
        kind: None,
        only_if: Some(RelationIs { kind: only_if }),
    };
    rani.act(undo(Some(RelationKind::Related))).await;
    let of_c = rani.see(c).await.details.relations;
    assert!(of_c.iter().any(|it| it.other == a));
    rani.act(undo(waits)).await;
    let entries = world.history(a).await;
    let about = entries.iter();
    let about = about.filter(|it| matches!(it, Happened::Relation { .. }));
    assert!(about.count() >= 2);

    let related = |it| relates(it, a, Some(RelationKind::Related));
    let room = limits::RELATIONS - rani.see(a).await.details.relations.len();
    let tasks = (0..room).map(|nth| new_task(toko, &format!("T{nth}"), rani.id));
    let tasks: Vec<_> = tasks.collect();
    let sent = batch(tasks.iter().map(|it| related(it.id)).collect());
    rani.act(Command::CreateTasks { tasks }).await;
    assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
    let over = rani.plan(toko, "Satu lagi").await;
    rani.refused(related(over), FULL).await;
}
