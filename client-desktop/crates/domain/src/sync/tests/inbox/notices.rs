//! What a device says aloud, and how often.

use super::*;
use crate::{Arrival, Attention, InboxReason, Manner, MemberId, ReactionKind};

fn reasons(news: &[Arrival]) -> Vec<Option<InboxReason>> {
    news.iter().map(|it| it.reason).collect()
}

/// Nothing of the beginning is news.
fn silent_company() -> (Server, [Client; 4]) {
    let (server, mut clients) = company();
    for client in &mut clients {
        client.told();
    }
    (server, clients)
}

#[test]
fn every_device_says_it_once() {
    let (mut server, mut clients) = silent_company();
    clients[2].say(GENERAL, "@Rani tolong");
    clients[2].say(GENERAL, "halo");
    for ix in [2, 0, 1] {
        clients[ix].settle(&mut server);
    }
    let wanted = [Some(InboxReason::Mention), None];
    for ix in [0, 1] {
        let (manner, news) = clients[ix].told();
        assert_eq!((manner, reasons(&news)), (Manner::AtMost(3), wanted.into()));
        assert!(clients[ix].told().1.is_empty(), "only once");
    }
    assert!(clients[2].told().1.is_empty(), "nobody tells themselves");
    // Not after a restart, a new connection, or a whole new copy.
    clients[0].save();
    clients[0].restart();
    clients[0].reconnect(&mut server);
    clients[0].settle(&mut server);
    assert_eq!(clients[0].told().1, []);
    clients[0].load(&server);
    clients[0].settle(&mut server);
    assert_eq!(clients[0].told(), (Manner::AtMost(3), Vec::new()));
}

#[test]
fn a_notice_waits_for_the_disk_and_is_lost_rather_than_said_twice() {
    let (mut server, mut clients) = silent_company();
    clients[2].say(GENERAL, "@Rani tolong");
    clients[2].settle(&mut server);
    clients[0].stream(&server);
    clients[0].receive();
    let rani = &mut clients[0];
    assert!(rani.replica.is_save_urgent());
    assert!(!rani.replica.tell(&mut rani.root), "the disk does not know");
    let killed = rani.clone();
    assert_eq!(rani.told().1.len(), 1);
    // Whoever is killed before the disk knew hears it after the start.
    let mut killed = killed;
    killed.restart();
    killed.reconnect(&mut server);
    killed.settle(&mut server);
    assert_eq!(killed.told().1.len(), 1);
    // Whoever is killed after that does not.
    clients[0].restart();
    clients[0].reconnect(&mut server);
    clients[0].settle(&mut server);
    assert_eq!(clients[0].told().1, []);
}

#[test]
fn many_after_a_silence_are_told_in_one_go() {
    let (mut server, mut clients) = silent_company();
    clients[0].cut();
    for ix in 0..6 {
        clients[2].say(GENERAL, &format!("@Rani {ix}"));
    }
    clients[2].settle(&mut server);
    clients[0].reconnect(&mut server);
    clients[0].settle(&mut server);
    let (manner, news) = clients[0].told();
    assert_eq!((manner, news.len()), (Manner::AtMost(1), 6));
    // The next one is nothing special.
    clients[2].say(GENERAL, "@Rani lagi");
    clients[2].settle(&mut server);
    clients[0].settle(&mut server);
    assert_eq!(clients[0].told().0, Manner::AtMost(3));
}

#[test]
fn after_a_whole_new_copy_there_is_one_number() {
    let (mut server, mut clients) = silent_company();
    clients[0].cut();
    for ix in 0..6 {
        clients[2].say(GENERAL, &format!("@Rani {ix}"));
    }
    clients[2].settle(&mut server);
    clients[0].load(&server);
    // It is killed before the first page came.
    clients[0].save();
    clients[0].restart();
    clients[0].settle(&mut server);
    let (manner, news) = clients[0].told();
    assert_eq!((manner, news.len()), (Manner::OnlyCount, 0));
    assert_eq!(clients[0].unread(), 6);
    clients[0].load(&server);
    clients[0].settle(&mut server);
    assert_eq!(clients[0].told().0, Manner::AtMost(3), "not a second time");
}

#[test]
fn a_new_device_tells_the_past_only_as_a_number() {
    let (mut server, mut clients) = silent_company();
    clients[2].say(GENERAL, "@Rani tolong");
    clients[2].settle(&mut server);
    let mut client = Client::device(RANI, 5, &server);
    client.settle(&mut server);
    let (manner, news) = client.told();
    assert_eq!((manner, news.len()), (Manner::OnlyCount, 0));
    assert_eq!(client.told().1, []);
}

#[test]
fn what_is_muted_or_read_elsewhere_is_silent() {
    let (mut server, mut clients) = silent_company();
    clients[0].act(|it| it.set_attention(chat(GENERAL), Attention::Mentions));
    clients[0].act(|it| it.set_attention(chat(MONEY), Attention::Nothing));
    clients[0].say(GENERAL, "stok");
    meet(&mut server, &mut clients);
    let path = path(&clients[2], GENERAL, "stok");
    clients[0].told();
    clients[1].told();
    clients[2].say(GENERAL, "halo");
    clients[2].say(MONEY, "@Rani gaji");
    clients[2].act(|it| it.toggle_reaction(path, &ReactionKind::Agree));
    clients[2].settle(&mut server);
    for ix in [0, 1] {
        clients[ix].settle(&mut server);
        assert_eq!(clients[ix].told().1, []);
    }
    clients[2].say(GENERAL, "@Rani tolong");
    clients[2].settle(&mut server);
    clients[0].settle(&mut server);
    clients[0].act(|it| it.mark_read(chat(GENERAL)));
    clients[0].settle(&mut server);
    clients[1].settle(&mut server);
    assert!(clients[1].told().1.is_empty(), "it was read elsewhere");
}

#[test]
fn quiet_holds_notices_and_not_items() {
    let (mut server, mut clients) = silent_company();
    clients[0].act(|it| it.set_quiet(it.now().plus_minutes(30)));
    meet(&mut server, &mut clients);
    clients[0].told();
    for ix in 0..5 {
        clients[2].say(GENERAL, &format!("@Rani {ix}"));
    }
    clients[2].settle(&mut server);
    for ix in [0, 1] {
        clients[ix].settle(&mut server);
        assert_eq!(clients[ix].told().1, []);
        assert_eq!(clients[ix].unread(), 5);
        assert_eq!(clients[ix].root.held_count(), 5);
    }
    // One of them is read meanwhile.
    let first = clients[1].root.inbox_list(InboxList::All)[0].lead.id;
    clients[1].act(|it| it.set_inbox_read(first, true));
    clients[1].settle(&mut server);
    clients[0].settle(&mut server);
    at(31);
    clients[0].act(Workspace::follow_clock);
    let (manner, news) = clients[0].told();
    assert_eq!((manner, news.len()), (Manner::AtMost(1), 4));
    assert_eq!(clients[0].told().1, []);
}

#[test]
fn what_someone_did_themselves_is_no_news() {
    let (mut server, mut clients) = silent_company();
    server.tick();
    let task = clients[0].plan("Bayar");
    let today = clients[0].root.now().day();
    clients[0].act(|it| it.set_task_due(task, Some(crate::Due::on(today))));
    clients[0].settle(&mut server);
    assert_eq!(clients[0].unread(), 1, "it is due today");
    assert_eq!(clients[0].told().1, []);
    clients[1].settle(&mut server);
    assert_eq!(clients[1].told().1.len(), 1, "the other device says it");
}

#[test]
fn what_comes_back_is_said_again_and_on_every_device() {
    let (mut server, mut clients) = silent_company();
    clients[2].say(GENERAL, "@Rani tolong");
    for ix in [2, 0, 1] {
        clients[ix].settle(&mut server);
        clients[ix].told();
    }
    let item = clients[0].root.inbox_list(InboxList::All)[0].lead.id;
    clients[0].act(|it| it.snooze(&[item], it.now().plus_minutes(10)));
    meet(&mut server, &mut clients);
    at(11);
    clients[0].act(Workspace::follow_clock);
    assert!(clients[0].told().1.is_empty(), "the server says when");
    server.tick();
    for ix in [0, 1] {
        clients[ix].settle(&mut server);
        let news = clients[ix].told().1;
        assert_eq!(reasons(&news), [Some(InboxReason::Mention)]);
        assert_eq!(news[0].from, MemberId(DEWI));
    }
}

#[test]
fn a_copy_of_step_4_gets_the_inbox_and_tells_nothing_old() {
    at(0);
    let mut server = Server::with_talk();
    let mut rani = Client::device(RANI, 0, &server);
    let mut dewi = Client::device(DEWI, 0, &server);
    for client in [&mut rani, &mut dewi] {
        client.settle(&mut server);
    }
    dewi.say(GENERAL, "@Rani sebelum server baru");
    dewi.settle(&mut server);
    rani.settle(&mut server);
    rani.cut();
    rani.say(GENERAL, "belum terkirim");
    rani.save();
    // The application of step 4 knew none of these.
    let bytes = rani.disk.0.as_ref().expect("saved");
    let mut file: serde_json::Value = serde_json::from_slice(bytes).expect("a file");
    let whole = file.as_object_mut().expect("an object");
    whole.insert("records".into(), 3.into());
    for new in [
        "told_to",
        "jumped",
        "inbox",
        "section_aliases",
        "taken_over",
        "draft_versions",
    ] {
        assert!(whole.remove(new).is_some(), "{new}");
    }
    rani.disk.0 = Some(serde_json::to_vec(&file).expect("a file"));
    rani.restart();
    assert_eq!(rani.told().1.len(), 0);

    server.learn_own();
    server.learn_inbox();
    dewi.cut();
    rani.reconnect(&mut server);
    rani.settle(&mut server);
    assert_eq!(rani.told(), (Manner::AtMost(3), Vec::new()));
    assert_eq!(
        server.texts(GENERAL),
        ["@Rani sebelum server baru", "belum terkirim"]
    );
    assert!(rani.root.has_shared_inbox());
    dewi.reconnect(&mut server);
    dewi.say(GENERAL, "@Rani setelahnya");
    dewi.settle(&mut server);
    rani.settle(&mut server);
    assert_eq!(rani.unread(), 1);
    assert_eq!(reasons(&rani.told().1), [Some(InboxReason::Mention)]);
}
