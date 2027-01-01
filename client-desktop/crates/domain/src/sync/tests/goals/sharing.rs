//! Who sees goals, and what the inbox says about them.

use super::*;
use crate::{InboxList, InboxReason, InboxSource, MessageFilter, OnScreen, sync::Arc};

fn news(client: &Client) -> Vec<(InboxSource, bool)> {
    let items = client.root.inbox();
    let items = items.filter(|it| it.reason == InboxReason::CheckIn);
    items.map(|it| (it.source, it.is_read)).collect()
}

fn look(client: &mut Client) {
    client.act(|it| it.look_at(vec![OnScreen::Inbox(InboxList::All)]));
}

#[test]
fn a_guest_has_no_goals_and_gets_them_back() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    look(&mut dewi);
    let gone = dewi.set_goal(plan("Rahasia Dewi"));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let change = dewi.replan(id, |it| it.owner = MemberId(DEWI));
    let deleted = dewi.act(|it| it.delete_goal(gone)).expect("deleted");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    rani.settle(&mut server);
    rani.check_in(id, "pelan saja", 3);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(news(&dewi).len(), 1);

    dewi.cut();
    dewi.check_in(id, "sebelum tamu", 4);
    server.set_access(DEWI, wire::Access::Guest);
    dewi.settle(&mut server);
    assert!(dewi.root.goal(id).is_none() && !dewi.root.can_set_goals());
    assert_eq!(dewi.root.setup.goals.items, []);
    let found = dewi
        .root
        .find_goals(&Query::new("gudang"), MessageFilter::default());
    assert_eq!(found, []);
    assert_eq!(news(&dewi), []);
    let goal = wired(id);
    assert_eq!(
        dewi.kept_words(),
        [(UnsentPlace::CheckIn { goal }, "sebelum tamu")]
    );
    let file = String::from_utf8(dewi.disk.0.clone().expect("a file")).expect("text");
    assert!(!file.contains("Semua gudang") && !file.contains("Rahasia Dewi"));
    assert!(!file.contains("pelan saja"));
    assert!(!dewi.undo(change) && !dewi.undo(deleted));
    let refused = dewi.act(|it| it.save_goal(None, plan("Semua")));
    assert_eq!(refused, Err(GoalProblem::NotAllowed));
    assert!(dewi.root.goal_owners().all(|it| it.id != MemberId(DEWI)));

    server.set_access(DEWI, wire::Access::Member);
    dewi.settle(&mut server);
    assert_eq!(dewi.title(id), "Semua gudang");
    assert_eq!(dewi.notes(id), ["pelan saja"]);
    assert_eq!(news(&dewi).len(), 1);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
}

#[test]
fn only_those_who_have_a_part_hear_of_a_check_in() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    let mut budi = Client::new(BUDI, &server);
    for client in [&mut rani, &mut dewi, &mut budi] {
        look(client);
    }
    dewi.check_in(id, "satu", 1);
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    let counts = [&rani, &dewi, &budi].map(|it| news(it).len());
    assert_eq!(counts, [1, 0, 0]);
    let mut new = draft("Hitung", STORE);
    new.owner = MemberId(BUDI);
    let task = rani.act(|it| it.create_task(&new)).expect("a task");
    rani.act(|it| it.link_goal_task(id, task, true));
    rani.check_in(id, "dua", 2);
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    let counts = [&rani, &dewi, &budi].map(|it| news(it).len());
    assert_eq!(counts, [1, 1, 1]);
    budi.save_copy();
    budi.replica.tell(&mut budi.root);
    let arrived = budi.root.take_arrivals().into_iter();
    let arrived = arrived.filter(|it| it.reason == Some(InboxReason::CheckIn));
    assert_eq!(arrived.count(), 1, "told once");

    assert!(budi.act(|it| it.read_goal(id)));
    assert!(matches!(
        budi.waiting()[..],
        [Command::ReadInbox {
            about: wire::InboxSubject::Goal { .. },
            ..
        }]
    ));
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    assert!(news(&budi)[0].1);

    // What the queue takes away is gone from here at once.
    let gone = rani.act(|it| it.delete_goal(id)).expect("deleted");
    assert_eq!(news(&rani), []);
    assert!(rani.undo(gone));
    assert_eq!(news(&rani).len(), 1);
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    let said = rani.goal(id).check_ins().next().expect("it").id;
    rani.act(|it| it.delete_check_in(id, said));
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    let counts = [&rani, &dewi, &budi].map(|it| news(it).len());
    assert_eq!(counts, [1, 0, 0]);
}

/// The same record in the copy and behind the screen means that nobody has to
/// look into it.
#[test]
fn a_goal_that_nobody_changed_is_shared() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    let other = rani.set_goal(plan("Lain"));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let from = |client: &Client, id| {
        let from = client.goal(id).loaded.0.as_ref();
        Arc::clone(&from.expect("it was written").0)
    };
    let before = (from(&dewi, id), from(&dewi, other));
    dewi.replan(id, |it| it.title = "Baru".into());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(!Arc::ptr_eq(&before.0, &from(&dewi, id)));
    assert!(Arc::ptr_eq(&before.1, &from(&dewi, other)));
}
