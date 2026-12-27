//! Words whose place is not here, or not any more, are still found.

use inupm_protocol::{Position, Record, Scope};

use super::*;
use crate::{FileSource, MessagePath, NewFile, SendProblem};

/// A device that starts with the last message of each conversation alone.
fn with_little(me: u64, device: u128, server: &Server) -> Client {
    let mut client = Client::device(me, device, server);
    let mut all = server.snapshot(me);
    for content in &mut all.scopes {
        if !matches!(content.scope, Scope::Conversation { .. }) {
            continue;
        }
        let place = |it: &Record| match it {
            Record::Message(it) => Some(it.position),
            _ => None,
        };
        let last = content.records.iter().filter_map(place).max();
        content.from = Some(last.unwrap_or(Position(1)));
        content
            .records
            .retain(|it| place(it).is_none() || place(it) == last);
    }
    let step = client.replica.load(&mut client.root, all);
    client.done(step.expect("a sound snapshot"));
    client
}

#[test]
fn a_reply_waits_and_a_draft_stands_below_a_message_that_was_not_loaded() {
    at(0);
    let mut server = Server::with_inbox();
    let mut rani = Client::device(RANI, 0, &server);
    rani.settle(&mut server);
    rani.say(GENERAL, "Topik lama");
    let root = rani.find(GENERAL, "Topik lama");
    rani.say(GENERAL, "Topik lain");
    let other = rani.find(GENERAL, "Topik lain");
    rani.say(GENERAL, "Yang terakhir");
    let place = SendPlace::thread(chat(GENERAL), root);
    let id = rani.act(|it| it.schedule(place, "balas nanti", later(it, 10)));
    let id = id.expect("it can wait");
    let draft = DraftPlace::Thread(chat(GENERAL), other);
    rani.leave(draft, "belum selesai");
    rani.settle(&mut server);

    let mut phone = with_little(RANI, 1, &server);
    assert_eq!(phone.texts(GENERAL), ["Yang terakhir"]);
    phone.settle(&mut server);
    let waiting = phone.root.all_scheduled();
    assert_eq!(waiting.iter().map(|it| it.id).collect::<Vec<_>>(), [id]);
    assert_eq!(phone.root.drafts().count(), 1);
    // Both stay with their messages when nobody looks at the conversation.
    phone.act(|it| it.look_at(vec![crate::OnScreen::Chat(chat(LUNCH))]));
    phone.save();
    phone.restart();
    phone.settle(&mut server);
    assert_eq!(phone.root.all_scheduled().len(), 1);
    assert_eq!(phone.root.drafts().count(), 1);
    assert!(phone.act(|it| it.send_scheduled(id)).is_some());
}

/// Its one notice may be long gone.
#[test]
fn one_that_could_not_go_out_stays_in_the_list_without_its_place() {
    let (mut server, mut all) = company();
    let place = SendPlace::chat(chat(MONEY));
    let id = all[2].act(|it| it.schedule(place, "gaji", later(it, 10)));
    let id = id.expect("it can wait");
    all[2].settle(&mut server);
    all[0].say(GENERAL, "Topik");
    let root = all[0].find(GENERAL, "Topik");
    let place = SendPlace::thread(chat(GENERAL), root);
    all[0].act(|it| it.schedule(place, "balas", later(it, 10)));
    all[0].act(|it| it.remove_person(chat(MONEY), crate::MemberId(DEWI)));
    all[0].act(|it| it.delete_message(MessagePath::in_chat(chat(GENERAL), root)));
    all[0].settle(&mut server);
    at(11);
    server.work_off();
    meet(&mut server, &mut all);
    for (who, text) in [(0, "balas"), (2, "gaji")] {
        let client = &mut all[who];
        client.act(Workspace::take_unsendable);
        client.save();
        client.restart();
        let waiting = client.root.all_scheduled();
        assert_eq!(waiting.len(), 1, "{text}");
        assert_eq!(&*waiting[0].text, text);
        assert_eq!(waiting[0].problem, Some(SendProblem::Gone));
    }
    assert!(all[2].act(|it| it.cancel_scheduled(id)).is_some());
    meet(&mut server, &mut all);
    assert_eq!(all[2].root.all_scheduled().len(), 0);
}

#[test]
fn planning_with_a_file_can_be_taken_back_and_sent_at_once() {
    let (mut server, mut all) = company();
    let rani = &mut all[0];
    let file = NewFile {
        name: "stok.pdf".into(),
        size: 12,
        source: FileSource::Path(std::path::Path::new("/rumah/stok.pdf").into()),
    };
    rani.act(|it| it.attach(TALK, vec![file]));
    rani.write(TALK, "daftar");
    let place = SendPlace::chat(chat(GENERAL));
    let id = rani.act(|it| it.schedule_draft(place, later(it, 10)));
    let id = id.expect("it can wait");
    rani.settle(&mut server);
    assert!(rani.act(|it| it.unschedule(id)));
    rani.settle(&mut server);
    assert_eq!(rani.words(TALK), "daftar");
    let sent = rani.act(|it| {
        let files = it.take_draft(TALK);
        it.post_with(chat(GENERAL), "daftar", files)
    });
    let path = MessagePath::in_chat(chat(GENERAL), sent.expect("sent"));
    meet(&mut server, &mut all);
    assert_eq!(all[0].reasons(), []);
    let shown = all[2].root.message_at(path).expect("everywhere");
    assert_eq!(shown.files.len(), 1);
}

/// Words below a message of one's own that the server did not take.
#[test]
fn a_draft_below_a_refused_message_is_not_lost() {
    let (mut server, mut all) = company();
    let [rani, _, dewi] = &mut all;
    rani.act(|it| it.remove_person(chat(MONEY), crate::MemberId(DEWI)));
    rani.settle(&mut server);
    dewi.say(MONEY, "Topik");
    let root = dewi.find(MONEY, "Topik");
    dewi.leave(DraftPlace::Thread(chat(MONEY), root), "balasan panjang");
    dewi.settle(&mut server);
    let unsent = dewi.replica.unsent();
    let is_handed_back = unsent.iter().any(|it| it.text == "balasan panjang");
    let is_shown = dewi.root.drafts().any(|it| &*it.text == "balasan panjang");
    assert!(is_handed_back || is_shown, "{unsent:?}");
}
