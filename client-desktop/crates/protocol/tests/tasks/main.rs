//! What step 4 adds: projects, tags, tasks with everything on them, and what an
//! older application makes of it.

use std::fmt::Debug;

use inupm_protocol::{
    Answer, Batch, Capability, Command, CommandId, Comment, CommentFileSearch, CommentSearch,
    CommentStretch, Dates, Day, Due, Emoji, Epoch, Field, FieldKind, FieldOption, FieldValue, File,
    FilePurpose, FoundCommentPlace, FoundComments, FoundTaskFile, FoundTaskFilePlace,
    FoundTaskFiles, GoalStatus, Handoff, Happened, IdMint, KeyIn, Load, Message, MessageContent,
    MinuteOfDay, NewTemplate, Outcome, PROTOCOL, Page, PlannedDue, PlannedStep, Position, Priority,
    Project, ProjectFacts, RECORDS, Rank, Reaction, Record, RecordKey, Relation, RelationKind,
    Repeat, ReplacedTag, SHOWN_FROM, SaidIn, Scope, Seq, Stage, StageKind, StageMark, Step, Tag,
    TagFate, Task, TaskChange, TaskDetails, TaskField, TaskFile, TaskLink, TaskName, TaskPlan,
    Template, Timestamp, ValueIn, limits, search,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, from_str, from_value, json, to_string, to_value};

mod commands;

const AT: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);

fn id<T: TryFrom<u64>>(id: u64) -> T
where
    T::Error: Debug,
{
    id.try_into().expect("in range")
}

fn returns<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
    let text = to_string(value).expect("it can be written");
    let read = from_str::<T>(&text).expect("it can be read");
    assert_eq!(&read, value, "{text}");
}

fn is_written<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T, as_json: &Value) {
    assert_eq!(&to_value(value).expect("it can be written"), as_json);
    returns(value);
}

fn day(day: i32) -> Day {
    Day::new(day).expect("in range")
}

fn due() -> Due {
    Due {
        day: day(20_813),
        minute: MinuteOfDay::new(870),
    }
}

fn file(of: u64) -> File {
    File {
        id: id(of),
        name: "Rak.pdf".into(),
        size: 9_000_000,
        picture: None,
    }
}

fn task(details: TaskDetails) -> Task {
    Task {
        id: id(12),
        project: id(9),
        number: 3,
        title: "Pesan rak".into(),
        description: String::new(),
        stage: id(90),
        priority: Priority::Normal,
        owner: id(1),
        dates: Dates::default(),
        rank: Rank(0),
        created_by: id(1),
        created_at: AT,
        details,
    }
}

fn values() -> Vec<ValueIn> {
    let values = [
        FieldValue::Text {
            value: "Bekasi".into(),
        },
        FieldValue::Number { value: -1_500 },
        FieldValue::Choice { option: id(41) },
        FieldValue::Date { day: day(20_800) },
        FieldValue::Person { member: id(2) },
        FieldValue::Checked,
    ];
    let values = (31..).zip(values);
    values
        .map(|(field, value)| ValueIn {
            field: id(field),
            value,
        })
        .collect()
}

fn details() -> TaskDetails {
    TaskDetails {
        former: vec![KeyIn {
            project: id(8),
            number: 214,
        }],
        whole: Some(id(11)),
        helpers: vec![id(2), id(3)],
        tags: vec![id(21), id(20)],
        steps: vec![
            Step {
                id: id(51),
                text: "Ukur".into(),
                is_done: true,
                owner: Some(id(2)),
                due: Some(due()),
            },
            Step {
                id: id(50),
                text: "Pesan".into(),
                is_done: false,
                owner: None,
                due: None,
            },
        ],
        values: values(),
        files: vec![TaskFile {
            file: file(60),
            by: id(2),
            at: AT,
        }],
        relations: vec![Relation {
            other: id(13),
            project: id(8),
            kind: RelationKind::BlockedBy,
        }],
        repeat: Some(Repeat::Month { day: 31 }),
        next: Some(id(14)),
        comments: 4,
        finished_at: Some(AT),
        handoff: Some(Handoff {
            from: id(1),
            to: id(2),
            at: AT,
        }),
        only: Some(id(1)),
    }
}

fn plan() -> TaskPlan {
    TaskPlan {
        title: "Buka gudang".into(),
        description: "Tiap cabang".into(),
        priority: Priority::High,
        owner: id(1),
        helpers: vec![id(2)],
        start: Some(0),
        due: Some(PlannedDue {
            after: 14,
            minute: MinuteOfDay::new(0),
        }),
        tags: vec![id(20)],
        values: values(),
        steps: vec![PlannedStep {
            text: "Kunci".into(),
            owner: Some(id(1)),
            due: Some(PlannedDue {
                after: 1,
                minute: None,
            }),
        }],
        repeat: Some(Repeat::TwoWeeks),
        whole: Some(0),
    }
}

#[test]
fn records_return() {
    let options = vec![FieldOption {
        id: id(41),
        name: "Timur".into(),
        color: 2,
    }];
    let field = |of, kind, options| Field {
        id: id(of),
        name: "Lokasi".into(),
        kind,
        is_shown: true,
        options,
    };
    let kinds = [
        FieldKind::Text,
        FieldKind::Number,
        FieldKind::Date,
        FieldKind::Person,
        FieldKind::Checkbox,
    ];
    let fields = (31..).zip(kinds);
    let fields = fields.map(|(of, kind)| field(of, kind, Vec::new()));
    let project = Record::Project(Project {
        id: id(9),
        name: "Gudang".into(),
        prefix: "GD".into(),
        is_private: false,
        is_archived: true,
        is_restricted: true,
        members: vec![id(2), id(1)],
        stages: vec![Stage {
            id: id(90),
            kind: StageKind::Done,
            name: Some("Beres".into()),
            color: Some(5),
        }],
        fields: fields
            .chain([field(40, FieldKind::Choice, options)])
            .collect(),
        facts: ProjectFacts {
            client: "PT Sumber Rejeki".into(),
            category: "Produk digital".into(),
            deadline: Day::new(20_800),
            health: Some(GoalStatus::AtRisk),
        },
    });
    let comment = Record::Comment(Comment {
        id: id(70),
        task: id(12),
        project: id(9),
        position: Position(5),
        author: id(2),
        at: AT,
        body: "Sudah @rani".into(),
        is_edited: true,
        answers: Some(id(69)),
        files: vec![file(61)],
        reactions: vec![Reaction {
            emoji: Emoji::Custom { id: id(3) },
            by: vec![id(1)],
        }],
    });
    let template = Record::Template(Template {
        id: id(80),
        project: id(9),
        name: "Cabang baru".into(),
        plans: vec![plan()],
    });
    for record in [project, Record::Task(task(details())), comment, template] {
        returns(&record);
        assert_eq!(record.scope(), Scope::Project { id: id(9) });
        returns(&record.key());
    }
}

#[test]
fn a_tag_is_seen_where_it_is_used() {
    let tag = |private_in, fate| {
        Record::Tag(Tag {
            id: id(20),
            name: "rak".into(),
            color: 7,
            private_in,
            fate,
        })
    };
    let shared = tag(None, Some(TagFate::MergedInto { tag: id(21) }));
    assert_eq!(shared.scope(), Scope::Workspace);
    is_written(
        &shared,
        &json!({
            "record": "tag", "id": 20, "name": "rak", "color": 7,
            "fate": { "fate": "merged_into", "tag": 21 },
        }),
    );
    let private = tag(Some(id(9)), None);
    assert_eq!(private.scope(), Scope::Project { id: id(9) });
    assert_eq!(private.key(), RecordKey::Tag { id: id(20) });
    returns(&private);
    let later = json!({ "fate": "archived", "since": 3 });
    let later: TagFate = from_value(later).expect("it can be read");
    assert_eq!(later, TagFate::Unknown);
}

#[test]
fn values_of_two_fields_are_two_fields() {
    let value = |field, value| TaskField::Value {
        field: id(field),
        value,
    };
    assert!(value(31, None).is_same_field(&value(31, Some(FieldValue::Checked))));
    assert!(!value(31, None).is_same_field(&value(32, None)));
    assert!(!value(31, None).is_same_field(&TaskField::Whole { value: None }));
    for value in values() {
        assert_ne!(value.value.kind(), FieldKind::Unknown);
    }
}

fn that_happened() -> Vec<Happened> {
    let key = Some(KeyIn {
        project: id(8),
        number: 214,
    });
    let mark = |name| StageMark {
        id: id(90),
        kind: StageKind::Blocked,
        name,
    };
    vec![
        Happened::Created,
        Happened::Copied { of: key },
        Happened::Repeated { after: None },
        Happened::FromTemplate {
            name: "Cabang".into(),
        },
        Happened::Title {
            from: "a".into(),
            to: "b".into(),
        },
        Happened::Description {
            had_some: false,
            has_some: true,
        },
        Happened::Stage {
            from: mark(None),
            to: mark(Some("Macet".into())),
        },
        Happened::Priority {
            from: Priority::Normal,
            to: Priority::Urgent,
        },
        Happened::Owner {
            from: id(1),
            to: id(2),
        },
        Happened::Dates {
            from: Dates::default(),
            to: Dates {
                start: None,
                due: Some(due()),
            },
        },
        Happened::Tagged {
            tag: id(20),
            name: "rak".into(),
        },
        Happened::Untagged {
            tag: id(20),
            name: "rak".into(),
        },
        Happened::Helpers {
            from: Vec::new(),
            to: vec![id(2)],
        },
    ]
}

fn that_happened_to_parts() -> Vec<Happened> {
    let key = Some(KeyIn {
        project: id(8),
        number: 214,
    });
    let (step, text) = (id(51), || "Ukur".to_owned());
    vec![
        Happened::StepAdded { step, text: text() },
        Happened::StepRenamed {
            step,
            from: text(),
            to: "Timbang".into(),
        },
        Happened::StepDone { step, text: text() },
        Happened::StepReopened { step, text: text() },
        Happened::StepRemoved { step, text: text() },
        Happened::StepOwner {
            step,
            text: text(),
            from: None,
            to: Some(id(2)),
        },
        Happened::StepDue {
            step,
            text: text(),
            from: Some(due()),
            to: None,
        },
        Happened::PartAdded { part: key },
        Happened::PartRemoved { part: None },
        Happened::Whole {
            was_part: false,
            is_part: true,
            from: None,
            to: key,
        },
        Happened::Project {
            from: None,
            to: key,
        },
        Happened::Relation {
            other: KeyIn {
                project: id(8),
                number: 214,
            },
            from: None,
            to: Some(RelationKind::Related),
        },
        Happened::Value {
            field: id(40),
            name: "Wilayah".into(),
            from: None,
            to: Some(SaidIn {
                value: FieldValue::Choice { option: id(41) },
                option: Some("Timur".into()),
            }),
        },
        Happened::Repeat {
            from: None,
            to: Some(Repeat::Day),
        },
    ]
}

#[test]
fn loads_and_pages_return() {
    for load in [
        Load::Comments {
            task: id(12),
            before: Some(Position(5)),
        },
        Load::CommentPieces {
            comments: vec![id(70)],
        },
        Load::History {
            task: id(12),
            before: Some(3),
        },
        Load::LatestChanges { project: id(9) },
        Load::Talk {
            task: id(12),
            before: Some(id(30)),
        },
        Load::TasksIn {
            conversation: id(5),
        },
    ] {
        returns(&load);
    }
    let changes = (1..).zip(that_happened().into_iter().chain(that_happened_to_parts()));
    let changes = changes.map(|(number, what)| TaskChange {
        task: id(12),
        number,
        by: id(1),
        rule: None,
        at: AT,
        what,
    });
    returns(&Page {
        request: 3,
        at: Seq(9),
        comments: Some(CommentStretch {
            task: id(12),
            from: Position(1),
        }),
        changes: changes.collect(),
        tasks: vec![id(12)],
        messages: vec![id(30)],
        count: Some(0),
        ..Page::default()
    });
}

#[test]
fn a_message_names_a_task_only_for_those_who_see_it() {
    let content = || MessageContent::Text {
        body: String::new(),
        is_edited: false,
    };
    let message = Message::new(id(30), id(5), Position(1), id(1), AT, content());
    let seen = Message {
        task: Some(TaskLink {
            task: id(12),
            project: id(9),
            was: Some(TaskName {
                key: "GD-3".into(),
                title: "Pesan rak".into(),
            }),
        }),
        shares_task: true,
        ..message.clone()
    };
    returns(&seen);
    let hidden = Message {
        shares_task: true,
        ..message
    };
    is_written(
        &hidden,
        &json!({
            "id": 30, "conversation": 5, "position": 1, "author": 1, "at": 1_800_000_000_000_i64,
            "content": { "type": "text", "body": "", "is_edited": false }, "shares_task": true,
        }),
    );
}

#[test]
fn searches_return() {
    let place = FoundCommentPlace {
        at: AT,
        comment: id(70),
    };
    returns(&CommentSearch {
        words: "rak".into(),
        author: Some(id(1)),
        before: Some(place),
        ..CommentSearch::default()
    });
    returns(&FoundComments {
        comments: Vec::new(),
        count: 0,
        next: Some(place),
    });
    let place = FoundTaskFilePlace {
        at: AT,
        comment: id(70),
        file: id(61),
    };
    returns(&CommentFileSearch {
        project: Some(id(9)),
        before: Some(place),
        ..CommentFileSearch::default()
    });
    returns(&FoundTaskFiles {
        files: vec![FoundTaskFile {
            file: file(61),
            task: id(12),
            comment: id(70),
            by: id(1),
            at: AT,
        }],
        count: 1,
        next: Some(place),
    });
    assert_eq!(
        [
            search::search_comments(id(7)),
            search::search_comment_files(id(7))
        ],
        [
            "/v1/workspaces/7/search/comments",
            "/v1/workspaces/7/search/comment-files"
        ],
    );
    is_written(&FilePurpose::Task, &json!("task"));
}

#[test]
fn an_answer_names_tags_that_were_there() {
    let answer = |replaced_tags| Answer {
        id: CommandId::from_bytes([1; 16]),
        epoch: Epoch::from_bytes([2; 16]),
        seq: Seq(4),
        outcome: Outcome::Accepted,
        replaced: Vec::new(),
        replaced_tags,
        replaced_sections: Vec::new(),
    };
    let replaced = answer(vec![ReplacedTag {
        from: id(22),
        to: id(20),
    }]);
    let json = to_value(&replaced).expect("it can be written");
    assert_eq!(json["replaced_tags"], json!([{ "from": 22, "to": 20 }]));
    assert!(json.get("replaced").is_none());
    returns(&replaced);
}

#[test]
fn a_project_says_who_it_is_for_only_if_it_is_known() {
    let mut wire = json!({
        "record": "project", "id": 9, "name": "Gudang", "prefix": "GD", "is_private": false,
        "is_archived": false, "stages": [], "facts": { "health": "paused" },
    });
    let Record::Project(project) = from_value(wire.clone()).expect("it can be read") else {
        panic!("no project");
    };
    assert_eq!(project.facts.health, Some(GoalStatus::Unknown));
    wire["facts"] = json!({
        "client": "PT Sumber", "category": "Audit", "deadline": 20_800, "health": "on_track",
    });
    let read: Record = from_value(wire.clone()).expect("it can be read");
    is_written(&read, &wire);
    let names = to_value(Capability::STEP_13).expect("JSON");
    assert_eq!(names, json!(["project_facts"]));
    let names = to_value(Capability::STEP_17).expect("JSON");
    assert_eq!(names, json!(["project_categories"]));
    wire["is_restricted"] = json!(true);
    wire["members"] = json!([2, 1]);
    let read: Record = from_value(wire.clone()).expect("it can be read");
    is_written(&read, &wire);
    let names = to_value(Capability::STEP_19).expect("JSON");
    assert_eq!(names, json!(["project_members"]));
}

/// A copy, a queue, or a server of step 3.
#[test]
fn what_step_3_wrote_is_still_read() {
    let old = json!({
        "record": "task", "id": 12, "project": 9, "number": 3, "title": "Pesan rak",
        "description": "", "stage": 90, "priority": "normal", "owner": 1, "dates": {}, "rank": 0,
        "created_by": 1, "created_at": 1_800_000_000_000_i64,
    });
    let bare = Record::Task(task(TaskDetails::default()));
    is_written(&bare, &old);
    let project = json!({
        "record": "project", "id": 9, "name": "Gudang", "prefix": "GD", "is_private": false,
        "is_archived": false, "stages": [{ "id": 90, "kind": "done" }],
    });
    let read: Record = from_value(project.clone()).expect("it can be read");
    is_written(&read, &project);
    let create = json!({
        "command": "create_task", "id": 12, "project": 9, "title": "Pesan rak", "description": "",
        "stage": 90, "priority": "normal", "owner": 1, "dates": {},
    });
    let read: Command = from_value(create.clone()).expect("it can be read");
    is_written(&read, &create);
    // Its copy stays readable until everything is loaded again, and nobody is told
    // to be outdated.
    assert!((SHOWN_FROM..RECORDS).contains(&3));
    assert_eq!((PROTOCOL, RECORDS), (2, 19));
}

/// Newer servers say things that this application does not know.
#[test]
fn unknown_things_do_not_break_anything() {
    let what: Happened = from_value(json!({ "what": "estimated", "hours": 3 })).expect("read");
    assert_eq!(what, Happened::Unknown);
    let value: FieldValue = from_value(json!({ "type": "place", "x": 1 })).expect("read");
    assert_eq!(value, FieldValue::Unknown);
    let repeat: Repeat = from_value(json!({ "every": "year", "day": 4 })).expect("read");
    assert_eq!(repeat, Repeat::Unknown);
    let relation: RelationKind = from_value(json!("doubles")).expect("read");
    assert_eq!(relation, RelationKind::Unknown);
    let field: TaskField = from_value(json!({ "field": "budget", "value": 3 })).expect("read");
    assert_eq!(field, TaskField::Unknown);
}

#[test]
fn a_relation_reads_the_other_way_round() {
    for kind in [
        RelationKind::Blocks,
        RelationKind::BlockedBy,
        RelationKind::Related,
    ] {
        assert_eq!(kind.opposite().opposite(), kind);
    }
    assert_eq!(RelationKind::Blocks.opposite(), RelationKind::BlockedBy);
}

#[test]
fn only_some_repeats_are_possible() {
    let possible = |repeat: Repeat| repeat.is_possible();
    assert!(possible(Repeat::Day) && possible(Repeat::Month { day: 31 }));
    assert!(!possible(Repeat::Month { day: 0 }) && !possible(Repeat::Month { day: 32 }));
    assert!(possible(Repeat::Weekdays { days: 127 }));
    assert!(!possible(Repeat::Weekdays { days: 0 }) && !possible(Repeat::Weekdays { days: 128 }));
}

/// The application of step 3 has views for what these four name, and would show
/// them although it can send nothing of it.
#[test]
fn an_older_application_does_not_know_the_new_capabilities() {
    let known = [
        "projects",
        "task_details",
        "task_history",
        "task_links",
        "scheduled_messages",
        "people",
        "teams_and_emoji",
        "inbox",
        "documents",
        "goals",
        "approvals",
        "meetings",
        "calls",
        "automation",
        "apps",
        "office",
    ];
    let mut names = Capability::STEP_4.map(|it| to_value(it).expect("a name"));
    for name in &names {
        assert!(!known.contains(&name.as_str().expect("a text")), "{name}");
        let read: Capability = from_value(name.clone()).expect("it can be read");
        assert_ne!(read, Capability::Unknown);
    }
    names.sort_by_key(ToString::to_string);
    assert!(names.windows(2).all(|pair| pair[0] != pair[1]));
    let is_kept = |it: &Capability| Capability::STEP_4.contains(it);
    assert!(Capability::STEP_3.iter().all(is_kept));
}

#[test]
fn a_mint_makes_ids_for_everything_new() {
    let next = IdMint::default().next(AT, 5);
    let ids: [u64; 7] = [
        inupm_protocol::TagId::from(next).get(),
        inupm_protocol::FieldId::from(next).get(),
        inupm_protocol::OptionId::from(next).get(),
        inupm_protocol::StepId::from(next).get(),
        inupm_protocol::CommentId::from(next).get(),
        inupm_protocol::TemplateId::from(next).get(),
        inupm_protocol::StageId::from(next).get(),
    ];
    assert_eq!(ids, [next.get(); 7]);
}

/// The largest thing that one command may hold still fits into a request.
#[test]
fn a_full_template_fits_into_a_batch() {
    let whole = limits::TASKS_AT_ONCE;
    let words = "a".repeat(limits::TEMPLATE_TEXTS / whole);
    let bare = TaskPlan {
        title: words,
        description: String::new(),
        values: Vec::new(),
        ..plan()
    };
    let batch = Batch {
        id: CommandId::from_bytes([1; 16]),
        commands: vec![Command::SaveTemplate(NewTemplate {
            id: id(80),
            project: id(9),
            name: "a".repeat(limits::TEMPLATE_NAME),
            plans: vec![bare; whole],
        })],
    };
    let size = to_string(&batch).expect("it can be written").len();
    assert!(size < limits::BATCH_BYTES, "{size}");
}
