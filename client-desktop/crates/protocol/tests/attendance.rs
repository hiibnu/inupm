//! How attendance goes over the wire, and the rules that both sides share.

use inupm_protocol::{
    Attend, Attendance, AttendanceToday, Capability, Day, Timestamp, WorkMark, WorkState,
    WorkspaceId,
    attendance::{attendance, attendance_between, attendance_today, minutes, state_after},
};
use serde_json::{from_value, json, to_value};

fn marks(of: &[(i64, WorkState)]) -> Vec<WorkMark> {
    let marks = of.iter().map(|(minute, state)| WorkMark {
        at: Timestamp::from_unix_millis(minute * 60_000),
        state: *state,
    });
    marks.collect()
}

#[test]
fn it_keeps_its_form() {
    let wire = json!({
        "now": 1_800_000_000_000_i64, "today": 20_833,
        "days": [
            { "day": 20_833, "marks": [{ "at": 1_799_990_000_000_i64, "state": "working" }] },
            { "day": 20_830, "marks": [{ "at": 1_799_700_000_000_i64, "state": "outside" }] },
        ],
    });
    let read: Attendance = from_value(wire.clone()).expect("it reads");
    assert_eq!(state_after(read.marks_today()), WorkState::Working);
    assert_eq!(to_value(&read).expect("JSON"), wire);
    let tomorrow = Attendance {
        today: inupm_protocol::Day::new(20_834).expect("a day"),
        ..read
    };
    assert_eq!(state_after(tomorrow.marks_today()), WorkState::Off);

    let wire = json!({ "now": 5, "people": [
        { "member": 2, "marks": [{ "at": 1, "state": "break" }, { "at": 2, "state": "off" }] },
    ] });
    let read: AttendanceToday = from_value(wire.clone()).expect("it reads");
    assert_eq!(to_value(read).expect("JSON"), wire);

    let later: Attend = from_value(json!({ "to": "abroad" })).expect("it is skipped");
    assert_eq!(later.to, WorkState::Unknown);
    let names = to_value(Capability::STEP_15).expect("JSON");
    assert_eq!(names, json!(["attendance"]));
    let names = to_value(Capability::STEP_20).expect("JSON");
    assert_eq!(names, json!(["attendance_months"]));
}

#[test]
fn it_has_addresses_of_its_own() {
    let workspace = WorkspaceId::new(7).expect("an ID");
    assert_eq!(attendance(workspace), "/v1/workspaces/7/attendance");
    assert_eq!(
        attendance_today(workspace),
        "/v1/workspaces/7/attendance/today"
    );
    let day = |day| Day::new(day).expect("a day");
    assert_eq!(
        attendance_between(workspace, day(20_819), day(20_849)),
        "/v1/workspaces/7/attendance/20819/20849"
    );
}

#[test]
fn everything_but_coming_needs_someone_who_came() {
    use WorkState::{Break, Off, Outside, Unknown, Working};
    assert!(Off.allows(Working));
    for to in [Break, Outside, Off, Unknown] {
        assert!(!Off.allows(to), "{to:?}");
    }
    for from in [Working, Break, Outside] {
        for to in [Working, Break, Outside, Off] {
            assert!(from.allows(to), "{from:?} {to:?}");
        }
        assert!(!from.allows(Unknown));
    }
}

#[test]
fn work_and_breaks_are_counted_apart() {
    use WorkState::{Break, Off, Outside, Working};
    let day = marks(&[(480, Working), (720, Break), (780, Outside), (1_020, Off)]);
    let now = |minute: i64| Some(Timestamp::from_unix_millis(minute * 60_000));
    assert_eq!(minutes(&day, None), (480, 60));
    assert_eq!(minutes(&day, now(1_200)), (480, 60), "the evening is free");

    // Nobody knows when they went, so only what ended counts.
    assert_eq!(minutes(&day[..3], None), (240, 60));
    assert_eq!(minutes(&day[..3], now(800)), (260, 60));
    assert_eq!(
        minutes(&day[..1], now(470)),
        (0, 0),
        "a clock that went back"
    );
    assert_eq!(minutes(&[], now(800)), (0, 0));
}
