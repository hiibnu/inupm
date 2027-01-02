//! What people say about how a project goes: who may, and what comes of it.
//! Section 116 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{MALFORMED, NOT_THERE, Refusal, SIGNED_OUT},
    work::*,
    *,
};
use inupm_protocol::{
    ErrorCode, GoalStatus, ProjectId, ProjectUpdateId, ProjectUpdates, SayUpdate, limits,
    updates::{update, update_delete, update_restore, updates},
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const FULL: Refusal = (507, ErrorCode::OverQuota);
const ALL: &str = "SELECT count(*) FROM project_updates";

type Told = Result<ProjectUpdates, Refusal>;

async fn read(person: &Person, project: ProjectId, before: Option<ProjectUpdateId>) -> Told {
    let path = updates(person.workspace, project, before);
    person.device().get(&path).await
}

async fn say(
    person: &Person,
    (project, id): (ProjectId, ProjectUpdateId),
    health: GoalStatus,
    note: &str,
) -> Told {
    let path = update(person.workspace, project, id);
    let note = note.to_owned();
    person
        .device()
        .post(&path, &SayUpdate { health, note })
        .await
}

async fn delete(person: &Person, (project, id): (ProjectId, ProjectUpdateId)) -> Told {
    let path = update_delete(person.workspace, project, id);
    person.device().post(&path, &()).await
}

async fn restore(person: &Person, (project, id): (ProjectId, ProjectUpdateId)) -> Told {
    let path = update_restore(person.workspace, project, id);
    person.device().post(&path, &()).await
}

fn ids(told: &ProjectUpdates) -> Vec<ProjectUpdateId> {
    told.updates.iter().map(|it| it.id).collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_says_something_also_says_how_it_goes(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let first = (gudang, content().into());
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let told = say(rani, first, GoalStatus::AtRisk, " Rak terlambat \n").await;
    let told = told.unwrap();
    assert_eq!(ids(&told), [first.1]);
    let it = &told.updates[0];
    assert_eq!((it.by, it.health), (rani.id, GoalStatus::AtRisk));
    assert_eq!((it.note.as_str(), told.has_older), ("Rak terlambat", false));
    let seq = rani.snapshot().await.seq;
    copy.follow_to(&mut live, seq).await;
    let known = copy.projects().find(|it| it.id == gudang).unwrap();
    assert_eq!(known.facts.health, Some(GoalStatus::AtRisk));

    // An answer that got lost makes no second one. The words may have changed
    // since.
    let again = say(rani, first, GoalStatus::AtRisk, "Rak datang Senin").await;
    let again = again.unwrap();
    assert_eq!(again.updates.len(), 1);
    assert_eq!(again.updates[0].note, "Rak datang Senin");
    assert_eq!(again.updates[0].at, it.at);
    assert_eq!(rani.snapshot().await.seq, seq, "nobody hears of the log");

    // The newest comes first, and nobody changes what someone else said.
    let second = (gudang, content().into());
    let told = say(dewi, second, GoalStatus::OnTrack, "Rak datang").await;
    assert_eq!(ids(&told.unwrap()), [second.1, first.1]);
    let taken = say(dewi, first, GoalStatus::Behind, "Bukan saya").await;
    assert_eq!(taken, Err(NOT_THERE));
    assert_eq!(delete(dewi, first).await, Err(NOT_THERE));
    let facts = rani.sees_project(gudang).await.facts;
    assert_eq!(facts.health, Some(GoalStatus::OnTrack));

    // Taking it back leaves how the project goes.
    for _ in 0..2 {
        assert_eq!(ids(&delete(dewi, second).await.unwrap()), [first.1]);
    }
    let facts = rani.sees_project(gudang).await.facts;
    assert_eq!(facts.health, Some(GoalStatus::OnTrack));
    let gone = say(dewi, second, GoalStatus::Behind, "Lagi").await;
    assert_eq!(gone, Err(NOT_THERE));
    assert_eq!(restore(rani, second).await, Err(NOT_THERE));
    for _ in 0..2 {
        let told = restore(dewi, second).await.unwrap();
        assert_eq!(ids(&told), [second.1, first.1]);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_who_shares_the_project_reads_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi, sari) = (&world.rani, &world.budi, &world.sari);
    let gudang = rani.project("Gudang").await;
    let mine = (gudang, content().into());
    say(rani, mine, GoalStatus::OnTrack, "Aman").await.unwrap();
    assert!(read(budi, gudang, None).await.is_ok());
    world.make_guest(budi).await;
    assert_eq!(read(budi, gudang, None).await, Err(NOT_THERE));
    let other = (gudang, content().into());
    let told = say(budi, other, GoalStatus::Behind, "Tamu").await;
    assert_eq!(told, Err(NOT_THERE));

    // Another company, nobody at all, and a project of one person alone.
    let path = updates(rani.workspace, gudang, None);
    let (status, _) = sari.get(&path).await;
    assert_eq!(status, 404);
    let told = world.device().get::<ProjectUpdates>(&path).await;
    assert_eq!(told, Err(SIGNED_OUT));
    let pribadi = rani.project("Pribadi").await;
    assert_eq!(read(rani, pribadi, None).await, Err(NOT_THERE));
    let own = (pribadi, content().into());
    let told = say(rani, own, GoalStatus::OnTrack, "Sendiri").await;
    assert_eq!(told, Err(NOT_THERE));

    // An archived one is only read. The last open one cannot be archived.
    rani.make_project("Toko", "TK").await;
    rani.act(archives(gudang, true)).await;
    assert_eq!(ids(&read(rani, gudang, None).await.unwrap()), [mine.1]);
    let told = say(rani, other, GoalStatus::Behind, "Lagi").await;
    assert_eq!(told, Err(NOT_THERE));
    assert_eq!(delete(rani, mine).await, Err(NOT_THERE));
    assert_eq!(world.number(ALL).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_makes_no_sense_is_refused(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let long = "a".repeat(limits::UPDATE_NOTE + 1);
    for (health, note) in [
        (GoalStatus::OnTrack, " \n "),
        (GoalStatus::OnTrack, &*long),
        (GoalStatus::OnTrack, "a\0b"),
        (GoalStatus::Unknown, "Aman"),
    ] {
        let told = say(rani, (gudang, content().into()), health, note).await;
        assert_eq!(told, Err(MALFORMED), "{note:?}");
    }
    assert_eq!(world.number(ALL).await, 0);
    let longest = "é".repeat(limits::UPDATE_NOTE);
    let it = (gudang, content().into());
    let told = say(rani, it, GoalStatus::OnTrack, &longest).await.unwrap();
    assert_eq!(told.updates[0].note, longest);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_long_log_comes_in_pages(pool: PgPool) {
    let mut world = World::new(pool).await;
    let gudang = world.rani.project("Gudang").await;
    let last = (gudang, content().into());
    let told = say(&world.rani, last, GoalStatus::OnTrack, "Terakhir").await;
    told.unwrap();
    // Several at the same moment.
    world
        .run(
            "INSERT INTO project_updates
                (workspace_id, id, project_id, by_id, said_at, health, note)
            SELECT workspace_id, n, project_id, by_id, said_at - n / 7 * interval '1 hour'
                - interval '1 hour', 'behind', 'Kabar ' || n
            FROM project_updates, generate_series(1, 999) n",
        )
        .await;
    let mut found = Vec::new();
    let mut before = None;
    loop {
        let page = read(&world.rani, gudang, before).await.unwrap();
        assert!(page.updates.len() <= limits::UPDATES_PAGE);
        before = ids(&page).last().copied();
        found.extend(ids(&page));
        if !page.has_older {
            break;
        }
    }
    assert_eq!((found.len(), found[0]), (limits::PROJECT_UPDATES, last.1));
    let mut once = found.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), found.len());

    let more = (gudang, content().into());
    let full = say(&world.rani, more, GoalStatus::Behind, "Lagi").await;
    assert_eq!(full, Err(FULL));
    // Nothing of it stays, and what is there can still be said again.
    let facts = world.rani.sees_project(gudang).await.facts;
    assert_eq!(facts.health, Some(GoalStatus::OnTrack));
    let again = say(&world.rani, last, GoalStatus::OnTrack, "Lagi").await;
    assert!(again.is_ok());

    // A page goes on after one that was deleted meanwhile, until that is gone
    // for good.
    delete(&world.rani, (gudang, found[49])).await.unwrap();
    let page = read(&world.rani, gudang, Some(found[49])).await.unwrap();
    assert_eq!(ids(&page), found[50..100]);
    world
        .run(
            "UPDATE project_updates SET deleted_at = now() - interval '31 days'
            WHERE deleted_at IS NOT NULL",
        )
        .await;
    world.restart().await;
    world.until(ALL, 999).await;
}
