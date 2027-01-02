//! Files that wait for the server: what goes out before what, and what a person
//! can still decide.

use std::path::Path;

use inupm_protocol::{
    self as wire, Command, FileId, Outcome, ProfileField, Refusal, RefusalReason,
    files::{FilePurpose, FileState},
    search::FoundMessages,
};

use super::{Client, DEWI, GENERAL, MONEY, RANI, Server, chat, company};
use crate::{
    ApprovalDraft, ApprovalKind, Capability, Delivery, DraftPlace, FilePlace, FileSource,
    FindState, Finder, Findings, LooksAt, MemberId, MessageFilter, MessagePath, NewFile, Picture,
    Query, Question, SendPlace, UploadChoice, UploadProblem, Workspace, sync::Replica,
};

const PLACE: DraftPlace = DraftPlace::Chat(chat(GENERAL));

fn owner() -> (Server, Client) {
    let (server, mut rani, _) = company();
    rani.replica.capabilities = Capability::STEP_3.to_vec();
    rani.notice();
    (server, rani)
}

fn report(size: u64) -> NewFile {
    NewFile {
        name: "laporan.pdf".into(),
        size,
        source: FileSource::Path(Path::new("/rumah/laporan.pdf").into()),
    }
}

impl Client {
    fn send_files(&mut self, body: &str, files: Vec<NewFile>) -> MessagePath {
        self.root.attach(PLACE, files);
        self.root.set_draft(PLACE, body);
        let files = self.root.take_draft(PLACE);
        let sent = self.act(|it| it.post_with(chat(GENERAL), body, files));
        MessagePath::in_chat(chat(GENERAL), sent.expect("it is sent"))
    }

    /// Looks at every file on the disk and saves what it saw.
    fn see(&mut self, size: u64) {
        for file in self.replica.unseen_files() {
            let step = self.replica.note_stamp(&mut self.root, file.id, 7, size);
            self.done(step);
        }
        self.save_copy();
    }

    fn state(&mut self, id: FileId, missing: Vec<u32>) {
        let state = FileState { id, missing };
        let step = self.replica.note_state(&mut self.root, &state);
        self.done(step);
    }

    fn arrive(&mut self) {
        for file in self.replica.uploads() {
            self.state(file.id, Vec::new());
        }
    }

    fn hear_outcome(&mut self, outcome: Outcome) {
        let id = self.replica.next_batch().expect("it waits").id;
        let answer = wire::Answer {
            id,
            epoch: self.replica.epoch.expect("known"),
            outcome,
            replaced: Vec::new(),
            replaced_tags: Vec::new(),
            replaced_sections: Vec::new(),
            seq: self.replica.cursor,
        };
        let step = self.replica.answer(&mut self.root, &answer);
        self.done(step.expect("it fits"));
    }

    fn next(&self) -> Option<String> {
        let batch = self.replica.next_batch()?;
        Some(match &batch.commands[0] {
            Command::SendMessage(it) => it.body.clone(),
            Command::CreateTask(it) => it.title.clone(),
            other => format!("{other:?}"),
        })
    }
}

fn refused(reason: RefusalReason) -> Outcome {
    Outcome::Refused(Refusal { command: 0, reason })
}

#[test]
fn a_message_goes_after_its_files_and_holds_up_only_what_depends_on_it() {
    let (_, mut rani) = owner();
    let path = rani.send_files("dengan berkas", vec![report(20)]);
    rani.say(GENERAL, "sesudahnya");
    rani.say(MONEY, "di tempat lain");
    rani.act(|it| it.edit_message(path, "dengan berkas, lagi"));
    rani.plan("tugas");
    rani.see(20);

    assert_eq!(rani.next().as_deref(), Some("di tempat lain"));
    let id = rani.replica.next_batch().expect("ready").id;
    rani.replica.leaves(id);
    // The files arrive while the other one is on its way.
    let file = rani.replica.uploads()[0].id;
    let message = rani.root.message_at(path).expect("on screen").clone();
    assert_eq!(message.delivery, Delivery::Sending);
    assert_eq!(rani.root.uploading(&message).expect("on its way").size, 20);
    rani.state(file, Vec::new());
    assert_eq!(rani.next().as_deref(), Some("di tempat lain"));
    rani.hear_outcome(Outcome::Accepted);

    let mut order = Vec::new();
    while let Some(next) = rani.next() {
        order.push(next);
        rani.hear_outcome(Outcome::Accepted);
    }
    assert_eq!(order[0], "dengan berkas");
    assert_eq!(order[1], "sesudahnya");
    assert_eq!(order.len(), 4, "{order:?}");
    assert!(rani.root.uploading(&message).is_none());
}

#[test]
fn nothing_of_a_file_goes_before_the_disk_has_what_was_seen_of_it() {
    let (_, mut rani) = owner();
    rani.send_files("", vec![report(20)]);
    assert_eq!(rani.replica.uploads(), []);
    let file = rani.replica.unseen_files().remove(0);
    let step = rani.replica.note_stamp(&mut rani.root, file.id, 7, 20);
    rani.done(step);
    assert!(rani.replica.uploads().is_empty() && rani.replica.is_save_urgent());
    rani.save_copy();
    assert_eq!(rani.replica.uploads()[0].stamp, Some(7));
}

#[test]
fn an_upload_is_still_there_after_the_application_died() {
    let (_, mut rani) = owner();
    let picture = NewFile::from_bytes("Tangkapan layar.png", *b"\x89PNG isi");
    let path = rani.send_files("lihat", vec![report(9 << 20), picture]);
    for file in rani.replica.unseen_files() {
        let step = rani
            .replica
            .note_stamp(&mut rani.root, file.id, 7, file.size);
        rani.done(step);
    }
    rani.save();
    let before = rani.replica.uploads();
    rani.state(before[0].id, vec![1]);
    assert_eq!(rani.replica.pasted().len(), 1);
    rani.save();

    let bytes = rani.disk.0.clone().expect("saved");
    rani.replica = Replica::read(&bytes).expect("a good file");
    rani.replica.find_pasted(Path::new("/data/files"));
    rani.root = crate::mock::workspace();
    rani.show();
    rani.save_copy();
    let after = rani.replica.uploads();
    let ids = |all: &[super::super::Upload]| all.iter().map(|it| it.id).collect::<Vec<_>>();
    assert_eq!(ids(&after), ids(&before));
    assert_eq!(after[0].source, before[0].source);
    let FileSource::Path(pasted) = &after[1].source else {
        panic!("it is in the folder");
    };
    assert!(pasted.starts_with("/data/files"));
    let message = rani.root.message_at(path).expect("still on screen");
    assert_eq!(message.files.len(), 2);
    rani.arrive();
    let Command::SendMessage(sent) = &rani.replica.next_batch().expect("whole").commands[0] else {
        panic!("the message");
    };
    assert_eq!(sent.files, ids(&before));
}

#[test]
fn cancelling_takes_all_of_it_back() {
    let (_, mut rani) = owner();
    let path = rani.send_files("lihat", vec![report(20)]);
    rani.see(20);
    let file = rani.replica.uploads()[0].id;
    assert!(rani.act(|it| it.choose_upload(path, UploadChoice::Cancel)));
    assert!(rani.root.message_at(path).is_none());
    assert_eq!(rani.replica.take_dropped(), [file]);
    assert_eq!(
        (rani.replica.waiting(), rani.replica.unsent().len()),
        (0, 0)
    );

    let path = rani.send_files("lihat", vec![report(20)]);
    rani.see(20);
    rani.act(|it| it.choose_upload(path, UploadChoice::ToDraft));
    assert!(rani.root.message_at(path).is_none());
    let draft = rani.root.draft(PLACE).expect("back where it was written");
    assert_eq!((&*draft.text, draft.files.len()), ("lihat", 1));
    assert_eq!(draft.files[0].source, report(20).source);
}

#[test]
fn deleting_a_message_ends_the_upload_of_its_files() {
    let (_, mut rani) = owner();
    let path = rani.send_files("lihat", vec![report(20)]);
    rani.see(20);
    let file = rani.replica.uploads()[0].id;
    let deleted = rani.act(|it| it.delete_message(path)).expect("its own");
    assert_eq!(rani.replica.take_dropped(), [file]);
    assert_eq!(
        (rani.replica.waiting(), rani.replica.unsent().len()),
        (0, 0)
    );

    // Taking that back sends it, with a file that the server did not drop.
    assert!(rani.act(|it| it.restore_message(&deleted)));
    assert!(matches!(rani.waiting()[..], [Command::SendMessage(_)]));
    rani.see(20);
    let again = rani.replica.uploads();
    assert_eq!(again.len(), 1);
    assert_ne!(again[0].id, file);

    // What others in the queue answer to goes the usual way.
    let chat = path.chat;
    rani.act(|it| it.reply(chat, path.id, "sudah"))
        .expect("sent");
    rani.act(|it| it.delete_message(path)).expect("its own");
    assert!(matches!(
        rani.waiting()[..],
        [
            Command::SendMessage(_),
            Command::SendMessage(_),
            Command::DeleteMessage { .. }
        ]
    ));
}

/// Nobody could read them again, because whoever wrote them has only the queue.
#[test]
fn deleting_a_message_keeps_what_was_asked_or_planned_below_it() {
    let (_, mut rani) = owner();
    let more = [Capability::ScheduledMessages, Capability::Approvals];
    rani.replica.capabilities.extend(more);
    rani.notice();
    let path = rani.send_files("lihat", vec![report(20)]);
    let draft = ApprovalDraft {
        kind: ApprovalKind::Document,
        title: "Kasbon".into(),
        note: "Untuk sekolah".into(),
        files: Vec::new(),
        approvers: vec![MemberId(DEWI)],
        is_in_order: false,
        task: None,
        chat: Some((path.chat, Some(path.id))),
    };
    let (id, _) = rani.act(|it| it.ask_approval(draft)).expect("complete");
    rani.act(|it| it.delete_message(path)).expect("its own");
    assert!(matches!(
        rani.waiting()[..],
        [
            Command::SendMessage(_),
            Command::AskApproval(_),
            Command::DeleteMessage { .. }
        ]
    ));
    assert!(rani.root.approval(id).is_some());

    let path = rani.send_files("lihat lagi", vec![report(20)]);
    let place = SendPlace {
        parent: Some(path.id),
        ..SendPlace::chat(path.chat)
    };
    let planned = rani.act(|it| {
        let at = it.now().plus_minutes(60);
        it.schedule(place, "nanti", at)
    });
    assert!(planned.is_some());
    rani.act(|it| it.delete_message(path)).expect("its own");
    let waiting = rani.waiting();
    assert!(waiting.iter().any(|it| matches!(it, Command::Schedule(_))));
}

#[test]
fn a_request_waits_for_its_files_and_can_be_undone_before_they_are_there() {
    let (_, mut rani) = owner();
    let more = [Capability::Approvals, Capability::ApprovalFiles];
    rani.replica.capabilities.extend(more);
    rani.notice();
    let draft = ApprovalDraft {
        kind: ApprovalKind::Document,
        title: "Kontrak".into(),
        note: String::new(),
        files: vec![report(20)],
        approvers: vec![MemberId(DEWI)],
        is_in_order: false,
        task: None,
        chat: Some((chat(GENERAL), None)),
    };
    let (_, undo) = rani
        .act(|it| it.ask_approval(draft.clone()))
        .expect("complete");
    rani.see(20);
    assert_eq!(rani.next(), None);
    let file = rani.replica.uploads()[0].id;
    let undo = undo.expect("it can be undone");
    rani.act(|it| it.undo_setup(undo));
    assert!(rani.waiting().is_empty(), "{:?}", rani.waiting());
    assert!(rani.replica.uploads().is_empty());
    assert_eq!(rani.replica.take_dropped(), [file]);

    let (id, _) = rani.act(|it| it.ask_approval(draft)).expect("complete");
    rani.say(MONEY, "di tempat lain");
    rani.see(20);
    assert_eq!(rani.next().as_deref(), Some("di tempat lain"));
    rani.arrive();
    let waiting = rani.waiting();
    assert!(matches!(&waiting[0], Command::AskApproval(new) if new.files.len() == 1));
    let place = FilePlace::Approval(id);
    let shown = rani.root.files_at(place);
    assert_eq!(&*shown[0].name, "laporan.pdf");
    assert!(!rani.root.can_remove_file(place, shown[0].id));
}

#[test]
fn two_views_look_for_different_words_in_one_conversation() {
    let (_, mut rani) = owner();
    let filter = MessageFilter::default();
    let (one, other) = (Finder(1), Finder(2));
    let data = &mut rani.root;
    assert!(data.look_for_messages(one, "stok", filter, true));
    assert!(data.look_for_messages(other, "gaji", filter, true));
    let asked = data.questions();
    assert_eq!(asked.len(), 2);
    let hits = Findings::Messages(found(901, GENERAL, "stok gudang"));
    assert!(data.hear_findings(asked[0].0, Some(hits)));
    let count = |data: &Workspace, who| data.found_messages(who).map(|it| it.messages().len());
    assert_eq!((count(data, one), count(data, other)), (Some(1), Some(0)));
    assert!(data.stop_looking(one));
    assert_eq!((count(data, one), count(data, other)), (None, Some(0)));
}

#[test]
fn a_file_that_changed_waits_for_a_decision() {
    let (_, mut rani) = owner();
    let path = rani.send_files("lihat", vec![report(20)]);
    rani.see(20);
    let old = rani.replica.uploads()[0].id;
    let step = rani
        .replica
        .note_problem(&mut rani.root, old, UploadProblem::Changed);
    rani.done(step);
    rani.save_copy();
    assert!(rani.replica.uploads().is_empty() && rani.next().is_none());
    let message = rani.root.message_at(path).expect("it stays").clone();
    let problem = rani.root.uploading(&message).expect("shown");
    assert_eq!(
        problem.problem,
        Some(("laporan.pdf".into(), UploadProblem::Changed))
    );

    rani.act(|it| it.choose_upload(path, UploadChoice::AsItIs));
    rani.see(33);
    let new = rani.replica.uploads().remove(0);
    assert!(new.id != old && new.size == 33);
    assert_eq!(rani.replica.take_dropped(), [old]);
    rani.arrive();
    let Command::SendMessage(sent) = &rani.replica.next_batch().expect("whole").commands[0] else {
        panic!("the message");
    };
    assert_eq!(sent.files, [new.id]);
}

#[test]
fn a_file_that_is_gone_can_stay_behind() {
    let (_, mut rani) = owner();
    let path = rani.send_files("lihat", vec![report(20)]);
    rani.see(20);
    let file = rani.replica.uploads()[0].id;
    let step = rani
        .replica
        .note_problem(&mut rani.root, file, UploadProblem::Missing);
    rani.done(step);
    rani.act(|it| it.choose_upload(path, UploadChoice::Without));
    rani.save_copy();
    assert_eq!(rani.next().as_deref(), Some("lihat"));
    assert_eq!(rani.root.message_at(path).expect("shown").files, []);
}

#[test]
fn without_room_everything_stays_until_someone_tries_again() {
    let (_, mut rani) = owner();
    let path = rani.send_files("lihat", vec![report(20)]);
    rani.see(20);
    let file = rani.replica.uploads()[0].id;
    let step = rani
        .replica
        .note_problem(&mut rani.root, file, UploadProblem::NoRoom);
    rani.done(step);
    rani.save_copy();
    assert!(rani.replica.uploads().is_empty() && rani.refused.is_empty());
    rani.act(|it| it.choose_upload(path, UploadChoice::Again));
    rani.save_copy();
    assert_eq!(rani.replica.uploads()[0].id, file);
}

#[test]
fn files_that_the_server_forgot_are_sent_once_more_and_then_kept() {
    let (_, mut rani) = owner();
    let path = rani.send_files("lihat", vec![report(20)]);
    rani.see(20);
    rani.arrive();
    let first = rani.replica.next_batch().expect("whole").id;
    rani.hear_outcome(refused(RefusalReason::Unavailable));
    assert!(rani.root.message_at(path).is_some() && rani.refused.is_empty());
    rani.save_copy();
    assert_eq!(rani.replica.uploads().len(), 1);
    rani.arrive();
    assert_ne!(rani.replica.next_batch().expect("again").id, first);
    rani.hear_outcome(refused(RefusalReason::Unavailable));
    assert_eq!(rani.refused.len(), 1);

    let words = rani.replica.unsent()[0].clone();
    assert_eq!((&*words.text, words.files.len()), ("lihat", 1));
    let read = Replica::read(&rani.replica.to_bytes().expect("a file")).expect("good");
    assert_eq!(read.unsent()[0].files[0].source, report(20).source);
    assert!(rani.replica.go_on_with(&mut rani.root, &words));
    assert_eq!(rani.replica.unsent(), []);
    assert_eq!(rani.root.draft(PLACE).expect("back").files.len(), 1);
}

#[test]
fn a_file_goes_from_a_message_and_comes_back() {
    let (_, mut rani) = owner();
    let path = rani.send_files("lihat", vec![report(20)]);
    let place = FilePlace::Message(path);
    let id = rani.root.files_at(place)[0].id;
    let removed = rani.act(|it| it.remove_file(place, id)).expect("its own");
    assert_eq!(rani.root.files_at(place).len(), 0);
    assert!(rani.act(|it| it.restore_file(&removed)));
    assert_eq!(rani.root.files_at(place).len(), 1);
    let last = rani.waiting().split_off(1);
    assert!(matches!(
        last[..],
        [Command::RemoveFile { .. }, Command::RestoreFile { .. }]
    ));
}

#[test]
fn a_photo_and_an_emoji_go_after_their_pictures() {
    let (_, mut rani) = owner();
    let picture = |last: u8| Picture::read(vec![0xFF, 0xD8, 0xFF, last]).expect("a picture");
    rani.act(|it| it.set_my_photo(picture(1)));
    let emoji = rani.act(|it| it.add_emoji("Kopi Susu", picture(2)));
    let emoji = emoji.expect("anyone may");
    rani.plan("tugas");
    let files = rani.replica.unseen_files();
    let purposes: Vec<_> = files.iter().map(|it| it.purpose).collect();
    assert_eq!(purposes, [FilePurpose::Photo, FilePurpose::Emoji]);
    let mine = rani.root.member(rani.root.me()).expect("here");
    assert_eq!(mine.photo, Some(picture(1)));
    assert_eq!(
        rani.root.any_custom_emoji(emoji).expect("shown").picture,
        picture(2)
    );
    rani.see(4);
    assert_eq!(rani.next().as_deref(), Some("tugas"));
    rani.hear_outcome(Outcome::Accepted);
    rani.arrive();
    let batch = rani.replica.next_batch().expect("whole");
    let named = ProfileField::Photo {
        file: Some(files[0].id),
    };
    assert_eq!(batch.commands, [Command::ChangeProfile { to: named }]);

    // Nothing says so on a message, so a photo without room is taken back.
    let step = rani
        .replica
        .note_problem(&mut rani.root, files[0].id, UploadProblem::NoRoom);
    rani.done(step);
    assert_eq!(rani.refused[0].reason, RefusalReason::Full);
    let mine = rani.root.member(rani.root.me()).expect("here");
    assert_eq!(mine.photo, None);
}

#[test]
fn a_picture_shows_as_soon_as_it_is_here() {
    let (server, mut rani) = owner();
    let mut all = server.snapshot(RANI);
    let file = FileId::new(77).expect("an ID");
    for scope in &mut all.scopes {
        for record in &mut scope.records {
            if let wire::Record::Member(member) = record
                && member.id.get() == DEWI
            {
                member.profile.photo = Some(file);
            }
        }
    }
    all.capabilities = Capability::STEP_3.to_vec();
    let step = rani.replica.load(&mut rani.root, all).expect("sound");
    rani.done(step);
    assert_eq!(rani.replica.missing_pictures(), [(file, None)]);
    assert!(rani.replica.named_files().contains(&file));
    let picture = Picture::read(vec![0xFF, 0xD8, 0xFF, 9]).expect("a picture");
    let step = rani
        .replica
        .take_picture(&mut rani.root, file, picture.clone());
    assert!(step.is_changed);
    rani.done(step);
    let dewi = rani.root.member(crate::MemberId(DEWI)).expect("here");
    assert_eq!(dewi.photo, Some(picture));
    assert_eq!(rani.replica.missing_pictures(), []);
}

// Searching

fn found(id: u64, conversation: u64, body: &str) -> FoundMessages {
    let content = wire::MessageContent::Text {
        body: body.into(),
        is_edited: false,
    };
    let message = wire::Message::new(
        wire::MessageId::new(id).expect("an ID"),
        wire::ConversationId::new(conversation).expect("an ID"),
        wire::Position(1),
        wire::MemberId::new(DEWI).expect("an ID"),
        crate::clock::real_time(),
        content,
    );
    FoundMessages {
        messages: vec![message],
        count: 1,
        next: None,
    }
}

#[test]
fn only_the_answer_to_the_last_question_counts() {
    let (_, mut rani) = owner();
    let filter = MessageFilter::default();
    let data = &mut rani.root;
    assert_eq!(data.looks_at(), LooksAt::Server);
    assert!(data.look_for_messages(Finder(1), "sto", filter, false));
    let (first, _) = data.questions()[0];
    assert!(data.look_for_messages(Finder(1), "stok", filter, false));
    assert!(!data.look_for_messages(Finder(1), "stok", filter, false));
    let (second, question) = data.questions()[0].clone();
    let Question::Messages(asked) = question else {
        panic!("for messages");
    };
    assert_eq!(asked.words, "stok");
    let late = Findings::Messages(found(900, GENERAL, "sto lama"));
    assert!(!data.hear_findings(first, Some(late)));
    let new = Findings::Messages(found(901, GENERAL, "stok baru"));
    assert!(data.hear_findings(second, Some(new)));
    let shown = data.found_messages(Finder(1)).expect("asked");
    assert_eq!((shown.state(), shown.count()), (FindState::Here, 1));
    let (path, message) = shown.messages().next().expect("one");
    assert_eq!(&*message.body, "stok baru");
    assert!(data.message_at(path).is_none(), "it is in no conversation");
    let query = Query::new("stok");
    assert_eq!(data.find_messages(&query, filter).len(), 0);

    // Nothing more is asked without words.
    assert!(data.look_for_messages(Finder(1), "", filter, false));
    assert!(data.found_messages(Finder(1)).is_none() && data.questions().is_empty());
}

#[test]
fn results_go_with_the_place_they_are_from() {
    let (server, mut rani) = owner();
    let filter = MessageFilter::default();
    rani.root
        .look_for_messages(Finder(1), "gaji", filter, false);
    let (number, _) = rani.root.questions()[0];
    let news = Findings::Messages(found(900, MONEY, "gaji"));
    assert!(rani.root.hear_findings(number, Some(news)));
    let count = |client: &Client| {
        let found = client.root.found_messages(Finder(1)).expect("asked");
        found.messages().len()
    };
    assert_eq!(count(&rani), 1);

    // Dewi takes Rani out of the private channel.
    let from = rani.replica.cursor;
    let mut news = server.deliver(RANI, from);
    news.lost.push(wire::Scope::Conversation {
        id: wire::ConversationId::new(MONEY).expect("an ID"),
    });
    let step = rani.replica.deliver(&mut rani.root, news).expect("no gap");
    rani.done(step);
    assert_eq!(count(&rani), 0);

    // An answer from before that brings nothing back.
    rani.root
        .look_for_messages(Finder(1), "gaji lagi", filter, false);
    let (number, _) = rani.root.questions()[0];
    let late = Findings::Messages(found(901, MONEY, "gaji lagi"));
    rani.root.hear_findings(number, Some(late));
    assert_eq!(count(&rani), 0);
}

#[test]
fn comments_are_looked_for_on_the_server_and_joined_with_those_here() {
    use wire::search::{FoundCommentPlace, FoundComments, FoundTaskFile, FoundTaskFiles};

    super::at(0);
    let mut server = Server::with_talk();
    server.capabilities.push(Capability::Search);
    let mut rani = Client::new(RANI, &server);
    let task = rani.plan("Hitung stok");
    rani.settle(&mut server);
    let filter = MessageFilter::default();
    let data = &mut rani.root;
    data.comment(task, "stok lama");
    let mine = data.task(task).expect("it").comments[0].id;
    assert!(data.look_for_comments(Finder(1), "stok", filter));
    let (number, _) = data.questions()[0];
    let comment = |id: u64, task: u64, body: &str| wire::Comment {
        id: wire::CommentId::new(id).expect("an ID"),
        task: wire::TaskId::new(task).expect("an ID"),
        project: wire::ProjectId::new(1).expect("an ID"),
        position: wire::Position(1),
        author: wire::MemberId::new(DEWI).expect("an ID"),
        at: crate::clock::real_time(),
        body: body.into(),
        is_edited: false,
        answers: None,
        files: Vec::new(),
        reactions: Vec::new(),
    };
    let there = comment(900, task.0, "stok dari gudang");
    let found = FoundComments {
        // One is on a task that this computer does not see.
        comments: vec![there.clone(), comment(901, 77, "stok rahasia")],
        count: 5,
        next: Some(FoundCommentPlace {
            at: there.at,
            comment: there.id,
        }),
    };
    assert!(data.hear_findings(number, Some(Findings::Comments(found))));
    let here = data.find_comments(&Query::new("stok"), filter);
    let shown = data.with_found_comments(Finder(1), here);
    let id = crate::CommentId(900);
    assert!(shown.rows.contains(&(task, id)) && !shown.rows.iter().any(|it| it.0.0 == 77));
    assert!(shown.has_more && data.find_more_comments(Finder(1)));
    assert_eq!(
        &*data.known_comment(task, id).expect("found").body,
        "stok dari gudang"
    );
    assert!(data.task(task).expect("it").comment(id).is_none());
    assert!(data.known_comment(task, mine).is_some());

    // The files of comments stand among all files.
    let everywhere = crate::FileScope::Everywhere;
    assert!(data.look_for_files(Finder(2), "", everywhere, None, filter));
    let questions = data.questions();
    let of_files = |it: &&(u32, Question)| matches!(it.1, Question::CommentFiles(_));
    let number = questions.iter().find(of_files).expect("asked").0;
    let file = wire::files::File {
        id: FileId::new(950).expect("an ID"),
        name: "nota.pdf".into(),
        size: 3,
        picture: None,
    };
    let found = FoundTaskFiles {
        files: vec![FoundTaskFile {
            file,
            task: there.task,
            comment: there.id,
            by: there.author,
            at: there.at,
        }],
        count: 1,
        next: None,
    };
    data.hear_findings(number, Some(Findings::CommentFiles(found)));
    let place = FilePlace::Comment(task, id);
    assert!(data.found_file(place, crate::FileId(950)).is_some());

    // The task goes out of sight, and the results with it.
    rani.act(|it| it.delete_task(task));
    let left = rani.root.with_found_comments(Finder(1), Vec::new());
    assert_eq!(left.rows, []);
    assert!(rani.root.known_comment(task, id).is_none());
}
