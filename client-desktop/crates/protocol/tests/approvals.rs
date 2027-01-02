//! What goes over the wire about requests for approval, and what an older side
//! makes of it.

use inupm_protocol::{
    ApprovalId, ApprovalKind, Capability, Command, InboxItem, InboxReason, InboxSource,
    InboxSubject, Message, RECORDS, Record, RecordKey, Scope,
};
use serde_json::{Value, from_value, json, to_value};

const AT: i64 = 1_800_000_000_000;

fn id() -> ApprovalId {
    ApprovalId::new(31).expect("an ID")
}

#[test]
fn a_request_goes_over_the_wire_flat() {
    let wire = json!({ "record": "approval", "id": 31, "by": 1, "at": AT,
        "what": { "kind": "leave", "from": 20_000, "to": 20_002 }, "title": "Cuti",
        "note": "Tiga hari",
        "files": [{ "id": 40, "name": "surat.pdf", "size": 9 }], "is_in_order": true, "task": 12, "card": 20, "is_withdrawn": true,
        "approvers": [
            { "member": 2, "answer": { "is_yes": false, "reason": "Terlalu ramai", "at": AT } },
            { "member": 3 },
        ] });
    let record: Record = from_value(wire.clone()).expect("it reads");
    assert_eq!(to_value(&record).expect("it can be written"), wire);
    assert_eq!(record.key(), RecordKey::Approval { id: id() });
    assert_eq!(record.scope(), Scope::Own);
    let key = json!({ "record": "approval", "id": 31 });
    assert_eq!(to_value(record.key()).expect("it can be written"), key);

    let least = json!({ "record": "approval", "id": 31, "by": 1, "at": AT,
        "what": { "kind": "other" }, "title": "Akses", "approvers": [{ "member": 2 }] });
    let record: Record = from_value(least.clone()).expect("it reads");
    assert_eq!(to_value(record).expect("it can be written"), least);
}

#[test]
fn each_kind_has_its_details() {
    for (wire, is_known) in [
        (json!({ "kind": "leave", "from": 1, "to": 1 }), true),
        (json!({ "kind": "purchase", "amount": 2_500_000 }), true),
        (json!({ "kind": "document" }), true),
        (json!({ "kind": "other" }), true),
        (json!({ "kind": "travel", "to": "Solo" }), false),
    ] {
        let kind: ApprovalKind = from_value(wire.clone()).expect("it reads");
        assert_eq!(kind != ApprovalKind::Unknown, is_known);
        if is_known {
            assert_eq!(to_value(kind).expect("it can be written"), wire);
        }
    }
}

#[test]
fn commands_are_written_like_this() {
    for wire in [
        json!({ "command": "ask_approval", "id": 31,
            "what": { "kind": "purchase", "amount": 2_500_000 }, "title": "Rak", "note": "Dua",
            "files": [40, 41],
            "approvers": [2, 3], "is_in_order": true, "task": 12,
            "card": { "id": 20, "conversation": 5, "thread": 19 } }),
        json!({ "command": "ask_approval", "id": 31, "what": { "kind": "document" },
            "title": "Kontrak", "approvers": [2] }),
        json!({ "command": "answer_approval", "approval": 31, "is_yes": true }),
        json!({ "command": "answer_approval", "approval": 31, "is_yes": false,
            "reason": "Terlalu mahal" }),
        json!({ "command": "take_back_answer", "approval": 31 }),
        json!({ "command": "withdraw_approval", "approval": 31, "is_withdrawn": true }),
        json!({ "command": "delete_approval", "approval": 31 }),
    ] {
        let command: Command = from_value(wire.clone()).expect("it reads");
        assert_ne!(command, Command::Unknown);
        assert_eq!(to_value(command).expect("it can be written"), wire);
    }
}

#[test]
fn an_item_is_about_the_request_alone() {
    for (word, reason) in [
        ("approval", InboxReason::Approval),
        ("answered", InboxReason::Answered),
    ] {
        let wire = json!({ "id": 900, "reason": word, "source": { "about": "approval",
            "approval": 31 }, "from": 2, "at": AT, "raised": 7, "shown_at": AT });
        let item: InboxItem = from_value(wire.clone()).expect("it reads");
        assert_eq!(item.reason, reason);
        assert_eq!(item.source, InboxSource::Approval { approval: id() });
        assert_eq!(to_value(&item).expect("it can be written"), wire);
        assert_eq!(Record::InboxItem(item).scope(), Scope::Own);
    }
    let subject = InboxSubject::Approval { approval: id() };
    let wire = json!({ "subject": "approval", "approval": 31 });
    assert_eq!(to_value(subject).expect("it can be written"), wire);
}

/// The others in the conversation get nothing but this.
#[test]
fn a_card_says_only_that_somebody_asks() {
    let card = |more: Value| {
        let mut wire = json!({ "id": 20, "conversation": 5, "position": 3, "author": 1, "at": AT,
            "content": { "type": "text", "body": "", "is_edited": false } });
        let fields = wire.as_object_mut().expect("an object");
        fields.extend(more.as_object().expect("an object").clone());
        wire
    };
    let wire = card(json!({ "asks_approval": true }));
    let message: Message = from_value(wire.clone()).expect("it reads");
    assert!(message.asks_approval);
    assert_eq!(to_value(message).expect("it can be written"), wire);
    let message: Message = from_value(card(json!({}))).expect("it reads");
    assert!(!message.asks_approval);
}

/// An application of step 6 has the simulation behind the name `approvals`.
#[test]
fn an_older_application_does_not_know_the_capability() {
    let name = to_value(Capability::Approvals).expect("a name");
    assert_eq!(name, json!("approval_requests"));
    let old: Capability = from_value(json!("approvals")).expect("it reads");
    assert_eq!(old, Capability::Unknown);
    assert_eq!(Capability::STEP_7, [Capability::Approvals]);
    for older in [&Capability::STEP_5[..], &Capability::STEP_6[..]] {
        assert!(!older.contains(&Capability::Approvals));
    }
    let name = to_value(Capability::STEP_23).expect("a name");
    assert_eq!(name, json!(["approval_files"]));
    assert_eq!(RECORDS, 19);
}
