//! Reading, clearing, and putting off, on one device and seen on another.

use super::*;
use crate::{InboxId, InboxReason, MemberId, MessagePath, Moment, ReactionKind};

/// Dewi and Budi write to Rani, who has not looked yet.
fn with_news() -> (Server, [Client; 4]) {
    let (mut server, mut clients) = company();
    clients[2].say(GENERAL, "@Rani tolong cek");
    clients[3].say(GENERAL, "halo semua");
    clients[3].say(GENERAL, "rapat @kanal");
    let task = clients[2].act(|it| {
        let mut draft = draft("Kirim barang", STORE);
        draft.owner = MemberId(RANI);
        it.create_task(&draft)
    });
    clients[2].act(|it| it.comment(task.expect("a task"), "sudah @rani?"));
    meet(&mut server, &mut clients);
    (server, clients)
}

fn ids(client: &Client) -> Vec<InboxId> {
    let rows = client.root.inbox_list(InboxList::All);
    rows.iter().flat_map(|it| it.items.clone()).collect()
}

fn mentions(client: &Client) -> usize {
    client.root.unread_mentions(chat(GENERAL))
}

fn later(client: &Client, minutes: u32) -> Moment {
    client.root.now().plus_minutes(minutes)
}

#[test]
fn what_someone_reads_is_read_on_their_other_device() {
    let (mut server, mut clients) = with_news();
    // The task and its comment are one row.
    assert_eq!((clients[0].unread(), mentions(&clients[0])), (3, 2));
    clients[0].act(|it| it.mark_read(chat(GENERAL)));
    assert_eq!((clients[0].unread(), mentions(&clients[0])), (1, 0));
    meet(&mut server, &mut clients);
    assert_eq!((clients[1].unread(), mentions(&clients[1])), (1, 0));

    let task = clients[1].task("Kirim barang");
    clients[1].act(|it| it.read_task(task));
    assert_eq!(clients[1].unread(), 0);
    meet(&mut server, &mut clients);
    assert_eq!(clients[0].unread(), 0);
    // Reading is not clearing.
    assert_eq!(clients[0].root.inbox_part(InboxList::All).rows, 3);
}

#[test]
fn a_missed_call_is_read_with_its_conversation() {
    let (mut server, mut clients) = company();
    for client in &mut clients {
        client.told();
    }
    for way in ["leave", "enter", "look"] {
        server.miss_call(DEWI, RANI, GENERAL);
        meet(&mut server, &mut clients);
        assert_eq!(clients[2].unread(), 0, "not for the caller");
        assert_eq!((clients[1].unread(), mentions(&clients[1])), (1, 1));
        assert_eq!(clients[1].root.inbox_part(InboxList::Mentions).rows, 0);
        if way == "look" {
            clients[0].act(|it| it.look_at(vec![OnScreen::Chat(chat(GENERAL))]));
        }
        let (_, told) = clients[0].told();
        let reasons: Vec<_> = told.iter().map(|it| it.reason).collect();
        assert_eq!(reasons, [Some(InboxReason::MissedCall)]);
        assert!(!clients[0].root.is_mentioned_in(chat(GENERAL)));
        clients[0].act(|it| match way {
            "leave" => it.leave(chat(GENERAL)),
            "enter" => it.enter(chat(GENERAL)),
            _ => assert!(it.see_fresh()),
        });
        assert_eq!((clients[0].unread(), mentions(&clients[0])), (0, 0));
        meet(&mut server, &mut clients);
        assert_eq!((clients[1].unread(), mentions(&clients[1])), (0, 0));
    }
}

#[test]
fn a_muted_conversation_has_no_badge_for_a_missed_call() {
    let (mut server, mut clients) = company();
    clients[0].act(|it| it.set_muted(chat(GENERAL), true));
    clients[2].say(GENERAL, "@Rani tolong cek");
    server.miss_call(DEWI, RANI, GENERAL);
    meet(&mut server, &mut clients);
    assert_eq!((clients[0].unread(), mentions(&clients[0])), (2, 1));
    assert!(clients[0].root.is_mentioned_in(chat(GENERAL)));
}

#[test]
fn marks_and_clearing_go_to_the_other_device_and_can_be_taken_back() {
    let (mut server, mut clients) = with_news();
    let all = ids(&clients[0]);
    clients[0].act(|it| it.set_inbox_read(all[1], true));
    clients[0].act(|it| it.set_inbox_cleared(&all, true));
    assert_eq!(clients[0].root.inbox_part(InboxList::All).rows, 0);
    assert_eq!(mentions(&clients[0]), 0);
    let before = server.items(RANI);
    meet(&mut server, &mut clients);
    assert_eq!(clients[1].root.inbox_list(InboxList::All), []);
    clients[0].act(|it| it.set_inbox_cleared(&all, false));
    meet(&mut server, &mut clients);
    assert_eq!(ids(&clients[1]), all);
    let read = server.items(RANI).iter().filter(|it| it.is_read).count();
    assert_eq!((read, before.len()), (1, 4), "it stays as read as it was");
}

#[test]
fn what_was_put_off_comes_back_on_every_device() {
    let (mut server, mut clients) = with_news();
    let all = ids(&clients[0]);
    clients[0].act(|it| it.set_inbox_read(all[0], true));
    let at_ten = later(&clients[0], 30);
    let before = clients[0].act(|it| it.snooze(&all[..1], at_ten));
    meet(&mut server, &mut clients);
    let waiting = clients[1].root.inbox_part(InboxList::Later);
    assert_eq!((waiting.rows, waiting.here), (1, 1));

    // It was read before, and is again.
    clients[1].act(|it| it.restore_news(&before));
    meet(&mut server, &mut clients);
    let first = clients[0].root.inbox_item(all[0]).expect("it");
    assert!(first.is_read && first.later.is_none());

    clients[0].act(|it| it.snooze(&all[..1], at_ten));
    meet(&mut server, &mut clients);
    at(31);
    server.tick();
    meet(&mut server, &mut clients);
    assert_eq!(
        ids(&clients[1])[0],
        all[0],
        "it comes back above the others"
    );
    let back = clients[1].root.inbox_item(all[0]).expect("it");
    assert!(back.is_unread() && back.later.is_none());
}

#[test]
fn what_comes_back_offline_waits_for_nobody() {
    let (mut server, mut clients) = with_news();
    let all = ids(&clients[0]);
    let soon = later(&clients[0], 30);
    clients[0].act(|it| it.snooze(&all, soon));
    clients[0].settle(&mut server);
    clients[0].cut();
    at(31);
    clients[0].act(crate::Workspace::follow_clock);
    assert_eq!(clients[0].unread(), 3);
    server.tick();
    meet(&mut server, &mut clients);
}

#[test]
fn an_offline_day_arrives_once_and_in_order() {
    let (mut server, mut clients) = with_news();
    let all = ids(&clients[0]);
    clients[0].cut();
    clients[0].act(|it| it.set_inbox_read(all[0], true));
    clients[0].act(|it| it.set_inbox_read(all[0], false));
    clients[0].act(|it| it.set_inbox_cleared(&all[1..2], true));
    clients[0].act(|it| it.mark_read(chat(GENERAL)));
    clients[0].act(|it| it.mute_until(chat(MONEY), it.now().plus_minutes(300)));
    let seen = clients[0].mail();
    clients[0].save();
    clients[0].restart();
    assert_eq!(
        clients[0].mail(),
        seen,
        "a killed application shows the same"
    );

    // Meanwhile somebody calls again, which nobody here has seen.
    clients[2].say(GENERAL, "@Rani masih?");
    clients[2].settle(&mut server);
    clients[0].reconnect(&mut server);
    clients[0].settle(&mut server);
    assert_eq!(mentions(&clients[0]), 1);
    meet(&mut server, &mut clients);
    let seen = server.commands_seen();
    clients[0].restart();
    meet(&mut server, &mut clients);
    assert_eq!(server.commands_seen(), seen, "nothing is sent twice");
}

#[test]
fn an_item_goes_with_what_it_is_about() {
    let (mut server, mut clients) = with_news();
    let gone = path(&clients[2], GENERAL, "@Rani tolong cek");
    let deleted = clients[2].act(|it| it.delete_message(gone)).expect("hers");
    let task = clients[0].task("Kirim barang");
    // Whoever deletes it here sees it go at once.
    clients[0].act(|it| it.delete_task(task));
    assert_eq!(clients[0].unread(), 2);
    meet(&mut server, &mut clients);
    assert_eq!((clients[0].unread(), mentions(&clients[0])), (1, 1));
    clients[2].act(|it| it.restore_message(&deleted));
    meet(&mut server, &mut clients);
    assert_eq!((clients[1].unread(), mentions(&clients[1])), (2, 2));
}

#[test]
fn lost_rights_take_the_items_along_and_new_ones_bring_them_back() {
    let (mut server, mut clients) = company();
    clients[0].say(MONEY, "@Dewi gaji");
    meet(&mut server, &mut clients);
    assert_eq!(clients[2].unread(), 1);
    clients[0].act(|it| it.remove_person(chat(MONEY), MemberId(DEWI)));
    meet(&mut server, &mut clients);
    let part = clients[2].root.inbox_part(InboxList::All);
    assert_eq!((part.rows, clients[2].root.inbox.len()), (0, 0));
    let file = clients[2].disk.0.clone().expect("a file");
    let has_words = file.windows(4).any(|it| it == b"gaji");
    assert!(!has_words, "nothing of it stays on the disk");
    clients[0].act(|it| it.add_people(chat(MONEY), &[MemberId(DEWI)]));
    meet(&mut server, &mut clients);
    assert_eq!(clients[2].unread(), 1);
}

#[test]
fn a_thread_is_read_where_it_is_open() {
    let (mut server, mut clients) = company();
    clients[0].say(GENERAL, "stok habis");
    let root = clients[0].find(GENERAL, "stok habis");
    meet(&mut server, &mut clients);
    clients[2].act(|it| it.look_at(vec![OnScreen::Thread(chat(GENERAL), root)]));
    clients[2].act(|it| it.reply(chat(GENERAL), root, "beli lagi"));
    clients[3].act(|it| it.reply(chat(GENERAL), root, "@Rani setuju"));
    let path = MessagePath {
        chat: chat(GENERAL),
        parent: None,
        id: root,
    };
    clients[3].act(|it| it.toggle_reaction(path, &ReactionKind::Agree));
    meet(&mut server, &mut clients);
    let mut reasons: Vec<_> = clients[0].heard().into_iter().map(|it| it.0).collect();
    reasons.sort_by_key(|it| format!("{it:?}"));
    let wanted = [
        InboxReason::Mention,
        InboxReason::Reaction,
        InboxReason::Reply,
    ];
    assert_eq!(reasons, wanted);
    let part = clients[0].root.inbox_part(InboxList::All);
    assert_eq!((part.rows, part.unread), (1, 1), "one thread is one row");
    clients[0].act(|it| it.look_at(vec![OnScreen::Thread(chat(GENERAL), root)]));
    clients[0].act(|it| it.read_thread(chat(GENERAL), root));
    meet(&mut server, &mut clients);
    assert_eq!(clients[1].unread(), 0);
}

#[test]
fn a_long_inbox_comes_page_by_page() {
    let (mut server, mut clients) = company();
    server.rows_in_page = 5;
    clients[1].cut();
    for ix in 0..23 {
        at(ix);
        clients[2].say(GENERAL, &format!("@Rani {ix}"));
    }
    clients[2].settle(&mut server);
    let mut client = Client::device(RANI, 7, &server);
    client.settle(&mut server);
    let part = client.root.inbox_part(InboxList::All);
    assert_eq!((part.rows, part.here, part.window.is_end), (23, 5, false));
    client.act(|it| it.load_more_inbox(InboxList::All));
    client.settle(&mut server);
    assert_eq!(client.root.inbox_list(InboxList::All).len(), 10);
    assert_eq!(client.unread(), 23, "the number is that of the server");
    // Reading the conversation also reads what is not here.
    client.act(|it| it.mark_read(chat(GENERAL)));
    assert_eq!(mentions(&client), 0);
    client.settle(&mut server);
    assert_eq!(client.unread(), 0);
    meet(&mut server, &mut clients);
}

#[test]
fn a_new_name_in_an_old_message_is_read_with_the_conversation() {
    let (mut server, mut clients) = company();
    clients[2].say(GENERAL, "siapa bisa?");
    meet(&mut server, &mut clients);
    clients[0].act(|it| it.mark_read(chat(GENERAL)));
    meet(&mut server, &mut clients);
    let path = path(&clients[2], GENERAL, "siapa bisa?");
    clients[2].act(|it| it.edit_message(path, "@Rani bisa?"));
    meet(&mut server, &mut clients);
    assert_eq!((clients[0].unread(), mentions(&clients[0])), (1, 1));
    clients[0].act(|it| it.mark_read(chat(GENERAL)));
    meet(&mut server, &mut clients);
    assert_eq!((clients[0].unread(), mentions(&clients[1])), (0, 0));
}
