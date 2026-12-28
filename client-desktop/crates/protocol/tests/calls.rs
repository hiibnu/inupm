//! What goes over the wire about calls and meetings, and what an older side makes of it.

use inupm_protocol::{
    Call, CallAnswer, CallPass, CallSeat, CallState, Capability, ChatLine, Command, ContentId,
    ConversationId, LeaveCall, MemberId, Message, MessageContent, MessageId, Position, Record,
    RecordKey, Scope, StartCall, Timestamp,
};
use serde_json::{from_value, json, to_value};

fn call() -> Call {
    Call {
        id: MessageId::new(9).expect("an ID"),
        conversation: ConversationId::new(5).expect("an ID"),
        by: MemberId::new(1).expect("an ID"),
        meeting: None,
        state: CallState::Ringing,
        started: Timestamp::from_unix_millis(1_800_000_000_000),
        ended: None,
        people: vec![MemberId::new(1).expect("an ID")],
        guests: vec![MemberId::new(1).expect("an ID")],
    }
}

fn seat() -> CallSeat {
    CallSeat {
        member: MemberId::new(1).expect("an ID"),
        stay: ContentId::new(77).expect("an ID"),
    }
}

#[test]
fn a_call_is_a_record_of_its_conversation_and_a_line() {
    let record = Record::Call(call());
    let wire = json!({ "record": "call", "id": 9, "conversation": 5, "by": 1,
        "state": "ringing", "started": 1_800_000_000_000_i64, "people": [1], "guests": [1] });
    assert_eq!(to_value(&record).expect("it can be written"), wire);
    assert_eq!(from_value::<Record>(wire).expect("it reads"), record);
    assert_eq!(record.key(), RecordKey::Call { id: call().id });
    let id = call().conversation;
    assert_eq!(record.scope(), Scope::Conversation { id });

    let line = ChatLine::Call { call: call() };
    let content = MessageContent::Line { line };
    let started = call().started;
    let line = Message::new(call().id, id, Position(3), call().by, started, content);
    let wire = to_value(&line).expect("it can be written");
    assert_eq!(wire["content"]["line"]["line"], json!("call"), "{wire}");
    assert_eq!(from_value::<Message>(wire).expect("it reads"), line);
}

#[test]
fn a_meeting_goes_over_the_wire_flat() {
    let wire = json!({ "record": "meeting", "id": 9, "conversation": 5, "by": 1,
        "title": "Stok", "at": 1_800_000_000_000_i64, "minutes": 30, "people": [1, 2] });
    let record: Record = from_value(wire.clone()).expect("it reads");
    assert_eq!(to_value(&record).expect("it can be written"), wire);
    let id = MessageId::new(9).expect("an ID");
    assert_eq!(record.key(), RecordKey::Meeting { id });
    let conversation = call().conversation;
    assert_eq!(record.scope(), Scope::Conversation { id: conversation });

    let change = json!({ "command": "change_meeting", "meeting": 9, "title": "Stok",
        "at": 1_800_000_000_000_i64, "minutes": 30, "people": [1], "note": "Bawa daftar" });
    let command: Command = from_value(change.clone()).expect("it reads");
    assert_eq!(to_value(command).expect("it can be written"), change);
    // As an application from before meetings says it.
    let start: StartCall = from_value(json!({ "conversation": 5 })).expect("it reads");
    assert_eq!(start.meeting, None);
}

#[test]
fn what_is_new_reads_as_unknown_and_is_over() {
    let state: CallState = from_value(json!("on_hold")).expect("it reads");
    assert!(state == CallState::Unknown && state.is_over());
    let answer: CallAnswer = from_value(json!({ "result": "later", "by": 3 })).expect("it reads");
    assert_eq!(answer, CallAnswer::Unknown);
}

#[test]
fn a_seat_has_one_name() {
    assert_eq!(seat().to_string(), "1-77");
    assert_eq!("1-77".parse(), Ok(seat()));
    for wrong in [
        "", "1", "1-", "-1", "0-7", "1-0", "+1-77", "01-77", "1-77-", "1- 77", "rani-1",
    ] {
        assert!(wrong.parse::<CallSeat>().is_err(), "{wrong}");
    }
    let leave = LeaveCall {
        call: call().id,
        seat: seat(),
    };
    let wire = json!({ "call": 9, "seat": "1-77" });
    assert_eq!(to_value(leave).expect("it can be written"), wire);
}

#[test]
fn a_pass_never_shows_its_token() {
    let pass = CallPass {
        call: call(),
        seat: seat(),
        url: "wss://inupm.example".into(),
        token: "hidden".into(),
    };
    assert!(!format!("{:?}", CallAnswer::In(pass)).contains("hidden"));
}

/// An application of step 5 has the simulation behind the name `calls`.
#[test]
fn an_older_application_does_not_know_the_capability() {
    let name = to_value(Capability::Calls).expect("a name");
    assert_eq!(name, json!("live_calls"));
    assert!(!Capability::STEP_5.contains(&Capability::Calls));
    let name = to_value(Capability::Meetings).expect("a name");
    assert_eq!(name, json!("planned_meetings"));
}
