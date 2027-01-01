//! The wire of step 5: the inbox, messages that wait, teams, and what members
//! set up for themselves.

use std::fmt::Debug;

use inupm_protocol::{
    Answer, Attention, Batch, Capability, ChatChoice, Command, CommandId, ConversationId, Draft,
    DraftPlace, InboxCount, InboxCounts, InboxFilter, InboxItem, InboxPlace, InboxReason,
    InboxSource, InboxStretch, InboxSubject, Kept, KeptSection, Load, MemberId, MessageId,
    MinuteOfDay, NewMessage, NewScheduled, NewTeam, OtherWords, Page, QuietHours, Rank, Record,
    RecordKey, RowOrder, SavedView, Scheduled, Scope, ScopeContent, Section, SendProblem, Seq,
    Settings, Shelf, ShelfOrder, Team, Timestamp, ViewPlace, arrange_rows, limits,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, from_str, from_value, json, to_string, to_value};

const AT: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);
const LATER: Timestamp = Timestamp::from_unix_millis(1_800_003_600_000);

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

fn item(reason: InboxReason, source: InboxSource) -> InboxItem {
    InboxItem {
        id: id(900),
        reason,
        source,
        from: id(2),
        rule: None,
        text: String::new(),
        at: AT,
        raised: Seq(7),
        shown_at: AT,
        later: None,
        is_read: false,
        is_cleared: false,
    }
}

fn message() -> NewMessage {
    let message = json!({ "id": 20, "conversation": 5, "body": "Nanti" });
    from_value(message).expect("a message")
}

fn settings() -> Settings {
    Settings {
        keywords: vec!["diskon".into()],
        quiet_until: Some(LATER),
        quiet_hours: Some(QuietHours {
            days: 31,
            from: MinuteOfDay::new(1_080).expect("a time"),
            to: MinuteOfDay::new(480).expect("a time"),
        }),
        skipped_until: Some(AT),
        rows: vec![id(6), id(5)],
        orders: vec![
            ShelfOrder {
                shelf: Shelf::Section { id: id(3) },
                order: RowOrder::Name,
            },
            ShelfOrder {
                shelf: Shelf::Chats,
                order: RowOrder::Recent,
            },
        ],
    }
}

fn view() -> SavedView {
    SavedView {
        id: id(4),
        place: ViewPlace::Project { id: id(9) },
        name: "Milik saya".into(),
        setup: "owner=1".into(),
    }
}

fn choice() -> ChatChoice {
    ChatChoice {
        conversation: id(5),
        is_starred: true,
        section: Some(id(3)),
        attention: Attention::Mentions,
        muted_until: Some(LATER),
    }
}

/// Every new record but the items, with its scope, and how it is written.
fn records() -> Vec<(Record, Scope, Value)> {
    let place = Scope::Conversation { id: id(5) };
    vec![
        (
            Record::Team(Team {
                id: id(3),
                name: "gudang".into(),
                members: vec![id(2), id(1)],
            }),
            Scope::Workspace,
            json!({ "record": "team", "id": 3, "name": "gudang", "members": [2, 1] }),
        ),
        (
            Record::ChatChoice(choice()),
            place,
            json!({ "record": "chat_choice", "conversation": 5, "is_starred": true, "section": 3,
                "attention": "mentions", "muted_until": LATER }),
        ),
        (
            Record::Settings(settings()),
            Scope::Own,
            json!({ "record": "settings", "keywords": ["diskon"], "quiet_until": LATER,
                "quiet_hours": { "days": 31, "from": 1080, "to": 480 }, "skipped_until": AT,
                "rows": [6, 5], "orders": [
                    { "shelf": "section", "id": 3, "order": "name" },
                    { "shelf": "chats", "order": "recent" },
                ] }),
        ),
        (
            Record::Section(Section {
                id: id(3),
                name: "Klien".into(),
                rank: Rank(4),
            }),
            Scope::Own,
            json!({ "record": "section", "id": 3, "name": "Klien", "rank": 4 }),
        ),
        (
            Record::SavedView(view()),
            Scope::Own,
            json!({ "record": "saved_view", "id": 4, "place": { "place": "project", "id": 9 },
                "name": "Milik saya", "setup": "owner=1" }),
        ),
        (
            Record::Draft(Draft {
                place: DraftPlace::Thread { id: id(20) },
                conversation: Some(id(5)),
                version: Seq(8),
                text: "Hampir".into(),
                written_at: AT,
                others: vec![OtherWords {
                    version: Seq(6),
                    text: "Lain".into(),
                }],
            }),
            Scope::Own,
            json!({ "record": "draft", "place": { "place": "thread", "id": 20 }, "conversation": 5,
                "version": 8, "text": "Hampir", "written_at": AT,
                "others": [{ "version": 6, "text": "Lain" }] }),
        ),
        (
            Record::Scheduled(Scheduled {
                message: id(20),
                conversation: id(5),
                thread: None,
                echo: None,
                body: "Nanti".into(),
                files: Vec::new(),
                shares: Some(id(12)),
                at: LATER,
                problem: Some(SendProblem::Closed),
            }),
            Scope::Own,
            json!({ "record": "scheduled", "message": 20, "conversation": 5, "body": "Nanti",
                "shares": 12, "at": LATER, "problem": "closed" }),
        ),
        (
            Record::InboxCounts(InboxCounts {
                all: InboxCount { rows: 3, unread: 1 },
                ..InboxCounts::default()
            }),
            Scope::Own,
            json!({ "record": "inbox_counts", "all": { "rows": 3, "unread": 1 },
                "mentions": { "rows": 0, "unread": 0 }, "tasks": { "rows": 0, "unread": 0 },
                "later": { "rows": 0, "unread": 0 } }),
        ),
    ]
}

/// One about each kind of thing.
fn items() -> Vec<(Record, Scope, Value)> {
    let place = Scope::Conversation { id: id(5) };
    let work = Scope::Project { id: id(9) };
    let mention = InboxSource::Message {
        conversation: id(5),
        message: id(20),
        thread: Some(id(19)),
    };
    let on_task = InboxSource::Task {
        task: id(12),
        project: id(9),
    };
    let on_comment = InboxSource::Comment {
        task: id(12),
        project: id(9),
        comment: id(71),
    };
    let written = |reason: &str, source: Value| {
        json!({ "record": "inbox_item", "id": 900, "reason": reason, "source": source, "from": 2,
            "at": AT, "raised": 7, "shown_at": AT })
    };
    vec![
        (
            Record::InboxItem(item(InboxReason::Mention, mention)),
            place,
            written(
                "mention",
                json!({ "about": "message", "conversation": 5, "message": 20, "thread": 19 }),
            ),
        ),
        (
            Record::InboxItem(item(InboxReason::Assigned, on_task)),
            work,
            written(
                "assigned",
                json!({ "about": "task", "task": 12, "project": 9 }),
            ),
        ),
        (
            Record::InboxItem(item(InboxReason::Reaction, on_comment)),
            work,
            written(
                "reaction",
                json!({ "about": "comment", "task": 12, "project": 9, "comment": 71 }),
            ),
        ),
    ]
}

#[test]
fn records_are_written_like_this_and_belong_somewhere() {
    for (record, scope, as_json) in records().into_iter().chain(items()) {
        is_written(&record, &as_json);
        assert_eq!(record.scope(), scope);
        returns(&record.key());
    }
    is_written(&Scope::Own, &json!({ "scope": "own" }));
    let content = ScopeContent {
        scope: Scope::Own,
        from: None,
        records: vec![Record::Settings(Settings::default())],
    };
    returns(&content);
    is_written(
        &Record::Settings(Settings::default()),
        &json!({ "record": "settings" }),
    );
}

#[test]
fn keys_name_one_thing() {
    let draft = |place| RecordKey::Draft { place };
    let keys = [
        (
            RecordKey::Team { id: id(3) },
            json!({ "record": "team", "id": 3 }),
        ),
        (
            RecordKey::ChatChoice {
                conversation: id(5),
            },
            json!({ "record": "chat_choice", "conversation": 5 }),
        ),
        (RecordKey::Settings, json!({ "record": "settings" })),
        (RecordKey::InboxCounts, json!({ "record": "inbox_counts" })),
        (
            RecordKey::Scheduled { message: id(20) },
            json!({ "record": "scheduled", "message": 20 }),
        ),
        (
            draft(DraftPlace::Conversation { id: id(5) }),
            json!({ "record": "draft", "place": "conversation", "id": 5 }),
        ),
        (
            draft(DraftPlace::Thread { id: id(5) }),
            json!({ "record": "draft", "place": "thread", "id": 5 }),
        ),
        (
            draft(DraftPlace::Task { id: id(5) }),
            json!({ "record": "draft", "place": "task", "id": 5 }),
        ),
    ];
    for (key, as_json) in keys {
        is_written(&key, &as_json);
    }
}

#[test]
fn what_someone_does_with_items_is_written_like_this() {
    let commands = [
        (
            Command::ReadInbox {
                about: InboxSubject::Thread { message: id(20) },
                up_to: Seq(7),
            },
            json!({ "command": "read_inbox", "about": { "subject": "thread", "message": 20 },
                "up_to": 7 }),
        ),
        (
            Command::ReadInbox {
                about: InboxSubject::Task { task: id(12) },
                up_to: Seq(7),
            },
            json!({ "command": "read_inbox", "about": { "subject": "task", "task": 12 },
                "up_to": 7 }),
        ),
        (
            Command::MarkInbox {
                items: vec![id(900)],
                is_read: false,
                up_to: Seq(7),
            },
            json!({ "command": "mark_inbox", "items": [900], "is_read": false, "up_to": 7 }),
        ),
        (
            Command::ClearInbox {
                items: vec![id(900)],
                is_cleared: true,
                up_to: Seq(7),
            },
            json!({ "command": "clear_inbox", "items": [900], "is_cleared": true, "up_to": 7 }),
        ),
        (
            Command::PutOff {
                items: vec![id(900)],
                until: Some(LATER),
                up_to: Seq(7),
            },
            json!({ "command": "put_off", "items": [900], "until": LATER, "up_to": 7 }),
        ),
    ];
    for (command, as_json) in &commands {
        is_written(command, as_json);
    }
}

#[test]
fn messages_that_wait_and_teams_are_written_like_this() {
    let team: inupm_protocol::TeamId = id(3);
    let commands = [
        (
            Command::Schedule(NewScheduled {
                message: message(),
                at: LATER,
            }),
            json!({ "command": "schedule", "at": LATER,
                "message": { "id": 20, "conversation": 5, "body": "Nanti" } }),
        ),
        (
            Command::MoveScheduled {
                message: id(20),
                at: LATER,
            },
            json!({ "command": "move_scheduled", "message": 20, "at": LATER }),
        ),
        (
            Command::CreateTeam(NewTeam {
                id: team,
                name: "gudang".into(),
                members: vec![id(2)],
            }),
            json!({ "command": "create_team", "id": 3, "name": "gudang", "members": [2] }),
        ),
        (
            Command::RenameTeam {
                team,
                name: "rak".into(),
                only_if: Some("gudang".into()),
            },
            json!({ "command": "rename_team", "team": 3, "name": "rak", "only_if": "gudang" }),
        ),
        (
            Command::SetTeamMember {
                team,
                member: id(2),
                is_in: true,
            },
            json!({ "command": "set_team_member", "team": 3, "member": 2, "is_in": true }),
        ),
    ];
    for (command, as_json) in &commands {
        is_written(command, as_json);
    }
}

#[test]
fn what_someone_sets_up_is_written_like_this() {
    let commands = [
        (
            Command::PutInSection {
                conversation: id(5),
                section: None,
            },
            json!({ "command": "put_in_section", "conversation": 5 }),
        ),
        (
            Command::SetAttention {
                conversation: id(5),
                to: Attention::Nothing,
                muted_until: None,
            },
            json!({ "command": "set_attention", "conversation": 5, "to": "nothing" }),
        ),
        (
            Command::SortShelf {
                shelf: Shelf::Section { id: id(3) },
                order: RowOrder::Recent,
            },
            json!({ "command": "sort_shelf", "shelf": "section", "id": 3, "order": "recent" }),
        ),
        (
            Command::SetDraft {
                place: DraftPlace::Conversation { id: id(5) },
                text: String::new(),
                written_at: AT,
                over: Some(Seq(8)),
            },
            json!({ "command": "set_draft", "place": { "place": "conversation", "id": 5 },
                "text": "", "written_at": AT, "over": 8 }),
        ),
        (
            Command::SetQuiet {
                until: None,
                skipped_until: None,
            },
            json!({ "command": "set_quiet" }),
        ),
        (
            Command::SaveView(view()),
            json!({ "command": "save_view", "id": 4, "place": { "place": "project", "id": 9 },
                "name": "Milik saya", "setup": "owner=1" }),
        ),
    ];
    for (command, as_json) in &commands {
        is_written(command, as_json);
    }
}

#[test]
fn every_other_command_returns() {
    let (message, section, view): (MessageId, _, _) = (id(20), id(3), id(4));
    let conversation: ConversationId = id(5);
    let place = DraftPlace::Task { id: id(12) };
    for command in [
        Command::EditScheduled {
            message,
            body: "Besok".into(),
        },
        Command::SendScheduled { message },
        Command::DeleteScheduled { message },
        Command::RestoreScheduled { message },
        Command::DeleteTeam { team: id(3) },
        Command::RestoreTeam { team: id(3) },
        Command::SetStar {
            conversation,
            is_starred: true,
        },
        Command::CreateSection {
            id: section,
            name: "Klien".into(),
        },
        Command::RenameSection {
            section,
            name: "Mitra".into(),
        },
        Command::PlaceSection {
            section,
            after: Some(id(6)),
        },
        Command::DeleteSection { section },
        Command::RestoreSection { section },
        Command::OrderRows {
            rows: vec![conversation],
        },
        Command::RenameView {
            view,
            name: "Baru".into(),
        },
        Command::ChangeView {
            view,
            setup: "x".into(),
        },
        Command::DeleteView { view },
        Command::RestoreView { view },
        Command::AddKeyword {
            word: "diskon".into(),
            place: Some(0),
        },
        Command::RemoveKeyword {
            word: "diskon".into(),
        },
        Command::SetQuietHours {
            hours: settings().quiet_hours,
        },
        Command::DropWords {
            place,
            version: Seq(6),
        },
        Command::TakeOver(Kept {
            sections: vec![KeptSection {
                id: section,
                name: "Klien".into(),
            }],
            choices: vec![choice()],
            views: vec![self::view()],
            settings: settings(),
        }),
        Command::TakeOver(Kept::default()),
    ] {
        returns(&command);
        let name = to_value(&command).expect("it can be written")["command"].clone();
        assert_ne!(name, "unknown");
    }
}

#[test]
fn a_page_of_the_inbox_says_how_far_it_goes() {
    let before = InboxPlace {
        at: AT,
        item: id(900),
    };
    let load = Load::Inbox {
        filter: InboxFilter::Mentions,
        before: Some(before),
    };
    is_written(
        &load,
        &json!({ "load": "inbox", "filter": "mentions", "before": { "at": AT, "item": 900 } }),
    );
    let first: Load = from_value(json!({ "load": "inbox", "filter": "later" })).expect("read");
    returns(&first);
    let page = Page {
        inbox: Some(InboxStretch {
            filter: InboxFilter::Mentions,
            next: Some(before),
        }),
        ..Page::default()
    };
    let json = to_value(&page).expect("it can be written");
    let next = json!({ "at": AT, "item": 900 });
    assert_eq!(json["inbox"], json!({ "filter": "mentions", "next": next }));
    returns(&page);
    let empty = to_value(Page::default()).expect("it can be written");
    assert!(empty.get("inbox").is_none());
}

/// A server of step 6 says things that this application does not know.
#[test]
fn unknown_things_do_not_break_anything() {
    fn reads<T: DeserializeOwned + PartialEq + Debug>(from: Value, expected: &T) {
        assert_eq!(&from_value::<T>(from).expect("it can be read"), expected);
    }
    let new = || json!("brand_new");
    reads(new(), &InboxReason::Unknown);
    reads(new(), &InboxFilter::Unknown);
    reads(new(), &Attention::All);
    reads(new(), &RowOrder::Manual);
    reads(new(), &SendProblem::Gone);
    reads(json!({ "about": "room", "room": 1 }), &InboxSource::Unknown);
    reads(
        json!({ "subject": "room", "room": 1 }),
        &InboxSubject::Unknown,
    );
    reads(json!({ "shelf": "apps", "id": 1 }), &Shelf::Unknown);
    reads(json!({ "place": "document", "id": 1 }), &ViewPlace::Unknown);
    reads(
        json!({ "place": "document", "id": 1 }),
        &DraftPlace::Unknown,
    );
    assert_eq!(InboxSource::Unknown.scope(), Scope::Unknown);
}

/// The application of step 4 has views for what these name, and would show them
/// although it can send nothing of it.
#[test]
fn an_older_application_does_not_know_the_new_capabilities() {
    let old = ["scheduled_messages", "inbox", "teams_and_emoji", "teams"];
    let names = Capability::STEP_5.map(|it| to_value(it).expect("a name"));
    for name in &names[..] {
        let read: Capability = from_value(name.clone()).expect("it can be read");
        assert_ne!(read, Capability::Unknown, "{name}");
    }
    let new = Capability::STEP_5
        .iter()
        .filter(|it| !Capability::STEP_4.contains(it));
    let new: Vec<_> = new.map(|it| to_value(it).expect("a name")).collect();
    assert_eq!(new.len(), 7);
    // Nobody knew a capability `teams`: only the last one is new.
    for name in &old[..3] {
        assert!(!new.contains(&json!(name)), "{name}");
    }
    let is_kept = |it: &Capability| Capability::STEP_5.contains(it);
    assert!(Capability::STEP_4.iter().all(is_kept));
    let mut sorted = names.to_vec();
    sorted.sort_by_key(ToString::to_string);
    assert!(sorted.windows(2).all(|pair| pair[0] != pair[1]));
    assert!((Capability::Unknown as u32) < 64);
}

#[test]
fn what_step_4_wrote_is_still_read() {
    let mark = json!({ "record": "read_mark", "conversation": 5, "seen": 3 });
    let Record::ReadMark(mark) = from_value(mark).expect("it can be read") else {
        panic!("a mark");
    };
    assert_eq!(mark.mentions, 0);
    let answer = json!({ "id": "01".repeat(16), "epoch": "02".repeat(16), "seq": 4,
        "outcome": { "result": "accepted" } });
    let answer: Answer = from_value(answer).expect("it can be read");
    assert_eq!(answer.replaced_sections, []);
}

#[test]
fn rows_of_a_shelf_come_last_in_their_new_order() {
    let ids = |of: &[u64]| of.iter().map(|it| id(*it)).collect::<Vec<ConversationId>>();
    let mut rows = ids(&[1, 2, 3, 4]);
    arrange_rows(&mut rows, &ids(&[3, 5, 1]));
    assert_eq!(rows, ids(&[2, 4, 3, 5, 1]));
    arrange_rows(&mut rows, &[]);
    assert_eq!(rows, ids(&[2, 4, 3, 5, 1]));
}

/// The largest things that one command may hold still fit into a request.
#[test]
fn full_commands_fit_into_a_batch() {
    let fits = |command: Command| {
        let batch = Batch {
            id: CommandId::from_bytes([1; 16]),
            commands: vec![command],
        };
        let size = to_string(&batch).expect("it can be written").len();
        assert!(size < limits::BATCH_BYTES, "{size}");
    };
    let conversations = |count: usize| {
        let ids = (1..=count).map(|it| id(ConversationId::LIMIT - u64::try_from(it).unwrap()));
        ids.collect::<Vec<ConversationId>>()
    };
    let members = (1..=limits::TEAM).map(|it| id(MemberId::LIMIT - u64::try_from(it).unwrap()));
    fits(Command::CreateTeam(NewTeam {
        id: id(1),
        name: "a".repeat(limits::CHANNEL_NAME),
        members: members.collect(),
    }));
    fits(Command::OrderRows {
        rows: conversations(limits::ROWS),
    });
    fits(Command::TakeOver(Kept {
        sections: Vec::new(),
        choices: conversations(limits::KEPT_CHOICES)
            .into_iter()
            .map(|conversation| ChatChoice {
                conversation,
                ..choice()
            })
            .collect(),
        views: vec![
            SavedView {
                setup: "a".repeat(limits::VIEW_SETUP),
                ..view()
            };
            limits::KEPT_VIEWS
        ],
        settings: Settings {
            rows: conversations(limits::ROWS),
            ..settings()
        },
    }));
}

#[test]
fn quiet_hours_need_a_day() {
    let hours = |days| QuietHours {
        days,
        ..settings().quiet_hours.expect("some")
    };
    assert!(hours(1).is_possible() && hours(127).is_possible());
    assert!(!hours(0).is_possible() && !hours(128).is_possible());
}

/// What fits below the ceilings makes a snapshot that the application takes.
#[test]
fn the_ceilings_leave_room_for_the_rest() {
    let held = usize::try_from(limits::SHARED_BYTES + limits::OWN_BYTES).expect("positive");
    let rest = limits::SNAPSHOT_BYTES - held - limits::SNAPSHOT_MESSAGES;
    assert!(rest >= 32 * 1024 * 1024);
}
