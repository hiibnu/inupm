//! How rules and the audit go over the wire, and what an older application makes
//! of them.

use inupm_protocol::{
    AuditEntry, AuditId, Audited, Capability, Command, ConversationId, InboxItem, InboxReason,
    Message, Record, RecordKey, RuleDeed, RuleId, RuleRun, RunFailure, RunOutcome, RunStep, Scope,
    WorkspaceId, audit::audit,
};
use serde_json::{from_value, json, to_value};

fn plan() -> serde_json::Value {
    json!({
        "name": "Kabari soal stok", "home": { "in": "channel", "conversation": 4 },
        "trigger": { "when": "words", "words": ["stok habis"] },
        "conditions": [{ "if": "author", "member": 2 }],
        "deeds": [
            { "do": "post", "conversation": 9, "text": "{nama}: {pesan}" },
            { "do": "tell", "member": 3, "text": "Cek gudang" },
        ],
    })
}

#[test]
fn a_rule_keeps_its_form() {
    let mut rule = plan();
    let more = json!({
        "record": "rule", "id": 5, "by": 1, "at": 1_798_000_000_000_i64, "runs_as": 2,
        "is_on": true, "last_run": 77,
    });
    let fields = more.as_object().expect("an object").clone();
    rule.as_object_mut().expect("an object").extend(fields);
    let read: Record = from_value(rule.clone()).expect("a rule");
    let id = ConversationId::new(4).expect("an ID");
    assert_eq!(read.scope(), Scope::Conversation { id });
    let id = RuleId::new(5).expect("an ID");
    assert_eq!(read.key(), RecordKey::Rule { id });
    assert_eq!(to_value(read).expect("JSON"), rule);

    let create = json!({ "command": "create_rule", "id": 5, "plan": plan() });
    let read: Command = from_value(create.clone()).expect("a command");
    assert_eq!(to_value(read).expect("JSON"), create);
}

#[test]
fn a_run_says_what_each_deed_did() {
    let run = json!({
        "id": 77, "rule": 5, "at": 1_798_000_000_000_i64,
        "subject": { "about": "message", "conversation": 4, "message": 8 },
        "outcome": { "outcome": "did", "steps": [
            { "did": "posted", "conversation": 9, "text": "Dewi: stok habis", "message": 10 },
            { "did": "failed", "why": "no_person" },
        ] },
    });
    let read: RuleRun = from_value(run.clone()).expect("a run");
    let failed = RunStep::Failed {
        why: RunFailure::NoPerson,
    };
    assert!(matches!(&read.outcome, RunOutcome::Did { steps } if steps[1] == failed));
    assert_eq!(to_value(read).expect("JSON"), run);
}

#[test]
fn what_a_rule_did_says_so() {
    let item = json!({
        "id": 1, "reason": "rule", "from": 2, "rule": { "id": 5, "name": "Kabari" },
        "source": { "about": "rule", "rule": 5, "run": 77,
            "subject": { "about": "clock", "at": 1_798_000_000_000_i64 } },
        "text": "Cek gudang", "at": 1_798_000_000_000_i64, "raised": 3,
        "shown_at": 1_798_000_000_000_i64,
    });
    let read: InboxItem = from_value(item.clone()).expect("an item");
    assert_eq!(read.reason, InboxReason::Rule);
    assert_eq!(read.source.scope(), Scope::Own);
    assert_eq!(to_value(read).expect("JSON"), item);

    let said = json!({
        "id": 1, "conversation": 4, "position": 2, "author": 2, "at": 0,
        "content": { "type": "text", "body": "Halo", "is_edited": false },
    });
    let read: Message = from_value(said).expect("a message of a person");
    assert_eq!(read.rule, None);
}

#[test]
fn the_audit_has_pages() {
    let id = WorkspaceId::new(7).expect("an ID");
    assert_eq!(audit(id, None), "/v1/workspaces/7/audit");
    let before = AuditId::new(9).expect("an ID");
    assert_eq!(audit(id, Some(before)), "/v1/workspaces/7/audit?before=9");
    let entry = json!({
        "id": 9, "by": 1, "at": 0, "what": { "what": "rule_switched", "rule": 5, "is_on": false },
    });
    let read: AuditEntry = from_value(entry.clone()).expect("an entry");
    assert_eq!(to_value(read).expect("JSON"), entry);
}

#[test]
fn what_comes_later_can_be_skipped() {
    let deed: RuleDeed = from_value(json!({ "do": "call", "member": 3 })).expect("a deed");
    assert_eq!(deed, RuleDeed::Unknown);
    let what: Audited = from_value(json!({ "what": "exported" })).expect("an entry");
    assert_eq!(what, Audited::Unknown);
    let why: RunFailure = from_value(json!("no_room")).expect("a reason");
    assert_eq!(why, RunFailure::Other);
}

/// It has the simulation behind the name `automation`.
#[test]
fn an_older_application_is_offered_nothing() {
    let names = to_value(Capability::STEP_10).expect("JSON");
    assert_eq!(names, json!(["shared_automation", "audit_log"]));
}
