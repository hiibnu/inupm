//! What a member tries who wants to know what is hidden from them, or to keep
//! everyone else from working. Sections 27, 32, and 33 of the contract.
#![cfg(debug_assertions)]

mod common;

use std::time::{Duration, Instant};

use common::{work::*, *};
use inupm_protocol::{
    Command, FieldKind, FieldValue, MemberId, NewDetails, Outcome, ProjectId, RelationKind, Repeat,
    StageId, StageKind, TagId, TaskField, TaskId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// What a task says in a project that it left is told by no answer.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_guesses_what_a_task_said_elsewhere(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let field = new_field(own, FieldKind::Number, "Gaji", &[]);
    let salary = field.id;
    rani.act(Command::AddField(field)).await;
    let task = rani.plan(own, "Bayar").await;
    let is = |value| Some(FieldValue::Number { value });
    rani.act(fills(task, salary, is(700))).await;
    rani.act(moves(task, own, gudang)).await;
    let guess = |to, only_if| Command::ChangeTask {
        task,
        to: TaskField::Value {
            field: salary,
            value: to,
        },
        only_if,
    };
    let if_it_is = |value| {
        Some(TaskField::Value {
            field: salary,
            value,
        })
    };
    let wrong = dewi.try_to(guess(is(1), None)).await;
    assert_eq!(wrong, dewi.try_to(guess(is(700), None)).await);
    // Nothing is taken away, whether there is something or not.
    assert_eq!(dewi.try_to(guess(None, None)).await, Outcome::Accepted);
    let wrong = dewi.try_to(guess(is(1), if_it_is(is(2)))).await;
    let right = dewi.try_to(guess(is(1), if_it_is(is(700)))).await;
    assert_eq!(wrong, right);

    // It is still there for whoever brings the task back.
    rani.act(moves(task, gudang, own)).await;
    let values = rani.see(task).await.details.values;
    assert_eq!(values[0].value, is(700).unwrap());
}

/// Deleted ones stay for good, because old tasks and their history name them.
#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_an_end_to_statuses_and_choices(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let field = new_field(gudang, FieldKind::Choice, "Ukuran", &["Besar"]);
    let size = field.id;
    rani.act(Command::AddField(field)).await;
    world
        .sql(
            "INSERT INTO stages (workspace_id, id, project_id, kind, name, place, deleted_at, replaced_by)
            SELECT $1, 500000 + n, $2, 'done', 'lama ' || n, 100 + n, now(), $2 * 10
            FROM generate_series(1, 994) AS n",
            gudang,
        )
        .await;
    world
        .sql(
            "INSERT INTO field_options (workspace_id, field_id, id, name, color, place, deleted_at)
            SELECT $1, $2, 500000 + n, 'lama ' || n, 1, 100 + n, now()
            FROM generate_series(1, 998) AS n",
            size,
        )
        .await;
    let adds = |name: &str| Command::AddOption {
        field: size,
        option: inupm_protocol::NewOption {
            id: option_id(),
            name: name.to_owned(),
            color: 1,
        },
    };
    let stage = |name| Command::AddStage(new_stage(gudang, StageKind::Done, name));
    rani.do_all(vec![stage("Seribu"), adds("Seribu")]).await;
    rani.refused(stage("Lagi"), FULL).await;
    rani.refused(adds("Lagi"), FULL).await;
}

/// Nobody else can do anything while a batch runs, so no batch runs for long,
/// and whoever sends such ones waits longer than the others.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_keeps_the_others_waiting(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Awal").await;
    // As if there was much to do for each of them.
    let slow = "CREATE FUNCTION slow() RETURNS trigger LANGUAGE plpgsql AS
        $$ BEGIN PERFORM pg_sleep(0.5); RETURN NEW; END $$";
    let trigger = "CREATE TRIGGER slow BEFORE UPDATE OF title ON tasks
        FOR EACH ROW EXECUTE FUNCTION slow()";
    for sql in [slow, trigger] {
        sqlx::query(sql).execute(&world.pool).await.unwrap();
    }
    let commands = (0..30).map(|nth| sets(task, title(&format!("Judul {nth}"))));
    let long = batch(commands.collect());
    let began = Instant::now();
    let answer = rani.send(&long).await;
    assert!(began.elapsed() < Duration::from_secs(13), "{began:?}");
    let Outcome::Refused(refusal) = answer.outcome else {
        panic!("it all happened");
    };
    assert_eq!(refusal.reason, FULL);
    assert!((15..25).contains(&refusal.command), "{refusal:?}");
    assert_eq!(rani.see(task).await.title, "Awal");
    // 1,000 less than the 600 that one has.
    let (status, _) = rani.post(&batch(vec![tags(task, tag_id(), true)])).await;
    assert_eq!(status, 429);
    dewi.comment(task, "Aku tidak menunggu").await;
}

/// What the storm below blows about. Few, so that everyone means the same.
struct Things {
    projects: Vec<ProjectId>,
    stages: Vec<StageId>,
    tasks: Vec<TaskId>,
    tags: Vec<TagId>,
}

/// One command that does not care what anyone else does.
fn gust(dice: &mut Dice, it: &Things, me: MemberId) -> Command {
    let [task, other] = [0; 2].map(|_| dice.pick(&it.tasks).unwrap());
    let [project, from] = [0; 2].map(|_| dice.pick(&it.projects).unwrap());
    let [stage, into] = [0; 2].map(|_| dice.pick(&it.stages).unwrap());
    let [tag, second] = [0; 2].map(|_| dice.pick(&it.tags).unwrap());
    let is_on = dice.roll(2) == 0;
    match dice.roll(24) {
        0 | 1 => {
            let mut new = with(project, "Lagi", me, NewDetails::default());
            new.id = task;
            Command::CreateTask(new)
        }
        2 if is_on => Command::DeleteTask { task },
        2 | 3 => Command::RestoreTask { task },
        4 | 5 => moves(task, from, project),
        6 | 7 => joins(task, is_on.then_some(other)),
        8 | 9 => relates(task, other, Some(RelationKind::Blocks)),
        10 => relates(task, other, None),
        11 | 12 => to_stage(task, stage),
        13 => repeats(task, Some(Repeat::Day)),
        14 | 15 if dice.roll(4) > 0 => Command::DeleteStage { stage, into },
        14 | 15 => Command::RestoreStage { stage },
        16 => archives(project, is_on),
        17 => creates_tag(tag_id(), ["satu", "dua"][dice.roll(2)], None),
        18 => Command::MergeTag { tag, into: second },
        19 if is_on => Command::DeleteTag { tag },
        19 => Command::RestoreTag { tag, from: None },
        20 => renames_tag(tag, ["Satu", "Dua", "Tiga"][dice.roll(3)]),
        21 => tags(task, tag, is_on),
        _ => repeats(task, Some(Repeat::Week)),
    }
}

/// Everything at once and without a look at what is there, while what was
/// deleted goes for good. No answer is an error, nothing waits for ever, and
/// what must be true still is.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_storm_breaks_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let projects = vec![
        rani.project("Gudang").await,
        rani.make_project("Toko", "TK").await,
        rani.make_project("Kantor", "KT").await,
    ];
    // All that the workspace had is closed but these.
    for other in rani.copy().await.projects() {
        if !other.is_private && !projects.contains(&other.id) {
            rani.act(archives(other.id, true)).await;
        }
    }
    let stages = projects.iter().flat_map(|it| {
        let kinds = [0, 1, 4];
        kinds.map(|kind| stage(*it, kind))
    });
    let mut things = Things {
        stages: stages.collect(),
        tasks: (0..24).map(|_| task_id()).collect(),
        tags: Vec::new(),
        projects,
    };
    for name in ["satu", "dua", "tiga", "empat"] {
        things.tags.push(rani.make_tag(name, None).await);
    }
    // Two of the kinds that no project can be without.
    for project in things.projects.clone() {
        for kind in [StageKind::NotStarted, StageKind::Done] {
            let new = new_stage(project, kind, &format!("{kind:?}"));
            things.stages.push(new.id);
            rani.act(Command::AddStage(new)).await;
        }
    }
    for (nth, id) in things.tasks.iter().enumerate() {
        let mut new = new_task(things.projects[nth % 3], "Awal", rani.id);
        new.id = *id;
        new.details.repeat = Some(Repeat::Week);
        rani.act(Command::CreateTask(new)).await;
    }
    let lane = async |person: &Person, seed: u64| {
        let mut dice = Dice(seed);
        let (mut accepted, mut closed) = (0, 0);
        for _ in 0..120 {
            let commands = (0..=dice.roll(4) / 3).map(|_| gust(&mut dice, &things, person.id));
            let sent = batch(commands.collect());
            if person.send(&sent).await.outcome == Outcome::Accepted {
                accepted += 1;
                let mut all = sent.commands.iter();
                closed += usize::from(all.any(|it| matches!(it, Command::DeleteStage { .. })));
            }
        }
        (accepted, closed)
    };
    let ages = async {
        for _ in 0..3 {
            let mut held = world.hold().await;
            let old = "UPDATE tasks SET deleted_at = deleted_at - interval '31 days'
                WHERE deleted_at IS NOT NULL";
            sqlx::query(old).execute(&mut *held).await.unwrap();
            held.commit().await.unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        0
    };
    let done = tokio::join!(
        lane(rani, 1),
        lane(rani, 2),
        lane(dewi, 3),
        lane(dewi, 4),
        lane(budi, 5),
        lane(budi, 6),
        ages
    );
    let lanes = [done.0, done.1, done.2, done.3, done.4, done.5];
    let accepted: usize = lanes.iter().map(|it| it.0).sum();
    assert!(accepted > 120, "{accepted} of 720");
    // Counted here, because by the end each of them may be open again.
    assert!(lanes.iter().any(|it| it.1 > 0), "no status was deleted");
    // Otherwise the rest would say nothing.
    let much = "SELECT jsonb_build_array((SELECT count(*) FROM task_relations),
        (SELECT count(*) FROM follow_ups), (SELECT count(*) FROM tasks WHERE whole_id > 0),
        (SELECT count(*) FROM tags WHERE merged_into > 0))";
    let query = sqlx::query_scalar::<_, sqlx::types::Json<Vec<i64>>>(much);
    let much = query.fetch_one(&world.pool).await.unwrap();
    assert!(!much.contains(&0), "{much:?}");
    for (wrong, sql) in WRONG {
        assert_eq!(world.number(sql).await, 0, "{wrong}");
    }
    // It still works for everyone.
    for person in [rani, dewi, budi] {
        person.copy().await;
    }
}

const WRONG: [(&str, &str); 11] = [
    (
        "a deadlock",
        "SELECT deadlocks FROM pg_stat_database WHERE datname = current_database()",
    ),
    (
        "a circle",
        "WITH RECURSIVE pairs AS (
            SELECT CASE kind WHEN 'low_blocks' THEN low_id ELSE high_id END AS a,
                CASE kind WHEN 'low_blocks' THEN high_id ELSE low_id END AS b
            FROM task_relations r WHERE kind <> 'related' AND NOT EXISTS (
                SELECT 1 FROM tasks t WHERE t.workspace_id = r.workspace_id
                    AND t.id IN (low_id, high_id) AND t.deleted_at IS NOT NULL)
        ), ways AS (
            SELECT a, b FROM pairs
            UNION SELECT ways.a, pairs.b FROM ways JOIN pairs ON pairs.a = ways.b
        ) SELECT count(*) FROM ways WHERE a = b",
    ),
    (
        "a part of a part",
        "SELECT count(*) FROM tasks p JOIN tasks w ON w.workspace_id = p.workspace_id
            AND w.id = p.whole_id WHERE w.whole_id IS NOT NULL OR w.project_id <> p.project_id",
    ),
    (
        "two next ones",
        "SELECT count(*) FROM (SELECT 1 FROM follow_ups WHERE NOT is_over
            GROUP BY workspace_id, finished_id HAVING count(*) > 1) it",
    ),
    (
        "a series in two places",
        "SELECT count(*) FROM follow_ups f
            JOIN tasks a ON a.workspace_id = f.workspace_id AND a.id = f.finished_id
            JOIN tasks b ON b.workspace_id = f.workspace_id AND b.id = f.next_id
        WHERE a.repeat IS NOT NULL AND b.repeat IS NOT NULL AND f.is_over
            AND a.deleted_at IS NULL AND b.deleted_at IS NULL AND a.project_id = b.project_id",
    ),
    (
        "a number above the last one, or that nobody has",
        "SELECT count(*) FROM tasks t JOIN projects p ON p.workspace_id = t.workspace_id
            AND p.id = t.project_id WHERE t.number > p.last_number OR NOT EXISTS (
                SELECT 1 FROM task_keys k WHERE k.workspace_id = t.workspace_id
                    AND k.task_id = t.id AND k.project_id = t.project_id
                    AND k.number = t.number)",
    ),
    (
        "one word for two tags",
        "SELECT count(*) FROM (SELECT 1 FROM tags WHERE is_live
            GROUP BY workspace_id, keeper_id, folded(name) HAVING count(*) > 1) it",
    ),
    (
        "a tag that means itself in the end",
        "WITH RECURSIVE ways AS (
            SELECT workspace_id, id, merged_into AS b FROM tags WHERE merged_into IS NOT NULL
            UNION SELECT w.workspace_id, w.id, t.merged_into FROM ways w JOIN tags t
                ON t.workspace_id = w.workspace_id AND t.id = w.b
            WHERE t.merged_into IS NOT NULL
        ) SELECT count(*) FROM ways WHERE id = b",
    ),
    (
        "a project where no work begins or ends",
        "SELECT count(*) FROM projects p WHERE (
            SELECT count(DISTINCT kind) FROM stages s WHERE s.workspace_id = p.workspace_id
                AND s.project_id = p.id AND s.deleted_at IS NULL
                AND kind IN ('not_started', 'done')) < 2",
    ),
    (
        "no open project",
        "SELECT count(*) FROM workspaces w WHERE NOT EXISTS (SELECT 1 FROM projects p
            WHERE p.workspace_id = w.id AND p.keeper_id IS NULL AND NOT p.is_archived)",
    ),
    (
        "a task in a status that is not there",
        "SELECT count(*) FROM tasks t WHERE deleted_at IS NULL AND NOT EXISTS (
            SELECT 1 FROM stages s WHERE s.workspace_id = t.workspace_id AND s.id = t.stage_id
                AND s.project_id = t.project_id AND s.deleted_at IS NULL)",
    ),
];

/// Whatever someone puts into a command, the answer is no error of the server.
#[sqlx::test(migrator = "MIGRATOR")]
async fn odd_values_are_refused_and_no_more(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let number = new_field(gudang, FieldKind::Number, "Jumlah", &[]);
    let day = new_field(gudang, FieldKind::Date, "Hari", &[]);
    let text = new_field(gudang, FieldKind::Text, "Teks", &[]);
    let ids = [number.id, day.id, text.id];
    for field in [number, day, text] {
        rani.act(Command::AddField(field)).await;
    }
    let task = rani.plan(gudang, "Awal").await;
    let step = rani.step(task, "Satu").await;
    let tag = rani.make_tag("satu", None).await;
    let odd = [
        "\0",
        "a\0b",
        "\u{202e}a\u{200b}",
        "\u{feff}",
        "\r\n\t",
        "İ ß ﬀ",
        "%_\\'\"",
    ];
    let mut commands = Vec::new();
    for odd in odd {
        let text = |value: &str| {
            Some(FieldValue::Text {
                value: value.to_owned(),
            })
        };
        let mut plan = plan_of(odd, rani.id);
        plan.description = odd.to_owned();
        let mut new = with(gudang, odd, rani.id, NewDetails::default());
        new.description = odd.to_owned();
        new.details.steps.push(new_step(odd));
        commands.extend([
            sets(task, title(odd)),
            sets(
                task,
                TaskField::Description {
                    value: odd.to_owned(),
                },
            ),
            fills(task, ids[2], text(odd)),
            Command::AddComment(new_comment(task, odd, &[])),
            sets_step(
                step,
                inupm_protocol::StepField::Text {
                    value: odd.to_owned(),
                },
            ),
            creates_tag(tag_id(), odd, None),
            renames_tag(tag, odd),
            renames_project(gudang, odd),
            Command::AddStage(new_stage(gudang, StageKind::Done, odd)),
            Command::AddField(new_field(gudang, FieldKind::Choice, odd, &[odd])),
            Command::SaveTemplate(new_template(gudang, odd, vec![plan])),
            Command::CreateTask(new),
            Command::CreateProject(new_project(odd, "ZZ")),
            Command::CreateProject(new_project("Lain", odd)),
        ]);
    }
    for value in [i64::MIN, i64::MAX] {
        commands.push(fills(task, ids[0], Some(FieldValue::Number { value })));
    }
    for day in [
        inupm_protocol::Day::new(0).unwrap(),
        inupm_protocol::Day::LAST,
    ] {
        commands.push(fills(task, ids[1], Some(FieldValue::Date { day })));
        commands.push(is_due(task, Some(day.get()), Some(day.get())));
        commands.push(repeats(task, Some(Repeat::Month { day: 31 })));
        commands.push(to_stage(task, stage(gudang, 4)));
        commands.push(to_stage(task, stage(gudang, 0)));
    }
    let highest = ProjectId::new(ProjectId::LIMIT - 1).unwrap();
    for (nth, id) in [1, highest.get(), highest.get() / 10, highest.get() / 10 - 1]
        .into_iter()
        .enumerate()
    {
        let mut new = new_project(
            &format!("Besar {nth}"),
            &format!("X{}", ["A", "B", "C", "D"][nth]),
        );
        new.id = ProjectId::new(id).unwrap();
        commands.push(Command::CreateProject(new));
    }
    for colour in [0, u64::MAX >> 1, u64::MAX] {
        commands.push(Command::CreateTag {
            id: tag_id(),
            name: format!("warna {colour}").chars().take(20).collect(),
            color: colour,
            private_in: None,
        });
    }
    for command in commands {
        let (status, body) = rani.post(&batch(vec![command.clone()])).await;
        assert!(matches!(status, 200 | 400), "{status} {body} {command:?}");
    }
    rani.copy().await;
}
