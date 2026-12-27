//! Tasks that change their project, and what that shows and hides. Section 38
//! of the contract, and the races of sections 35 to 38.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    Command, FieldKind, FieldValue, Happened, KeyIn, ProjectId, RelationKind, Scope, StageKind,
    StepField, TaskField, TaskId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

async fn at(person: &Person, task: TaskId) -> (ProjectId, u32) {
    let task = person.see(task).await;
    (task.project, task.number)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_goes_with_everything_and_comes_back_as_it_was(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let field = new_field(gudang, FieldKind::Checkbox, "Lunas", &[]);
    let (field, command) = (field.id, Command::AddField(field));
    rani.act(command).await;
    let whole = rani.plan(gudang, "Buka gudang").await;
    let part = rani.part(gudang, whole, "Pesan rak").await;
    let gone = rani.part(gudang, whole, "Batal").await;
    let other = rani.plan(gudang, "Bayar").await;
    let step = rani.step(part, "Ukur").await;
    let tag = rani.make_tag("Rak", None).await;
    rani.do_all(vec![
        tags(part, tag, true),
        helps(part, dewi.id, true),
        fills(part, field, Some(FieldValue::Checked)),
        relates(other, part, Some(RelationKind::BlockedBy)),
        to_stage(part, stage(gudang, 3)),
        Command::DeleteTask { task: gone },
    ])
    .await;
    let before = [rani.see(whole).await, rani.see(part).await];
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let seq = rani.act(moves(whole, gudang, toko)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    let there = copy.task(part).unwrap();
    assert_eq!((there.project, there.number), (toko, 2));
    assert_eq!(there.stage, stage(toko, 3), "the same kind");
    assert_eq!(
        there.details.former,
        [KeyIn {
            project: gudang,
            number: 2
        }]
    );
    assert_eq!(there.details.steps[0].id, step);
    assert_eq!(
        (there.details.tags.len(), there.details.helpers.len()),
        (1, 1)
    );
    assert!(there.details.values.is_empty(), "its field stayed behind");
    let related = copy.task(other).unwrap().details.relations[0];
    assert_eq!((related.other, related.project), (part, toko));
    let entries = world.history(whole).await;
    let from = KeyIn {
        project: gudang,
        number: 1,
    };
    let to = KeyIn {
        project: toko,
        number: 1,
    };
    let moved = Happened::Project {
        from: Some(from),
        to: Some(to),
    };
    assert_eq!(entries.last(), Some(&moved));

    // What was deleted stayed, and stands by itself if it comes back.
    rani.act(Command::RestoreTask { task: gone }).await;
    let seen = rani.see(gone).await;
    assert_eq!((seen.project, seen.details.whole), (gudang, None));
    // An old undo, or a second person with an old screen: nothing.
    let third = rani.make_project("Kios", "KS").await;
    dewi.act(moves(whole, gudang, third)).await;
    assert_eq!(at(rani, whole).await, (toko, 1));
    dewi.refused(moves(whole, toko, toko), INVALID).await;
    dewi.refused(moves(whole, toko, project_id()), UNAVAILABLE)
        .await;
    let new = rani.plan(gudang, "Baru").await;
    assert_eq!(rani.see(new).await.number, 5, "no number is given twice");

    // Back: the same numbers, statuses, and values.
    world.let_time_pass().await;
    let seq = rani.act(moves(whole, toko, gudang)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    for old in before {
        let now = copy.task(old.id).unwrap();
        assert_eq!((now.number, now.stage), (old.number, old.stage));
        assert_eq!(now.details.values, old.details.values);
        assert_eq!(now.details.relations, old.details.relations);
        assert_eq!(now.details.former[0].project, toko);
    }

    // A part that goes alone leaves its whole, and undo puts it back.
    rani.act(moves(part, gudang, toko)).await;
    let seen = rani.see(part).await;
    assert_eq!((seen.number, seen.details.whole), (2, None));
    let entries = world.history(whole).await;
    assert!(matches!(entries.last(), Some(Happened::PartRemoved { .. })));
    let sent = batch(vec![moves(part, toko, gudang), joins(part, Some(whole))]);
    rani.send(&sent).await;
    let seen = rani.see(part).await;
    assert_eq!((seen.number, seen.details.whole), (2, Some(whole)));
    rani.act(archives(toko, true)).await;
    rani.refused(moves(whole, gudang, toko), UNAVAILABLE).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_moved_task_finds_the_status_that_fits(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let task = rani.plan(gudang, "Kirim rak").await;
    let sent = new_stage(gudang, StageKind::InReview, "Dicek");
    let (checked, command) = (sent.id, Command::AddStage(sent));
    rani.act(command).await;
    rani.act(to_stage(task, checked)).await;
    rani.act(moves(task, gudang, toko)).await;
    let landed = rani.see(task).await.stage;
    let seen = rani.sees_project(toko).await;
    let kind = seen.stages.iter().find(|it| it.id == landed).unwrap().kind;
    assert_eq!(kind, StageKind::InReview);
    // While it was away its old status was deleted: what stands for that one.
    let into = stage(gudang, 2);
    let command = Command::DeleteStage {
        stage: checked,
        into,
    };
    rani.act(command).await;
    rani.act(moves(task, toko, gudang)).await;
    assert_eq!(rani.see(task).await.stage, into);
    // Someone went on with it there: the kind that it has now.
    rani.act(moves(task, gudang, toko)).await;
    rani.act(to_stage(task, stage(toko, 4))).await;
    let finished = rani.see(task).await.details.finished_at;
    rani.act(moves(task, toko, gudang)).await;
    let seen = rani.see(task).await;
    assert_eq!(seen.stage, stage(gudang, 4));
    assert_eq!(seen.details.finished_at, finished);
    // There is no status of its kind: another one for work under way.
    let checks = rani.sees_project(toko).await.stages;
    let checks = checks
        .into_iter()
        .filter(|it| it.kind == StageKind::InReview);
    for check in checks {
        let into = stage(toko, 1);
        let command = Command::DeleteStage {
            stage: check.id,
            into,
        };
        rani.act(command).await;
    }
    let other = rani.plan(gudang, "Dicek").await;
    let review = new_stage(gudang, StageKind::InReview, "Dicek lagi");
    let (review, command) = (review.id, Command::AddStage(review));
    rani.act(command).await;
    rani.act(to_stage(other, review)).await;
    rani.act(moves(other, gudang, toko)).await;
    assert_eq!(rani.see(other).await.stage, stage(toko, 1));
}

/// The second rule: what was private stays so until its keeper shows it, and
/// what others had to do with can not be taken from them.
#[sqlx::test(migrator = "MIGRATOR")]
async fn into_a_private_project_and_out_of_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let pribadi = rani.project("Pribadi").await;
    let umum = rani.channel("umum").await;
    let tag = rani.make_tag("Kejutan", Some(pribadi)).await;
    let own = rani.plan(pribadi, "Pesta rahasia").await;
    let part = rani.part(pribadi, own, "Kue rahasia").await;
    let friend = rani.plan(pribadi, "Teman rahasia").await;
    let step = rani.step(part, "Pesan kue").await;
    rani.do_all(vec![
        tags(part, tag, true),
        relates(own, friend, Some(RelationKind::Related)),
        sets(own, title("Pesta")),
    ])
    .await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    for command in [
        moves(own, pribadi, gudang),
        sets(own, title("x")),
        to_stage(own, stage(gudang, 1)),
        joins(own, None),
        helps(own, dewi.id, true),
        tags(own, tag, true),
        adds_step(own, new_step("x"), None),
        sets_step(step, StepField::Done { is_done: true }),
        Command::DeleteStep { step },
        Command::DeleteTask { task: own },
        Command::RestoreTask { task: own },
        Command::PlaceTask {
            task: own,
            after: None,
        },
        Command::CreateTask(new_task(pribadi, "x", dewi.id)),
    ] {
        dewi.refused(command.clone(), UNAVAILABLE).await;
        world.sari.refused(command, UNAVAILABLE).await;
    }
    let seq = rani.act(sets(own, title("Pesta kantor"))).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    for word in [
        "Pesta",
        "ahasia",
        "Kejutan",
        "Pesan kue",
        &own.get().to_string(),
    ] {
        assert!(!live.heard.contains(word), "{word}");
    }

    // Shown to everyone, with its tag and without its private relation. The
    // private one that it had to do with is not named.
    let seq = rani.act(moves(own, pribadi, gudang)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    let seen = copy.task(own).unwrap();
    assert_eq!((seen.title.as_str(), seen.number), ("Pesta kantor", 1));
    assert!(seen.details.former.is_empty() && seen.details.relations.is_empty());
    assert_eq!(copy.task(part).unwrap().details.tags, [tag]);
    assert_eq!(copy.tag(tag).unwrap().private_in, None);
    assert!(!live.heard.contains(&friend.get().to_string()));
    assert_eq!(rani.see(own).await.details.former.len(), 1);
    // What happened before is marked as hers, and moving out is not.
    let kept = "SELECT count(*) FROM task_changes WHERE keeper_id IS NOT NULL
        AND what->>'what' = 'project'";
    assert_eq!(world.number(kept).await, 0);
    let marked = "SELECT count(*) FROM task_changes WHERE keeper_id IS NOT NULL
        AND what->>'what' <> 'project'";
    assert!(world.number(marked).await > 3);

    // Back into it, as long as nobody else had to do with it.
    let seq = rani.act(moves(own, gudang, pribadi)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;
    assert!(copy.task(own).is_none() && copy.task(part).is_none());
    assert_eq!(at(rani, own).await, (pribadi, 1));
    let shared = rani.plan(gudang, "Bersama").await;
    let into = || moves(shared, gudang, pribadi);
    // Not into that of someone else, which nobody knows of.
    let theirs = dewi.copy().await;
    let theirs = theirs.projects().find(|it| it.is_private).unwrap().id;
    rani.refused(moves(shared, gudang, theirs), UNAVAILABLE)
        .await;
    dewi.refused(moves(shared, gudang, theirs), UNAVAILABLE)
        .await;
    let owner = |value| sets(shared, TaskField::Owner { value });
    // Each thing alone that ties it to others, and then taken away again.
    let other = rani.plan(gudang, "Lain").await;
    let step = rani.step(shared, "Ukur").await;
    let of_step = |value| sets_step(step, StepField::Owner { value });
    for (tie, untie) in [
        (owner(dewi.id), owner(rani.id)),
        (helps(shared, dewi.id, true), helps(shared, dewi.id, false)),
        (of_step(Some(dewi.id)), of_step(None)),
        (
            relates(shared, other, Some(RelationKind::Blocks)),
            relates(shared, other, None),
        ),
    ] {
        rani.act(tie).await;
        rani.refused(into(), UNAVAILABLE).await;
        rani.act(untie).await;
    }
    // A message about it, until that is deleted.
    let message = message_id();
    rani.act(says(message, umum, "Lihat ini")).await;
    let query = "UPDATE messages SET task_id = $1, shares_task = true, shared_key = 'GD-1', shared_title = 'Bersama'
        WHERE id = $2";
    let query = sqlx::query(query).bind(i64::from(shared));
    query
        .bind(i64::from(message))
        .execute(&world.pool)
        .await
        .unwrap();
    rani.refused(into(), UNAVAILABLE).await;
    // One that moves tells of every message about it.
    let toko = rani.make_project("Toko", "TK").await;
    let seq = rani.act(moves(shared, gudang, toko)).await;
    copy.follow_to(&mut live, seq).await;
    let query = "SELECT count(*) FROM events WHERE kind = 'message' AND record_id = $1";
    let query = sqlx::query_scalar::<_, i64>(query).bind(i64::from(message));
    assert_eq!(query.fetch_one(&world.pool).await.unwrap(), 2);
    rani.act(moves(shared, toko, gudang)).await;
    rani.act(Command::DeleteMessage { message }).await;
    rani.act(into()).await;
    let named = "SELECT count(*) FROM messages WHERE task_id IS NOT NULL";
    assert_eq!(world.number(named).await, 0);
    // Someone else changed it once: it is theirs too.
    let touched = rani.plan(gudang, "Disentuh").await;
    dewi.act(sets(touched, title("Disentuh Dewi"))).await;
    rani.refused(moves(touched, gudang, pribadi), UNAVAILABLE)
        .await;
}

/// The third rule: a guest hears of a project only while they see it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_guest_sees_no_trace_of_another_project(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let gudang = rani.project("Gudang").await;
    let rahasia = rani.make_project("Proyek X", "PX").await;
    world.make_guest(budi).await;
    let umum = rani.channel("umum").await;
    world.link(umum, gudang).await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let seen = rani.plan(gudang, "Terlihat").await;
    let hidden = rani.plan(rahasia, "Tersembunyi").await;
    let step = rani.step(hidden, "Langkah").await;
    let tied = Some(RelationKind::BlockedBy);
    rani.act(relates(seen, hidden, tied)).await;
    for command in [
        relates(seen, hidden, None),
        moves(seen, gudang, rahasia),
        moves(hidden, rahasia, gudang),
        joins(seen, Some(hidden)),
        sets(hidden, title("x")),
        helps(hidden, budi.id, true),
        sets_step(step, StepField::Done { is_done: true }),
        Command::PlaceTask {
            task: seen,
            after: Some(hidden),
        },
    ] {
        budi.refused(command, UNAVAILABLE).await;
    }
    let trip = rani.plan(rahasia, "Mampir").await;
    let seq = rani.act(moves(trip, rahasia, gudang)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;
    let details = &copy.task(seen).unwrap().details;
    assert_eq!(details.relations, []);
    assert_eq!(copy.task(trip).unwrap().details.former, []);
    for word in ["Proyek X", "Tersembunyi", &hidden.get().to_string()] {
        assert!(!live.heard.contains(word), "{word}");
    }
    assert!(
        !live
            .heard
            .contains(&format!("\"project\":{}", rahasia.get()))
    );
    // Out of the only project that they see: all of it is gone.
    let seq = rani.act(moves(trip, gudang, rahasia)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.task(trip).is_none());
    let seq = rani
        .act(Command::RemoveFromChannel {
            conversation: umum,
            member: budi.id,
        })
        .await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;
    assert!(!copy.has(Scope::Project { id: gudang }));
    assert!(copy.task(seen).is_none());
}

/// The tables of races in sections 35 to 38.
#[sqlx::test(migrator = "MIGRATOR")]
async fn two_arrange_tasks_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let toko = rani.make_project("Toko", "TK").await;
    let kios = rani.make_project("Kios", "KS").await;
    let plan = async |name| rani.plan(gudang, name).await;

    // Two numbers.
    let ids = [
        new_task(toko, "Satu", rani.id),
        new_task(toko, "Dua", dewi.id),
    ];
    let [one, two] = ids.map(Command::CreateTask);
    let answers = at_once(&world, (rani, one), (dewi, two)).await;
    assert_eq!(accepted(&answers), 2);
    let numbers = "SELECT count(DISTINCT number) FROM tasks WHERE title IN ('Satu', 'Dua')";
    assert_eq!(world.number(numbers).await, 2);

    // Two halves of a circle.
    let waits = Some(RelationKind::BlockedBy);
    let [a, b, c] = [plan("A").await, plan("B").await, plan("C").await];
    let first = (rani, relates(a, b, waits));
    let answers = at_once(&world, first, (dewi, relates(b, a, waits))).await;
    // The same pair: the second one turns it around, and no circle is left.
    assert_eq!(accepted(&answers), 2);
    assert_eq!(rani.see(a).await.details.relations.len(), 1);
    rani.act(relates(a, b, waits)).await;
    let first = (rani, relates(b, c, waits));
    let answers = at_once(&world, first, (dewi, relates(c, a, waits))).await;
    assert_eq!(accepted(&answers), 1);

    // A part of what becomes a part itself, and each a part of the other.
    let [a, b, c] = [plan("A").await, plan("B").await, plan("C").await];
    let first = (rani, joins(a, Some(b)));
    let answers = at_once(&world, first, (dewi, joins(b, Some(c)))).await;
    assert_eq!(accepted(&answers), 1);
    let [a, b] = [plan("A").await, plan("B").await];
    let first = (rani, joins(a, Some(b)));
    let answers = at_once(&world, first, (dewi, joins(b, Some(a)))).await;
    assert_eq!(accepted(&answers), 1);

    for is_first in [true, false] {
        let both = async |rani_does, dewi_does| {
            let [mine, theirs] = [(rani, rani_does), (dewi, dewi_does)];
            let answers = if is_first {
                at_once(&world, mine, theirs).await
            } else {
                at_once(&world, theirs, mine).await
            };
            accepted(&answers)
        };
        let later = if is_first { 1 } else { 2 };

        // Joining what is being deleted.
        let [a, whole] = [plan("A").await, plan("B").await];
        let delete = Command::DeleteTask { task: whole };
        assert_eq!(both(delete, joins(a, Some(whole))).await, later);
        let seen = dewi.see(a).await.details.whole;
        assert_eq!(seen, (!is_first).then_some(whole));

        // Moved against renamed, and against a status of the old project.
        let task = plan("Pindah").await;
        let went = moves(task, gudang, toko);
        assert_eq!(both(went, sets(task, title("Baru"))).await, 2);
        let seen = rani.see(task).await;
        assert_eq!((seen.project, &*seen.title), (toko, "Baru"));
        let task = plan("Pindah").await;
        let went = moves(task, gudang, toko);
        let set = to_stage(task, stage(gudang, 3));
        assert_eq!(both(went, set).await, later);
        let kind = if is_first { 0 } else { 3 };
        assert_eq!(rani.see(task).await.stage, stage(toko, kind));

        // To two different projects: it is where the first one put it.
        let task = plan("Pindah").await;
        let [one, two] = [toko, kios].map(|to| moves(task, gudang, to));
        assert_eq!(both(one, two).await, 2);
        let to = if is_first { toko } else { kios };
        assert_eq!(at(rani, task).await.0, to);

        // The move of a whole against a new part.
        let whole = plan("Induk").await;
        let details = inupm_protocol::NewDetails {
            whole: Some(whole),
            ..Default::default()
        };
        let part = with(gudang, "Bagian", dewi.id, details);
        let id = part.id;
        let went = moves(whole, gudang, toko);
        assert_eq!(both(went, Command::CreateTask(part)).await, later);
        if !is_first {
            assert_eq!(at(rani, id).await.0, toko);
        }

        // Into Pribadi against someone who begins to have to do with it.
        let pribadi = rani.project("Pribadi").await;
        let task = plan("Milikku").await;
        let hide = moves(task, gudang, pribadi);
        assert_eq!(both(hide, helps(task, dewi.id, true)).await, 1);
        assert_eq!(dewi.sees_task(task).await, !is_first);

        // Ticked twice: one entry.
        let task = plan("Centang").await;
        let step = rani.step(task, "Ukur").await;
        world.let_time_pass().await;
        let tick = || sets_step(step, StepField::Done { is_done: true });
        assert_eq!(both(tick(), tick()).await, 2);
        let entries = world.history(task).await;
        let ticked = entries.iter();
        let ticked = ticked.filter(|it| matches!(it, Happened::StepDone { .. }));
        assert_eq!(ticked.count(), 1);

        // Two reorder the steps, and one of the neighbours goes.
        let [x, y] = [rani.step(task, "X").await, rani.step(task, "Y").await];
        let place = |step, after| Command::PlaceStep { step, after };
        let mine = place(step, None);
        assert_eq!(both(mine, place(y, Some(x))).await, 2);
        let steps = dewi.see(task).await.details.steps;
        let steps: Vec<_> = steps.iter().map(|it| it.id).collect();
        assert_eq!(steps, [step, x, y]);
        let gone = Command::DeleteStep { step: x };
        assert_eq!(both(gone, place(step, Some(x))).await, 2);
        let steps = dewi.see(task).await.details.steps;
        let steps: Vec<_> = steps.iter().map(|it| it.id).collect();
        assert_eq!(steps, [step, y]);

        // One helper on, another one off.
        let budi = world.budi.id;
        rani.act(helps(task, budi, true)).await;
        let off = helps(task, budi, false);
        assert_eq!(both(helps(task, dewi.id, true), off).await, 2);
        assert_eq!(dewi.see(task).await.details.helpers, [dewi.id]);
        // A task is deleted against everything that changes it.
        let delete = Command::DeleteTask { task };
        assert_eq!(both(delete, helps(task, budi, true)).await, later);
        // Its order in the list against that of another one.
        let [a, b] = [plan("A").await, plan("B").await];
        let behind = |task, after| Command::PlaceTask { task, after };
        assert_eq!(both(behind(a, Some(b)), behind(b, None)).await, 2);
        let copy = dewi.copy().await;
        let order: Vec<_> = copy.tasks().iter().map(|it| it.id).collect();
        let spot = |id| order.iter().position(|it| *it == id).unwrap();
        assert_eq!(spot(b), 0);
        assert!(is_first || spot(a) == 1);
    }
}
