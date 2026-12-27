//! What two devices kept for themselves until the server of step 5 came, and
//! the files that the application of step 4 left behind.

use super::*;
use crate::views::ViewSetup;

/// Two devices on a server of step 4.
fn old_company() -> (Server, [Client; 3]) {
    at(0);
    let mut server = Server::with_talk();
    let mut all =
        [(RANI, 0), (RANI, 1), (DEWI, 0)].map(|(me, device)| Client::device(me, device, &server));
    all[0].settle(&mut server);
    all[0].act(|it| it.join_channel(chat(LUNCH)));
    for _ in 0..2 {
        for it in &mut all {
            it.settle(&mut server);
        }
    }
    (server, all)
}

/// The server gets a new version, which ends all connections.
fn learn(server: &mut Server, clients: &mut [Client]) {
    server.learn_own();
    clients.iter_mut().for_each(Client::cut);
}

fn set_up(client: &mut Client, sections: [&str; 2], starred: u64) {
    client.act(|it| {
        for name in sections {
            it.create_section(name).expect("a free name");
        }
        let id = it.sections()[1].id;
        it.move_to_section(chat(MONEY), Some(id));
        it.set_starred(chat(starred), true);
        it.set_folded(Shelf::Section(id), true);
        let setup = ViewSetup::first(Scope::Mine);
        it.save_view(Scope::Mine, sections[1], &setup)
            .expect("a free name");
        it.set_draft(TALK, sections[1]);
    });
    assert_eq!(client.replica.waiting(), 0);
}

#[test]
fn two_devices_hand_over_what_they_kept_and_lose_nothing() {
    let (mut server, mut all) = old_company();
    set_up(&mut all[0], ["Klien", "Tim"], GENERAL);
    at(1);
    set_up(&mut all[1], ["Vendor", "klien"], LUNCH);
    for client in &mut all {
        client.save();
        client.cut();
    }
    // Both wait for something while the server gets its new version.
    all[0].say(GENERAL, "belum terkirim");
    learn(&mut server, &mut all);
    meet(&mut server, &mut all);
    for client in &all[..2] {
        let names: Vec<_> = client.root.sections().iter().map(|it| &*it.name).collect();
        assert_eq!(names, ["Klien", "Tim", "Vendor"]);
        let stars = client.root.conversations.iter();
        let stars = stars.filter(|it| it.mine.is_starred).map(|it| it.id.0);
        assert_eq!(stars.collect::<Vec<_>>(), [GENERAL, LUNCH]);
        // The first device was first.
        let money = client.root.conversation(chat(MONEY)).expect("in sight");
        let tim = client.root.sections()[1].id;
        assert_eq!(client.root.shelf(money), Shelf::Section(tim));
        assert_eq!(client.root.views(Scope::Mine).count(), 2);
        assert_eq!(client.words(TALK), "klien");
        assert_eq!(client.others(TALK), ["Tim"]);
    }
    let klien = all[1].root.sections()[0].id;
    assert!(all[1].root.is_folded(Shelf::Section(klien)));
    assert_eq!(server.texts(GENERAL), ["belum terkirim"]);
    assert_eq!(all[2].root.sections(), []);
    assert_eq!(server.drafts(DEWI).len(), 0);

    // Once is enough: what goes later is gone.
    all[0].act(|it| it.delete_section(klien));
    meet(&mut server, &mut all);
    all[1].save();
    all[1].restart();
    meet(&mut server, &mut all);
    assert_eq!(all[1].root.sections().len(), 2);
}

#[test]
fn an_application_that_dies_while_it_hands_over_goes_on() {
    for saves in 0..3 {
        let (mut server, mut all) = old_company();
        set_up(&mut all[0], ["Klien", "Tim"], GENERAL);
        all[0].save();
        all[0].cut();
        learn(&mut server, &mut all);
        all[0].connect(&server);
        all[0].notice();
        for _ in 0..saves {
            all[0].save_copy();
            all[0].send();
            all[0].reach(&mut server);
        }
        all[0].restart();
        meet(&mut server, &mut all);
        assert_eq!(all[1].root.sections().len(), 2, "after {saves}");
        assert_eq!(all[1].root.views(Scope::Mine).count(), 1);
        assert_eq!(all[1].words(TALK), "Tim");
        assert_eq!(all[1].others(TALK), Vec::<String>::new());
    }
}

/// The file as the application of step 4 wrote it.
fn as_before(bytes: &[u8], records: u32) -> Vec<u8> {
    let mut file: serde_json::Value = serde_json::from_slice(bytes).expect("a file");
    let file = file.as_object_mut().expect("an object");
    file.insert("records".into(), records.into());
    for new in ["section_aliases", "taken_over", "draft_versions"] {
        assert!(file.remove(new).is_some(), "{new}");
    }
    serde_json::to_vec(file).expect("a file")
}

#[test]
fn a_copy_of_step_4_is_shown_and_worked_with_until_a_snapshot_came() {
    let (mut server, mut all) = old_company();
    let rani = &mut all[0];
    rani.say(GENERAL, "lama");
    let task = rani.plan("Hitung stok");
    rani.settle(&mut server);
    rani.cut();
    rani.say(GENERAL, "belum terkirim");
    set_up_words(rani);
    rani.save();
    let file = as_before(rani.disk.0.as_ref().expect("saved"), 3);
    rani.disk.0 = Some(file);
    rani.restart();
    assert!(rani.replica.needs_snapshot());
    assert!(rani.replica.has_content());
    assert_eq!(rani.texts(GENERAL), ["lama", "belum terkirim"]);
    assert_eq!(rani.words(TALK), "sedang ditulis");
    // Offline it goes on, and is still an old one after the next start.
    rani.say(GENERAL, "juga offline");
    rani.act(|it| it.rename_task(task, "Hitung stok akhir"));
    rani.save();
    rani.restart();
    assert!(rani.replica.needs_snapshot());
    assert_eq!(rani.replica.start(), None);
    learn(&mut server, &mut all);
    let rani = &mut all[0];
    rani.reconnect(&mut server);
    assert!(!rani.replica.needs_snapshot());
    meet(&mut server, &mut all);
    let texts = ["lama", "belum terkirim", "juga offline"];
    assert_eq!(server.texts(GENERAL), texts);
    assert_eq!(server.titles(), ["Hitung stok akhir"]);
    assert_eq!(all[1].words(TALK), "sedang ditulis");
    assert_eq!(all[0].refused, []);
}

fn set_up_words(client: &mut Client) {
    client.act(|it| it.set_draft(TALK, "sedang ditulis"));
}

#[test]
fn a_copy_of_any_other_version_keeps_only_what_was_not_sent() {
    for records in [2, inupm_protocol::RECORDS + 1] {
        let (mut server, mut all) = old_company();
        let rani = &mut all[0];
        rani.cut();
        rani.say(GENERAL, "belum terkirim");
        rani.save();
        let file = as_before(rani.disk.0.as_ref().expect("saved"), records);
        rani.disk.0 = Some(file);
        rani.restart();
        assert!(!rani.replica.has_content());
        rani.reconnect(&mut server);
        meet(&mut server, &mut all);
        assert_eq!(server.texts(GENERAL), ["belum terkirim"]);
    }
}

#[test]
fn what_arrived_without_an_answer_counts_once_after_a_snapshot() {
    let (mut server, mut all) = company();
    let task = all[0].plan("Hitung stok");
    meet(&mut server, &mut all);
    let rani = &mut all[0];
    rani.act(|it| assert!(it.comment(task, "sudah")));
    rani.save();
    rani.send();
    rani.reach(&mut server);
    // The answer is lost, and the server has another history by now.
    rani.restart();
    server.epoch = inupm_protocol::Epoch::from_bytes([9; 16]);
    rani.reconnect(&mut server);
    let shown = rani.root.task(task).expect("it is there");
    assert_eq!(shown.comment_count(), 1);
    assert!(rani.replica.in_doubt().is_none());
    rani.act(|it| assert!(it.comment(task, "lagi")));
    meet(&mut server, &mut all);
    let shown = all[2].root.task(task).expect("it is there");
    assert_eq!(shown.comment_count(), 2);
}

#[test]
fn nobody_hears_what_somebody_else_sets_up() {
    let (mut server, [mut rani, _, dewi]) = company();
    let from = server.seq();
    set_up_all(&mut rani);
    rani.settle(&mut server);
    assert!(server.seq() > from);
    let news = server.deliver(dewi.me, from);
    assert!(news.records.is_empty(), "{:?}", news.records);
    assert_eq!(news.removed, []);
    assert_eq!(news.gained, []);
    assert_eq!(news.lost, []);
}

fn set_up_all(client: &mut Client) {
    client.act(|it| {
        let id = it.create_section("Klien").expect("a free name");
        it.move_to_section(chat(GENERAL), Some(id));
        it.set_starred(chat(MONEY), true);
        let setup = ViewSetup::first(Scope::Mine);
        it.save_view(Scope::Mine, "Pagi", &setup).expect("free");
        it.schedule(SendPlace::chat(chat(GENERAL)), "nanti", later(it, 9))
            .expect("it can wait");
        it.set_draft(TALK, "rahasia");
        it.leave_draft(TALK);
    });
}
