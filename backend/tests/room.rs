//! How much there may be of each thing, and that nothing gets stuck between
//! two neighbours.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{Command, FieldKind, FieldValue, NewOption, Outcome, limits};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

impl World {
    /// Runs `sql` with the workspace, a number, and another ID.
    async fn fill(&self, sql: &'static str, count: usize, of: i64) {
        let query = sqlx::query(sql).bind(i64::from(self.rani.workspace));
        let query = query.bind(i64::try_from(count).unwrap()).bind(of);
        query.execute(&self.pool).await.unwrap();
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everything_ends_somewhere(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let pribadi = rani.project("Pribadi").await;
    let task = rani.plan(gudang, "Pesan rak").await;

    let field = new_field(gudang, FieldKind::Choice, "Ukuran", &["S"]);
    let id = i64::from(field.id);
    rani.act(Command::AddField(field.clone())).await;
    let options = "INSERT INTO field_options (workspace_id, id, field_id, name, color, place)
        SELECT $1, 1000 + n, $3, 'P' || n, 1, 1 + n FROM generate_series(1, $2) AS n";
    world.fill(options, limits::OPTIONS - 1, id).await;
    let option = NewOption {
        id: option_id(),
        name: "XL".to_owned(),
        color: 1,
    };
    let add = Command::AddOption {
        field: field.id,
        option,
    };
    rani.refused(add.clone(), FULL).await;
    let gone = field.options[0].id;
    rani.act(Command::DeleteOption { option: gone }).await;
    rani.act(add).await;
    rani.refused(Command::RestoreOption { option: gone }, FULL)
        .await;

    let fields = "INSERT INTO fields (workspace_id, id, project_id, name, kind, is_shown, rank)
        SELECT $1, 1000 + n, $3, 'K' || n, 'text', false, -n FROM generate_series(1, $2) AS n";
    world.fill(fields, limits::FIELDS - 1, gudang.into()).await;
    let more = || Command::AddField(new_field(gudang, FieldKind::Text, "Satu lagi", &[]));
    rani.refused(more(), FULL).await;
    rani.act(Command::DeleteField { field: field.id }).await;
    rani.act(more()).await;
    let back = Command::RestoreField { field: field.id };
    rani.refused(back, FULL).await;

    let steps = "INSERT INTO task_steps (workspace_id, id, task_id, text, rank)
        SELECT $1, 1000 + n, $3, 'L' || n, -n FROM generate_series(1, $2) AS n";
    let first = rani.step(task, "Ukur").await;
    world.fill(steps, limits::STEPS - 1, task.into()).await;
    rani.refused(adds_step(task, new_step("Lagi"), None), FULL)
        .await;
    rani.act(Command::DeleteStep { step: first }).await;
    rani.act(adds_step(task, new_step("Lagi"), None)).await;
    rani.refused(Command::RestoreStep { step: first }, FULL)
        .await;

    let people = "WITH one AS (
            INSERT INTO accounts (email, name)
            SELECT 'orang' || n || '@rakit.test', 'Orang' FROM generate_series(1, $2) AS n
            RETURNING id
        ), who AS (
            INSERT INTO members (workspace_id, account_id, name, access)
            SELECT $1, id, 'Orang', 'member' FROM one RETURNING id
        )
        INSERT INTO task_helpers (workspace_id, task_id, member_id)
        SELECT $1, $3, id FROM who";
    world.fill(people, limits::HELPERS, task.into()).await;
    rani.refused(helps(task, rani.id, true), FULL).await;

    // Private ones count apart, until they become everyone's.
    let own = rani.make_tag("Milikku", Some(pribadi)).await;
    let other = rani.make_tag("Lain", None).await;
    let tags_here = "INSERT INTO tags (workspace_id, id, name, color, deleted_at)
        SELECT $1, $3 + n, 'T' || $3 + n, 1, CASE WHEN $3 > 100000 THEN now() END
        FROM generate_series(1, $2) AS n";
    world.fill(tags_here, limits::TAGS - 1, 1_000).await;
    rani.refused(creates_tag(tag_id(), "Baru", None), FULL)
        .await;
    rani.refused(tags(task, own, true), FULL).await;
    rani.make_tag("Masih bisa", Some(pribadi)).await;
    // A word that is there already needs no room.
    assert_eq!(rani.make_tag("LAIN", None).await, other);
    rani.act(Command::DeleteTag { tag: other }).await;
    rani.act(tags(task, own, true)).await;
    let back = Command::RestoreTag {
        tag: other,
        from: None,
    };
    // Taking back is never refused for room. `TAGS_EVER` is the end of it.
    rani.act(back).await;
    let ever = limits::TAGS_EVER - limits::TAGS - 1;
    world.fill(tags_here, ever, 200_000).await;
    rani.act(Command::DeleteTag { tag: own }).await;
    rani.refused(creates_tag(tag_id(), "Baru", None), FULL)
        .await;

    let projects = "INSERT INTO projects (workspace_id, id, name, prefix)
        SELECT $1, 5000 + n, 'Proyek ' || n, 'Z' || chr($3::int + n::int / 26) || chr($3::int + n::int % 26)
        FROM generate_series(1, $2) AS n";
    let open = rani.copy().await;
    let open = open.projects().filter(|it| !it.is_private).count();
    world.fill(projects, limits::PROJECTS - open, 65).await;
    let command = Command::CreateProject(new_project("Lagi", "LAGI"));
    rani.refused(command, FULL).await;
}

/// Forty times into the same gap needs new numbers for the whole list.
#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_always_a_place_in_between(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let mut fields = Vec::new();
    for name in ["A", "B", "C"] {
        let new = new_field(gudang, FieldKind::Checkbox, name, &[]);
        fields.push(new.id);
        rani.act(Command::AddField(new)).await;
        rani.act(fills(
            task,
            *fields.last().unwrap(),
            Some(FieldValue::Checked),
        ))
        .await;
    }
    let mut steps = Vec::new();
    for name in ["C", "B", "A"] {
        steps.insert(0, rani.step(task, name).await);
    }
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let mut both = Vec::new();
    for nth in 0..40 {
        // The two others in turn, right behind the first one.
        both.push(Command::PlaceField {
            field: fields[1 + nth % 2],
            after: Some(fields[0]),
        });
        both.push(Command::PlaceStep {
            step: steps[1 + nth % 2],
            after: Some(steps[0]),
        });
    }
    let answer = rani.send(&batch(both)).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    copy.follow_to(&mut live, answer.seq).await;
    copy.must_match(dewi).await;
    let project = copy.projects().find(|it| it.id == gudang).unwrap();
    let seen: Vec<_> = project.fields.iter().map(|it| it.id).collect();
    assert_eq!(seen, [fields[0], fields[2], fields[1]]);
    let seen = &copy.task(task).unwrap().details.steps;
    let seen: Vec<_> = seen.iter().map(|it| it.id).collect();
    assert_eq!(seen, [steps[0], steps[2], steps[1]]);
    let spread = "SELECT count(*) FROM fields WHERE project_id = (SELECT id FROM projects
        WHERE name = 'Gudang' LIMIT 1) AND rank % 4294967296 = 0";
    assert!(world.number(spread).await > 0);
}
