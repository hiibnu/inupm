//! Two devices, or two people, in the same moment. The tables of sections 49 to
//! 54 of `docs/ARCHITECTURE.md`. Each case runs in both orders.
#![cfg(debug_assertions)]

mod common;

use common::{inbox::*, own::*, *};
use inupm_protocol::{
    Command, InboxFilter, InboxItem, InboxReason, Load, MessageId, NewMessage, Outcome, Seq,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// The first command is there before the second one, and both wait for the lock.
async fn in_order(
    world: &World,
    first: (&Person, Command),
    second: (&Person, Command),
) -> [Seq; 2] {
    let held = world.hold().await;
    let mut asked = Vec::new();
    for (nth, (person, command)) in [first, second].into_iter().enumerate() {
        let (person, sent) = (person.clone(), batch(vec![command]));
        asked.push(tokio::spawn(async move { person.send(&sent).await }));
        world
            .wait_for_blocked(i64::try_from(nth).unwrap() + 1)
            .await;
    }
    held.commit().await.unwrap();
    let mut done = Vec::new();
    for asked in asked {
        let answer = asked.await.unwrap();
        assert_eq!(answer.outcome, Outcome::Accepted);
        done.push(answer.seq);
    }
    assert!(done[0] <= done[1]);
    done.try_into().unwrap()
}

fn about(copy: &Copy, id: MessageId) -> InboxItem {
    let mut items = copy.items();
    items
        .find(|it| subject(it.source) == about_thread(id))
        .unwrap()
        .clone()
}

/// What Dewi has now, on a device that followed all of it, checked against
/// everything the server says.
async fn now(dewi: &Person, (copy, live): &mut (Copy, Live)) -> Copy {
    let umum = dewi.channel("umum").await;
    // Another worker does not wake the sender.
    let seq = dewi.say_seq(umum).await;
    copy.follow_to(live, seq).await;
    copy.must_match(dewi).await;
    copy.clone()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whatever_was_not_seen_stays(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let mut held = dewi.inbox().await;
    for round in 0..10 {
        let is_first = round % 2 == 0;
        macro_rules! race {
            ($mine:expr, $theirs:expr) => {
                if is_first {
                    in_order(&world, $mine, $theirs).await
                } else {
                    in_order(&world, $theirs, $mine).await
                }
            };
        }
        // A new reaction while another device reads the old one.
        let halo = dewi.say(umum, "Halo").await;
        rani.act(reacts(halo, "👍", true)).await;
        let copy = now(dewi, &mut held).await;
        let id = about(&copy, halo).id;
        race!(
            (dewi, reads(about_thread(halo), copy.cursor)),
            (budi, reacts(halo, "🎉", true))
        );
        let item = about(&now(dewi, &mut held).await, halo);
        assert_eq!((item.id, item.is_read, item.from), (id, false, budi.id));

        // A row is cleared while a reply is on its way to it.
        let copy = now(dewi, &mut held).await;
        let reply = replies(message_id(), umum, halo);
        race!(
            (dewi, clears(&[id], true, copy.cursor)),
            (rani, Command::SendMessage(reply))
        );
        let copy = now(dewi, &mut held).await;
        let rows = copy.rows(InboxFilter::All);
        let row = rows.iter().find(|it| it.about == about_thread(halo));
        let row = &row.unwrap().items;
        assert_eq!((row.len(), row[0].reason), (1, InboxReason::Reply));

        // Put off here and read there: it comes back unread.
        let id = row[0].id;
        let until = ahead(DAY);
        race!(
            (dewi, puts_off(&[id], Some(until), copy.cursor)),
            (dewi, marks(&[id], true, copy.cursor))
        );
        let copy = now(dewi, &mut held).await;
        let item = copy.item(id).unwrap().clone();
        assert_eq!((item.later, item.is_read), (Some(until), is_first));
        due_at(&world.pool, until).await;
        let item = now(dewi, &mut held).await.item(id).unwrap().clone();
        assert_eq!((item.later, item.is_read), (None, false));

        // Two devices clear it and put it back: the later one wins.
        let up_to = dewi.snapshot().await.seq;
        race!(
            (dewi, clears(&[id], true, up_to)),
            (dewi, clears(&[id], false, up_to))
        );
        assert_eq!(
            now(dewi, &mut held).await.item(id).unwrap().is_cleared,
            !is_first
        );

        // The words call someone while they are taken back.
        let said = rani.say(umum, "Halo").await;
        let calls = Command::EditMessage {
            message: said,
            body: "Halo @Dewi".to_owned(),
        };
        let delete = Command::DeleteMessage { message: said };
        if is_first {
            race!((rani, calls), (rani, delete));
            let copy = now(dewi, &mut held).await;
            assert!(
                copy.items()
                    .all(|it| subject(it.source) != about_thread(said))
            );
            rani.act(Command::RestoreMessage { message: said }).await;
            about(&now(dewi, &mut held).await, said);
        }

        // A team changes in the moment that it is called.
        let team = rani.make_team(&format!("tim-{round}"), &[dewi.id]).await;
        let said = message_id();
        let calls = says(said, umum, &format!("@tim-{round} rapat"));
        let leaves = Command::SetTeamMember {
            team,
            member: dewi.id,
            is_in: false,
        };
        race!((budi, calls), (rani, leaves));
        let copy = now(dewi, &mut held).await;
        let is_called = copy
            .items()
            .any(|it| subject(it.source) == about_thread(said));
        assert_eq!(is_called, is_first);
        // Whoever was called stays so, also without the team.
        rani.act(Command::DeleteTeam { team }).await;
        let after = now(dewi, &mut held).await;
        assert_eq!(after.items().count(), copy.items().count());
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_queue_of_yesterday_leaves_what_is_new(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let root = rani.say(umum, "@Dewi satu").await;
    let mut held = dewi.inbox().await;
    let copy = now(dewi, &mut held).await;
    let old = about(&copy, root);
    let late = NewMessage {
        thread: Some(root),
        ..NewMessage::text(message_id(), umum, "@Dewi dua")
    };
    let new = late.id;
    rani.act(Command::SendMessage(late)).await;
    dewi.act(reads(about_thread(root), copy.cursor)).await;
    dewi.act(clears(&[old.id], true, copy.cursor)).await;
    let copy = now(dewi, &mut held).await;
    assert!(copy.item(old.id).unwrap().is_cleared && copy.item(old.id).unwrap().is_read);
    let rest: Vec<_> = copy.items().filter(|it| it.id != old.id).collect();
    assert_eq!(rest.len(), 1);
    assert!(!rest[0].is_read && !rest[0].is_cleared);
    assert!(matches!(
        rest[0].source,
        inupm_protocol::InboxSource::Message { message, .. } if message == new
    ));
    // The word of a queue that comes twice, and one that comes from two devices.
    let adds = |word: &str| Command::AddKeyword {
        word: word.to_owned(),
        place: None,
    };
    for round in 0..10 {
        let word = format!("Stok {round}");
        let other = word.to_uppercase();
        let [first, second] = in_order(&world, (dewi, adds(&word)), (dewi, adds(&other))).await;
        assert_eq!(first, second);
        let words = dewi.copy().await.settings().keywords;
        assert_eq!(words.last(), Some(&word));
        assert_eq!(words.len(), round + 1);
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_page_on_its_way_misses_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let dalam = rani.make_channel("dalam", true, &[dewi.id]).await;
    for nth in 0..45 {
        let place = if nth % 9 == 0 { dalam } else { umum };
        rani.say(place, &format!("@Dewi {nth}")).await;
    }
    for round in 0..12 {
        let mut copy = dewi.copy().await;
        let mut live = dewi.follow(&copy).await;
        copy.load_list(&mut live, InboxFilter::All).await;
        let filter = InboxFilter::All;
        let before = copy.lists[&0];
        let load = Load::Inbox { filter, before };
        // Something happens while the page is on its way: a new item, a row
        // that comes up, or sight that is lost.
        let oldest = copy.rows(filter).last().unwrap().items[0].clone();
        let inupm_protocol::InboxSource::Message { message, .. } = oldest.source else {
            unreachable!("all are about messages");
        };
        let command = match round % 3 {
            0 => says(message_id(), umum, "@Dewi baru"),
            1 => Command::SendMessage(NewMessage {
                thread: Some(message),
                ..NewMessage::text(message_id(), oldest_place(&oldest), "@Dewi lagi")
            }),
            _ => removes(dalam, dewi.id),
        };
        let person = rani.clone();
        let doing = tokio::spawn(async move { person.act(command).await });
        if round % 2 == 0 {
            tokio::task::yield_now().await;
        }
        let request = live.ask(load.clone());
        copy.answer(&mut live, request, &load).await;
        let seq = doing.await.unwrap();
        copy.follow_to(&mut live, seq).await;
        copy.must_match(dewi).await;
        if round % 3 == 2 {
            rani.act(adds(dalam, dewi.id)).await;
        }
    }
}

fn oldest_place(item: &InboxItem) -> inupm_protocol::ConversationId {
    match item.source {
        inupm_protocol::InboxSource::Message { conversation, .. } => conversation,
        _ => unreachable!("all are about messages"),
    }
}
