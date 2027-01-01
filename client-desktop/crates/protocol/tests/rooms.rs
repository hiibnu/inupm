//! What goes over the wire about rooms for meetings, and what an older side makes
//! of it.

use inupm_protocol::{
    Booking, Capability, Command, MeetingPlan, MeetingRoom, Record, RecordKey, RoomId, Scope,
};
use serde_json::{from_value, json, to_value};

#[test]
fn a_room_tells_when_it_is_taken_and_nothing_more() {
    let wire = json!({ "record": "meeting_room", "id": 7, "name": "Ruang Lantai 2",
        "taken": [{ "meeting": 9, "at": 1_800_000_000_000_i64, "minutes": 30 }] });
    let record: Record = from_value(wire.clone()).expect("it reads");
    let id = RoomId::new(7).expect("an ID");
    assert_eq!(record.key(), RecordKey::MeetingRoom { id });
    assert_eq!(record.scope(), Scope::Workspace);
    let Record::MeetingRoom(MeetingRoom { taken, .. }) = &record else {
        panic!("{record:?}");
    };
    let [Booking { minutes: 30, .. }] = taken[..] else {
        panic!("{taken:?}");
    };
    assert_eq!(to_value(&record).expect("JSON"), wire);

    let free = json!({ "record": "meeting_room", "id": 7, "name": "Ruang Lantai 2" });
    let record: Record = from_value(free.clone()).expect("it reads");
    assert_eq!(to_value(record).expect("JSON"), free);
}

#[test]
fn a_plan_from_before_rooms_has_none() {
    let mut wire = json!({ "title": "Stok", "at": 1_800_000_000_000_i64, "minutes": 30,
        "people": [1] });
    let plan: MeetingPlan = from_value(wire.clone()).expect("it reads");
    assert_eq!(plan.room, None);
    assert_eq!(to_value(plan).expect("JSON"), wire);
    wire["room"] = json!(7);
    let plan: MeetingPlan = from_value(wire.clone()).expect("it reads");
    assert_eq!(plan.room, RoomId::new(7));
    assert_eq!(to_value(plan).expect("JSON"), wire);
}

#[test]
fn every_command_returns() {
    for wire in [
        json!({ "command": "create_room", "id": 7, "name": "Aula" }),
        json!({ "command": "rename_room", "room": 7, "name": "Aula" }),
        json!({ "command": "delete_room", "room": 7 }),
        json!({ "command": "restore_room", "room": 7 }),
    ] {
        let command: Command = from_value(wire.clone()).expect("it reads");
        assert_ne!(command, Command::Unknown, "{wire}");
        assert_eq!(to_value(command).expect("JSON"), wire);
    }
}

#[test]
fn rooms_have_a_name_of_their_own_among_the_capabilities() {
    let names = to_value(Capability::STEP_12).expect("JSON");
    assert_eq!(names, json!(["meeting_rooms"]));
    assert!((Capability::Unknown as u32) < 64);
}
