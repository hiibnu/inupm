//! Templates, and what new tasks say about where they came from. Section 41
//! of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    Command, FieldId, FieldValue, Happened, KeyIn, NewDetails, NewTemplate, Origin, Outcome,
    PlannedDue, PlannedStep, Priority, ProjectId, Repeat, TaskPlan, TemplateId, ValueIn, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn renames(template: TemplateId, name: &str, only_if: Option<&str>) -> Command {
    Command::RenameTemplate {
        template,
        name: name.to_owned(),
        only_if: only_if.map(ToOwned::to_owned),
    }
}

fn deletes(template: TemplateId) -> Command {
    Command::DeleteTemplate { template }
}

fn restores(template: TemplateId) -> Command {
    Command::RestoreTemplate { template }
}

type Spoil = fn(&mut NewTemplate);

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_template_keeps_tasks_for_later(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let tag = rani.make_tag("Rutin", None).await;
    let hidden = rani.make_tag("rahasia", Some(own)).await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let due = PlannedDue {
        after: 7,
        minute: None,
    };
    let plan = TaskPlan {
        description: " Tiap bulan \n".to_owned(),
        start: Some(2),
        due: Some(due),
        tags: vec![tag, hidden],
        steps: vec![PlannedStep {
            text: " Cek  kas ".to_owned(),
            owner: Some(dewi.id),
            due: Some(due),
        }],
        repeat: Some(Repeat::Month { day: 1 }),
        ..plan_of("  Tutup  buku ", rani.id)
    };
    let part = TaskPlan {
        whole: Some(0),
        ..plan_of("Kas", dewi.id)
    };
    let new = new_template(gudang, " Bulanan ", vec![plan, part]);
    let id = new.id;
    let sent = batch(vec![Command::SaveTemplate(new.clone())]);
    let answer = rani.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    assert_eq!(rani.send(&sent).await, answer);
    copy.follow_to(&mut live, answer.seq).await;
    let seen = copy.template(id).unwrap();
    assert_eq!((seen.name.as_str(), seen.project), ("Bulanan", gudang));
    let kept = &seen.plans[0];
    assert_eq!(
        (kept.title.as_str(), kept.description.as_str()),
        ("Tutup buku", "Tiap bulan")
    );
    assert_eq!(kept.steps[0].text, "Cek kas");
    // What only Rani knows is in nothing that others see.
    assert_eq!(kept.tags, [tag]);
    assert_eq!(seen.plans[1].whole, Some(0));

    let wrong: [(Spoil, _); 14] = [
        (|it| it.name = " ".to_owned(), INVALID),
        (
            |it| it.name = "x".repeat(limits::TEMPLATE_NAME + 1),
            INVALID,
        ),
        (|it| it.plans.clear(), INVALID),
        (|it| it.plans[1].whole = Some(1), INVALID),
        (|it| it.plans[0].whole = Some(0), INVALID),
        (
            |it| it.plans[0].title = "x".repeat(limits::TASK_TITLE + 1),
            INVALID,
        ),
        (|it| it.plans[0].start = Some(8), INVALID),
        (
            |it| it.plans[0].steps[0].text = "x".repeat(limits::STEP + 1),
            INVALID,
        ),
        (
            |it| it.plans[0].repeat = Some(Repeat::Month { day: 0 }),
            INVALID,
        ),
        (|it| it.plans[0].repeat = Some(Repeat::Unknown), UNSUPPORTED),
        (|it| it.plans[0].priority = Priority::Unknown, UNSUPPORTED),
        (
            |it| {
                let plan = it.plans[1].clone();
                let many = (0..limits::TASKS_AT_ONCE).map(|_| plan.clone());
                it.plans.extend(many);
            },
            INVALID,
        ),
        (
            |it| {
                let mut plan = it.plans[1].clone();
                plan.description = "x".repeat(limits::TASK_DESCRIPTION);
                let count = limits::TEMPLATE_TEXTS / limits::TASK_DESCRIPTION + 1;
                it.plans.extend((0..count).map(|_| plan.clone()));
            },
            INVALID,
        ),
        (
            |it| {
                let value = ValueIn {
                    field: FieldId::new(5).unwrap(),
                    value: FieldValue::Checked,
                };
                it.plans[0].values = vec![value.clone(), value];
            },
            INVALID,
        ),
    ];
    for (nth, (change, reason)) in wrong.into_iter().enumerate() {
        let mut new = new.clone();
        (new.id, new.name) = (template_id(), format!("Lain {nth}"));
        change(&mut new);
        let answer = rani.try_to(Command::SaveTemplate(new)).await;
        assert_eq!(answer, refused(reason), "{nth}");
    }
    dewi.refused(Command::SaveTemplate(new.clone()), UNAVAILABLE)
        .await;
    let mut same = new.clone();
    (same.id, same.name) = (template_id(), "BULANAN".to_owned());
    dewi.refused(Command::SaveTemplate(same), TAKEN).await;

    // Names, and taking them back after others.
    dewi.act(renames(id, "Tiap bulan", Some("Bulanan"))).await;
    rani.act(renames(id, "Bulanan", Some("Lain"))).await;
    let last = dewi.act(renames(id, "Tiap bulan", None)).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(copy.template(id).unwrap().name, "Tiap bulan");
    dewi.act(deletes(id)).await;
    let last = dewi.act(deletes(id)).await;
    copy.follow_to(&mut live, last).await;
    assert!(copy.template(id).is_none());
    dewi.refused(renames(id, "Lagi", None), UNAVAILABLE).await;
    let other = new_template(gudang, "tiap bulan", vec![plan_of("", rani.id)]);
    let other_id = other.id;
    rani.act(Command::SaveTemplate(other)).await;
    rani.refused(renames(other_id, " ", None), INVALID).await;
    let last = dewi.act(restores(id)).await;
    copy.follow_to(&mut live, last).await;
    assert_eq!(copy.template(id).unwrap().name, "Tiap bulan 2");
    rani.refused(renames(other_id, "tiap BULAN 2", None), TAKEN)
        .await;
    copy.must_match(budi).await;
    dewi.act(deletes(id)).await;
    world
        .run("UPDATE templates SET deleted_at = now() - interval '31 days' WHERE deleted_at IS NOT NULL")
        .await;
    dewi.refused(restores(id), UNAVAILABLE).await;

    let many = "INSERT INTO templates (workspace_id, id, project_id, name, plans)
        SELECT p.workspace_id, n, p.id, 'Banyak ' || n, '[{}]' FROM projects p,
            generate_series(1, 99) AS n WHERE p.id = $1";
    let query = sqlx::query(many).bind(i64::from(gudang));
    query.execute(&world.pool).await.unwrap();
    let more = new_template(gudang, "Lebih", vec![plan_of("", rani.id)]);
    rani.refused(Command::SaveTemplate(more), FULL).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_says_where_it_came_from(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let source = rani.plan(gudang, "Asal").await;
    let hidden = dewi.copy().await;
    let hidden = hidden.projects().find(|it| it.is_private).unwrap().id;
    let hidden = dewi.plan(hidden, "rahasia").await;
    let save = async |project, name: &str| {
        let new = new_template(project, name, vec![plan_of("", rani.id)]);
        let id = new.id;
        rani.act(Command::SaveTemplate(new)).await;
        id
    };
    let open = save(gudang, "Bulanan").await;
    let private = save(own, "rahasia Rani").await;
    let make = async |project: ProjectId, origin| {
        let details = NewDetails {
            origin: Some(origin),
            ..NewDetails::default()
        };
        let new = with(project, "Baru", rani.id, details);
        let id = new.id;
        rani.act(Command::CreateTask(new)).await;
        world.history(id).await.remove(0)
    };
    let of = Some(KeyIn {
        project: gudang,
        number: rani.see(source).await.number,
    });
    let from = |name: &str| Happened::FromTemplate {
        name: name.to_owned(),
    };
    let task = |task| Origin::Task { task };
    let template = |template| Origin::Template { template };
    assert_eq!(make(toko, task(source)).await, Happened::Copied { of });
    assert_eq!(make(gudang, template(open)).await, from("Bulanan"));
    assert_eq!(make(own, template(private)).await, from("rahasia Rani"));
    // What is gone, hidden, or would tell of another project is not said.
    assert_eq!(make(gudang, task(hidden)).await, Happened::Created);
    assert_eq!(make(gudang, template(private)).await, Happened::Created);
    assert_eq!(make(toko, template(open)).await, Happened::Created);
    assert_eq!(make(gudang, Origin::Unknown).await, Happened::Created);
    rani.act(Command::DeleteTask { task: source }).await;
    assert_eq!(make(gudang, task(source)).await, Happened::Created);

    // The template is deleted before the batch arrives.
    let details = NewDetails {
        origin: Some(template(open)),
        ..NewDetails::default()
    };
    let new = with(gudang, "Terlambat", rani.id, details);
    let id = new.id;
    let tasks = vec![new];
    let answers = at_once(
        &world,
        (dewi, deletes(open)),
        (rani, Command::CreateTasks { tasks }),
    )
    .await;
    assert_eq!(accepted(&answers), 2);
    assert_eq!(world.history(id).await, [Happened::Created]);

    // A field that is deleted meanwhile refuses all of it.
    let field = new_field(gudang, inupm_protocol::FieldKind::Text, "Merek", &[]);
    let field_id = field.id;
    rani.act(Command::AddField(field)).await;
    let value = ValueIn {
        field: field_id,
        value: FieldValue::Text {
            value: "Paus".to_owned(),
        },
    };
    let details = NewDetails {
        values: vec![value],
        ..NewDetails::default()
    };
    let tasks = vec![
        new_task(gudang, "Pertama", rani.id),
        with(gudang, "Kedua", rani.id, details),
    ];
    let ids: Vec<_> = tasks.iter().map(|it| it.id).collect();
    let deletes = Command::DeleteField { field: field_id };
    let makes = Command::CreateTasks { tasks };
    let answers = at_once(&world, (dewi, deletes), (rani, makes)).await;
    assert!(matches!(answers[1].outcome, Outcome::Refused(_)));
    for id in ids {
        assert!(!rani.sees_task(id).await);
    }

    // Undo of several is a batch, and repeating it is harmless.
    let tasks = vec![
        new_task(gudang, "A", rani.id),
        new_task(gudang, "B", rani.id),
    ];
    let ids: Vec<_> = tasks.iter().map(|it| it.id).collect();
    rani.act(Command::CreateTasks { tasks }).await;
    let undo = || {
        let ids = ids.iter();
        batch(
            ids.map(|task| Command::DeleteTask { task: *task })
                .collect(),
        )
    };
    let first = rani.send(&undo()).await;
    assert_eq!(rani.send(&undo()).await.seq, first.seq);
}
