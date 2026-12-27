//! Section 56: messages that wait.

use std::path::Path;

use super::*;
use crate::{FileSource, NewFile, SendProblem, sync::UnsentPlace};

fn general() -> SendPlace {
    SendPlace::chat(chat(GENERAL))
}

fn plan(client: &mut Client, text: &str) -> crate::ScheduledId {
    let id = client.act(|it| it.schedule(general(), text, later(it, 10)));
    id.expect("it can wait")
}

/// One that everybody knows.
fn planned(server: &mut Server, all: &mut [Client], text: &str) -> crate::ScheduledId {
    let id = plan(&mut all[0], text);
    meet(server, all);
    id
}

#[test]
fn it_goes_out_once_while_every_device_is_off() {
    let (mut server, mut all) = company();
    let rani = &mut all[0];
    rani.leave(TALK, "nanti");
    let id = rani.act(|it| it.schedule_draft(general(), later(it, 10)));
    let id = id.expect("it can wait");
    let last = rani.replica.queue.last().expect("one");
    assert!(matches!(last.batch.commands[0], Command::Schedule(_)));
    meet(&mut server, &mut all);
    assert_eq!(all[1].root.scheduled(id).map(|it| &*it.text), Some("nanti"));
    assert_eq!(all[2].root.all_scheduled().len(), 0);
    assert_eq!(server.drafts(RANI).len(), 0);

    all.iter_mut().for_each(Client::cut);
    server.work_off();
    assert_eq!(server.texts(GENERAL), Vec::<String>::new());
    at(11);
    server.work_off();
    server.work_off();
    // A device that does not know yet sends it as well.
    all[1].act(|it| it.send_scheduled(id)).expect("it waits");
    meet(&mut server, &mut all);
    assert_eq!(server.texts(GENERAL), ["nanti"]);
    for client in &all {
        assert_eq!(client.texts(GENERAL), ["nanti"]);
        assert_eq!(client.root.all_scheduled().len(), 0);
        assert_eq!(client.refused, []);
    }
}

#[test]
fn sending_now_shows_it_at_once_with_its_files() {
    let (mut server, mut all) = company();
    let rani = &mut all[0];
    let file = NewFile {
        name: "stok.pdf".into(),
        size: 12,
        source: FileSource::Path(Path::new("/rumah/stok.pdf").into()),
    };
    rani.act(|it| it.attach(TALK, vec![file]));
    rani.write(TALK, "daftar");
    let id = rani.act(|it| it.schedule_draft(general(), later(it, 10)));
    let id = id.expect("it can wait");
    meet(&mut server, &mut all);
    let phone = &mut all[1];
    let path = phone.act(|it| it.send_scheduled(id)).expect("it waits");
    let shown = phone.root.message_at(path).expect("at once");
    assert_eq!((&*shown.body, shown.files.len()), ("daftar", 1));
    assert_eq!(phone.root.all_scheduled().len(), 0);
    meet(&mut server, &mut all);
    let shown = all[2].root.message_at(path).expect("everywhere");
    assert_eq!((&*shown.body, shown.files.len()), ("daftar", 1));
}

/// The ID of the message is used up, so the words wait as another one.
#[test]
fn sending_now_can_be_taken_back() {
    let (mut server, mut all) = company();
    let id = planned(&mut server, &mut all, "tunggu dulu");
    let rani = &mut all[0];
    let known = rani.root.scheduled(id).expect("it waits").clone();
    let path = rani.act(|it| it.send_scheduled(id)).expect("it waits");
    meet(&mut server, &mut all);
    assert!(all[0].act(|it| it.unsend(path, known)));
    meet(&mut server, &mut all);
    assert_eq!(server.texts(GENERAL), Vec::<String>::new());
    for client in &all[..2] {
        let waiting = client.root.all_scheduled();
        assert_eq!(waiting.len(), 1);
        assert_eq!(&*waiting[0].text, "tunggu dulu");
        assert_ne!(waiting[0].id, id);
        assert_eq!(client.refused, []);
    }
}

#[test]
fn other_words_for_one_that_was_sent_come_back_to_the_draft() {
    let (mut server, mut all) = company();
    let id = planned(&mut server, &mut all, "lama");
    at(11);
    server.work_off();
    let rani = &mut all[0];
    rani.act(|it| it.edit_scheduled(id, "baru")).expect("known");
    rani.settle(&mut server);
    assert_eq!(rani.reasons(), [RefusalReason::Unavailable]);
    let words = &rani.replica.unsent()[0];
    let conversation = super::super::server::conversation(GENERAL);
    assert_eq!(words.text, "baru");
    assert_eq!(words.place, UnsentPlace::Message { conversation });
    let (replica, root) = (&mut rani.replica, &mut rani.root);
    let words = replica.unsent()[0].clone();
    assert!(replica.go_on_with(root, &words));
    assert_eq!(rani.words(TALK), "baru");
    rani.notice();
    meet(&mut server, &mut all);
    assert_eq!(all[1].words(TALK), "baru");
    assert_eq!(server.texts(GENERAL), ["lama"]);
}

#[test]
fn the_new_words_go_out_if_they_were_first() {
    let (mut server, mut all) = company();
    let id = planned(&mut server, &mut all, "lama");
    all[0].act(|it| it.edit_scheduled(id, "baru"));
    all[0].settle(&mut server);
    at(11);
    server.work_off();
    meet(&mut server, &mut all);
    assert_eq!(all[2].texts(GENERAL), ["baru"]);
}

#[test]
fn one_that_was_deleted_too_late_is_there_and_that_is_told() {
    let (mut server, mut all) = company();
    let id = planned(&mut server, &mut all, "halo");
    at(11);
    server.work_off();
    let rani = &mut all[0];
    rani.act(|it| it.cancel_scheduled(id)).expect("known");
    rani.settle(&mut server);
    assert_eq!(rani.reasons(), [RefusalReason::Unavailable]);
    assert!(rani.refused[0].is_worth_telling());
    assert_eq!(rani.texts(GENERAL), ["halo"]);
    // First deleted, then due: nothing.
    let id = planned(&mut server, &mut all, "tidak jadi");
    let gone = all[0].act(|it| it.cancel_scheduled(id)).expect("known");
    all[0].settle(&mut server);
    at(30);
    server.work_off();
    assert_eq!(server.texts(GENERAL), ["halo"]);
    // Back after its time, it goes out at once.
    assert!(all[0].act(|it| it.restore_scheduled(gone)));
    all[0].settle(&mut server);
    server.work_off();
    meet(&mut server, &mut all);
    assert_eq!(all[2].texts(GENERAL), ["halo", "tidak jadi"]);
}

#[test]
fn the_later_of_two_times_counts() {
    let (mut server, mut all) = company();
    let id = planned(&mut server, &mut all, "halo");
    let (one, two) = (later(&all[0].root, 60), later(&all[0].root, 120));
    all[0].act(|it| it.move_scheduled(id, one)).expect("moved");
    all[1].act(|it| it.move_scheduled(id, two)).expect("moved");
    meet(&mut server, &mut all);
    assert_eq!(all[0].root.scheduled(id).expect("it").at, two);
}

#[test]
fn a_lost_answer_schedules_nothing_twice() {
    let (mut server, mut all) = company();
    let rani = &mut all[0];
    plan(rani, "halo");
    rani.save();
    rani.connect(&server);
    rani.send();
    rani.reach(&mut server);
    rani.restart();
    meet(&mut server, &mut all);
    assert_eq!(all[1].root.all_scheduled().len(), 1);
    assert_eq!(all[0].refused, []);
}

#[test]
fn one_that_cannot_go_out_waits_and_is_told_once() {
    let (mut server, mut all) = company();
    let place = SendPlace::chat(chat(MONEY));
    let dewi = &mut all[2];
    let id = dewi.act(|it| it.schedule(place, "gaji", later(it, 10)));
    let id = id.expect("it can wait");
    dewi.settle(&mut server);
    let dewi_id = crate::MemberId(DEWI);
    all[0].act(|it| it.remove_person(chat(MONEY), dewi_id));
    all[0].settle(&mut server);
    at(11);
    server.work_off();
    let dewi = &mut all[2];
    dewi.settle(&mut server);
    let told = dewi.act(Workspace::take_unsendable);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].problem, Some(SendProblem::Gone));
    assert_eq!(&*told[0].text, "gaji");
    dewi.save();
    dewi.restart();
    assert_eq!(dewi.act(Workspace::take_unsendable), []);
    // Back in the channel, nothing goes out by itself.
    all[0].act(|it| it.add_people(chat(MONEY), &[dewi_id]));
    all[0].settle(&mut server);
    server.work_off();
    meet(&mut server, &mut all);
    assert_eq!(server.texts(MONEY), Vec::<String>::new());
    let at = later(&all[2].root, 5);
    all[2].act(|it| it.move_scheduled(id, at)).expect("again");
    all[2].settle(&mut server);
    super::at(20);
    server.work_off();
    meet(&mut server, &mut all);
    assert_eq!(all[0].texts(MONEY), ["gaji"]);
}

#[test]
fn a_reply_waits_with_its_thread() {
    let (mut server, mut all) = company();
    all[0].say(GENERAL, "Topik");
    let root = all[0].find(GENERAL, "Topik");
    let place = SendPlace::thread(chat(GENERAL), root);
    let id = all[0].act(|it| it.schedule(place, "balas", later(it, 10)));
    let id = id.expect("it can wait");
    meet(&mut server, &mut all);
    let waiting = all[1].root.scheduled(id).expect("on the phone too");
    assert_eq!(waiting.place, place);
    all[0].act(|it| it.delete_message(crate::MessagePath::in_chat(chat(GENERAL), root)));
    all[0].settle(&mut server);
    at(11);
    server.work_off();
    all[1].settle(&mut server);
    let told = all[1].act(Workspace::take_unsendable);
    assert_eq!(told[0].problem, Some(SendProblem::Gone));
}
