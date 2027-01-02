//! Projects, their statuses, and their fields: who may set them up, and what
//! that does to the tasks in them. Sections 31 to 33 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    Capability, Command, FieldId, FieldKind, FieldTrait, FieldValue, LabelField, NewStage,
    OptionId, Outcome, ProjectId, Scope, StageField, StageId, StageKind, TaskField, TaskId, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn stages(project: &inupm_protocol::Project) -> Vec<StageId> {
    project.stages.iter().map(|it| it.id).collect()
}

fn renames_stage(stage: StageId, name: Option<&str>) -> Command {
    let value = name.map(ToOwned::to_owned);
    Command::ChangeStage {
        stage,
        to: StageField::Name { value },
        only_if: None,
    }
}

fn deletes_stage(stage: StageId, into: StageId) -> Command {
    Command::DeleteStage { stage, into }
}

async fn stage_of(person: &Person, task: TaskId) -> StageId {
    person.see(task).await.stage
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_server_says_only_what_it_can_do(pool: PgPool) {
    let world = World::new(pool).await;
    let known = world.rani.snapshot().await.capabilities;
    let expected = Capability::STEP_5.into_iter().chain(Capability::STEP_6);
    let expected = expected.chain(Capability::STEP_7);
    let expected = expected.chain(Capability::STEP_8);
    let expected = expected.chain(Capability::STEP_9);
    let expected = expected.chain(Capability::STEP_10);
    let expected = expected.chain(Capability::STEP_11);
    let expected = expected.chain(Capability::STEP_12);
    let expected = expected.chain(Capability::STEP_13);
    let expected = expected.chain(Capability::STEP_14);
    let expected = expected.chain(Capability::STEP_15);
    let expected = expected.chain(Capability::STEP_16);
    let expected = expected.chain(Capability::STEP_17);
    let expected = expected.chain(Capability::STEP_18);
    let expected = expected.chain(Capability::STEP_19);
    let expected = expected.chain(Capability::STEP_20);
    let expected = expected.chain(Capability::STEP_21);
    let expected = expected.chain(Capability::STEP_22);
    let expected = expected.chain(Capability::STEP_23);
    let expected = expected.chain(Capability::STEP_24);
    let expected = expected.chain(Capability::STEP_25);
    assert_eq!(known, expected.collect::<Vec<_>>());
    // What nobody knows is refused, and leaves nothing of its batch behind.
    let gudang = world.rani.project("Gudang").await;
    let task = world.rani.plan(gudang, "Pesan rak").await;
    let sent = batch(vec![sets(task, title("Baru")), Command::Unknown]);
    let Outcome::Refused(it) = world.rani.send(&sent).await.outcome else {
        panic!("it was accepted");
    };
    assert_eq!((it.command, it.reason), (1, UNSUPPORTED));
    assert_eq!(world.rani.see(task).await.title, "Pesan rak");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_project_is_made_renamed_and_closed(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let new = new_project("  Toko   Baru ", "TB");
    let toko = new.id;
    let sent = batch(vec![Command::CreateProject(new)]);
    let answer = rani.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    // Once more counts once, and the same ID with another batch is not free.
    assert_eq!(rani.send(&sent).await, answer);
    let mut again = new_project("Lagi", "LG");
    again.id = toko;
    rani.refused(Command::CreateProject(again), UNAVAILABLE)
        .await;
    copy.follow_to(&mut live, answer.seq).await;
    let seen = copy.projects().find(|it| it.id == toko).unwrap();
    assert_eq!((seen.name.as_str(), &*seen.prefix), ("Toko Baru", "TB"));
    let standard: Vec<_> = (0..5).map(|kind| stage(toko, kind)).collect();
    assert_eq!(stages(seen), standard);
    let task = dewi.plan(toko, "Buka toko").await;
    assert_eq!(rani.see(task).await.number, 1);

    for (name, prefix, reason) in [
        ("", "AA", INVALID),
        ("x", "A", INVALID),
        ("x", "ABCDEF", INVALID),
        ("x", "ab", INVALID),
        ("TOKO baru", "AA", TAKEN),
        ("x", "TB", TAKEN),
        // What all private ones begin with.
        ("x", "PR", TAKEN),
    ] {
        let command = Command::CreateProject(new_project(name, prefix));
        rani.refused(command, reason).await;
    }
    // Nobody can tell that a private one has this name.
    dewi.make_project("Pribadi", "PB").await;
    rani.refused(renames_project(toko, "gudang"), TAKEN).await;
    rani.act(renames_project(toko, "Toko")).await;
    // Another value than the one that they knew: nothing.
    let known = |it: &str| inupm_protocol::ProjectField::Name {
        value: it.to_owned(),
    };
    dewi.act(Command::ChangeProject {
        project: toko,
        to: known("Kios"),
        only_if: Some(known("Toko Baru")),
    })
    .await;
    assert_eq!(rani.sees_project(toko).await.name, "Toko");

    rani.act(archives(toko, true)).await;
    rani.refused(renames_project(toko, "Kios"), UNAVAILABLE)
        .await;
    let late = Command::CreateTask(new_task(toko, "Telat", dewi.id));
    dewi.refused(late, UNAVAILABLE).await;
    dewi.refused(sets(task, title("Telat")), UNAVAILABLE).await;
    assert!(dewi.sees_task(task).await);
    dewi.act(archives(toko, false)).await;
    dewi.act(sets(task, title("Sempat"))).await;

    // Private ones stay as they are, also for whoever has them.
    let pribadi = dewi.project("Pribadi").await;
    let own = dewi.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    assert_ne!(own, pribadi);
    for command in [archives(own, true), renames_project(own, "Milikku")] {
        dewi.refused(command, UNAVAILABLE).await;
    }
    // The last one that is open stays open.
    let open = rani.copy().await;
    let shared = open.projects().filter(|it| !it.is_private);
    let shared: Vec<_> = shared.map(|it| it.id).collect();
    let (last, others) = shared.split_last().unwrap();
    for project in others {
        rani.act(archives(*project, true)).await;
    }
    rani.refused(archives(*last, true), UNAVAILABLE).await;

    world.make_guest(budi).await;
    let command = Command::CreateProject(new_project("Tamu", "TM"));
    budi.refused(command, UNAVAILABLE).await;
    budi.refused(archives(*last, true), UNAVAILABLE).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn statuses_have_an_order_and_names(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let standard: Vec<_> = (0..5).map(|kind| stage(gudang, kind)).collect();
    let add = |name: &str, kind, after| {
        let new = NewStage {
            after,
            ..new_stage(gudang, kind, name)
        };
        (new.id, Command::AddStage(new))
    };
    let (first, command) = add("Ide", StageKind::NotStarted, None);
    rani.act(command).await;
    let (packing, command) = add("Dikemas", StageKind::InProgress, Some(standard[1]));
    dewi.act(command).await;
    let seen = stages(&rani.sees_project(gudang).await);
    let [a, b, c, d, e] = standard[..] else {
        panic!("not five");
    };
    assert_eq!(seen, [first, a, b, packing, c, d, e]);

    let (_, twice) = add("dikemas", StageKind::Done, None);
    rani.refused(twice, TAKEN).await;
    let (_, blank) = add(" ", StageKind::Done, None);
    rani.refused(blank, INVALID).await;
    let (_, unknown) = add("Aneh", StageKind::Unknown, None);
    rani.refused(unknown, UNSUPPORTED).await;
    let (_, nowhere) = add("Mana", StageKind::Done, Some(stage_id()));
    rani.refused(nowhere, UNAVAILABLE).await;

    let place = |stage, after| Command::PlaceStage { stage, after };
    rani.act(place(e, None)).await;
    dewi.act(place(first, Some(d))).await;
    dewi.act(place(first, Some(d))).await;
    let seen = stages(&rani.sees_project(gudang).await);
    assert_eq!(seen, [e, a, b, packing, c, d, first]);
    rani.refused(place(a, Some(a)), INVALID).await;

    rani.refused(renames_stage(a, Some("IDE")), TAKEN).await;
    rani.act(renames_stage(a, Some("Antre"))).await;
    rani.act(renames_stage(packing, None)).await;
    let color = StageField::Color { value: Some(3) };
    rani.act(Command::ChangeStage {
        stage: a,
        to: color,
        only_if: None,
    })
    .await;
    let seen = rani.sees_project(gudang).await.stages;
    let antre = seen.iter().find(|it| it.id == a).unwrap();
    let antre = (antre.name.as_deref(), antre.color);
    assert_eq!(antre, (Some("Antre"), Some(3)));

    // One place is free, and it does not come back into a full project.
    rani.act(deletes_stage(first, a)).await;
    let living = stages(&rani.sees_project(gudang).await).len();
    let more = (living..limits::STAGES)
        .map(|nth| add(&format!("Tahap {nth}"), StageKind::InReview, None).1);
    let sent = batch(more.collect());
    assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
    rani.refused(Command::RestoreStage { stage: first }, FULL)
        .await;
    let (_, over) = add("Satu lagi", StageKind::InReview, None);
    rani.refused(over, FULL).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_deleted_status_gives_its_tasks_away_and_gets_them_back(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let [a, b, c] = [1, 2, 3].map(|kind| stage(gudang, kind));
    let mut tasks = Vec::new();
    for name in ["Satu", "Dua", "Tiga"] {
        let task = rani.plan(gudang, name).await;
        rani.act(to_stage(task, a)).await;
        tasks.push(task);
    }
    let [one, two, gone] = tasks[..] else {
        panic!("not three");
    };
    rani.act(Command::DeleteTask { task: gone }).await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    // Into one that is deleted into the next.
    rani.act(deletes_stage(a, b)).await;
    let seq = rani.act(deletes_stage(b, c)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    assert_eq!(stage_of(rani, one).await, c);
    rani.act(renames_stage(c, Some("Tunggu"))).await;
    // Whoever chose for a task meanwhile keeps their choice.
    dewi.act(to_stage(two, stage(gudang, 0))).await;
    dewi.act(to_stage(two, c)).await;
    // Came back while its first status was gone.
    rani.act(Command::RestoreTask { task: gone }).await;
    assert_eq!(stage_of(rani, gone).await, c);

    rani.act(Command::RestoreStage { stage: b }).await;
    assert_eq!(stage_of(rani, one).await, b);
    let seq = rani.act(Command::RestoreStage { stage: a }).await;
    rani.act(Command::RestoreStage { stage: a }).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    let now = [one, two, gone].map(|it| copy.task(it).unwrap().stage);
    assert_eq!(now, [a, c, a]);
    let project = copy.projects().find(|it| it.id == gudang).unwrap();
    assert_eq!(stages(project)[1..4], [a, b, c], "each in its old place");

    // There is always one for new and one for finished work.
    let [new, done] = [0, 4].map(|kind| stage(gudang, kind));
    rani.refused(deletes_stage(new, a), UNAVAILABLE).await;
    rani.refused(deletes_stage(done, a), UNAVAILABLE).await;
    rani.refused(deletes_stage(a, a), INVALID).await;
    // A name that is taken meanwhile.
    rani.act(renames_stage(a, Some("Dikemas"))).await;
    rani.act(deletes_stage(a, b)).await;
    rani.act(deletes_stage(a, b)).await;
    rani.act(renames_stage(b, Some("dikemas"))).await;
    rani.act(Command::RestoreStage { stage: a }).await;
    let project = rani.sees_project(gudang).await;
    assert_eq!(project.stages[1].name.as_deref(), Some("Dikemas 2"));
    // After a month it is gone for good.
    rani.act(deletes_stage(a, b)).await;
    world
        .run("UPDATE stages SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL")
        .await;
    rani.refused(Command::RestoreStage { stage: a }, UNAVAILABLE)
        .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn finished_work_has_a_time_as_long_as_it_is_finished(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let sent = new_stage(gudang, StageKind::Done, "Terkirim");
    let (sent, command) = (sent.id, Command::AddStage(sent));
    rani.act(command).await;
    let task = rani.plan(gudang, "Kirim rak").await;
    let finished = async || rani.see(task).await.details.finished_at;
    assert_eq!(finished().await, None);
    rani.act(to_stage(task, stage(gudang, 4))).await;
    let first = finished().await;
    assert!(first.is_some());
    // From one finished status to another, by hand and with a deleted one.
    rani.act(to_stage(task, sent)).await;
    assert_eq!(finished().await, first);
    rani.act(deletes_stage(sent, stage(gudang, 4))).await;
    assert_eq!(finished().await, first);
    rani.act(Command::RestoreStage { stage: sent }).await;
    assert_eq!(finished().await, first);
    // Into one that is not: the time begins anew when it comes back.
    rani.act(deletes_stage(sent, stage(gudang, 1))).await;
    assert_eq!(finished().await, None);
    rani.act(Command::RestoreStage { stage: sent }).await;
    assert!(finished().await > first);
}

fn chooses(task: TaskId, field: FieldId, option: OptionId) -> Command {
    fills(task, field, Some(FieldValue::Choice { option }))
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn fields_hold_values_of_their_kind(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let text = |it: &str| FieldValue::Text {
        value: it.to_owned(),
    };
    let day = FieldValue::Date {
        day: inupm_protocol::Day::try_from(20_800).unwrap(),
    };
    let person = |member| FieldValue::Person { member };
    let choice = new_field(gudang, FieldKind::Choice, "Ukuran", &["S", "M"]);
    let [small, _] = [0, 1].map(|nth| choice.options[nth].id);
    let kinds = [
        (
            new_field(gudang, FieldKind::Text, "Merek", &[]),
            text("Ikan"),
        ),
        (
            new_field(gudang, FieldKind::Number, "Harga", &[]),
            FieldValue::Number { value: -1_500 },
        ),
        (new_field(gudang, FieldKind::Date, "Tiba", &[]), day),
        (
            new_field(gudang, FieldKind::Person, "Kurir", &[]),
            person(budi.id),
        ),
        (
            new_field(gudang, FieldKind::Checkbox, "Lunas", &[]),
            FieldValue::Checked,
        ),
        (choice.clone(), FieldValue::Choice { option: small }),
    ];
    let mut wanted = Vec::new();
    for (field, value) in &kinds {
        rani.act(Command::AddField(field.clone())).await;
        dewi.act(fills(task, field.id, Some(value.clone()))).await;
        wanted.push((field.id, value.clone()));
    }
    // By their fields, whose order can change without touching the task.
    wanted.sort_by_key(|it| it.0);
    let seen = rani.see(task).await.details.values;
    let seen: Vec<_> = seen.into_iter().map(|it| (it.field, it.value)).collect();
    assert_eq!(seen, wanted);
    let seen = rani.sees_project(gudang).await.fields;
    let names: Vec<_> = seen.iter().map(|it| it.name.as_str()).collect();
    let known = ["Merek", "Harga", "Tiba", "Kurir", "Lunas", "Ukuran"];
    assert_eq!(names, known);

    let merek = kinds[0].0.id;
    for (field, value, reason) in [
        (merek, FieldValue::Checked, INVALID),
        (merek, text("  "), INVALID),
        (merek, text(&"x".repeat(limits::FIELD_TEXT + 1)), INVALID),
        (merek, FieldValue::Unknown, UNSUPPORTED),
        (field_id(), text("x"), UNAVAILABLE),
        (
            choice.id,
            FieldValue::Choice {
                option: option_id(),
            },
            UNAVAILABLE,
        ),
        // Nobody of this company.
        (kinds[3].0.id, person(world.sari.id), UNAVAILABLE),
    ] {
        dewi.refused(fills(task, field, Some(value)), reason).await;
    }
    // Two fields of one task are two things, and one of them ends with the last.
    let harga = kinds[1].0.id;
    dewi.act(fills(task, merek, Some(text("Paus")))).await;
    budi.act(fills(task, harga, None)).await;
    rani.act(fills(task, merek, Some(text("  Hiu ")))).await;
    let undo = Command::ChangeTask {
        task,
        to: TaskField::Value {
            field: merek,
            value: Some(text("Ikan")),
        },
        only_if: Some(TaskField::Value {
            field: merek,
            value: Some(text("Paus")),
        }),
    };
    dewi.act(undo).await;
    let values = rani.see(task).await.details.values;
    let hiu = values.iter().find(|it| it.field == merek).unwrap();
    assert_eq!(hiu.value, text("Hiu"));
    assert!(values.iter().all(|it| it.field != harga));

    // Out of sight with its field, and back with it.
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    rani.act(Command::DeleteField { field: merek }).await;
    let seq = rani.act(Command::DeleteField { field: merek }).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;
    assert_eq!(copy.task(task).unwrap().details.values.len(), 4);
    dewi.refused(fills(task, merek, None), UNAVAILABLE).await;
    rani.act(Command::AddField(new_field(
        gudang,
        FieldKind::Text,
        "MEREK",
        &[],
    )))
    .await;
    let seq = rani.act(Command::RestoreField { field: merek }).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;
    assert_eq!(copy.task(task).unwrap().details.values, values);
    let fields = &copy.projects().find(|it| it.id == gudang).unwrap().fields;
    assert_eq!((fields[0].id, &*fields[0].name), (merek, "Merek 2"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn fields_and_their_options_change(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let size = new_field(gudang, FieldKind::Choice, "Ukuran", &["S", "M"]);
    let [small, medium] = [0, 1].map(|nth| size.options[nth].id);
    rani.act(Command::AddField(size.clone())).await;
    let note = new_field(gudang, FieldKind::Text, "Catatan", &[]);
    rani.act(Command::AddField(note.clone())).await;
    for (field, reason) in [
        (new_field(gudang, FieldKind::Text, "ukuran", &[]), TAKEN),
        (
            new_field(gudang, FieldKind::Choice, "Warna", &["a", "A"]),
            TAKEN,
        ),
        (new_field(gudang, FieldKind::Text, "Warna", &["a"]), INVALID),
        (
            new_field(gudang, FieldKind::Unknown, "Warna", &[]),
            UNSUPPORTED,
        ),
        (size.clone(), UNAVAILABLE),
    ] {
        rani.refused(Command::AddField(field), reason).await;
    }
    let place = |field, after| Command::PlaceField { field, after };
    rani.act(place(note.id, None)).await;
    rani.act(place(note.id, None)).await;
    rani.refused(place(note.id, Some(field_id())), UNAVAILABLE)
        .await;
    let set = |to| Command::ChangeField {
        field: note.id,
        to,
        only_if: None,
    };
    rani.act(set(FieldTrait::Shown { is_shown: true })).await;
    let name = |it: &str| FieldTrait::Name {
        value: it.to_owned(),
    };
    rani.act(set(name("Keterangan"))).await;
    rani.refused(set(name("Ukuran")), TAKEN).await;
    let fields = rani.sees_project(gudang).await.fields;
    let seen: Vec<_> = fields.iter().map(|it| (it.id, it.is_shown)).collect();
    assert_eq!(seen, [(note.id, true), (size.id, false)]);

    dewi.act(chooses(task, size.id, small)).await;
    let large = inupm_protocol::NewOption {
        id: option_id(),
        name: "L".to_owned(),
        color: 4,
    };
    let add = Command::AddOption {
        field: size.id,
        option: large.clone(),
    };
    dewi.act(add.clone()).await;
    dewi.refused(add, UNAVAILABLE).await;
    let set = |option, to| Command::ChangeOption {
        option,
        to,
        only_if: None,
    };
    let label = |it: &str| LabelField::Name {
        value: it.to_owned(),
    };
    dewi.refused(set(large.id, label("s")), TAKEN).await;
    dewi.act(set(medium, label("Sedang"))).await;
    dewi.act(set(medium, LabelField::Color { value: 9 })).await;
    dewi.act(Command::DeleteOption { option: small }).await;
    dewi.act(Command::DeleteOption { option: small }).await;
    // The task keeps it, and nobody can choose it.
    let other = rani.plan(gudang, "Lain").await;
    rani.refused(chooses(other, size.id, small), UNAVAILABLE)
        .await;
    assert_eq!(rani.see(task).await.details.values.len(), 1);
    dewi.act(set(large.id, label("S"))).await;
    dewi.act(Command::RestoreOption { option: small }).await;
    let fields = rani.sees_project(gudang).await.fields;
    let options = fields[1].options.iter();
    let options: Vec<_> = options.map(|it| (it.id, &*it.name, it.color)).collect();
    let known = [(small, "S 2", 1), (medium, "Sedang", 9), (large.id, "S", 4)];
    assert_eq!(options, known);
    // An option goes out of reach with its field.
    rani.act(Command::DeleteField { field: size.id }).await;
    rani.refused(Command::DeleteOption { option: small }, UNAVAILABLE)
        .await;
}

/// Everything that can be tried on a project, its statuses, and its fields.
fn setup_commands(project: ProjectId, known: &inupm_protocol::Project) -> Vec<Command> {
    let stage = known.stages[1].id;
    let field = known.fields.first().map_or_else(field_id, |it| it.id);
    let options = known.fields.first().map(|it| it.options[0].id);
    let option = options.unwrap_or_else(option_id);
    let name = "Baru".to_owned();
    vec![
        archives(project, true),
        renames_project(project, "Baru"),
        Command::AddStage(new_stage(project, StageKind::Done, "Baru")),
        renames_stage(stage, Some("Lain")),
        Command::PlaceStage { stage, after: None },
        deletes_stage(stage, known.stages[2].id),
        Command::RestoreStage { stage },
        Command::AddField(new_field(project, FieldKind::Text, "Baru", &[])),
        Command::ChangeField {
            field,
            to: FieldTrait::Name {
                value: name.clone(),
            },
            only_if: None,
        },
        Command::PlaceField { field, after: None },
        Command::AddOption {
            field,
            option: inupm_protocol::NewOption {
                id: option_id(),
                name: name.clone(),
                color: 1,
            },
        },
        Command::ChangeOption {
            option,
            to: LabelField::Name { value: name },
            only_if: None,
        },
        Command::DeleteOption { option },
        Command::RestoreOption { option },
        Command::DeleteField { field },
        Command::RestoreField { field },
    ]
}

/// The first rule: missing, private to someone else, of another company, and
/// forbidden are all the same.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_sets_up_what_is_not_theirs(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let [gudang, pribadi] = [rani.project("Gudang").await, rani.project("Pribadi").await];
    for project in [gudang, pribadi] {
        let field = new_field(project, FieldKind::Choice, "Ukuran", &["S"]);
        rani.act(Command::AddField(field)).await;
    }
    world.make_guest(budi).await;
    let umum = rani.channel("umum").await;
    world.link(umum, gudang).await;
    let before = rani.copy().await;
    let shared = rani.sees_project(gudang).await;
    let private = rani.sees_project(pribadi).await;
    // The guest sees it, and may work in it, but not set it up.
    assert!(budi.copy().await.has(Scope::Project { id: gudang }));
    for command in setup_commands(gudang, &shared) {
        budi.refused(command.clone(), UNAVAILABLE).await;
        sari.refused(command, UNAVAILABLE).await;
    }
    for command in setup_commands(pribadi, &private) {
        for person in [dewi, budi, sari] {
            person.refused(command.clone(), UNAVAILABLE).await;
        }
    }
    assert_eq!(rani.copy().await.records, before.records);

    // A guest has one of their own, and sets that up.
    let own = budi.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().clone();
    let named = setup_commands(own.id, &own);
    for command in named.into_iter().skip(2).take(3) {
        budi.act(command).await;
    }
    let names = budi.sees_project(own.id).await;
    assert_eq!(names.stages[0].id, own.stages[1].id);
    for person in [rani, dewi] {
        assert!(!person.copy().await.has(Scope::Project { id: own.id }));
    }
}

/// The tables of races in sections 31 to 33.
#[sqlx::test(migrator = "MIGRATOR")]
async fn two_set_up_a_project_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let make = |name, prefix| Command::CreateProject(new_project(name, prefix));
    for (first, second) in [
        (make("Toko", "TK"), make("Kios", "TK")),
        (make("Warung", "WR"), make("WARUNG", "WG")),
    ] {
        let answers = at_once(&world, (rani, first), (dewi, second)).await;
        assert_eq!(accepted(&answers), 1);
        let taken = common::refused(TAKEN);
        assert!(answers.iter().any(|it| it.outcome == taken));
    }

    // Two statuses for new work, each deleted into the other.
    let ide = new_stage(gudang, StageKind::NotStarted, "Ide");
    let (ide, command) = (ide.id, Command::AddStage(ide));
    rani.act(command).await;
    let new = stage(gudang, 0);
    let first = (rani, deletes_stage(ide, new));
    let answers = at_once(&world, first, (dewi, deletes_stage(new, ide))).await;
    assert_eq!(accepted(&answers), 1);
    let left = rani.sees_project(gudang).await.stages;
    let left = left.iter().filter(|it| it.kind == StageKind::NotStarted);
    assert_eq!(left.count(), 1);

    // A status goes while someone uses it: the task is somewhere that is there.
    for is_first in [true, false] {
        let new = new_stage(gudang, StageKind::InProgress, "Dikemas");
        let (packing, command) = (new.id, Command::AddStage(new));
        rani.act(command).await;
        let task = dewi.plan(gudang, "Pesan rak").await;
        let delete = (rani, deletes_stage(packing, stage(gudang, 2)));
        let used = (dewi, to_stage(task, packing));
        let answers = if is_first {
            at_once(&world, delete, used).await
        } else {
            at_once(&world, used, delete).await
        };
        assert_eq!(accepted(&answers), if is_first { 1 } else { 2 });
        let kind = if is_first { 0 } else { 2 };
        assert_eq!(dewi.see(task).await.stage, stage(gudang, kind));
        // Restored against a choice: whichever came first, the choice stays.
        let restore = (rani, Command::RestoreStage { stage: packing });
        let choose = (dewi, to_stage(task, stage(gudang, 3)));
        let answers = at_once(&world, restore, choose).await;
        assert_eq!(accepted(&answers), 2);
        assert_eq!(dewi.see(task).await.stage, stage(gudang, 3));
        rani.act(deletes_stage(packing, stage(gudang, 2))).await;
    }

    // A field is deleted while someone fills it in.
    for is_first in [true, false] {
        let field = new_field(gudang, FieldKind::Checkbox, "Lunas", &[]);
        let (field, command) = (field.id, Command::AddField(field));
        rani.act(command).await;
        let task = dewi.plan(gudang, "Pesan rak").await;
        let delete = (rani, Command::DeleteField { field });
        let fill = (dewi, fills(task, field, Some(FieldValue::Checked)));
        let answers = if is_first {
            at_once(&world, delete, fill).await
        } else {
            at_once(&world, fill, delete).await
        };
        assert_eq!(accepted(&answers), if is_first { 1 } else { 2 });
        rani.act(Command::RestoreField { field }).await;
        let values = dewi.see(task).await.details.values.len();
        assert_eq!(values, usize::from(!is_first));
        rani.act(Command::DeleteField { field }).await;
    }

    // The last two projects, last because nothing else is open after it.
    let open = rani.copy().await;
    let mut shared: Vec<_> = open.projects().filter(|it| !it.is_private).collect();
    for project in shared.split_off(2) {
        rani.act(archives(project.id, true)).await;
    }
    let [one, two] = [shared[0].id, shared[1].id];
    let first = (rani, archives(one, true));
    let answers = at_once(&world, first, (dewi, archives(two, true))).await;
    assert_eq!(accepted(&answers), 1);
}
