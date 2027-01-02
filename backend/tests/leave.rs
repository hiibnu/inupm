//! Leave: what somebody may ask for beside what they have, and what the others
//! see of it. Section 113 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use std::time::{SystemTime, UNIX_EPOCH};

use common::{approvals::*, goals::gives, work::*, *};
use inupm_protocol::{
    Access, ApprovalKind, Away, Command, Day, Holiday, LeaveType, MemberId, NewApproval, Record,
    RecordKey, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// 4 January 2027.
const MONDAY: i32 = 20_822;

fn day(day: i32) -> Day {
    Day::new(day).unwrap()
}

fn leave(approver: MemberId, [from, to]: [i32; 2], leave: Option<LeaveType>) -> NewApproval {
    NewApproval {
        what: ApprovalKind::Leave {
            from: day(from),
            to: day(to),
            leave,
        },
        ..new_approval(&[approver])
    }
}

/// A Monday that is one or two weeks from now.
fn next_monday() -> i32 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let days = now.as_secs() / 86_400;
    let today = i32::try_from(days).unwrap();
    // Day 0 was a Thursday.
    today + 14 - (today + 3) % 7
}

fn away(copy: &Copy, id: MemberId) -> Vec<Away> {
    match &copy.records[&RecordKey::Member { id }] {
        Record::Member(it) => it.profile.away.clone(),
        other => panic!("{other:?}"),
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_leave_keeps_its_type_and_the_rules(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let ask = |from, to, kind| leave(rani.id, [MONDAY + from, MONDAY + to], Some(kind));
    for kind in [
        LeaveType::Annual,
        LeaveType::Sick,
        LeaveType::Permit,
        LeaveType::Unpaid,
    ] {
        let new = ask(0, 1, kind);
        dewi.act(asks(&new)).await;
        let read = rani.copy().await;
        assert_eq!(read.approval(new.id).unwrap().what, new.what);
        dewi.act(deletes(new.id)).await;
    }
    for (new, reason) in [
        (ask(5, 6, LeaveType::Sick), INVALID),
        (ask(0, 366, LeaveType::Unpaid), INVALID),
        (ask(0, 1, LeaveType::Unknown), UNSUPPORTED),
        (ask(0, 16, LeaveType::Annual), FULL),
    ] {
        dewi.refused(asks(&new), reason).await;
    }

    // Ten days, which count while they wait.
    let first = dewi.asks(ask(0, 11, LeaveType::Annual)).await;
    let three = ask(14, 16, LeaveType::Annual);
    dewi.refused(asks(&three), FULL).await;
    dewi.refused(asks(&ask(11, 14, LeaveType::Sick)), TAKEN)
        .await;
    // An older application asks without a type, and two leaves still cannot meet.
    let old = leave(rani.id, [MONDAY + 1, MONDAY + 1], None);
    dewi.refused(asks(&old), TAKEN).await;
    // Another person has their own days.
    rani.asks(leave(
        dewi.id,
        [MONDAY, MONDAY + 11],
        Some(LeaveType::Annual),
    ))
    .await;

    // A withdrawn one takes no days, and comes back only if they are free.
    dewi.act(withdraws(first, true)).await;
    let second = dewi.asks(three).await;
    dewi.refused(withdraws(first, false), FULL).await;
    dewi.act(withdraws(second, true)).await;
    dewi.act(withdraws(first, false)).await;

    // The same for one that was declined, but the approver is not told why.
    rani.act(no(first, REASON)).await;
    let third = dewi.asks(ask(4, 4, LeaveType::Sick)).await;
    rani.cannot(takes_back(first)).await;
    dewi.act(withdraws(third, true)).await;
    rani.act(takes_back(first)).await;
    let read = dewi.copy().await;
    assert!(is_waiting(read.approval(first).unwrap()));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everybody_but_guests_sees_the_days_of_an_approved_leave(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let monday = next_monday();
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;

    let days = [monday, monday + 1];
    let both = NewApproval {
        approvers: vec![rani.id, world.budi.id],
        ..leave(rani.id, days, Some(LeaveType::Sick))
    };
    let id = dewi.asks(both).await;
    let seq = rani.act(yes(id)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(away(&copy, dewi.id), [] as [Away; 0], "one still waits");
    budi.act(yes(id)).await;

    // This one is not for Budi, who learns only the days.
    let next = [monday + 7, monday + 7];
    let other = dewi
        .asks(leave(rani.id, next, Some(LeaveType::Annual)))
        .await;
    let seq = rani.act(yes(other)).await;
    copy.follow_to(&mut live, seq).await;
    let expected = [days, next].map(|[from, to]| Away {
        from: day(from),
        to: day(to),
    });
    assert_eq!(away(&copy, dewi.id), expected);
    assert!(copy.approval(other).is_none());
    copy.must_match(budi).await;

    // Whoever asked without a type was not told that others see it.
    let old = leave(rani.id, [monday + 8, monday + 8], None);
    let old = dewi.asks(old).await;
    let seq = rani.act(yes(old)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(away(&copy, dewi.id), expected);

    let seq = rani.act(takes_back(other)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(away(&copy, dewi.id), expected[..1]);

    // Whoever becomes a guest forgets it, and learns it again afterwards.
    let seq = rani.act(gives(budi.id, Access::Guest)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(away(&copy, dewi.id), [] as [Away; 0]);
    copy.must_match(budi).await;
    let seq = rani.act(gives(budi.id, Access::Member)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(away(&copy, dewi.id), expected[..1]);
    copy.must_match(budi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_leave_that_is_over_is_not_told(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let monday = next_monday() - 28;
    // Somebody was ill and says so afterwards.
    let days = [monday, monday + 2];
    let id = dewi.asks(leave(rani.id, days, Some(LeaveType::Sick))).await;
    rani.act(yes(id)).await;
    assert_eq!(away(&world.budi.copy().await, dewi.id), [] as [Away; 0]);

    // It still takes days of its year, however long ago it was asked for.
    world
        .run("UPDATE approvals SET asked_at = asked_at - interval '400 days'")
        .await;
    assert!(dewi.has(id).await);
}

fn names_day(day: Day, name: Option<&str>) -> Command {
    Command::SetHoliday {
        day,
        name: name.map(Into::into),
    }
}

fn holidays(copy: &Copy) -> Vec<Holiday> {
    match &copy.records[&RecordKey::Workspace] {
        Record::Workspace(it) => it.holidays.clone(),
        other => panic!("{other:?}"),
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn holidays_are_no_work_days(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let [monday, tuesday] = [day(MONDAY), day(MONDAY + 1)];
    dewi.refused(names_day(monday, Some("Nyepi")), UNAVAILABLE)
        .await;
    let long = "a".repeat(limits::HOLIDAY_NAME + 1);
    for name in [" ", &long] {
        rani.refused(names_day(monday, Some(name)), INVALID).await;
    }
    for (day, name) in [
        (tuesday, "Cuti bersama"),
        (monday, "Nyepi"),
        (monday, " Hari raya "),
    ] {
        rani.act(names_day(day, Some(name))).await;
    }
    let only = leave(rani.id, [MONDAY, MONDAY + 1], Some(LeaveType::Sick));
    dewi.refused(asks(&only), INVALID).await;
    // Fourteen days without the two, and no more.
    let whole = leave(rani.id, [MONDAY, MONDAY + 17], Some(LeaveType::Annual));
    let whole = dewi.asks(whole).await;
    let more = leave(rani.id, [MONDAY + 21; 2], Some(LeaveType::Annual));
    dewi.refused(asks(&more), FULL).await;

    let seq = rani.act(names_day(tuesday, None)).await;
    copy.follow_to(&mut live, seq).await;
    let left = Holiday {
        day: monday,
        name: "Hari raya".into(),
    };
    assert_eq!(holidays(&copy), [left]);
    copy.must_match(dewi).await;
    // What was asked for before stays, but it takes too many days to return.
    dewi.act(withdraws(whole, true)).await;
    dewi.refused(withdraws(whole, false), FULL).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_managers_and_oneself_know_a_quota(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let quota = |member, days| Command::SetLeaveQuota { member, days };
    let known = |copy: &Copy| match &copy.records[&RecordKey::Member { id: dewi.id }] {
        Record::Member(it) => it.profile.leave_quota,
        other => panic!("{other:?}"),
    };
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    dewi.refused(quota(dewi.id, Some(20)), UNAVAILABLE).await;
    let most = limits::LEAVE_QUOTA;
    rani.refused(quota(dewi.id, Some(most + 1)), INVALID).await;
    rani.act(quota(dewi.id, Some(3))).await;
    assert_eq!(known(&dewi.copy().await), Some(3));
    assert_eq!(known(&rani.copy().await), Some(3));

    let ask = |from, to| {
        leave(
            rani.id,
            [MONDAY + from, MONDAY + to],
            Some(LeaveType::Annual),
        )
    };
    dewi.refused(asks(&ask(0, 3)), FULL).await;
    let seq = rani.act(quota(dewi.id, Some(15))).await;
    dewi.asks(ask(0, 18)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(known(&copy), None);

    // Whoever begins to run the workspace learns it, and forgets it after that.
    let seq = rani.act(gives(budi.id, Access::Admin)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(known(&copy), Some(15));
    copy.must_match(budi).await;
    let seq = rani.act(gives(budi.id, Access::Member)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(known(&copy), None);
    copy.must_match(budi).await;
}
