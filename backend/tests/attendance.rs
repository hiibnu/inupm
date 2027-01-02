//! Checking in and out: what follows what, and who reads it. Section 114 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{
    device::{MALFORMED, NOT_THERE, Refusal, SIGNED_OUT, TOO_MANY},
    goals::gives,
    *,
};
use inupm_protocol::{
    Access, Attend, Attendance, AttendanceToday, Command, Day, ErrorCode, MemberId, WorkState,
    attendance::{attendance, attendance_between, attendance_today, state_after},
    limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const CHANGED: Refusal = (409, ErrorCode::Changed);
const MARKS: &str = "SELECT count(*) FROM attendance_marks";

async fn own(person: &Person) -> Result<Attendance, Refusal> {
    person.device().get(&attendance(person.workspace)).await
}

async fn between(person: &Person, first: i32, last: i32) -> Result<Attendance, Refusal> {
    let [first, last] = [first, last].map(|it| Day::new(it).unwrap());
    let path = attendance_between(person.workspace, first, last);
    person.device().get(&path).await
}

async fn attend(person: &Person, to: WorkState) -> Result<Attendance, Refusal> {
    let path = attendance(person.workspace);
    person.device().post(&path, &Attend { to }).await
}

/// Who came today, and what they are now.
async fn today(person: &Person) -> Result<Vec<(MemberId, WorkState)>, Refusal> {
    let path = attendance_today(person.workspace);
    let told: AttendanceToday = person.device().get(&path).await?;
    let people = told.people.iter();
    Ok(people
        .map(|it| (it.member, state_after(&it.marks)))
        .collect())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_day_has_its_order(pool: PgPool) {
    use WorkState::{Break, Off, Outside, Unknown, Working};
    let world = World::new(pool).await;
    let dewi = &world.dewi;
    let seq = dewi.snapshot().await.seq;
    assert_eq!(own(dewi).await.unwrap().days.len(), 0);
    for to in [Break, Outside] {
        assert_eq!(attend(dewi, to).await, Err(CHANGED));
    }
    // Who is not there cannot go either, and it is no mistake to ask.
    assert_eq!(attend(dewi, Off).await.unwrap().days.len(), 0);
    assert_eq!(attend(dewi, Unknown).await, Err(MALFORMED));

    let all = [Working, Break, Working, Outside, Off, Working, Off];
    for (ix, to) in all.into_iter().enumerate() {
        // A second device, or an answer that got lost, adds nothing.
        for _ in 0..2 {
            let told = attend(dewi, to).await.unwrap();
            assert_eq!(told.days.len(), 1);
            let states: Vec<_> = told.marks_today().iter().map(|it| it.state).collect();
            assert_eq!(states, all[..=ix]);
        }
    }
    let told = own(dewi).await.unwrap();
    let marks = told.marks_today();
    assert!(marks.is_sorted_by_key(|it| it.at) && marks[6].at <= told.now);
    assert_eq!(dewi.snapshot().await.seq, seq, "nobody hears of it");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_managers_see_others_and_only_today(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    for person in [dewi, budi, sari] {
        attend(person, WorkState::Working).await.unwrap();
    }
    attend(budi, WorkState::Outside).await.unwrap();
    let both = vec![(dewi.id, WorkState::Working), (budi.id, WorkState::Outside)];
    assert_eq!(today(rani).await, Ok(both));
    assert!(own(rani).await.unwrap().days.is_empty(), "not her own");
    assert_eq!(today(dewi).await, Err(NOT_THERE));
    let elsewhere = vec![(sari.id, WorkState::Working)];
    assert_eq!(today(sari).await, Ok(elsewhere));

    // Another company, and nobody at all.
    let path = attendance(rani.workspace);
    for path in [path.clone(), attendance_today(rani.workspace)] {
        let (status, _) = sari.get(&path).await;
        assert_eq!(status, 404);
    }
    let nobody = world.device();
    assert_eq!(nobody.get::<Attendance>(&path).await, Err(SIGNED_OUT));

    // A guest has none, and is in no list.
    rani.act(gives(budi.id, Access::Guest)).await;
    assert_eq!(own(budi).await, Err(NOT_THERE));
    assert_eq!(attend(budi, WorkState::Off).await, Err(NOT_THERE));
    let alone = vec![(dewi.id, WorkState::Working)];
    assert_eq!(today(rani).await, Ok(alone));

    // Yesterday is hers alone.
    world
        .run("UPDATE attendance_marks SET day = day - 1, at = at - interval '1 day'")
        .await;
    assert_eq!(today(rani).await, Ok(vec![]));
    let told = own(dewi).await.unwrap();
    assert!(told.marks_today().is_empty() && told.days.len() == 1);
    // A day that nobody ended does not go on.
    assert_eq!(attend(dewi, WorkState::Break).await, Err(CHANGED));
    let told = attend(dewi, WorkState::Working).await.unwrap();
    assert_eq!(told.days.len(), 2);
    assert!(told.days[0].day > told.days[1].day);

    // Who becomes an admin sees today, and who was sent away sees nothing.
    rani.act(gives(dewi.id, Access::Admin)).await;
    assert_eq!(today(dewi).await.unwrap().len(), 1);
    rani.act(Command::DeactivateMember { member: dewi.id })
        .await;
    assert!(own(dewi).await.is_err());
    assert_eq!(today(rani).await, Ok(vec![]));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_day_is_that_of_the_workspace(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    world
        .run("UPDATE workspaces SET utc_offset_minutes = 840")
        .await;
    let east = own(rani).await.unwrap().today;
    world
        .run("UPDATE workspaces SET utc_offset_minutes = -720")
        .await;
    let west = own(rani).await.unwrap().today;
    // 26 hours lie between them.
    assert!((1..=2).contains(&(east.get() - west.get())));
    let told = attend(rani, WorkState::Working).await.unwrap();
    assert_eq!(told.days[0].day, told.today);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_day_holds_so_many_changes(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    for ix in 0..limits::ATTENDANCE_MARKS {
        let to = [WorkState::Working, WorkState::Break][ix % 2];
        attend(rani, to).await.unwrap();
    }
    assert_eq!(attend(rani, WorkState::Working).await, Err(TOO_MANY));
    // Nobody is kept from going home.
    let told = attend(rani, WorkState::Off).await.unwrap();
    assert_eq!(state_after(told.marks_today()), WorkState::Off);
    assert_eq!(attend(rani, WorkState::Working).await, Err(TOO_MANY));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_history_ends_after_a_year(pool: PgPool) {
    let mut world = World::new(pool).await;
    world
        .run(
            "INSERT INTO attendance_marks (workspace_id, member_id, day, at, state)
            SELECT m.workspace_id, m.id, day::date, day, 'working'
            FROM members m, generate_series(now() - interval '410 days', now(), '1 day') AS day
            WHERE m.name IN ('Rani', 'Sari')",
        )
        .await;
    let told = own(&world.rani).await.unwrap();
    let oldest = told.days.last().unwrap().day;
    assert_eq!(
        told.today.get() - oldest.get(),
        limits::ATTENDANCE_DAYS - 1,
        "with today"
    );
    // An earlier month is hers alone as well, and only so many days at once.
    let today = told.today.get();
    let month = between(&world.rani, today - 380, today - 350)
        .await
        .unwrap();
    assert_eq!(month.today, told.today);
    assert_eq!(month.days.len(), 31);
    assert_eq!(month.days[0].day.get(), today - 350);
    assert_eq!(month.days[30].day.get(), today - 380);
    let other = between(&world.dewi, today - 380, today - 350).await;
    assert_eq!(other.unwrap().days, []);
    for (first, last) in [(today - 31, today), (today, today - 1)] {
        assert_eq!(between(&world.rani, first, last).await, Err(MALFORMED));
    }
    let path = attendance_between(world.rani.workspace, told.today, told.today);
    assert_eq!(world.sari.get(&path).await.0, 404);
    let (status, _) = world.rani.get(&format!("{path}x")).await;
    assert_eq!(status, 400);
    // What nobody can see any more goes, and nothing else.
    world.restart().await;
    let old = "
        SELECT count(*) FROM attendance_marks WHERE day < (now() AT TIME ZONE 'UTC')::date - 400
    ";
    world.until(old, 0).await;
    assert_eq!(world.number(MARKS).await, 802);
    assert_eq!(own(&world.rani).await.unwrap().days, told.days);
}
