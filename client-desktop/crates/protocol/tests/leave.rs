//! The rules about leave, and what goes over the wire about it.

use inupm_protocol::{
    ApprovalKind, Availability, Away, Capability, Day, Leave, LeaveProblem, LeaveRules, LeaveType,
    Profile, annual_left, limits,
};
use serde_json::{from_value, json, to_value};

/// 4 January 2027.
const MONDAY: i32 = 20_822;

fn day(after: i32) -> Day {
    Day::new(MONDAY + after).expect("a day")
}

fn leave(from: i32, to: i32, leave: LeaveType) -> Leave {
    Leave {
        from: day(from),
        to: day(to),
        leave: Some(leave),
    }
}

fn annual(from: i32, to: i32) -> Leave {
    leave(from, to, LeaveType::Annual)
}

#[test]
fn only_work_days_count() {
    for (from, to, days) in [
        (0, 0, 1),
        (0, 4, 5),
        (4, 7, 2),
        (5, 6, 0),
        (0, 6, 5),
        (0, 13, 10),
        (3, 17, 11),
        (6, 7, 1),
        (1, 0, 0),
    ] {
        assert_eq!(annual(from, to).work_days(&[]), days, "{from} to {to}");
    }
}

#[test]
fn a_leave_belongs_to_the_year_in_which_it_starts() {
    // 31 December 2026, 1 January 2027, and the last day of a leap year.
    for (from, year) in [
        (-4, 2026),
        (-3, 2027),
        (361, 2027),
        (362, 2028),
        (727, 2028),
    ] {
        assert_eq!(annual(from, from).year(), year, "{from}");
    }
    assert_eq!(annual(728, 728).year(), 2029);
}

#[test]
fn what_is_wrong_with_a_leave() {
    let rules = LeaveRules::default();
    let taken = [annual(0, 11), leave(21, 22, LeaveType::Sick)];
    assert_eq!(annual_left(2027, &taken, rules), 2);
    assert_eq!(annual_left(2028, &taken, rules), limits::ANNUAL_LEAVE);
    for (leave, problem) in [
        (annual(14, 15), None),
        (annual(14, 16), Some(LeaveProblem::NoneLeft)),
        (leave(14, 18, LeaveType::Unpaid), None),
        (annual(364, 368), None),
        (annual(1, 0), Some(LeaveProblem::WrongDays)),
        (annual(33, 34), Some(LeaveProblem::NoWorkDay)),
        (leave(11, 14, LeaveType::Sick), Some(LeaveProblem::Clash)),
        (leave(18, 25, LeaveType::Permit), Some(LeaveProblem::Clash)),
        (leave(28, 393, LeaveType::Unpaid), None),
        (
            leave(28, 394, LeaveType::Unpaid),
            Some(LeaveProblem::TooLong),
        ),
    ] {
        assert_eq!(leave.problem(&taken, rules), problem, "{leave:?}");
    }
    // Nobody can count what has no type.
    let old = Leave {
        leave: None,
        ..annual(0, 25)
    };
    assert_eq!(annual_left(2027, &[old], rules), limits::ANNUAL_LEAVE);
}

#[test]
fn holidays_and_ones_own_quota_count() {
    // A Wednesday, a Saturday, and a day of another week.
    let holidays = [day(2), day(5), day(9)];
    assert_eq!(annual(0, 6).work_days(&holidays), 4);
    assert_eq!(annual(2, 2).work_days(&holidays), 0);
    assert_eq!(annual(0, 13).work_days(&holidays), 8);
    let rules = LeaveRules {
        holidays: &holidays,
        quota: 5,
    };
    let problem = Some(LeaveProblem::NoWorkDay);
    assert_eq!(annual(2, 2).problem(&[], rules), problem);
    let taken = [annual(0, 6)];
    assert_eq!(annual_left(2027, &taken, rules), 1);
    assert_eq!(annual(8, 9).problem(&taken, rules), None);
    let problem = Some(LeaveProblem::NoneLeft);
    assert_eq!(annual(8, 10).problem(&taken, rules), problem);
    // Someone may have taken more than they have since.
    let fewer = LeaveRules { quota: 3, ..rules };
    assert_eq!(annual_left(2027, &taken, fewer), 0);
    let names = to_value(Capability::STEP_21).expect("JSON");
    assert_eq!(names, json!(["leave_rules"]));
}

#[test]
fn a_type_is_there_only_if_it_is_known() {
    let old = json!({ "kind": "leave", "from": 20_822, "to": 20_823 });
    let kind: ApprovalKind = from_value(old.clone()).expect("it reads");
    assert!(matches!(kind, ApprovalKind::Leave { leave: None, .. }));
    assert_eq!(to_value(kind).expect("it can be written"), old);
    for (word, leave) in [
        ("annual", LeaveType::Annual),
        ("sick", LeaveType::Sick),
        ("permit", LeaveType::Permit),
        ("unpaid", LeaveType::Unpaid),
    ] {
        let wire = json!({ "kind": "leave", "from": 20_822, "to": 20_823, "leave": word });
        let kind: ApprovalKind = from_value(wire.clone()).expect("it reads");
        let expected = ApprovalKind::Leave {
            from: day(0),
            to: day(1),
            leave: Some(leave),
        };
        assert_eq!(kind, expected);
        assert_eq!(to_value(kind).expect("it can be written"), wire);
    }
    let newer: LeaveType = from_value(json!("parental")).expect("it reads");
    assert_eq!(newer, LeaveType::Unknown);
}

#[test]
fn others_learn_the_days_and_nothing_else() {
    let profile = Profile {
        away: vec![Away {
            from: day(0),
            to: day(1),
        }],
        ..Profile::default()
    };
    let wire = json!({ "availability": Availability::default(),
        "away": [{ "from": 20_822, "to": 20_823 }] });
    assert_eq!(to_value(&profile).expect("it can be written"), wire);
    let names = to_value(Capability::STEP_14).expect("JSON");
    assert_eq!(names, json!(["leave_types"]));
}
