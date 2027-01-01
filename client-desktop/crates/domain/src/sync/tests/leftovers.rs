//! What must not stay behind once something is refused, deleted, or out of
//! sight.

use inupm_protocol::{
    self as wire, Command, Delivery, FileId, MessageContent, MessagePlace, Outcome, Record,
    Refusal, RefusalReason, Scope, files::File, search::FoundFiles, search::FoundMessages,
};

use super::{Client, DEWI, GENERAL, MONEY, RANI, Server, chat, company};
use crate::{
    Capability, Emoji, FileScope, FindState, Finder, Findings, MessageFilter, MessagePath, Picture,
    ReactionKind, clock::real_time, mock,
};

const PAGE: Finder = Finder(1);

fn sit_down() -> (Server, Client) {
    let (server, mut rani, _) = company();
    rani.replica.capabilities = Capability::STEP_3.to_vec();
    rani.notice();
    (server, rani)
}

fn file(id: u64) -> File {
    File {
        id: FileId::new(id).expect("an ID"),
        name: format!("berkas {id}.pdf"),
        size: 4,
        picture: None,
    }
}

fn message(id: u64, body: &str) -> wire::Message {
    let content = MessageContent::Text {
        body: body.into(),
        is_edited: false,
    };
    wire::Message::new(
        wire::MessageId::new(id).expect("an ID"),
        wire::ConversationId::new(GENERAL).expect("an ID"),
        wire::Position(1),
        wire::MemberId::new(DEWI).expect("an ID"),
        real_time(),
        content,
    )
}

/// The same message as something that was passed on from another conversation.
fn passed_on(id: u64, from: u64) -> wire::Message {
    let mut message = message(id, "lihat");
    message.quote = Some(wire::Quote {
        author: message.author,
        at: message.at,
        body: "gaji".into(),
        files: Vec::new(),
        rule: None,
        source: Some(MessagePlace {
            conversation: wire::ConversationId::new(from).expect("an ID"),
            message: wire::MessageId::new(800).expect("an ID"),
            thread: None,
        }),
    });
    message
}

impl Client {
    fn finds(&mut self, message: &wire::Message) {
        let filter = MessageFilter::default();
        self.root.look_for_messages(PAGE, "lihat", filter, false);
        let everywhere = FileScope::Everywhere;
        self.root
            .look_for_files(PAGE, "berkas", everywhere, None, filter);
        let files = message.files.iter().map(|file| wire::search::FoundFile {
            file: file.clone(),
            place: MessagePlace {
                conversation: message.conversation,
                message: message.id,
                thread: None,
            },
            by: message.author,
            at: message.at,
        });
        let files = FoundFiles {
            files: files.collect(),
            count: 1,
            next: None,
        };
        let messages = FoundMessages {
            messages: vec![message.clone()],
            count: 1,
            next: None,
        };
        let asked = self.root.questions();
        assert_eq!(asked.len(), 2);
        self.root
            .hear_findings(asked[0].0, Some(Findings::Messages(messages)));
        self.root
            .hear_findings(asked[1].0, Some(Findings::Files(files)));
    }

    /// The bodies, and the names of the files.
    fn found(&self) -> (Vec<String>, Vec<String>) {
        let messages = self.root.found_messages(PAGE).expect("asked").messages();
        let files = self.root.found_files(PAGE).expect("asked").files();
        (
            messages.map(|(_, it)| it.body.to_string()).collect(),
            files.map(|it| it.file.name.to_string()).collect(),
        )
    }

    fn hear_of(&mut self, server: &Server, change: impl FnOnce(&mut Delivery)) {
        let mut news = server.deliver(RANI, self.replica.cursor);
        change(&mut news);
        let step = self.replica.deliver(&mut self.root, news);
        self.done(step.expect("no gap"));
    }
}

#[test]
fn a_file_taken_out_of_a_message_that_is_not_held_is_noticed() {
    let (server, mut rani) = sit_down();
    let mut old = message(990, "lihat");
    old.files = vec![file(71), file(72)];
    rani.finds(&old);
    // Nobody looks at the results any more, but the cache has the files.
    rani.root.stop_looking(PAGE);
    let news = |message: &wire::Message| {
        let mut news = server.deliver(RANI, rani.replica.cursor);
        news.records.push(Record::Message(message.clone()));
        news
    };
    assert!(!rani.replica.loses_files(&rani.root, &news(&old)));
    old.files.pop();
    assert!(rani.replica.loses_files(&rani.root, &news(&old)));
    assert!(
        !rani
            .replica
            .loses_files(&rani.root, &news(&message(991, "baru")))
    );
}

#[test]
fn a_refused_emoji_takes_along_what_names_it() {
    let (mut server, mut rani, _) = company();
    rani.say(GENERAL, "kopi?");
    rani.settle(&mut server);
    rani.replica.capabilities = Capability::STEP_3.to_vec();
    rani.notice();
    let path = MessagePath::in_chat(chat(GENERAL), rani.find(GENERAL, "kopi?"));
    let picture = Picture::read(vec![0xFF, 0xD8, 0xFF, 2]).expect("a picture");
    let emoji = rani.act(|it| it.add_emoji("kopi", picture)).expect("free");
    let kind = ReactionKind::Emoji(Emoji::Custom(emoji));
    rani.act(|it| it.toggle_reaction(path, &kind));
    rani.act(|it| it.toggle_reaction(path, &ReactionKind::Love));
    let queued = rani.waiting().len();
    let added = rani.replica.queue.iter().find(|it| {
        let mut all = it.batch.commands.iter();
        all.any(|it| matches!(it, Command::AddEmoji { .. }))
    });
    let id = added.expect("it waits").batch.id;
    let answer = wire::Answer {
        id,
        epoch: rani.replica.epoch.expect("known"),
        outcome: Outcome::Refused(Refusal {
            command: 0,
            reason: RefusalReason::Taken,
        }),
        replaced: Vec::new(),
        replaced_tags: Vec::new(),
        replaced_sections: Vec::new(),
        seq: rani.replica.cursor,
    };
    let step = rani.replica.answer(&mut rani.root, &answer).expect("fits");
    rani.done(step);
    assert_eq!(queued, 3);
    assert_eq!(rani.waiting().len(), 1, "the other reaction");
    assert_eq!(rani.refused.len(), 1, "it is told once");
    assert_eq!(rani.refused[0].batches.len(), 2);
}

#[test]
fn results_follow_what_becomes_of_a_message() {
    let (server, mut rani) = sit_down();
    let mut said = message(900, "lihat");
    said.files = vec![file(70), file(71)];
    rani.finds(&said);
    let words = |all: &[&str]| all.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(rani.found().1, words(&["berkas 70.pdf", "berkas 71.pdf"]));

    // One file is taken away, and the words are others now.
    said.files.remove(0);
    said.content = MessageContent::Text {
        body: "lihat lagi".into(),
        is_edited: true,
    };
    let changed = Record::Message(said.clone());
    rani.hear_of(&server, |news| news.records.push(changed));
    let now = (words(&["lihat lagi"]), words(&["berkas 71.pdf"]));
    assert_eq!(rani.found(), now);

    // Someone answered it, so its place stays when it is deleted.
    (said.content, said.files) = (MessageContent::Deleted, Vec::new());
    let deleted = Record::Message(said);
    rani.hear_of(&server, |news| news.records.push(deleted));
    assert_eq!(rani.found(), (Vec::new(), Vec::new()));
}

#[test]
fn a_lost_place_leaves_no_way_back_in_results_and_undo() {
    let (server, mut rani) = sit_down();
    rani.finds(&passed_on(900, MONEY));
    let source = |client: &Client| {
        let found = client.root.found_messages(PAGE).expect("asked");
        let (_, message) = found.messages().next().expect("it stays");
        message.quote.as_ref().expect("passed on").source()
    };
    assert!(source(&rani).is_some());
    rani.replica.bin.put(Record::Message(passed_on(901, MONEY)));
    let money = Scope::Conversation {
        id: wire::ConversationId::new(MONEY).expect("an ID"),
    };
    rani.hear_of(&server, |news| news.lost.push(money));
    assert_eq!(source(&rani), None);
    let kept = wire::MessageId::new(901).expect("an ID");
    let kept = rani.replica.bin.message(kept).expect("it stays");
    assert_eq!(kept.quote.as_ref().expect("passed on").source, None);
}

/// Nobody says what was deleted before a snapshot.
#[test]
fn a_new_beginning_asks_everything_again() {
    let (server, mut rani) = sit_down();
    rani.finds(&message(900, "lihat"));
    let mut all = server.snapshot(RANI);
    all.capabilities = Capability::STEP_3.to_vec();
    let step = rani.replica.load(&mut rani.root, all).expect("sound");
    rani.done(step);
    assert_eq!(rani.found(), (Vec::new(), Vec::new()));
    assert_eq!(rani.root.questions().len(), 2);
    let found = rani.root.found_messages(PAGE).expect("asked");
    assert_eq!(found.state(), FindState::Waiting);
}

/// Another workspace opens in its place, and everything on screen goes.
#[test]
fn a_workspace_that_is_put_away_looks_for_nothing() {
    let (_, mut rani) = sit_down();
    rani.finds(&message(900, "lihat"));
    let sample = mock::workspace().id();
    assert!(rani.root.switch_workspace(sample));
    let parked = rani.root.parked.iter();
    let mut parked = parked.filter(|it| it.is_on_server());
    let ours = parked.next().expect("put away");
    assert!(ours.found_messages(PAGE).is_none() && ours.questions().is_empty());
}
