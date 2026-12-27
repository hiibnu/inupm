//! Section 61: every line of its tables that an application takes part in.

use super::*;

#[test]
fn words_go_when_somebody_rests_or_turns_away() {
    let (mut server, [mut rani, mut phone, _]) = company();
    rani.write(TALK, "satu");
    assert_eq!(rani.replica.waiting(), 0);
    let now = crate::clock::real_time();
    let left = rani.act(|it| it.rest_drafts(now)).expect("one waits");
    assert_eq!(left.as_secs(), 3);
    let after = |ms| wire_time(now, ms);
    assert!(rani.act(|it| it.rest_drafts(after(2_999))).is_some());
    assert_eq!(rani.replica.waiting(), 0);
    assert_eq!(rani.act(|it| it.rest_drafts(after(3_000))), None);
    assert_eq!(rani.replica.waiting(), 1);

    rani.leave(TALK, "satu dua");
    // Still one, because the first one did not leave yet.
    assert_eq!(rani.replica.waiting(), 1);
    rani.settle(&mut server);
    phone.settle(&mut server);
    assert_eq!(phone.words(TALK), "satu dua");
    assert_eq!(server.drafts(RANI).len(), 1);
    assert_eq!(server.drafts(DEWI).len(), 0);
}

fn wire_time(from: inupm_protocol::Timestamp, ms: i64) -> inupm_protocol::Timestamp {
    inupm_protocol::Timestamp::from_unix_millis(from.unix_millis() + ms)
}

#[test]
fn both_words_survive_when_two_devices_write_at_once() {
    let (mut server, mut all) = company();
    let [rani, phone, _] = &mut all;
    rani.leave(TALK, "dari laptop");
    at(1);
    phone.leave(TALK, "dari ponsel");
    rani.settle(&mut server);
    phone.settle(&mut server);
    rani.settle(&mut server);
    for device in [&*rani, &*phone] {
        assert_eq!(device.words(TALK), "dari ponsel");
        assert_eq!(device.others(TALK), ["dari laptop"]);
    }
    // Going on makes no further copy.
    rani.leave(TALK, "dari ponsel, lalu laptop");
    rani.settle(&mut server);
    phone.settle(&mut server);
    assert_eq!(phone.others(TALK), ["dari laptop"]);
    let version = phone.root.other_words(TALK).next().expect("one").version;
    assert!(phone.act(|it| it.insert_other_words(TALK, version)));
    meet(&mut server, &mut all);
    assert_eq!(all[0].words(TALK), "dari ponsel, lalu laptop\ndari laptop");
    assert_eq!(all[0].others(TALK), Vec::<String>::new());
}

#[test]
fn whoever_lost_goes_on_with_their_own_words() {
    let (mut server, mut all) = company();
    let [rani, phone, _] = &mut all;
    at(5);
    rani.leave(TALK, "menang");
    rani.settle(&mut server);
    // Its clock is behind.
    at(2);
    phone.leave(TALK, "kalah");
    phone.save();
    phone.connect(&server);
    phone.send();
    phone.reach(&mut server);
    // It writes on before it hears that it lost.
    phone.write(TALK, "kalah juga");
    phone.hear();
    phone.stream(&server);
    while phone.receive() {}
    assert_eq!(phone.words(TALK), "kalah juga");
    phone.act(|it| it.leave_draft(TALK));
    phone.settle(&mut server);
    meet(&mut server, &mut all);
    assert_eq!(all[1].words(TALK), "menang");
    assert_eq!(all[1].others(TALK), ["kalah juga"]);
}

#[test]
fn a_delivery_never_touches_words_that_were_not_sent() {
    let (mut server, [mut rani, mut phone, _]) = company();
    phone.write(TALK, "belum selesai");
    rani.leave(TALK, "lain");
    rani.settle(&mut server);
    phone.settle(&mut server);
    assert_eq!(phone.words(TALK), "belum selesai");
    phone.act(|it| it.leave_draft(TALK));
    phone.settle(&mut server);
    let kept = server.drafts(RANI)[0].clone();
    assert_eq!(kept.others.len(), 1);
    // One without words of its own shows what came.
    rani.settle(&mut server);
    assert_eq!(rani.words(TALK), kept.text);
}

#[test]
fn sending_clears_the_draft_everywhere_and_keeps_newer_words() {
    let (mut server, mut all) = company();
    let [rani, phone, _] = &mut all;
    rani.leave(TALK, "halo");
    rani.settle(&mut server);
    phone.settle(&mut server);
    assert_eq!(phone.words(TALK), "halo");
    let send = |it: &mut Workspace| {
        it.take_draft(TALK);
        it.post(chat(GENERAL), "halo").expect("sent");
    };
    rani.act(send);
    // One batch, so nobody ever sees both or none of them.
    let last = rani.replica.queue.last().expect("one");
    assert!(matches!(
        last.batch.commands[..],
        [Command::SendMessage(_), Command::SetDraft { .. }]
    ));
    rani.settle(&mut server);
    // Meanwhile the phone went on, and has not heard of it.
    phone.leave(TALK, "halo semua");
    meet(&mut server, &mut all);
    assert_eq!(server.texts(GENERAL), ["halo"]);
    assert_eq!(all[0].words(TALK), "halo semua");
    assert_eq!(all[0].others(TALK), Vec::<String>::new());
}

#[test]
fn a_lost_answer_and_a_killed_application_change_nothing() {
    let (mut server, mut all) = company();
    let rani = &mut all[0];
    rani.leave(TALK, "satu");
    rani.save();
    rani.connect(&server);
    rani.send();
    rani.reach(&mut server);
    // The answer never comes.
    rani.restart();
    assert_eq!(rani.words(TALK), "satu");
    rani.write(TALK, "satu dua");
    rani.save();
    rani.restart();
    assert_eq!(rani.words(TALK), "satu dua");
    rani.act(Workspace::leave_drafts);
    meet(&mut server, &mut all);
    assert_eq!(all[1].words(TALK), "satu dua");
    assert_eq!(all[1].others(TALK), Vec::<String>::new());
}

#[test]
fn the_queue_wins_over_an_older_file_of_the_screen() {
    let (mut server, mut all) = company();
    let rani = &mut all[0];
    rani.write(TALK, "lama");
    rani.save();
    at(1);
    rani.leave(TALK, "baru");
    rani.save_copy();
    rani.restart();
    assert_eq!(rani.words(TALK), "baru");
    meet(&mut server, &mut all);
    assert_eq!(all[1].words(TALK), "baru");
}

#[test]
fn a_refused_message_gives_its_words_back_to_the_draft() {
    let (mut server, mut all) = company();
    let [rani, _, dewi] = &mut all;
    let money = DraftPlace::Chat(chat(MONEY));
    dewi.leave(money, "gaji");
    dewi.settle(&mut server);
    rani.act(|it| it.remove_person(chat(MONEY), crate::MemberId(DEWI)));
    rani.settle(&mut server);
    dewi.act(|it| {
        it.take_draft(money);
        it.post(chat(MONEY), "gaji").expect("it does not know yet");
    });
    dewi.settle(&mut server);
    assert_eq!(dewi.reasons(), [RefusalReason::Unavailable]);
    assert_eq!(dewi.replica.unsent()[0].text, "gaji");
    // The draft stays for the day on which she is back.
    assert_eq!(server.drafts(DEWI)[0].text, "gaji");
}

#[test]
fn a_refused_draft_stays_here_and_is_marked() {
    let (mut server, mut all) = company();
    let [rani, _, dewi] = &mut all;
    let money = DraftPlace::Chat(chat(MONEY));
    rani.act(|it| it.remove_person(chat(MONEY), crate::MemberId(DEWI)));
    rani.settle(&mut server);
    dewi.leave(money, "rahasia");
    dewi.settle(&mut server);
    assert_eq!(dewi.reasons(), [RefusalReason::Unavailable]);
    assert!(!dewi.refused[0].is_worth_telling());
    assert_eq!(dewi.replica.unsent(), []);
    assert_eq!(dewi.words(money), "rahasia");
    assert!(dewi.root.is_draft_refused(money));
    dewi.save();
    dewi.restart();
    assert_eq!(dewi.words(money), "rahasia");
    rani.act(|it| it.add_people(chat(MONEY), &[crate::MemberId(DEWI)]));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.leave(money, "rahasia lagi");
    meet(&mut server, &mut all);
    assert!(!all[2].root.is_draft_refused(money));
    assert_eq!(server.drafts(DEWI)[0].text, "rahasia lagi");
}

#[test]
fn words_wait_for_the_task_and_the_message_that_they_belong_to() {
    let (mut server, mut all) = company();
    let rani = &mut all[0];
    let task = rani.plan("Hitung stok");
    let place = DraftPlace::Task(task);
    rani.leave(place, "nanti");
    rani.say(GENERAL, "Topik");
    let root = rani.find(GENERAL, "Topik");
    let thread = DraftPlace::Thread(chat(GENERAL), root);
    rani.leave(thread, "balas");
    meet(&mut server, &mut all);
    assert_eq!(all[1].words(place), "nanti");
    assert_eq!(all[1].words(thread), "balas");
    assert!(all.iter().all(|it| it.refused.is_empty()));
}

#[test]
fn words_that_the_server_has_are_not_on_this_device_alone() {
    let (mut server, mut all) = company();
    let [rani, _, dewi] = &mut all;
    let money = DraftPlace::Chat(chat(MONEY));
    dewi.leave(money, "gaji");
    dewi.settle(&mut server);
    rani.act(|it| it.remove_person(chat(MONEY), crate::MemberId(DEWI)));
    rani.settle(&mut server);
    dewi.leave(money, "gaji besar");
    dewi.settle(&mut server);
    assert_eq!(dewi.reasons(), [RefusalReason::Unavailable]);
    rani.act(|it| it.add_people(chat(MONEY), &[crate::MemberId(DEWI)]));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert!(dewi.root.is_draft_refused(money));
    let mut phone = Client::device(DEWI, 1, &server);
    phone.leave(money, "gaji besar");
    phone.settle(&mut server);
    all[2].settle(&mut server);
    assert!(!all[2].root.is_draft_refused(money));
    phone.leave(money, "gaji kecil");
    phone.settle(&mut server);
    all[2].settle(&mut server);
    assert_eq!(all[2].words(money), "gaji kecil");
}
