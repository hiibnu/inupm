//! How goals go over the wire, and what an older application makes of them.

use inupm_protocol::{
    Capability, CheckInId, Command, GoalChange, GoalId, InboxReason, InboxSource, KeyResult,
    Measure, Quarter, RECORDS, Record, RecordKey, ResultId, Scope,
};
use serde_json::{from_value, json, to_value};

#[test]
fn a_goal_and_its_check_in_keep_their_form() {
    let goal = json!({
        "record": "goal", "id": 5, "title": "Semua gudang memakai portal", "owner": 2,
        "quarter": { "year": 2027, "number": 1 },
        "results": [
            { "id": 6, "title": "Gudang terhubung", "measure": "number", "from": 2000,
                "to": 12000, "unit": "gudang" },
            { "id": 7, "title": "Tugas selesai", "measure": "tasks" },
        ],
        "projects": [3], "tasks": [214],
    });
    let read: Record = from_value(goal.clone()).expect("a goal");
    assert_eq!(read.scope(), Scope::Goals);
    let id = GoalId::new(5).expect("an ID");
    assert_eq!(read.key(), RecordKey::Goal { id });
    assert_eq!(to_value(read).expect("JSON"), goal);

    let said = json!({
        "record": "check_in", "id": 8, "goal": 5, "by": 1, "at": 1_798_000_000_000_i64,
        "status": "at_risk", "note": "Lambat", "values": [{ "result": 6, "value": 7000 }],
    });
    let read: Record = from_value(said.clone()).expect("a check-in");
    assert_eq!(read.scope(), Scope::Goals);
    assert_eq!(to_value(read).expect("JSON"), said);
}

#[test]
fn a_change_says_only_what_is_different() {
    let goal = GoalId::new(5).expect("an ID");
    let id = ResultId::new(6).expect("an ID");
    let change = GoalChange {
        results: vec![KeyResult {
            id,
            title: "Selesai".into(),
            measure: Measure::Tasks,
        }],
        without_results: vec![id],
        ..GoalChange::default()
    };
    let command = Command::ChangeGoal { goal, change };
    let wire = json!({
        "command": "change_goal", "goal": 5,
        "results": [{ "id": 6, "title": "Selesai", "measure": "tasks" }],
        "without_results": [6],
    });
    assert_eq!(to_value(&command).expect("JSON"), wire);
    assert_eq!(from_value::<Command>(wire).expect("a command"), command);
}

#[test]
fn what_comes_later_can_be_skipped() {
    let result = json!({ "id": 6, "title": "Lain", "measure": "money", "currency": "IDR" });
    let result: KeyResult = from_value(result).expect("a result");
    assert_eq!(result.measure, Measure::Unknown);
    let source = json!({ "about": "check_in", "goal": 5, "check_in": 8 });
    let source: InboxSource = from_value(source).expect("a source");
    let check_in = CheckInId::new(8).expect("an ID");
    let goal = GoalId::new(5).expect("an ID");
    assert_eq!(source, InboxSource::CheckIn { goal, check_in });
    assert_eq!(source.scope(), Scope::Goals);
    let reason = to_value(InboxReason::CheckIn).expect("JSON");
    assert_eq!(reason, "check_in");
}

#[test]
fn quarters_have_their_range() {
    let is_valid = |year, number| Quarter { year, number }.is_valid();
    assert!(is_valid(2027, 1) && is_valid(2000, 4) && is_valid(2999, 4));
    assert!(!is_valid(2027, 0) && !is_valid(2027, 5) && !is_valid(1999, 1) && !is_valid(3000, 1));
}

/// It has the simulation behind the name `goals`.
#[test]
fn an_older_application_is_offered_nothing() {
    let names = to_value(Capability::STEP_9).expect("JSON");
    assert_eq!(names, json!(["shared_goals"]));
    assert_eq!(RECORDS, 17);
}
