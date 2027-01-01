//! The tables of races in sections 50, 51, 53, and 54, line by line. Each is
//! run in both orders.

use super::*;
use crate::{Due, InboxId, MemberId, MessagePath, Moment, ReactionKind};

/// Rani is called by Dewi. Both devices have it.
fn called() -> (Server, [Client; 4], MessagePath) {
    let (mut server, mut clients) = company();
    clients[0].say(GENERAL, "stok");
    clients[2].say(GENERAL, "@Rani tolong");
    meet(&mut server, &mut clients);
    let path = path(&clients[0], GENERAL, "stok");
    (server, clients, path)
}

fn first(client: &Client) -> InboxId {
    client.root.inbox_list(InboxList::All)[0].lead.id
}

#[test]
fn a_reaction_while_it_is_read_stays_unread() {
    for is_read_first in [true, false] {
        let (mut server, mut clients, path) = called();
        clients[2].act(|it| it.toggle_reaction(path, &ReactionKind::Agree));
        meet(&mut server, &mut clients);
        let item = first(&clients[0]);
        clients[0].act(|it| it.set_inbox_read(item, true));
        clients[3].act(|it| it.toggle_reaction(path, &ReactionKind::Love));
        let order = if is_read_first { [0, 3] } else { [3, 0] };
        for ix in order {
            clients[ix].settle(&mut server);
        }
        meet(&mut server, &mut clients);
        let item = clients[1].root.inbox_item(item).expect("it");
        assert!(item.is_unread());
        assert_eq!(item.from, MemberId(BUDI));
    }
}

#[test]
fn a_cleared_row_comes_back_with_a_new_reply_alone() {
    for is_cleared_first in [true, false] {
        let (mut server, mut clients, path) = called();
        clients[2].act(|it| it.reply(path.chat, path.id, "satu"));
        meet(&mut server, &mut clients);
        let row = clients[0].root.inbox_list(InboxList::All)[0].items.clone();
        clients[0].act(|it| it.set_inbox_cleared(&row, true));
        clients[3].act(|it| it.reply(path.chat, path.id, "dua"));
        let order = if is_cleared_first { [0, 3] } else { [3, 0] };
        for ix in order {
            clients[ix].settle(&mut server);
        }
        meet(&mut server, &mut clients);
        let rows = clients[1].root.inbox_list(InboxList::All);
        assert_eq!(rows[0].items.len(), 1);
        assert_ne!(rows[0].items, row);
    }
}

#[test]
fn putting_off_and_reading_meet() {
    for is_read_first in [true, false] {
        let (mut server, mut clients, _) = called();
        let item = first(&clients[0]);
        clients[0].act(|it| it.set_inbox_read(item, true));
        clients[1].act(|it| it.snooze(&[item], it.now().plus_minutes(10)));
        let order = if is_read_first { [0, 1] } else { [1, 0] };
        for ix in order {
            clients[ix].settle(&mut server);
        }
        meet(&mut server, &mut clients);
        let waits = server.items(RANI)[0].clone();
        assert!(waits.later.is_some());
        assert_eq!(waits.is_read, !is_read_first);
        at(11);
        server.tick();
        meet(&mut server, &mut clients);
        assert_eq!(clients[0].unread(), 1, "that is what it was put off for");
    }
}

#[test]
fn putting_off_again_while_it_comes_back() {
    for is_job_first in [true, false] {
        let (mut server, mut clients, _) = called();
        let item = first(&clients[0]);
        clients[0].act(|it| it.snooze(&[item], it.now().plus_minutes(10)));
        meet(&mut server, &mut clients);
        at(9);
        clients[1].act(|it| it.snooze(&[item], it.now().plus_minutes(60)));
        if is_job_first {
            at(11);
            server.tick();
        }
        clients[1].settle(&mut server);
        at(12);
        server.tick();
        meet(&mut server, &mut clients);
        assert_eq!(clients[0].unread(), usize::from(is_job_first));
    }
}

#[test]
fn two_devices_clear_and_put_back() {
    for order in [[0, 1], [1, 0]] {
        let (mut server, mut clients, _) = called();
        let item = first(&clients[0]);
        clients[0].act(|it| it.set_inbox_cleared(&[item], true));
        clients[1].act(|it| it.set_inbox_cleared(&[item], true));
        clients[1].act(|it| it.set_inbox_cleared(&[item], false));
        for ix in order {
            clients[ix].settle(&mut server);
        }
        meet(&mut server, &mut clients);
        let is_there = server.items(RANI).iter().any(|it| !it.is_cleared);
        assert_eq!(is_there, order == [0, 1], "the last one counts");
    }
}

#[test]
fn a_page_and_news_cross() {
    let (mut server, mut clients) = company();
    server.rows_in_page = 3;
    for ix in 0..8 {
        at(ix);
        clients[2].say(GENERAL, &format!("@Rani {ix}"));
    }
    clients[2].settle(&mut server);
    let mut client = Client::device(RANI, 9, &server);
    client.settle(&mut server);
    // A row moves up between two pages, and one goes away below.
    let path = path(&clients[2], GENERAL, "@Rani 1");
    clients[3].settle(&mut server);
    clients[3].act(|it| it.reply(path.chat, path.id, "@Rani lagi"));
    client.act(|it| it.load_more_inbox(InboxList::All));
    clients[3].settle(&mut server);
    client.stream(&server);
    client.receive();
    client.settle(&mut server);
    let shown = client.root.inbox_list(InboxList::All);
    assert_eq!(shown.len(), 7, "the row above, and two pages");
    assert_eq!(shown[0].items.len(), 2, "with what it had before");
    clients[0] = client;
    meet(&mut server, &mut clients);
}

#[test]
fn a_date_that_moves_in_the_moment_of_the_morning_fits_either_way() {
    for is_job_first in [true, false] {
        let (mut server, mut clients) = company();
        let task = clients[0].act(|it| it.create_task(&draft("Bayar", STORE)));
        let task = task.expect("a task");
        let tomorrow = Moment::new(clients[0].root.now().day() + 1, 0, 0);
        clients[0].act(|it| it.set_task_due(task, Some(Due::on(tomorrow.day()))));
        meet(&mut server, &mut clients);
        assert_eq!(clients[0].unread(), 0);
        at(24 * 60);
        let next = Moment::new(tomorrow.day() + 1, 0, 0);
        clients[1].act(|it| it.set_task_due(task, Some(Due::on(next.day()))));
        if is_job_first {
            server.tick();
            clients[0].settle(&mut server);
            assert_eq!(clients[0].unread(), 1);
        }
        clients[1].settle(&mut server);
        server.tick();
        meet(&mut server, &mut clients);
        assert_eq!(clients[0].unread(), 0);
        // And back again.
        clients[1].act(|it| it.set_task_due(task, Some(Due::on(tomorrow.day()))));
        meet(&mut server, &mut clients);
        assert_eq!(clients[0].unread(), 1);
    }
}

#[test]
fn a_longer_pause_begins_while_the_old_one_ends() {
    for is_job_first in [true, false] {
        let (mut server, mut clients) = company();
        clients[0].act(|it| it.set_quiet(it.now().plus_minutes(10)));
        meet(&mut server, &mut clients);
        at(9);
        clients[1].act(|it| it.set_quiet(it.now().plus_minutes(60)));
        at(10);
        if is_job_first {
            server.tick();
        }
        clients[1].settle(&mut server);
        server.tick();
        meet(&mut server, &mut clients);
        assert!(!no_quiet(&clients[0].root));
        assert!(clients[2].root.is_quiet(MemberId(RANI)));
    }
}
