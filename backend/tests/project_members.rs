//! Who works on a project, and whether only they see it. Section 117 of the
//! contract.
#![cfg(debug_assertions)]

mod common;

use common::{docs::*, goals::gives, rules::*, work::*, *};
use inupm_protocol::{
    Access, Command, MemberId, ProjectField, ProjectId, RuleDeed, RunFailure, RunStep, Scope,
    StepField,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn restricts(project: ProjectId, is_restricted: bool) -> Command {
    Command::ChangeProject {
        project,
        to: ProjectField::Restricted { is_restricted },
        only_if: None,
    }
}

fn puts_in(project: ProjectId, member: MemberId, is_in: bool) -> Command {
    Command::SetProjectMember {
        project,
        member,
        is_in,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_restricted_project_leaves_everybody_else(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    let scope = Scope::Project { id: gudang };
    let umum = rani.channel("umum").await;
    world.link(umum, gudang).await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let doc = rani.begin_doc(in_project(gudang), "Denah", "Rak").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    assert!(copy.task(task).is_some() && copy.doc(doc).is_some());

    // Whoever closes it stays in it, and being in the channel is not enough.
    let seq = dewi.act(restricts(gudang, true)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(!copy.has(scope) && copy.task(task).is_none() && copy.doc(doc).is_none());
    copy.must_match(budi).await;
    let shown = dewi.copy().await;
    let project = shown.projects().find(|it| it.id == gudang).unwrap();
    assert!(project.is_restricted && project.members == [dewi.id]);
    assert!(rani.copy().await.has(scope), "an owner always sees it");

    for command in [
        sets(task, title("Aku")),
        Command::CreateTask(new_task(gudang, "Aku", budi.id)),
        Command::AddComment(new_comment(task, "Aku", &[])),
        puts_in(gudang, budi.id, true),
        restricts(gudang, false),
        writes(doc, &text("Denah", "Rak"), &text("Denah", "Aku")),
    ] {
        budi.refused(command, UNAVAILABLE).await;
    }
    // Nobody is given work that they cannot open.
    rani.refused(helps(task, budi.id, true), UNAVAILABLE).await;
    let step = new_step("Ukur");
    let id = step.id;
    rani.act(adds_step(task, step, None)).await;
    let owner = StepField::Owner {
        value: Some(budi.id),
    };
    rani.refused(sets_step(id, owner), UNAVAILABLE).await;

    let seq = dewi.act(puts_in(gudang, budi.id, true)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.task(task).is_some() && copy.doc(doc).is_some());
    copy.must_match(budi).await;
    rani.act(helps(task, budi.id, true)).await;
    // The same again changes nothing.
    dewi.act(puts_in(gudang, budi.id, true)).await;

    let seq = rani.act(puts_in(gudang, budi.id, false)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(!copy.has(scope));
    let seq = dewi.act(restricts(gudang, false)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.task(task).is_some());
    copy.must_match(budi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_guest_in_a_project_reads_and_comments(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let doc = rani.begin_doc(in_project(gudang), "Denah", "Rak").await;
    let theirs = rani.remark(doc, None, "Ukur lagi").await;
    world.make_guest(budi).await;
    budi.refused(
        Command::AddComment(new_comment(task, "Aku", &[])),
        UNAVAILABLE,
    )
    .await;
    rani.act(puts_in(gudang, budi.id, true)).await;

    budi.comment(task, "Bagus").await;
    let own = budi.remark(doc, None, "Setuju").await;
    budi.act(resolves(own, true)).await;
    for command in [
        sets(task, title("Aku")),
        Command::CreateTask(new_task(gudang, "Aku", budi.id)),
        Command::DeleteTask { task },
        adds_step(task, new_step("Aku"), None),
        helps(task, budi.id, true),
        creates_doc(doc_id(), in_project(gudang), "Aku", ""),
        writes(doc, &text("Denah", "Rak"), &text("Denah", "Aku")),
        deletes_doc(doc),
        resolves(theirs, true),
        puts_in(gudang, budi.id, false),
        restricts(gudang, true),
    ] {
        budi.refused(command, UNAVAILABLE).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nobody_else_sets_the_members_of_a_project(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, sari) = (&world.rani, &world.dewi, &world.sari);
    let gudang = rani.project("Gudang").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    for person in [rani, dewi, sari] {
        for command in [puts_in(own, person.id, true), restricts(own, true)] {
            person.refused(command, UNAVAILABLE).await;
        }
    }
    sari.refused(puts_in(gudang, sari.id, true), UNAVAILABLE)
        .await;
    // Nor is someone from another company put in.
    let stranger = MemberId::try_from(9_999_i64).unwrap();
    rani.refused(puts_in(gudang, stranger, true), UNAVAILABLE)
        .await;
    assert_eq!(
        world.number("SELECT count(*) FROM project_members").await,
        0
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_manager_sees_a_restricted_project_while_they_are_one(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let gudang = rani.project("Gudang").await;
    let scope = Scope::Project { id: gudang };
    let umum = rani.channel("umum").await;
    world.link(umum, gudang).await;
    rani.act(restricts(gudang, true)).await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    for (access, sees_it) in [(Access::Admin, true), (Access::Member, false)] {
        let seq = rani.act(gives(budi.id, access)).await;
        copy.follow_to(&mut live, seq).await;
        assert_eq!(copy.has(scope), sees_it);
        copy.must_match(budi).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_names_a_project_only_to_its_people(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let gudang = rani.project("Gudang").await;
    let umum = rani.channel("umum").await;
    rani.act(restricts(gudang, true)).await;
    let tell = |text: &str| RuleDeed::Tell {
        member: budi.id,
        text: text.into(),
    };
    let deeds = vec![
        RuleDeed::MakeTask {
            project: gudang,
            title: "Pesan rak".into(),
            owner: rani.id,
        },
        tell("Ada kabar"),
        tell("{tugas}"),
    ];
    let plan = rule_plan(in_chat_home(umum), on_word("rak"), deeds);
    let rule = rani.makes_rule(&plan).await;
    rani.say(umum, "rak").await;
    world.answered().await;
    let steps = rani.steps(rule).await;
    assert!(matches!(steps[1], RunStep::Told { .. }), "{steps:?}");
    let why = RunFailure::NoPerson;
    assert_eq!(steps[2], RunStep::Failed { why });
}
