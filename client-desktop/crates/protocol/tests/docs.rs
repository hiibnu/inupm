//! What goes over the wire about documents, and what an older side makes of it.

use inupm_protocol::{
    Capability, Command, ConversationId, DocCommentId, DocHome, DocId, InboxItem, InboxReason,
    InboxSource, InboxSubject, Load, Message, Page, ProjectId, RECORDS, Record, RecordKey, Scope,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, from_value, json, to_value};

const AT: i64 = 1_800_000_000_000;

fn doc() -> DocId {
    DocId::new(41).expect("an ID")
}

fn comment() -> DocCommentId {
    DocCommentId::new(51).expect("an ID")
}

fn channel() -> DocHome {
    let conversation = ConversationId::new(5).expect("an ID");
    DocHome::Channel { conversation }
}

fn project() -> DocHome {
    let project = ProjectId::new(9).expect("an ID");
    DocHome::Project { project }
}

/// Reads it, and writes the same again.
fn both_ways<T: DeserializeOwned + Serialize>(wire: &Value) -> T {
    let read: T = from_value(wire.clone()).expect("it reads");
    assert_eq!(&to_value(&read).expect("it can be written"), wire);
    read
}

#[test]
fn a_document_goes_over_the_wire_flat() {
    let record: Record = both_ways(&json!({ "record": "doc", "id": 41, "home": "channel",
        "conversation": 5, "author": 1,
        "now": { "number": 3, "title": "Rencana", "body": "satu\ndua", "by": 2, "from": AT,
            "at": AT + 5, "restored": AT - 5 },
        "places": [{ "comment": 51, "part": 1 }] }));
    assert_eq!(record.key(), RecordKey::Doc { id: doc() });
    assert_eq!(record.scope(), channel().scope());
    both_ways::<RecordKey>(&json!({ "record": "doc", "id": 41 }));

    let least = json!({ "record": "doc", "id": 41, "home": "project", "project": 9, "author": 1,
        "now": { "number": 1, "by": 1, "from": AT, "at": AT } });
    assert_eq!(both_ways::<Record>(&least).scope(), project().scope());
}

#[test]
fn a_comment_names_the_home_of_its_document() {
    let record: Record = both_ways(&json!({ "record": "doc_comment", "id": 51, "doc": 41,
        "home": "project", "project": 9, "author": 1, "at": AT, "body": "Yakin?",
        "passage": "dua", "answers": [{ "author": 2, "at": AT, "body": "Ya" }], "resolved": 2 }));
    assert_eq!(record.key(), RecordKey::DocComment { id: comment() });
    assert_eq!(record.scope(), project().scope());
    both_ways::<RecordKey>(&json!({ "record": "doc_comment", "id": 51 }));
    both_ways::<Record>(
        &json!({ "record": "doc_comment", "id": 51, "doc": 41, "home": "channel",
        "conversation": 5, "author": 1, "at": AT, "body": "Yakin?" }),
    );
}

#[test]
fn a_home_that_nobody_knows_is_in_no_scope() {
    let wire = json!({ "record": "doc", "id": 41, "home": "shelf", "shelf": 3, "author": 1,
        "now": { "number": 1, "by": 1, "from": AT, "at": AT } });
    let record: Record = from_value(wire).expect("it reads");
    assert_eq!(record.scope(), Scope::Unknown);
}

#[test]
fn commands_are_written_like_this() {
    for wire in [
        json!({ "command": "create_doc", "id": 41, "home": "channel", "conversation": 5 }),
        json!({ "command": "create_doc", "id": 41, "home": "project", "project": 9,
            "title": "Rencana", "body": "satu" }),
        json!({ "command": "write_doc", "doc": 41, "from": {}, "to": { "title": "Rencana" } }),
        json!({ "command": "write_doc", "doc": 41, "from": { "body": "satu" },
            "to": { "body": "satu PG-3" }, "guessed": [{ "task": 12, "key": "PG-3" }],
            "restores": 2 }),
        json!({ "command": "delete_doc", "doc": 41 }),
        json!({ "command": "delete_doc", "doc": 41, "only_if_blank": true }),
        json!({ "command": "restore_doc", "doc": 41 }),
        json!({ "command": "comment_doc", "id": 51, "doc": 41, "body": "Yakin?" }),
        json!({ "command": "comment_doc", "id": 51, "doc": 41, "body": "Yakin?",
            "passage": { "text": "dua", "part": 1 } }),
        json!({ "command": "answer_doc_comment", "comment": 51, "body": "Ya" }),
        json!({ "command": "resolve_doc_comment", "comment": 51, "is_resolved": true }),
        json!({ "command": "delete_doc_comment", "comment": 51 }),
        json!({ "command": "restore_doc_comment", "comment": 51 }),
        json!({ "command": "send_message", "id": 20, "conversation": 5, "body": "",
            "shares_doc": 41 }),
    ] {
        assert_ne!(both_ways::<Command>(&wire), Command::Unknown);
    }
}

#[test]
fn older_versions_come_as_a_page() {
    both_ways::<Load>(&json!({ "load": "doc_versions", "doc": 41 }));
    let next = both_ways::<Load>(&json!({ "load": "doc_versions", "doc": 41, "before": 7 }));
    let before = Some(7);
    assert_eq!(next, Load::DocVersions { doc: doc(), before });
    let page = Page::default();
    let wire = to_value(&page).expect("it can be written");
    assert!(wire.get("versions").is_none() && wire.get("has_older").is_none());
}

#[test]
fn an_item_is_about_a_comment_on_the_document() {
    let item: InboxItem = both_ways(&json!({ "id": 900, "reason": "doc_comment",
        "source": { "about": "doc_comment", "doc": 41, "home": "channel", "conversation": 5,
            "comment": 51 },
        "from": 2, "at": AT, "raised": 7, "shown_at": AT }));
    assert_eq!(item.reason, InboxReason::DocComment);
    let source = InboxSource::DocComment {
        doc: doc(),
        home: channel(),
        comment: comment(),
    };
    assert_eq!(item.source, source);
    assert_eq!(Record::InboxItem(item).scope(), channel().scope());
    let subject: InboxSubject = both_ways(&json!({ "subject": "doc", "doc": 41 }));
    assert_eq!(subject, InboxSubject::Doc { doc: doc() });
}

/// Whoever does not see the document learns nothing but that there is one.
#[test]
fn a_message_shows_a_document() {
    let wire = json!({ "id": 20, "conversation": 5, "position": 3, "author": 1, "at": AT,
        "content": { "type": "text", "body": "", "is_edited": false }, "shares_doc": true });
    let hidden: Message = both_ways(&wire);
    assert!(hidden.shares_doc && hidden.doc.is_none());
    let mut wire = wire;
    wire["doc"] = json!({ "doc": 41, "home": "project", "project": 9, "was": "Rencana" });
    let link = both_ways::<Message>(&wire).doc.expect("a link");
    assert_eq!((link.doc, link.home), (doc(), project()));
}

/// An application of step 7 has the simulation behind the name `documents`.
#[test]
fn an_older_application_does_not_know_the_capability() {
    let name = to_value(Capability::Documents).expect("a name");
    assert_eq!(name, json!("shared_documents"));
    let old: Capability = from_value(json!("documents")).expect("it reads");
    assert_eq!(old, Capability::Unknown);
    assert_eq!(Capability::STEP_8, [Capability::Documents]);
    let older = Capability::STEP_5.into_iter().chain(Capability::STEP_6);
    let mut older = older.chain(Capability::STEP_7);
    assert!(older.all(|it| it != Capability::Documents));
    assert_eq!(RECORDS, 10);
}
