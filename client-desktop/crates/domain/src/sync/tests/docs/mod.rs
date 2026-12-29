//! Documents, against a server that follows sections 89 to 93 of the contract.

mod sharing;
mod walk;

use inupm_protocol as wire;
use wire::Command;

use super::{
    assert_converged, at,
    client::{Client, chat},
    draft,
    server::{BUDI, DEWI, GENERAL, LUNCH, MONEY, OWN, RANI, STORE, Server},
};
use crate::{
    Doc, DocHome, DocId, MemberId, OnScreen, ProjectId, Workspace, page,
    sync::{Progress, UnsentPlace},
};

const HOME: DocHome = DocHome::Channel(chat(GENERAL));

impl Client {
    fn begin(&mut self, home: DocHome, title: &str, body: &str) -> DocId {
        let made = self.act(|it| it.create_doc(home, title, body));
        made.expect("may write")
    }

    fn type_in(&mut self, id: DocId, body: &str) {
        self.act(|it| {
            let title = it.doc(id).expect("in sight").title().clone();
            it.write_doc(id, &title, body);
        });
    }

    fn doc(&self, id: DocId) -> &Doc {
        self.root.doc(id).expect("in sight")
    }

    fn body(&self, id: DocId) -> &str {
        self.doc(id).body()
    }

    fn unsent_words(&self) -> Vec<(UnsentPlace, &str)> {
        let words = self.replica.unsent().iter();
        words.map(|it| (it.place, it.text.as_str())).collect()
    }
}

fn wired(id: DocId) -> wire::DocId {
    id.on_wire().expect("made for a server")
}

fn company() -> (Server, Client, Client) {
    at(0);
    let mut server = Server::with_docs();
    let mut rani = Client::new(RANI, &server);
    let mut dewi = Client::new(DEWI, &server);
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    (server, rani, dewi)
}

fn settle(server: &mut Server, clients: &mut [&mut Client]) {
    for _ in 0..2 {
        for client in &mut *clients {
            client.settle(server);
        }
    }
    let clients: Vec<_> = clients.iter().map(|it| &**it).collect();
    assert_converged(server, &clients);
}

fn with_doc(body: &str) -> (Server, Client, Client, DocId) {
    let (mut server, mut rani, mut dewi) = company();
    let id = rani.begin(HOME, "Panduan", body);
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    (server, rani, dewi, id)
}

#[test]
fn a_document_is_there_for_whoever_sees_its_home() {
    let (mut server, mut rani, mut dewi) = company();
    let mut budi = Client::new(BUDI, &server);
    let open = rani.begin(HOME, "  Panduan\nrak ", "Hitung rak A");
    let secret = rani.begin(DocHome::Channel(chat(MONEY)), "Gaji", "angka");
    let own = rani.begin(DocHome::Project(ProjectId(OWN)), "Rencana", "sendiri");
    settle(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    assert_eq!(&**budi.doc(open).title(), "Panduan rak");
    assert_eq!(budi.body(open), "Hitung rak A");
    assert!(budi.root.doc(secret).is_none() && budi.root.doc(own).is_none());
    assert!(dewi.root.doc(secret).is_some() && dewi.root.doc(own).is_none());
    // She reads the channel, and may not write there.
    let lunch = DocHome::Channel(chat(LUNCH));
    assert!(rani.act(|it| it.create_doc(lunch, "Menu", "")).is_none());

    rani.act(|it| it.remove_person(chat(MONEY), MemberId(DEWI)));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(dewi.root.doc(secret).is_none());
    rani.act(|it| it.add_people(chat(MONEY), &[MemberId(DEWI)]));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.body(secret), "angka");
}

#[test]
fn a_server_without_documents_gets_none() {
    at(0);
    let mut server = Server::with_inbox();
    let mut rani = Client::new(RANI, &server);
    rani.settle(&mut server);
    assert!(rani.act(|it| it.create_doc(HOME, "Panduan", "")).is_none());
}

#[test]
fn texts_that_wait_become_one() {
    let (mut server, mut rani, mut dewi) = company();
    // The first one that waits may have left before the last start.
    rani.say(GENERAL, "awal");
    let id = rani.begin(HOME, "Panduan", "satu");
    for body in ["satu dua", "satu dua tiga"] {
        rani.type_in(id, body);
    }
    let [_, Command::CreateDoc { text, .. }] = &rani.waiting()[..] else {
        panic!("one command: {:?}", rani.waiting());
    };
    assert_eq!(text.body, "satu dua tiga");
    settle(&mut server, &mut [&mut rani, &mut dewi]);

    rani.say(GENERAL, "akhir");
    for body in ["satu", "satu empat", "satu empat lima"] {
        rani.type_in(id, body);
    }
    let [_, Command::WriteDoc { from, to, .. }] = &rani.waiting()[..] else {
        panic!("one command: {:?}", rani.waiting());
    };
    assert_eq!(
        (&*from.body, &*to.body),
        ("satu dua tiga", "satu empat lima")
    );
    rani.type_in(id, "satu dua tiga");
    assert_eq!(rani.waiting().len(), 1, "it is as it was");
}

#[test]
fn a_text_that_left_is_never_changed() {
    let (mut server, mut rani, _, id) = with_doc("satu");
    rani.type_in(id, "satu dua");
    rani.save();
    assert!(rani.send());
    let sent = rani.replica.queue[0].batch.clone();
    rani.type_in(id, "satu dua tiga");
    rani.type_in(id, "satu dua tiga empat");
    assert_eq!(rani.replica.queue[0].batch, sent);
    assert_eq!(rani.waiting().len(), 2);
    rani.reach(&mut server);
    rani.hear();
    // The connection goes before the second answer comes.
    rani.save();
    assert!(rani.send());
    rani.reach(&mut server);
    rani.cut();
    rani.restart();
    let sent = rani.waiting();
    rani.type_in(id, "satu dua tiga empat");
    rani.type_in(id, "satu dua tiga empat lima");
    assert_eq!(rani.waiting().len(), sent.len() + 1);
    assert!(rani.waiting().starts_with(&sent));
    rani.settle(&mut server);
    assert_eq!(server.docs(), [("Panduan", "satu dua tiga empat lima")]);
    assert_eq!(rani.body(id), "satu dua tiga empat lima");
}

#[test]
fn two_people_write_at_once() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Rak A\nRak B\nRak C");
    rani.type_in(id, "Rak A kosong\nRak B\nRak C");
    dewi.type_in(id, "Rak A\nRak B\nRak C penuh");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.body(id), "Rak A kosong\nRak B\nRak C penuh");

    // What someone writes without a connection goes on from what they had.
    dewi.cut();
    dewi.type_in(id, "Rak A kosong\nRak B\nRak C penuh\nRak D");
    dewi.save();
    dewi.restart();
    rani.type_in(id, "Rak A kosong\nRak B rusak\nRak C penuh");
    rani.settle(&mut server);
    dewi.type_in(id, "Rak A kosong\nRak B\nRak C penuh\nRak D b");
    dewi.type_in(id, "Rak A kosong\nRak B\nRak C penuh\nRak D baru");
    assert_eq!(dewi.waiting().len(), 2);
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    let all = "Rak A kosong\nRak B rusak\nRak C penuh\nRak D baru";
    assert_eq!((rani.body(id), dewi.body(id)), (all, all));
}

#[test]
fn a_text_goes_on_from_the_screen_after_others_wrote() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Rak A\nRak B");
    rani.type_in(id, "Rak A satu\nRak B");
    dewi.type_in(id, "Rak A\nRak B dua");
    dewi.settle(&mut server);
    // Only the news come, and what she wrote still waits.
    rani.stream(&server);
    rani.receive();
    assert_eq!(rani.body(id), "Rak A satu\nRak B dua");
    rani.type_in(id, "Rak A satu\nRak B dua tiga");
    let waiting = rani.waiting();
    let [
        Command::WriteDoc { from: first, .. },
        Command::WriteDoc { from, .. },
    ] = &waiting[..]
    else {
        panic!("two commands: {waiting:?}");
    };
    assert_eq!(first.body, "Rak A\nRak B");
    assert_eq!(from.body, "Rak A satu\nRak B dua");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.body(id), "Rak A satu\nRak B dua tiga");
}

#[test]
fn a_text_that_came_before_its_answer_is_there_once() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Rak A");
    let said = rani.act(|it| it.comment_doc(id, Some(0), "yang mana?"));
    let said = said.expect("may write");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    rani.act(|it| {
        it.write_doc(id, "Panduan", "Rak A\nRak B");
        it.answer_doc_comment(id, said, "yang kiri");
    });
    rani.save();
    assert!(rani.send());
    rani.reach(&mut server);
    rani.stream(&server);
    assert!(rani.receive());
    assert_eq!(rani.replica.queue.len(), 1, "no answer came yet");
    assert_eq!(rani.body(id), "Rak A\nRak B");
    let comment = rani.doc(id).comment(said).expect("it");
    assert_eq!(comment.answers.len(), 1);
    rani.hear();
    settle(&mut server, &mut [&mut rani, &mut dewi]);
}

/// Rani's text reached the server, but the connection went before the answer.
fn unanswered(server: &mut Server, rani: &mut Client, id: DocId, body: &str) {
    rani.type_in(id, body);
    rani.save();
    assert!(rani.send());
    rani.reach(server);
    rani.cut();
}

#[test]
fn a_text_that_others_went_on_with_is_there_once() {
    for (hers, all) in [
        ("Rak A\nRak B\nRak C", "Rak A\nRak B\nRak C"),
        ("Rak A\nRak B rusak", "Rak A\nRak B rusak"),
    ] {
        let (mut server, mut rani, mut dewi, id) = with_doc("Rak A");
        unanswered(&mut server, &mut rani, id, "Rak A\nRak B");
        dewi.settle(&mut server);
        dewi.type_in(id, hers);
        dewi.settle(&mut server);
        rani.reconnect(&mut server);
        rani.stream(&server);
        assert!(rani.receive());
        assert_eq!(rani.replica.queue.len(), 1, "no answer came yet");
        assert_eq!(rani.body(id), all);
        rani.type_in(id, &format!("{all}o"));
        settle(&mut server, &mut [&mut rani, &mut dewi]);
        assert_eq!(dewi.body(id), format!("{all}o"));
    }
}

#[test]
fn a_text_that_never_arrived_stays_on_the_screen() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Rak A");
    rani.cut();
    rani.type_in(id, "Rak A\nRak B");
    dewi.type_in(id, "Rak A\nRak C");
    dewi.settle(&mut server);
    rani.save();
    rani.reconnect(&mut server);
    rani.stream(&server);
    assert!(rani.receive());
    assert_eq!(rani.body(id), "Rak A\nRak C\nRak B");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
}

#[test]
fn a_text_that_left_stays_as_it_is_in_a_new_epoch() {
    for has_restart in [false, true] {
        let (mut server, mut rani, mut dewi, one) = with_doc("satu");
        let two = rani.begin(HOME, "Lain", "dua");
        settle(&mut server, &mut [&mut rani, &mut dewi]);
        for (id, body) in [(one, "satu a"), (two, "dua b")] {
            rani.type_in(id, body);
            rani.save();
            assert!(rani.send());
            rani.reach(&mut server);
            rani.hear();
        }
        // The deliveries never come.
        rani.cut();
        server.epoch = wire::Epoch::from_bytes([2; 16]);
        rani.reconnect(&mut server);
        rani.save();
        if has_restart {
            rani.restart();
        }
        rani.type_in(two, "dua b penting");
        settle(&mut server, &mut [&mut rani, &mut dewi]);
        assert_eq!(dewi.body(two), "dua b penting");
        assert_eq!(rani.unsent_words(), []);
    }
}

#[test]
fn words_typed_right_before_deleting_return_with_the_document() {
    for is_sent in [false, true] {
        let (mut server, mut rani, mut dewi, id) = with_doc("Rak A");
        rani.act(|it| {
            it.write_doc(id, "Panduan", "Rak A penting");
            it.delete_doc(id);
        });
        if is_sent {
            settle(&mut server, &mut [&mut rani, &mut dewi]);
        }
        assert!(rani.act(|it| it.return_doc(id)));
        settle(&mut server, &mut [&mut rani, &mut dewi]);
        assert_eq!(dewi.body(id), "Rak A penting");
    }
}

#[test]
fn a_comment_keeps_the_words_of_a_line_that_went_before_it() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Dua\nTiga");
    dewi.type_in(id, "Dua");
    let said = dewi.act(|it| it.comment_doc_on_gone(id, "Tiga", "Soal tiga"));
    let said = said.expect("may write");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        let comment = client.doc(id).comment(said).expect("it");
        let passage = comment.passage.as_ref().expect("the words");
        assert_eq!((&*passage.text, passage.part), ("Tiga", None));
    }
}

#[test]
fn words_that_are_refused_are_kept_once() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Rak A");
    let said = rani.act(|it| it.comment_doc(id, None, "bagus"));
    let said = said.expect("may write");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    dewi.cut();
    dewi.type_in(id, "Rak A dan B");
    dewi.act(|it| it.answer_doc_comment(id, said, "setuju"));
    dewi.act(|it| it.comment_doc(id, None, "tambah C?"));
    dewi.type_in(id, "Rak A, B, dan C");
    assert_eq!(dewi.waiting().len(), 4);
    rani.act(|it| it.delete_doc(id));
    rani.settle(&mut server);
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(dewi.root.doc(id).is_none());
    let doc = wired(id);
    let comment = said.on_wire().expect("made for a server");
    let mut words = dewi.unsent_words();
    words.sort_by_key(|it| it.1);
    let wanted = [
        (UnsentPlace::Doc { doc }, "Panduan\nRak A, B, dan C"),
        (UnsentPlace::DocAnswer { comment }, "setuju"),
        (UnsentPlace::DocComment { doc }, "tambah C?"),
    ];
    assert_eq!(words, wanted);
}

#[test]
fn what_was_said_about_a_document_that_never_came_goes_with_it() {
    let (mut server, mut rani, mut dewi) = company();
    dewi.cut();
    let id = dewi.begin(DocHome::Channel(chat(MONEY)), "Gaji", "angka");
    dewi.act(|it| it.comment_doc(id, None, "benar?"));
    dewi.act(|it| it.share_doc(id, crate::Destination::Conversation(chat(GENERAL)), "lihat"));
    rani.act(|it| it.remove_person(chat(MONEY), MemberId(DEWI)));
    rani.settle(&mut server);
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(server.docs(), []);
    let words: Vec<_> = dewi.unsent_words().into_iter().map(|it| it.1).collect();
    assert!(words.contains(&"Gaji\nangka") && words.contains(&"benar?"));
    assert!(words.contains(&"lihat"));
}

#[test]
fn a_blank_document_goes_unless_somebody_wrote_in_it() {
    let (mut server, mut rani, mut dewi) = company();
    let [one, two] = ["", ""].map(|it| rani.begin(HOME, it, it));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    dewi.type_in(two, "ada isinya");
    dewi.settle(&mut server);
    rani.act(|it| it.delete_doc(one));
    rani.act(|it| it.delete_doc(two));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(rani.root.doc(one).is_none());
    assert_eq!(rani.body(two), "ada isinya");
}

#[test]
fn a_deleted_document_returns_with_its_comments() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Rak A\nRak B");
    let said = rani.act(|it| it.comment_doc(id, Some(1), "rusak"));
    let said = said.expect("may write");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    for is_sent in [false, true] {
        rani.act(|it| it.delete_doc(id));
        assert!(rani.root.doc(id).is_none());
        if is_sent {
            settle(&mut server, &mut [&mut rani, &mut dewi]);
        }
        assert!(rani.act(|it| it.return_doc(id)));
        settle(&mut server, &mut [&mut rani, &mut dewi]);
        for client in [&rani, &dewi] {
            let comment = client.doc(id).comment(said).expect("it");
            let passage = comment.passage.as_ref().expect("a line");
            assert_eq!((&*passage.text, passage.part), ("Rak B", Some(1)));
        }
    }
}

#[test]
fn a_comment_stays_with_its_line() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Rak A\nRak B");
    let said = dewi.act(|it| it.comment_doc(id, Some(1), "yang mana?"));
    let said = said.expect("may write");
    let line = |client: &Client| {
        let passage = client.doc(id).comment(said).expect("it").passage.clone();
        let passage = passage.expect("a line");
        (passage.text.to_string(), passage.part)
    };
    // Somebody adds a line above before the comment arrives.
    rani.type_in(id, "Awal\nRak A\nRak B");
    rani.settle(&mut server);
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        assert_eq!(line(client), ("Rak B".into(), Some(2)));
    }
    rani.type_in(id, "Awal\nRak A\nRak B besar");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(line(&dewi), ("Rak B besar".into(), Some(2)));
    rani.type_in(id, "Awal");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(line(&dewi), ("Rak B besar".into(), None));
    rani.type_in(id, "Rak B besar\nAwal");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(line(&dewi), ("Rak B besar".into(), Some(0)));

    assert!(dewi.act(|it| it.resolve_doc_comment(id, said, true)));
    assert!(dewi.act(|it| it.delete_doc_comment(id, said)));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(rani.doc(id).comment(said).is_none());
    assert!(dewi.act(|it| it.return_doc_comment(id, said)));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    let comment = rani.doc(id).comment(said).expect("it is back");
    assert_eq!(comment.resolved, Some(MemberId(DEWI)));
    assert!(rani.act(|it| it.answer_doc_comment(id, said, "sudah")));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.doc(id).open_comments().count(), 1);
}

// Versions

fn numbers(client: &Client, id: DocId) -> Vec<u64> {
    client.doc(id).versions().map(|it| it.id.0).collect()
}

#[test]
fn older_versions_come_in_parts_when_someone_looks() {
    let (mut server, mut rani, mut dewi, id) = with_doc("kata 0");
    for nth in 1..=60 {
        at(nth * 31);
        rani.type_in(id, &format!("kata {nth}"));
        rani.settle(&mut server);
    }
    dewi.settle(&mut server);
    assert_eq!(numbers(&dewi, id), [61]);
    assert!(dewi.root.past_versions(id).is_none());

    dewi.act(|it| it.look_at(vec![OnScreen::DocHistory(id)]));
    let loading = dewi.root.past_versions(id);
    assert!(loading.is_none_or(|it| it.is_loading && it.items.is_empty()));
    dewi.settle(&mut server);
    assert_eq!(numbers(&dewi, id).len(), 50);
    assert!(!dewi.root.past_versions(id).expect("a part").is_whole);
    assert!(dewi.act(|it| it.load_more_versions(id)));
    assert!(dewi.root.past_versions(id).expect("a part").is_loading);
    assert!(!dewi.act(|it| it.load_more_versions(id)), "it asked");
    dewi.settle(&mut server);
    assert_eq!(numbers(&dewi, id), (1..=61).rev().collect::<Vec<_>>());
    assert!(dewi.root.past_versions(id).expect("all").is_whole);
    assert!(!dewi.act(|it| it.load_more_versions(id)));

    // What somebody writes meanwhile shows up, with the one of before.
    at(62 * 31);
    rani.type_in(id, "kata akhir");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(numbers(&dewi, id), (1..=62).rev().collect::<Vec<_>>());
    let before = dewi.doc(id).versions().nth(1).expect("one");
    assert_eq!(&*before.body, "kata 60");

    // Nothing of it is in a file, and it goes when nobody looks.
    dewi.save();
    dewi.restart();
    assert_eq!(numbers(&dewi, id), [62]);
    dewi.act(|it| it.look_at(vec![OnScreen::DocHistory(id)]));
    dewi.settle(&mut server);
    assert_eq!(numbers(&dewi, id).len(), 50);
    dewi.act(|it| it.look_at(Vec::new()));
    assert_eq!(numbers(&dewi, id), [62]);
    assert!(dewi.root.past_versions(id).is_none());
}

#[test]
fn the_last_version_is_whole_after_a_change_without_a_connection() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Satu");
    dewi.act(|it| it.look_at(vec![OnScreen::DocHistory(id)]));
    dewi.settle(&mut server);
    // The same sitting, so the number stays.
    rani.type_in(id, "Satu\nlanjutan");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.cut();
    dewi.type_in(id, "Satu\nlanjutan saya");
    let before = dewi.doc(id).versions().nth(1).expect("one");
    assert_eq!((before.id.0, &*before.body), (1, "Satu\nlanjutan"));
}

#[test]
fn a_version_comes_back_and_goes_again() {
    let (mut server, mut rani, mut dewi, id) = with_doc("asli\nakhir");
    at(5);
    dewi.type_in(id, "asli diganti\nakhir");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    rani.act(|it| it.look_at(vec![OnScreen::DocHistory(id)]));
    rani.settle(&mut server);
    assert_eq!(numbers(&rani, id), [2, 1]);

    at(10);
    let first = rani.doc(id).versions().last().expect("one").id;
    let made = rani.act(|it| it.restore_version(id, first)).expect("older");
    let waiting = rani.waiting();
    let [Command::WriteDoc { restores, .. }] = &waiting[..] else {
        panic!("one command: {waiting:?}");
    };
    assert_eq!(*restores, Some(1));
    assert!(rani.doc(id).now().restored.is_some());
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.body(id), "asli\nakhir");
    assert_eq!(
        dewi.doc(id).now().restored,
        Some(rani.doc(id).versions().last().expect("one").at)
    );
    assert_eq!(numbers(&rani, id), [3, 2, 1]);

    // What came after it stays.
    dewi.type_in(id, "asli\nakhir\nbaris baru");
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(rani.act(|it| it.undo_restore(id, made)));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.body(id), "asli diganti\nakhir\nbaris baru");
    assert_eq!(numbers(&rani, id), [5, 4, 3, 2, 1]);
    assert!(!rani.act(|it| it.undo_restore(id, made)), "only once");
}

// Tasks from lines

#[test]
fn a_guessed_key_becomes_the_real_one() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Beli rak\nCat rak");
    let other = dewi.act(|it| it.create_task(&draft("Lain", STORE)));
    dewi.settle(&mut server);
    let task = rani.act(|it| {
        let task = it.create_task(&draft("Beli rak", STORE)).expect("made");
        assert!(it.note_task_in_doc(id, 0, task));
        task
    });
    assert_eq!(rani.body(id), "Beli rak (GD-1)\nCat rak");
    // She goes on typing before anything is sent.
    let more = "Beli rak (GD-1)\nCat rak putih";
    rani.type_in(id, more);
    rani.settle(&mut server);
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        assert_eq!(client.body(id), "Beli rak (GD-2)\nCat rak putih");
    }
    assert!(other.is_some());
    assert!(rani.act(|it| it.forget_task_in_doc(id, task)));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.body(id), "Beli rak\nCat rak putih");
}

#[test]
fn a_key_is_real_in_what_still_waits() {
    let (mut server, mut rani, mut dewi, id) = with_doc("Beli rak");
    dewi.act(|it| it.create_task(&draft("Lain", STORE)));
    dewi.settle(&mut server);
    let task = rani.act(|it| it.create_task(&draft("Beli rak", STORE)));
    let task = task.expect("made");
    rani.act(|it| it.note_task_in_doc(id, 0, task));
    rani.save();
    assert!(rani.send(), "the task alone");
    rani.reach(&mut server);
    rani.hear();
    rani.stream(&server);
    rani.receive();
    assert_eq!(rani.replica.queue[0].progress, Progress::Waiting);
    assert_eq!(rani.body(id), "Beli rak (GD-2)");
    rani.act(|it| it.forget_task_in_doc(id, task));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(server.docs(), [("Panduan", "Beli rak")]);
}

#[test]
fn many_guessed_keys_all_become_the_real_ones() {
    let lines = |keys: Option<usize>| {
        let line = |ix: usize| match keys {
            Some(first) => format!("baris{ix} (GD-{})", first + ix),
            None => format!("baris{ix}"),
        };
        (0..25).map(line).collect::<Vec<_>>().join("\n")
    };
    let (mut server, mut rani, mut dewi, id) = with_doc(&lines(None));
    rani.cut();
    for ix in 0..25 {
        rani.act(|it| {
            let task = it.create_task(&draft(&format!("baris{ix}"), STORE));
            assert!(it.note_task_in_doc(id, ix, task.expect("made")));
        });
    }
    dewi.act(|it| it.create_task(&draft("Lain", STORE)));
    dewi.settle(&mut server);
    assert_eq!(rani.body(id), lines(Some(1)));
    rani.save();
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.body(id), lines(Some(2)));
}

#[test]
fn a_text_can_be_as_long_as_the_limit() {
    let (mut server, mut rani, mut dewi) = company();
    let line = "Hitung isi rak. ".repeat(50);
    let body = vec![line.trim_end(); 124].join("\n");
    assert!(body.chars().count() <= wire::limits::DOC);
    let id = rani.begin(HOME, "Panjang", &body);
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    dewi.type_in(id, &format!("{body}\nakhir"));
    rani.type_in(id, &format!("awal\n{body}"));
    settle(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.body(id), format!("awal\n{body}\nakhir"));
    assert_eq!(page::parts(rani.body(id)).len(), 126);
}

/// What an older version wrote has none of this.
#[test]
fn a_file_without_documents_opens() {
    let (mut server, mut rani, _) = company();
    rani.settle(&mut server);
    let has_docs = |data: &Workspace| !data.docs.is_empty();
    assert!(!has_docs(&rani.root));
    rani.save();
    let bytes = rani.disk.0.as_mut().expect("a file");
    let text = String::from_utf8(bytes.clone()).expect("text");
    let current = format!("\"records\":{}", wire::RECORDS);
    assert!(text.contains(&current), "{}", &text[..200]);
    *bytes = text.replacen(&current, "\"records\":7", 1).into_bytes();
    rani.restart();
    assert!(rani.replica.has_content());
    rani.settle(&mut server);
}
