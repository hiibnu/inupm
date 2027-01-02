//! What goes over the wire, and what an older application makes of it.

use std::fmt::Debug;

use inupm_protocol::{
    Access, Answer, Batch, Capability, ChatLine, ClientFrame, Command, CommandId, Conversation,
    ConversationId, ConversationKind, Dates, Day, Delivery, Due, Epoch, ErrorBody, ErrorCode,
    GoodbyeReason, Hello, Member, MemberId, Membership, Message, MessageContent, MessageId,
    MinuteOfDay, NewDetails, NewMessage, NewTask, Outcome, PROTOCOL, Position, Posting, Priority,
    Profile, ProfileField, Project, ProjectFacts, ProjectId, Rank, ReadMark, Record, RecordKey,
    Refusal, RefusalReason, Resume, Scope, ScopeContent, Seq, ServerFrame, SessionInfo, Snapshot,
    Stage, StageId, StageKind, Task, TaskDetails, TaskField, TaskId, Timestamp, Workspace,
    WorkspaceId,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, from_str, from_value, json, to_string, to_value};

const EPOCH: Epoch = Epoch::from_bytes([7; 16]);
const COMMAND: CommandId = CommandId::from_bytes([0xab; 16]);
const AT: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);

fn id<T: TryFrom<u64>>(id: u64) -> T
where
    T::Error: Debug,
{
    id.try_into().expect("in range")
}

fn returns<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
    let text = to_string(value).expect("it can be written");
    assert_eq!(
        &from_str::<T>(&text).expect("it can be read"),
        value,
        "{text}"
    );
}

fn dates() -> Dates {
    let day = |day| Day::new(day).expect("in range");
    Dates {
        start: Some(day(20_810)),
        due: Some(Due {
            day: day(20_813),
            minute: MinuteOfDay::new(17 * 60),
        }),
    }
}

fn message(content: MessageContent) -> Record {
    Record::Message(Message::new(
        id(MessageId::LIMIT - 1),
        id(ConversationId::LIMIT - 1),
        Position(12),
        id(MemberId::LIMIT - 1),
        AT,
        content,
    ))
}

fn task() -> Record {
    Record::Task(Task {
        id: id(TaskId::LIMIT - 1),
        project: id(ProjectId::LIMIT - 1),
        number: 12,
        title: "Pesan \"rak\"".into(),
        description: "- satu\n- dua".into(),
        stage: id(StageId::LIMIT - 1),
        priority: Priority::Urgent,
        owner: id(3),
        dates: dates(),
        rank: Rank(-Rank::GAP),
        created_by: id(4),
        created_at: AT,
        details: TaskDetails::default(),
    })
}

fn records() -> Vec<Record> {
    let lines = [
        ChatLine::Joined,
        ChatLine::Left,
        ChatLine::Added {
            members: vec![id(1), id(2)],
        },
        ChatLine::Removed { member: id(2) },
        ChatLine::Manager {
            member: id(2),
            is_manager: true,
        },
    ];
    let lines = lines.map(|line| message(MessageContent::Line { line }));
    let mut records = vec![
        Record::Workspace(Workspace {
            id: id(WorkspaceId::LIMIT - 1),
            name: "Rakit".into(),
            utc_offset_minutes: 420,
            holidays: vec![inupm_protocol::Holiday {
                day: inupm_protocol::Day::FIRST_IN_APP,
                name: "Cuti bersama".into(),
            }],
        }),
        Record::Member(Member {
            id: id(1),
            name: "Rani".into(),
            job: String::new(),
            access: Access::Owner,
            is_active: true,
            profile: Profile::default(),
        }),
        Record::Conversation(Conversation {
            id: id(5),
            kind: ConversationKind::Channel,
            name: "gudang".into(),
            description: "Stok".into(),
            members: vec![id(1), id(2)],
            managers: vec![id(1)],
            posting: Posting::Managers,
            project: Some(id(9)),
            is_private: true,
            is_archived: false,
        }),
        Record::ReadMark(ReadMark {
            conversation: id(5),
            seen: Position(11),
            unread: None,
            mentions: 0,
        }),
        Record::Project(Project {
            id: id(9),
            name: "Gudang".into(),
            prefix: "PG".into(),
            is_private: false,
            is_archived: false,
            is_restricted: false,
            members: Vec::new(),
            stages: vec![
                Stage {
                    id: id(90),
                    kind: StageKind::NotStarted,
                    name: None,
                    color: None,
                },
                Stage {
                    id: id(92),
                    kind: StageKind::InReview,
                    name: Some("Dicek".into()),
                    color: Some(3),
                },
            ],
            fields: Vec::new(),
            facts: ProjectFacts::default(),
        }),
        task(),
        message(MessageContent::Text {
            body: "Halo 👋\n\"dunia\"".into(),
            is_edited: true,
        }),
    ];
    records.extend(lines);
    records
}

fn commands() -> Vec<Command> {
    let fields = [
        TaskField::Title { value: "A".into() },
        TaskField::Description {
            value: String::new(),
        },
        TaskField::Stage { value: id(91) },
        TaskField::Priority {
            value: Priority::High,
        },
        TaskField::Owner { value: id(2) },
        TaskField::Dates { value: dates() },
        TaskField::Dates {
            value: Dates::default(),
        },
    ];
    let mut commands = vec![
        Command::SendMessage(NewMessage::text(id(1), id(5), "Halo")),
        Command::EditMessage {
            message: id(1),
            body: "Halo!".into(),
        },
        Command::DeleteMessage { message: id(1) },
        Command::RestoreMessage { message: id(1) },
        Command::MarkRead {
            conversation: id(5),
            seen: Position(3),
        },
        Command::CreateTask(NewTask {
            id: id(2),
            project: id(9),
            title: "Pesan rak".into(),
            description: String::new(),
            stage: id(90),
            priority: Priority::Normal,
            owner: id(1),
            dates: dates(),
            after: Some(id(7)),
            details: NewDetails::default(),
        }),
        Command::PlaceTask {
            task: id(2),
            after: None,
        },
        Command::DeleteTask { task: id(2) },
        Command::RestoreTask { task: id(2) },
        Command::AddToChannel {
            conversation: id(5),
            members: vec![id(3)],
        },
        Command::RemoveFromChannel {
            conversation: id(5),
            member: id(3),
        },
        Command::RenameWorkspace {
            name: "Rakit".into(),
        },
        Command::ChangeProfile {
            to: ProfileField::Name {
                value: "Rani".into(),
            },
        },
        Command::ChangeProfile {
            to: ProfileField::Job {
                value: String::new(),
            },
        },
        Command::SetAccess {
            member: id(3),
            to: Access::Guest,
            only_if: Some(Access::Member),
        },
        Command::DeactivateMember { member: id(3) },
        Command::RestoreMember { member: id(3) },
    ];
    for field in fields {
        for only_if in [None, Some(field.clone())] {
            commands.push(Command::ChangeTask {
                task: id(2),
                to: field.clone(),
                only_if,
            });
        }
    }
    commands
}

#[test]
fn everything_returns_as_it_was() {
    let records = records();
    for record in &records {
        returns(record);
        returns(&record.key());
        returns(&record.scope());
    }
    returns(&Batch {
        id: COMMAND,
        commands: commands(),
    });
    for outcome in [
        Outcome::Accepted,
        Outcome::Refused(Refusal {
            command: 3,
            reason: RefusalReason::Unavailable,
        }),
    ] {
        returns(&Answer {
            id: COMMAND,
            epoch: EPOCH,
            seq: Seq(u64::MAX),
            outcome,
            replaced: Vec::new(),
            replaced_tags: Vec::new(),
            replaced_sections: Vec::new(),
        });
    }
    let content = ScopeContent {
        scope: Scope::Conversation { id: id(5) },
        from: None,
        records: records.clone(),
    };
    let delivery = Delivery {
        from: Seq(4),
        to: Seq(9),
        lost: vec![Scope::Project { id: id(9) }],
        gained: vec![content.clone()],
        removed: vec![RecordKey::Message { id: id(1) }],
        records,
    };
    returns(&ServerFrame::Delivery(delivery));
    returns(&ServerFrame::Delivery(Delivery {
        from: Seq(4),
        to: Seq(9),
        ..Delivery::default()
    }));
    returns(&ServerFrame::Hello(Hello {
        protocol: PROTOCOL,
        epoch: EPOCH,
        seq: Seq(9),
        me: id(1),
        capabilities: Capability::STEP_1.to_vec(),
        resume: Resume::Continue,
    }));
    returns(&ServerFrame::Goodbye {
        reason: GoodbyeReason::SignedOut,
    });
    returns(&ClientFrame::Start {
        protocol: PROTOCOL,
        epoch: EPOCH,
        cursor: Seq(4),
    });
    returns(&Snapshot {
        epoch: EPOCH,
        seq: Seq(9),
        me: id(1),
        capabilities: Capability::STEP_1.to_vec(),
        scopes: vec![content],
    });
    returns(&SessionInfo {
        memberships: vec![Membership {
            workspace: id(1 << 31),
            member: id(1),
            name: "Rakit".into(),
            people: 3,
            access: Access::Admin,
        }],
        account: None,
        invitations: Vec::new(),
        is_closed: false,
    });
    returns(&ErrorBody::from(ErrorCode::Unavailable));
}

/// Saved copies and other versions read these names, so they never change.
#[test]
fn the_names_on_the_wire_stay() {
    let batch = Batch {
        id: COMMAND,
        commands: vec![
            Command::SendMessage(NewMessage::text(id(1), id(5), "Halo")),
            Command::ChangeTask {
                task: id(2),
                to: TaskField::Dates { value: dates() },
                only_if: None,
            },
        ],
    };
    assert_eq!(
        to_value(batch).unwrap(),
        json!({
            "id": "abababababababababababababababab",
            "commands": [
                { "command": "send_message", "id": 1, "conversation": 5, "body": "Halo" },
                { "command": "change_task", "task": 2, "to": {
                    "field": "dates",
                    "value": { "start": 20_810, "due": { "day": 20_813, "minute": 1020 } },
                } },
            ],
        })
    );
    let delivery = ServerFrame::Delivery(Delivery {
        from: Seq(4),
        to: Seq(5),
        lost: vec![Scope::Conversation { id: id(5) }],
        gained: vec![ScopeContent {
            scope: Scope::Workspace,
            from: None,
            records: Vec::new(),
        }],
        removed: vec![RecordKey::Task { id: id(2) }],
        records: vec![Record::ReadMark(ReadMark {
            conversation: id(6),
            seen: Position(1),
            unread: None,
            mentions: 0,
        })],
    });
    assert_eq!(
        to_value(delivery).unwrap(),
        json!({
            "frame": "delivery", "from": 4, "to": 5,
            "lost": [{ "scope": "conversation", "id": 5 }],
            "gained": [{ "scope": "workspace", "records": [] }],
            "removed": [{ "record": "task", "id": 2 }],
            "records": [{ "record": "read_mark", "conversation": 6, "seen": 1, "mentions": 0 }],
        })
    );
    let refused = Outcome::Refused(Refusal {
        command: 0,
        reason: RefusalReason::Invalid,
    });
    assert_eq!(
        to_value(refused).unwrap(),
        json!({ "result": "refused", "command": 0, "reason": "invalid" })
    );
}

#[test]
fn news_from_a_newer_server_is_skipped_and_the_rest_is_kept() {
    let mut known = to_value(task()).unwrap();
    known["emoji"] = json!({ "any": ["thing"] });
    known["priority"] = json!("whenever");
    let frame = json!({
        "frame": "delivery", "from": 4, "to": 9, "mood": 1,
        "lost": [{ "scope": "document", "id": 3 }],
        "gained": [{ "scope": "document", "id": 3, "records": [{ "record": "document", "id": 1 }] }],
        "removed": [{ "record": "document", "id": 3 }],
        "records": [
            { "record": "document", "id": 3, "body": { "deep": [1, 2] } },
            known,
            { "record": "message", "id": 1, "conversation": 5, "position": 1, "author": 1, "at": 0,
              "content": { "type": "poll", "options": ["a"] } },
            { "record": "message", "id": 2, "conversation": 5, "position": 2, "author": 1, "at": 0,
              "content": { "type": "line", "line": { "line": "painted", "to": "x" } } },
        ],
    });
    let ServerFrame::Delivery(delivery) = from_value(frame).unwrap() else {
        panic!("a delivery");
    };
    assert_eq!((delivery.from, delivery.to), (Seq(4), Seq(9)));
    assert_eq!(delivery.lost, [Scope::Unknown]);
    assert_eq!(delivery.gained[0].scope, Scope::Unknown);
    assert_eq!(delivery.gained[0].records, [Record::Unknown]);
    assert_eq!(delivery.removed, [RecordKey::Unknown]);
    assert_eq!(delivery.records[0], Record::Unknown);
    assert!(
        matches!(&delivery.records[1], Record::Task(task) if task.priority == Priority::Unknown)
    );
    let contents = delivery.records[2..].iter().map(|record| match record {
        Record::Message(message) => message.content.clone(),
        _ => panic!("a message"),
    });
    assert_eq!(
        contents.collect::<Vec<_>>(),
        [
            MessageContent::Unknown,
            MessageContent::Line {
                line: ChatLine::Unknown
            }
        ]
    );
}

#[test]
fn every_open_list_knows_the_unknown() {
    fn reads<T: DeserializeOwned + PartialEq + Debug>(from: Value, expected: &T) {
        assert_eq!(&from_value::<T>(from).unwrap(), expected);
    }
    let new = || json!("brand_new");
    reads(new(), &Access::Unknown);
    reads(new(), &ConversationKind::Unknown);
    reads(new(), &Posting::Unknown);
    reads(new(), &StageKind::Unknown);
    reads(new(), &Capability::Unknown);
    reads(new(), &GoodbyeReason::Unknown);
    reads(new(), &RefusalReason::Unknown);
    reads(new(), &ErrorCode::Unknown);
    reads(new(), &Resume::Reload);
    reads(
        json!({ "frame": "singing", "member": 1 }),
        &ServerFrame::Unknown,
    );
    reads(
        json!({ "frame": "singing", "in": 1 }),
        &ClientFrame::Unknown,
    );
    reads(json!({ "command": "vote", "to": 1 }), &Command::Unknown);
    reads(json!({ "field": "tags", "add": [1] }), &TaskField::Unknown);
    reads(
        json!({ "field": "motto", "file": 1 }),
        &ProfileField::Unknown,
    );
}

#[test]
fn a_number_out_of_range_is_no_id() {
    assert!(from_value::<MessageId>(json!(0)).is_err());
    assert!(from_value::<MessageId>(json!(MessageId::LIMIT)).is_err());
    assert!(from_value::<MemberId>(json!(1_u64 << 40)).is_err());
    assert!(MemberId::try_from(-1_i64).is_err());
    assert_eq!(i64::from(id::<TaskId>(7)), 7);
    for text in ["", "ab", &"AB".repeat(16), &"+1".repeat(16)] {
        assert!(from_value::<CommandId>(json!(text)).is_err(), "{text}");
    }
    assert!(from_value::<Day>(json!(-1)).is_err());
    assert!(from_value::<MinuteOfDay>(json!(1440)).is_err());
}
