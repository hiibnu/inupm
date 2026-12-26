//! What someone did not read yet, also if they do not hold it, and which
//! threads they follow.
#![cfg(debug_assertions)]

mod common;

use common::*;
use inupm_protocol::{
    Command, ConversationId, MessageId, NewMessage, Outcome, Position, ReadMark, Record, RecordKey,
    ThreadMark, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn read_mark(copy: &Copy, conversation: ConversationId) -> ReadMark {
    match copy.records.get(&RecordKey::ReadMark { conversation }) {
        Some(Record::ReadMark(it)) => *it,
        other => panic!("{other:?}"),
    }
}

fn unread(copy: &Copy, conversation: ConversationId) -> Option<(u32, u64)> {
    let unread = read_mark(copy, conversation).unread;
    unread.map(|it| (it.count, it.first.0))
}

fn thread_mark(copy: &Copy, thread: MessageId) -> Option<ThreadMark> {
    match copy.records.get(&RecordKey::ThreadMark { thread })? {
        Record::ThreadMark(it) => Some(*it),
        other => panic!("{other:?}"),
    }
}

fn thread_unread(copy: &Copy, thread: MessageId) -> Option<(u32, u64)> {
    let unread = thread_mark(copy, thread)?.unread;
    unread.map(|it| (it.count, it.first.0))
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_is_unread_is_counted_without_being_there(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let ids: Vec<_> = (0..130).map(|_| message_id()).collect();
    let said = ids.iter().map(|it| says(*it, umum, "Halo"));
    rani.send(&batch(said.collect())).await;
    // Two devices of one person.
    let mut laptop = dewi.copy().await;
    let mut phone = laptop.clone();
    let mut laptop_live = dewi.follow(&laptop).await;
    let mut phone_live = dewi.follow(&phone).await;
    assert_eq!(laptop.messages().len(), limits::PAGE);
    assert_eq!(unread(&laptop, umum), Some((130, 1)));
    // Her own is not unread, and neither is what nobody can read any more.
    dewi.say(umum, "Hai").await;
    rani.act(Command::DeleteMessage { message: ids[0] }).await;
    budi.act(removes(umum, budi.id)).await;
    let seen = |seen| Command::MarkRead {
        conversation: umum,
        seen: Position(seen),
    };
    let last = dewi.act(seen(100)).await;
    laptop.follow_to(&mut laptop_live, last).await;
    phone.follow_to(&mut phone_live, last).await;
    for copy in [&laptop, &phone] {
        assert_eq!(unread(copy, umum), Some((30, 101)));
        copy.must_match(dewi).await;
    }
    // A device that is behind takes nothing back, and nobody reads further than
    // the end.
    assert_eq!(dewi.act(seen(40)).await, last);
    dewi.act(seen(u64::MAX)).await;
    assert_eq!(unread(&dewi.copy().await, umum), None);
    // From here on: also back, into what is not loaded.
    let from = |from| Command::MarkUnread {
        conversation: umum,
        from: Position(from),
    };
    let last = dewi.act(from(20)).await;
    phone.follow_to(&mut phone_live, last).await;
    assert_eq!(read_mark(&phone, umum).seen, Position(19));
    assert_eq!(unread(&phone, umum), Some((111, 20)));
    assert_eq!(dewi.act(from(20)).await, last, "the same is nothing");

    // More than anybody counts.
    for person in [rani, budi] {
        if person.id == budi.id {
            budi.act(adds(umum, budi.id)).await;
        }
        for _ in 0..3 {
            let many = (0..150).map(|_| says(message_id(), umum, "Halo"));
            let answer = person.send(&batch(many.collect())).await;
            assert_eq!(answer.outcome, Outcome::Accepted);
        }
    }
    assert_eq!(
        unread(&dewi.copy().await, umum),
        Some((limits::COUNTED, 20))
    );
    // Whoever comes back begins at the end.
    dewi.act(removes(umum, dewi.id)).await;
    dewi.act(adds(umum, dewi.id)).await;
    assert_eq!(unread(&dewi.copy().await, umum), None);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_thread_is_read_by_itself(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let root = rani.say(umum, "Siapa ikut?").await;
    assert_eq!(thread_mark(&rani.copy().await, root), None, "no thread yet");
    let mut laptop = rani.copy().await;
    let mut phone = laptop.clone();
    let mut laptop_live = rani.follow(&laptop).await;
    let mut phone_live = rani.follow(&phone).await;

    dewi.reply(umum, root).await;
    let echoed = NewMessage {
        echo: Some(message_id()),
        ..replies(message_id(), umum, root)
    };
    let echo = echoed.id;
    let last = dewi.act(Command::SendMessage(echoed)).await;
    laptop.follow_to(&mut laptop_live, last).await;
    // One message, unread in both places.
    assert_eq!(thread_unread(&laptop, root), Some((2, 2)));
    assert_eq!(unread(&laptop, umum), Some((1, 3)));
    let read = |seen| Command::MarkThreadRead {
        thread: root,
        seen: Position(seen),
    };
    rani.act(read(3)).await;
    assert_eq!(rani.act(read(2)).await, rani.act(read(3)).await);
    let last = rani.snapshot().await.seq;
    phone.follow_to(&mut phone_live, last).await;
    assert_eq!(thread_unread(&phone, root), None);
    assert_eq!(unread(&phone, umum), Some((1, 3)));
    assert!(thread_mark(&phone, root).unwrap().is_followed());

    // Budi has nothing to do with it, and nothing to read there.
    assert_eq!(thread_mark(&budi.copy().await, root), None);
    let before = budi.snapshot().await.seq;
    assert_eq!(budi.act(read(3)).await, before);
    // Taken back before anyone read it.
    let third = dewi.reply(umum, root).await;
    let last = dewi.act(Command::DeleteMessage { message: third }).await;
    phone.follow_to(&mut phone_live, last).await;
    assert_eq!(thread_unread(&phone, root), None);
    let last = dewi.act(Command::DeleteMessage { message: echo }).await;
    phone.follow_to(&mut phone_live, last).await;
    assert_eq!(unread(&phone, umum), None);
    phone.must_match(rani).await;

    // Whoever leaves hears nothing of it, and finds it again.
    let last = rani.act(removes(umum, rani.id)).await;
    phone.follow_to(&mut phone_live, last).await;
    assert_eq!(thread_mark(&phone, root), None);
    dewi.reply(umum, root).await;
    let last = rani.act(adds(umum, rani.id)).await;
    phone.follow_to(&mut phone_live, last).await;
    assert_eq!(thread_unread(&phone, root).unwrap().0, 1);
    phone.must_match(rani).await;
    laptop.follow_to(&mut laptop_live, last).await;
    assert_eq!(laptop.records, phone.records);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_is_meant_follows(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let followers = async |root| {
        let mut found = Vec::new();
        for person in [rani, dewi, budi] {
            let mark = thread_mark(&person.copy().await, root);
            if mark.is_some_and(|it| it.is_followed()) {
                found.push(person.id);
            }
        }
        found
    };
    let ask = async |body: &str| {
        let root = rani.say(umum, body).await;
        dewi.reply(umum, root).await;
        root
    };
    let both = [rani.id, dewi.id];
    let all = [rani.id, dewi.id, budi.id];
    assert_eq!(followers(ask("Siapa ikut?").await).await, both);
    assert_eq!(followers(ask("@Budi ikut?").await).await, all);
    assert_eq!(followers(ask("@kanal ikut?").await).await, all);
    // Who is there at this moment is written down nowhere.
    let root = ask("@sini ikut? budi@toko.test").await;
    assert_eq!(followers(root).await, both);
    // Called by a reply, or by one that is changed later.
    let reply = NewMessage {
        body: "@budi juga".to_owned(),
        ..replies(message_id(), umum, root)
    };
    let id = reply.id;
    rani.act(Command::SendMessage(reply)).await;
    assert_eq!(followers(root).await, all);
    assert_eq!(thread_unread(&budi.copy().await, root).unwrap().0, 1);
    let edit = |message, body: &str| Command::EditMessage {
        message,
        body: body.to_owned(),
    };
    // Nobody is taken out because a text changed.
    rani.act(edit(id, "Tidak jadi")).await;
    assert_eq!(followers(root).await, all);
    for is_root in [true, false] {
        let root = ask("Siapa ikut?").await;
        let reply = rani.reply(umum, root).await;
        let mut copy = budi.copy().await;
        let mut live = budi.follow(&copy).await;
        let message = if is_root { root } else { reply };
        let last = rani.act(edit(message, "Eh @Budi")).await;
        copy.follow_to(&mut live, last).await;
        assert_eq!(thread_unread(&copy, root).unwrap().0, 1);
        copy.must_match(budi).await;
    }
    // Someone who is not in the place is called in vain.
    let root = rani.say(keuangan, "@Budi lihat").await;
    dewi.reply(keuangan, root).await;
    let marks = "SELECT count(*) FROM thread_marks t WHERE NOT EXISTS (
        SELECT 1 FROM conversation_members i WHERE i.workspace_id = t.workspace_id
            AND i.conversation_id = t.conversation_id AND i.member_id = t.member_id)";
    assert_eq!(world.number(marks).await, 0);

    // The bell wins over everything, and over whatever comes later.
    let bell = |thread, is_followed| Command::FollowThread {
        thread,
        is_followed,
    };
    let root = ask("Siapa ikut?").await;
    dewi.act(bell(root, false)).await;
    dewi.reply(umum, root).await;
    budi.act(bell(root, true)).await;
    assert_eq!(followers(root).await, [rani.id, budi.id]);
    // He followed from the end on.
    let copy = budi.copy().await;
    assert_eq!(thread_unread(&copy, root), None);
    rani.reply(umum, root).await;
    assert_eq!(thread_unread(&budi.copy().await, root).unwrap().0, 1);
    // One can wait for the first answer too.
    let quiet = rani.say(umum, "Nanti kujawab").await;
    budi.act(bell(quiet, true)).await;
    assert!(thread_mark(&budi.copy().await, quiet).is_some());
    let line = rani.copy().await;
    let line = line
        .messages()
        .into_iter()
        .find(|it| matches!(it.content, inupm_protocol::MessageContent::Line { .. }));
    assert!(line.is_none());
}
