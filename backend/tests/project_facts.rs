//! Who a project is for, what kind of work it is, when it should be done, and how
//! it goes: who may say so, and that no guest is ever told. Section 112 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{goals::gives, work::*, *};
use inupm_protocol::{
    Access, Command, ConversationId, Day, GoalStatus, MemberId, Outcome, ProjectFacts,
    ProjectField, ProjectId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn says(project: ProjectId, to: ProjectField) -> Command {
    Command::ChangeProject {
        project,
        to,
        only_if: None,
    }
}

fn client(value: &str) -> ProjectField {
    ProjectField::Client {
        value: value.to_owned(),
    }
}

fn category(value: &str) -> ProjectField {
    ProjectField::Category {
        value: value.to_owned(),
    }
}

fn health(status: GoalStatus) -> ProjectField {
    ProjectField::Health {
        status: Some(status),
    }
}

fn add(conversation: ConversationId, member: MemberId) -> Command {
    Command::AddToChannel {
        conversation,
        members: vec![member],
    }
}

fn remove(conversation: ConversationId, member: MemberId) -> Command {
    Command::RemoveFromChannel {
        conversation,
        member,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_project_says_who_it_is_for(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let day = Day::new(20_800);
    let empty = rani.sees_project(gudang).await.facts;
    assert_eq!(empty, ProjectFacts::default());

    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    rani.act(says(gudang, client("  PT  Sumber "))).await;
    rani.act(says(gudang, category(" Situs  web"))).await;
    rani.act(says(gudang, ProjectField::Deadline { day })).await;
    let seq = dewi.act(says(gudang, health(GoalStatus::AtRisk))).await;
    copy.follow_to(&mut live, seq).await;
    let known = ProjectFacts {
        client: "PT Sumber".to_owned(),
        category: "Situs web".to_owned(),
        deadline: day,
        health: Some(GoalStatus::AtRisk),
    };
    let seen = copy.projects().find(|it| it.id == gudang).unwrap();
    assert_eq!(seen.facts, known);

    // Another value than the one that they knew: nothing.
    rani.act(Command::ChangeProject {
        project: gudang,
        to: health(GoalStatus::Behind),
        only_if: Some(health(GoalStatus::OnTrack)),
    })
    .await;
    assert_eq!(rani.sees_project(gudang).await.facts, known);

    let too_long = [client(&"x".repeat(81)), category(&"x".repeat(41))];
    for to in too_long.into_iter().chain([health(GoalStatus::Unknown)]) {
        rani.refused(says(gudang, to), INVALID).await;
    }
    let pribadi = rani.project("Pribadi").await;
    rani.refused(says(pribadi, client("Saya")), UNAVAILABLE)
        .await;

    rani.act(says(gudang, client(""))).await;
    rani.act(says(gudang, category(""))).await;
    rani.act(says(gudang, ProjectField::Deadline { day: None }))
        .await;
    rani.act(says(gudang, ProjectField::Health { status: None }))
        .await;
    assert_eq!(rani.sees_project(gudang).await.facts, empty);

    rani.make_project("Toko", "TK").await;
    rani.act(archives(gudang, true)).await;
    rani.refused(says(gudang, client("PT Sumber")), UNAVAILABLE)
        .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn no_guest_is_told(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let gudang = rani.project("Gudang").await;
    let umum = rani.channel("umum").await;
    world.link(umum, gudang).await;
    rani.act(says(gudang, client("PT Sumber"))).await;
    let known = rani.sees_project(gudang).await.facts;

    // Whoever becomes one forgets it, and learns no more of it.
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let facts_in = |copy: &Copy| {
        let mut projects = copy.projects();
        projects.find(|it| it.id == gudang).unwrap().facts.clone()
    };
    assert_eq!(facts_in(&copy), known);
    let seq = rani.act(gives(budi.id, Access::Guest)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(facts_in(&copy), ProjectFacts::default());
    let seq = rani.act(says(gudang, health(GoalStatus::Behind))).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(facts_in(&copy), ProjectFacts::default());
    copy.must_match(budi).await;
    // A project that only says what kind of work it is counts too.
    rani.act(says(gudang, client(""))).await;
    rani.act(says(gudang, ProjectField::Health { status: None }))
        .await;
    let seq = rani.act(says(gudang, category("Audit"))).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(facts_in(&copy), ProjectFacts::default());
    budi.refused(says(gudang, client("Saya")), UNAVAILABLE)
        .await;

    // Whoever is one no more learns all of it.
    let seq = rani.act(gives(budi.id, Access::Member)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(facts_in(&copy), rani.sees_project(gudang).await.facts);
    copy.must_match(budi).await;

    // Not in the channel until the same batch that makes them a guest.
    rani.act(remove(umum, budi.id)).await;
    let both = batch(vec![gives(budi.id, Access::Guest), add(umum, budi.id)]);
    let answer = rani.send(&both).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    copy.follow_to(&mut live, answer.seq).await;
    assert_eq!(facts_in(&copy), ProjectFacts::default());
    copy.must_match(budi).await;

    // And the other way round.
    let both = batch(vec![remove(umum, budi.id), gives(budi.id, Access::Member)]);
    let answer = rani.send(&both).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    copy.follow_to(&mut live, answer.seq).await;
    assert_eq!(facts_in(&copy), rani.sees_project(gudang).await.facts);
    copy.must_match(budi).await;
}
