//! What step 3 puts on the wire: whole chats, parts of them, files, and
//! looking for things.

use std::fmt::Debug;

use inupm_protocol::{
    Answer, Availability, Capability, ChannelField, ChatLine, ClientFrame, Command, CommandId,
    Contact, Conversation, ConversationKind, CustomEmoji, Drawn, Emoji, Epoch, ErrorCode, File,
    FileId, FileKind, FilePurpose, FileSearch, FileState, FoundFile, FoundFilePlace, FoundFiles,
    FoundMessages, FoundPlace, Hair, Has, IdMint, Lane, Load, Look, Member, MemberId, Message,
    MessageContent, MessagePlace, MessageSearch, NewChannel, NewFile, NewMessage, Outcome, Page,
    PictureSize, Pin, Position, Posting, Profile, ProfileField, Quote, Reaction, ReadMark, Record,
    RecordKey, RefusalReason, Replaced, Replies, ReplyPlace, Saved, Scope, ScopeContent, Seq,
    ServerFrame, Status, Stretch, ThreadMark, ThreadPlace, Timestamp, Unread, Zone,
    files::{PART, part, part_size, parts},
    is_emoji, limits,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, from_str, from_value, json, to_string, to_value};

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

/// The value has exactly this shape, and is read back from it.
fn is_written<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T, as_json: &Value) {
    assert_eq!(&to_value(value).expect("it can be written"), as_json);
    returns(value);
}

fn timeline() -> Lane {
    Lane {
        conversation: id(5),
        thread: None,
    }
}

fn thread() -> Lane {
    Lane {
        thread: Some(id(20)),
        ..timeline()
    }
}

fn picture() -> File {
    File {
        id: id(FileId::LIMIT - 1),
        name: "rak \"baru\".png".into(),
        size: 9_000_000,
        picture: Some(PictureSize {
            width: 640,
            height: 480,
        }),
    }
}

fn words(body: &str) -> MessageContent {
    MessageContent::Text {
        body: body.into(),
        is_edited: false,
    }
}

/// A reply with everything that a message can bring.
fn full() -> Message {
    Message {
        reply: Some(ReplyPlace {
            thread: id(20),
            echo: Some(id(22)),
        }),
        files: vec![picture()],
        quote: Some(Quote {
            author: id(2),
            at: AT,
            body: "Aslinya".into(),
            files: vec![File {
                picture: None,
                ..picture()
            }],
            source: Some(MessagePlace {
                conversation: id(6),
                message: id(3),
                thread: Some(id(2)),
            }),
            rule: None,
        }),
        reactions: vec![
            Reaction {
                emoji: Emoji::Drawn { name: Drawn::Agree },
                by: vec![id(1), id(2)],
            },
            Reaction {
                emoji: Emoji::Plain {
                    text: "🎉".into()
                },
                by: vec![id(1)],
            },
            Reaction {
                emoji: Emoji::Custom { id: id(8) },
                by: vec![id(2)],
            },
        ],
        ..Message::new(id(21), id(5), Position(8), id(1), AT, words(""))
    }
}

fn root() -> Message {
    Message {
        replies: Some(Replies {
            count: 2,
            last: Position(8),
            last_at: AT,
            authors: vec![id(1), id(2)],
        }),
        ..Message::new(
            id(20),
            id(5),
            Position(4),
            id(2),
            AT,
            MessageContent::Deleted,
        )
    }
}

fn profile() -> Profile {
    Profile {
        look: Some(Look {
            skin: 3,
            hair: Hair::Headscarf,
            hair_color: 5,
            outfit: 7,
            glasses: true,
        }),
        photo: Some(id(30)),
        contact: Some(Contact {
            team: "Gudang".into(),
            phone: "+62 811".into(),
            email: "rani@rakit.test".into(),
            zone: Zone::Central,
        }),
        availability: Availability::InConversation,
        status: Some(Status {
            text: "Rapat".into(),
            until: Some(AT),
        }),
        is_quiet: true,
        away: vec![inupm_protocol::Away {
            from: inupm_protocol::Day::FIRST_IN_APP,
            to: inupm_protocol::Day::LAST,
        }],
        sees_sales: true,
        leave_quota: Some(18),
    }
}

fn thread_mark() -> ThreadMark {
    ThreadMark {
        conversation: id(5),
        thread: id(20),
        choice: Some(false),
        is_involved: true,
        seen: Position(6),
        unread: Some(Unread {
            count: 1,
            first: Position(8),
        }),
        last_at: Some(AT),
    }
}

fn records() -> Vec<Record> {
    let chat = |kind| Conversation {
        id: id(5),
        kind,
        name: String::new(),
        description: String::new(),
        members: vec![id(1), id(2)],
        managers: Vec::new(),
        posting: Posting::Everyone,
        project: None,
        is_private: true,
        is_archived: false,
    };
    let lines = [
        ChatLine::Renamed {
            from: "gudang".into(),
            to: "stok".into(),
        },
        ChatLine::Described,
        ChatLine::Privacy { is_private: true },
        ChatLine::Posting {
            posting: Posting::Managers,
        },
        ChatLine::Project {
            is_linked: true,
            project: None,
        },
        ChatLine::Project {
            is_linked: true,
            project: Some(id(9)),
        },
        ChatLine::Archived { is_archived: true },
    ];
    let lines = lines.into_iter().map(|line| {
        let content = MessageContent::Line { line };
        Record::Message(Message::new(id(1), id(5), Position(1), id(1), AT, content))
    });
    let mut records = vec![
        Record::Conversation(chat(ConversationKind::Direct)),
        Record::Conversation(chat(ConversationKind::Group)),
        Record::Member(Member {
            id: id(1),
            name: "Rani".into(),
            job: String::new(),
            access: inupm_protocol::Access::Owner,
            is_active: true,
            profile: profile(),
        }),
        Record::Message(full()),
        Record::Message(root()),
        Record::ReadMark(ReadMark {
            conversation: id(5),
            seen: Position(3),
            unread: Some(Unread {
                count: limits::COUNTED,
                first: Position(4),
            }),
            mentions: 2,
        }),
        Record::ThreadMark(thread_mark()),
        Record::Pin(Pin {
            conversation: id(5),
            message: id(20),
            by: id(1),
            at: AT,
        }),
        Record::Saved(Saved {
            conversation: id(5),
            message: id(20),
            at: AT,
        }),
        Record::Emoji(CustomEmoji {
            id: id(8),
            name: "rakit".into(),
            file: id(31),
            by: id(1),
            is_deleted: true,
        }),
    ];
    records.extend(lines);
    records
}

fn changes() -> Vec<Command> {
    let fields = [
        ChannelField::Name {
            value: "stok".into(),
        },
        ChannelField::Description {
            value: String::new(),
        },
        ChannelField::Privacy { is_private: true },
        ChannelField::Posting {
            value: Posting::Managers,
        },
        ChannelField::Project { value: Some(id(9)) },
        ChannelField::Project { value: None },
        ChannelField::Archived { is_archived: true },
    ];
    let profile = profile();
    let profile = [
        ProfileField::Look {
            value: profile.look.expect("it is there"),
        },
        ProfileField::Photo { file: Some(id(30)) },
        ProfileField::Photo { file: None },
        ProfileField::Contact {
            value: profile.contact.expect("it is there"),
        },
        ProfileField::Availability {
            value: Availability::Away,
        },
        ProfileField::Status {
            value: profile.status,
        },
        ProfileField::Status { value: None },
    ];
    let mut commands = Vec::new();
    for field in fields {
        for only_if in [None, Some(field.clone())] {
            commands.push(Command::ChangeChannel {
                conversation: id(7),
                to: field.clone(),
                only_if,
            });
        }
    }
    commands.extend(profile.map(|to| Command::ChangeProfile { to }));
    commands
}

fn commands() -> Vec<Command> {
    let mut commands = vec![
        Command::SendMessage(NewMessage {
            thread: Some(id(20)),
            echo: Some(id(22)),
            files: vec![id(30), id(31)],
            forwards: Some(id(3)),
            shares: None,
            ..NewMessage::text(id(21), id(5), "")
        }),
        Command::RemoveFile {
            message: id(21),
            file: id(30),
        },
        Command::RestoreFile {
            message: id(21),
            file: id(30),
        },
        Command::MarkUnread {
            conversation: id(5),
            from: Position(3),
        },
        Command::MarkThreadRead {
            thread: id(20),
            seen: Position(8),
        },
        Command::FollowThread {
            thread: id(20),
            is_followed: false,
        },
        Command::PinMessage { message: id(21) },
        Command::UnpinMessage { message: id(21) },
        Command::SaveMessage { message: id(21) },
        Command::UnsaveMessage { message: id(21) },
        Command::CreateChannel(NewChannel {
            id: id(7),
            name: "stok".into(),
            description: "Isi rak".into(),
            is_private: true,
            members: vec![id(2)],
        }),
        Command::SetManager {
            conversation: id(7),
            member: id(2),
            is_manager: true,
        },
        Command::StartChat {
            id: id(8),
            members: vec![id(2), id(3)],
        },
        Command::AddEmoji {
            id: id(8),
            name: "rakit".into(),
            file: id(31),
        },
        Command::DeleteEmoji { emoji: id(8) },
        Command::RestoreEmoji { emoji: id(8) },
    ];
    commands.extend(full().reactions.into_iter().map(|it| Command::React {
        message: id(21),
        emoji: it.emoji,
        is_on: true,
    }));
    commands.extend(changes());
    commands
}

#[test]
fn everything_returns_as_it_was() {
    for record in &records() {
        returns(record);
        returns(&record.key());
        assert_ne!(record.key(), RecordKey::Unknown);
        assert_ne!(record.scope(), Scope::Unknown);
    }
    for command in commands() {
        returns(&command);
    }
    let stretch = Stretch {
        lane: thread(),
        from: Position(1),
        to: Some(Position(9)),
    };
    returns(&ServerFrame::Page(Page {
        request: 7,
        at: Seq(9),
        stretches: vec![stretch],
        records: records(),
        next: Some(ThreadPlace {
            at: AT,
            thread: id(20),
        }),
        ..Page::default()
    }));
    returns(&NewFile {
        id: id(30),
        name: "a.pdf".into(),
        size: 1,
        purpose: FilePurpose::Message,
    });
    returns(&FileState {
        id: id(30),
        missing: vec![0, 62],
    });
    returns(&MessageSearch {
        words: "100%".into(),
        author: Some(id(1)),
        place: Some(id(5)),
        from: Some(AT),
        until: Some(AT),
        has: Some(Has::Link),
        is_timeline_only: true,
        before: Some(FoundPlace {
            at: AT,
            message: id(3),
        }),
    });
    returns(&MessageSearch::default());
    returns(&FoundMessages {
        messages: vec![full(), root()],
        count: 31,
        next: None,
    });
    returns(&FileSearch {
        words: "rak".into(),
        kind: Some(FileKind::Sheet),
        by: Some(id(1)),
        place: Some(id(5)),
        project: Some(id(9)),
        from: Some(AT),
        until: Some(AT),
        before: Some(FoundFilePlace {
            at: AT,
            message: id(3),
            file: id(30),
        }),
    });
    returns(&FileSearch::default());
    returns(&FoundFiles {
        files: vec![FoundFile {
            file: picture(),
            place: MessagePlace {
                conversation: id(5),
                message: id(21),
                thread: None,
            },
            by: id(1),
            at: AT,
        }],
        count: 1,
        next: None,
    });
}

/// Saved copies and other versions read these names, so they never change.
#[test]
fn the_names_on_the_wire_stay() {
    is_written(
        &Record::Message(full()),
        &json!({
            "record": "message", "id": 21, "conversation": 5, "position": 8, "author": 1,
            "at": 1_800_000_000_000_i64,
            "content": { "type": "text", "body": "", "is_edited": false },
            "reply": { "thread": 20, "echo": 22 },
            "files": [{ "id": FileId::LIMIT - 1, "name": "rak \"baru\".png", "size": 9_000_000,
                "picture": { "width": 640, "height": 480 } }],
            "quote": { "author": 2, "at": 1_800_000_000_000_i64, "body": "Aslinya",
                "files": [{ "id": FileId::LIMIT - 1, "name": "rak \"baru\".png",
                    "size": 9_000_000 }],
                "source": { "conversation": 6, "message": 3, "thread": 2 } },
            "reactions": [
                { "emoji": { "kind": "drawn", "name": "agree" }, "by": [1, 2] },
                { "emoji": { "kind": "plain", "text": "🎉" }, "by": [1] },
                { "emoji": { "kind": "custom", "id": 8 }, "by": [2] },
            ],
        }),
    );
    is_written(
        &Record::ThreadMark(thread_mark()),
        &json!({
            "record": "thread_mark", "conversation": 5, "thread": 20, "choice": false,
            "is_involved": true, "seen": 6, "unread": { "count": 1, "first": 8 },
            "last_at": 1_800_000_000_000_i64,
        }),
    );
    is_written(
        &Command::StartChat {
            id: id(8),
            members: vec![id(2)],
        },
        &json!({ "command": "start_chat", "id": 8, "members": [2] }),
    );
    is_written(
        &Answer {
            id: CommandId::from_bytes([1; 16]),
            epoch: Epoch::from_bytes([2; 16]),
            seq: Seq(4),
            outcome: Outcome::Accepted,
            replaced: vec![Replaced {
                from: id(8),
                to: id(6),
            }],
            replaced_tags: Vec::new(),
            replaced_sections: Vec::new(),
        },
        &json!({
            "id": "01".repeat(16), "epoch": "02".repeat(16), "seq": 4,
            "outcome": { "result": "accepted" }, "replaced": [{ "from": 8, "to": 6 }],
        }),
    );
    is_written(
        &ScopeContent {
            scope: Scope::Conversation { id: id(5) },
            from: Some(Position(3)),
            records: Vec::new(),
        },
        &json!({ "scope": "conversation", "id": 5, "from": 3, "records": [] }),
    );
    is_written(&RefusalReason::Taken, &json!("taken"));
    is_written(&RefusalReason::Full, &json!("full"));
    is_written(&ErrorCode::OverQuota, &json!("over_quota"));
}

#[test]
fn the_frames_stay() {
    let loads = [
        (
            Load::Latest { lane: thread() },
            json!({ "load": "latest", "lane": { "conversation": 5, "thread": 20 } }),
        ),
        (
            Load::Earlier {
                lane: timeline(),
                before: Position(9),
            },
            json!({ "load": "earlier", "lane": { "conversation": 5 }, "before": 9 }),
        ),
        (
            Load::Later {
                lane: timeline(),
                after: Position(9),
            },
            json!({ "load": "later", "lane": { "conversation": 5 }, "after": 9 }),
        ),
        (
            Load::Around {
                lane: timeline(),
                message: id(3),
            },
            json!({ "load": "around", "lane": { "conversation": 5 }, "message": 3 }),
        ),
        (
            Load::Messages {
                messages: vec![id(3)],
            },
            json!({ "load": "messages", "messages": [3] }),
        ),
        (Load::Threads { before: None }, json!({ "load": "threads" })),
    ];
    for (load, as_json) in loads {
        is_written(
            &ClientFrame::Load { request: 1, load },
            &json!({ "frame": "load", "request": 1, "load": as_json }),
        );
    }
    is_written(
        &ClientFrame::Typing { lane: timeline() },
        &json!({ "frame": "typing", "lane": { "conversation": 5 } }),
    );
    is_written(
        &ServerFrame::Typing {
            lane: thread(),
            member: id(2),
        },
        &json!({ "frame": "typing", "lane": { "conversation": 5, "thread": 20 }, "member": 2 }),
    );
    is_written(
        &ServerFrame::Presence {
            is_whole: true,
            came: vec![id(1)],
            left: Vec::new(),
        },
        &json!({ "frame": "presence", "is_whole": true, "came": [1] }),
    );
    // A place that is out of sight.
    is_written(
        &ServerFrame::Page(Page {
            request: 1,
            at: Seq(4),
            ..Page::default()
        }),
        &json!({ "frame": "page", "request": 1, "at": 4 }),
    );
}

#[test]
fn what_step_2_wrote_is_still_read() {
    let send = json!({ "command": "send_message", "id": 1, "conversation": 5, "body": "Halo" });
    is_written(
        &Command::SendMessage(NewMessage::text(id(1), id(5), "Halo")),
        &send,
    );
    let member: Member = from_value(json!({
        "id": 1, "name": "Rani", "job": "", "access": "owner", "is_active": true,
    }))
    .expect("it is whole");
    assert_eq!(member.profile, Profile::default());
}

#[test]
fn every_open_list_knows_the_unknown() {
    fn reads<T: DeserializeOwned + PartialEq + Debug>(from: Value, expected: &T) {
        assert_eq!(&from_value::<T>(from).expect("it is skipped"), expected);
    }
    let new = || json!("brand_new");
    reads(new(), &Drawn::Unknown);
    reads(new(), &Hair::Unknown);
    reads(new(), &Zone::Western);
    reads(new(), &Availability::Open);
    reads(new(), &FilePurpose::Unknown);
    reads(new(), &FileKind::Other);
    reads(new(), &Has::Unknown);
    reads(json!({ "kind": "sticker", "id": 1 }), &Emoji::Unknown);
    reads(json!({ "load": "dreams", "of": 1 }), &Load::Unknown);
    reads(
        json!({ "field": "colour", "value": 1 }),
        &ChannelField::Unknown,
    );
}

#[test]
fn a_reply_stands_where_it_says() {
    let mut message = full();
    assert!(message.is_in_timeline());
    message.reply = Some(ReplyPlace {
        thread: id(20),
        echo: None,
    });
    assert!(!message.is_in_timeline());
    assert!(root().is_in_timeline());

    let mut mark = thread_mark();
    assert!(!mark.is_followed());
    mark.choice = None;
    assert!(mark.is_followed());
}

#[test]
fn parts_cover_a_file_exactly() {
    for size in [1, PART - 1, PART, PART + 1, limits::FILE_BYTES] {
        let count = u32::try_from(parts(size)).expect("few");
        let sizes = (0..count).map(|it| part_size(size, it).expect("a part"));
        assert_eq!(sizes.sum::<u64>(), size);
        assert_eq!(part_size(size, count), None);
        assert_eq!(part_size(size, u32::MAX), None);
    }
    assert_eq!(parts(limits::FILE_BYTES), 63);
    assert_eq!(part(id(9), id(3), 2), "/v1/workspaces/9/files/3/parts/2");
}

#[test]
fn names_of_files_are_only_names() {
    for (typed, clean) in [
        ("laporan akhir.pdf", "laporan akhir.pdf"),
        ("../../etc/passwd", "passwd"),
        ("C:\\Users\\rani\\foto.png", "foto.png"),
        ("a\r\nb\0.txt", "ab.txt"),
        ("gambar\u{202e}gnp.exe", "gambargnp.exe"),
        ("..", ""),
        ("a/", ""),
        ("  ", ""),
        (".env", ".env"),
    ] {
        assert_eq!(limits::clean_file_name(typed), clean, "{typed:?}");
    }
}

#[test]
fn a_reaction_is_no_text() {
    for emoji in ["👍", "👍🏽", "❤️", "👨‍👩‍👧‍👦", "🇮🇩", "1️⃣", "🏴󠁧󠁢󠁥󠁮󠁧󠁿", "☎", "©️"]
    {
        assert!(is_emoji(emoji), "{emoji}");
    }
    let long = "👍".repeat(17);
    for text in [
        "", " ", "a", "ok", "12", "漢", "👍 ", "👍a", "\u{200d}", "\u{2028}", &long,
    ] {
        assert!(!is_emoji(text), "{text:?}");
    }
}

/// The application keeps capabilities as bits of one number.
#[test]
fn capabilities_fit_into_a_number() {
    let last = Capability::Unknown as u32;
    assert!(last < 64, "{last}");
    let mut names = Capability::STEP_3.map(|it| to_string(&it).expect("a name"));
    names.sort();
    assert!(names.windows(2).all(|pair| pair[0] != pair[1]));
    let is_kept = |it: &Capability| Capability::STEP_3.contains(it);
    assert!(Capability::STEP_2.iter().all(is_kept));
}

#[test]
fn a_look_has_colours() {
    let look = profile().look.expect("it is there");
    assert!(look.is_known());
    assert!(!Look { skin: 4, ..look }.is_known());
    assert!(
        !Look {
            hair: Hair::Unknown,
            ..look
        }
        .is_known()
    );
}

#[test]
fn a_mint_makes_every_id_of_the_application() {
    let next = IdMint::default().next(AT, 5);
    let file = FileId::from(next);
    assert_eq!(file.get(), next.get());
    assert!(MemberId::new(next.get()).is_none(), "it cannot be mixed up");
}
