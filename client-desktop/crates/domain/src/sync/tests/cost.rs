//! What a change costs in a workspace that has seen some years. Run with
//!
//! ```sh
//! cargo test -p inupm-domain --release -- --ignored --nocapture sync::tests::cost
//! ```

use std::time::{Duration, Instant};

use inupm_protocol as wire;
use wire::{
    Dates, Delivery, Message, MessageContent, Position, Priority, Rank, Record, Scope, Seq, Task,
    TaskId, Timestamp,
};

use super::{
    MORNING, at,
    client::{Client, chat},
    server::{self, DEWI, GENERAL, LUNCH, MONEY, RANI, STORE, Server},
};
use crate::{Group, Placement, Priority as Level, TaskStatus};

const MESSAGES: u64 = 10_000;
const TASKS: u64 = 5_000;
/// Above this, changes would have to be marked where they happen.
const MOST: Duration = Duration::from_millis(2);

fn message(ix: u64) -> Message {
    // Most of them in one channel, which is the worst case for a list.
    let chat = match ix % 10 {
        0 => MONEY,
        1 => LUNCH,
        _ => GENERAL,
    };
    Message {
        id: wire::MessageId::new((1 << 40) + ix).expect("an ID"),
        conversation: server::conversation(chat),
        position: Position(ix + 1),
        author: server::member(if ix.is_multiple_of(3) { RANI } else { DEWI }),
        at: Timestamp::from_unix_millis(MORNING),
        content: MessageContent::Text {
            body: format!("Pesan nomor {ix} tentang stok di gudang dan pengiriman besok pagi"),
            is_edited: false,
        },
    }
}

fn task(ix: u64) -> Task {
    let number = u32::try_from(ix + 1).expect("small");
    Task {
        id: TaskId::new((1 << 41) + ix).expect("an ID"),
        project: server::project(STORE),
        number,
        title: format!("Tugas nomor {ix} untuk gudang"),
        description: "Hitung isi rak, lalu tulis hasilnya di sini. ".repeat(4),
        stage: server::stage(STORE, ix % 5),
        priority: Priority::Normal,
        owner: server::member(RANI),
        dates: Dates::default(),
        rank: Rank(i64::from(number) * Rank::GAP),
        created_by: server::member(DEWI),
        created_at: Timestamp::from_unix_millis(MORNING),
    }
}

/// The middle and the worst of many runs.
fn measure(name: &str, mut run: impl FnMut() -> Duration) -> Duration {
    let mut times: Vec<_> = (0..200).map(|_| run()).collect();
    times.sort();
    let (middle, worst) = (times[times.len() / 2], times[times.len() - 1]);
    println!("{name}: {middle:?}, at worst {worst:?}");
    middle
}

fn timed(act: impl FnOnce()) -> Duration {
    let start = Instant::now();
    act();
    start.elapsed()
}

#[test]
#[ignore = "a measurement, which means something only in a release build"]
fn one_change_among_many_records() {
    at(0);
    let server = Server::new();
    let mut client = Client::new(RANI, &server);
    let mut all = server.snapshot(RANI);
    for ix in 0..MESSAGES {
        let message = message(ix);
        let id = message.conversation;
        let mut scopes = all.scopes.iter_mut();
        let scope = scopes.find(|it| it.scope == Scope::Conversation { id });
        let records = &mut scope.expect("in sight").records;
        records.push(Record::Message(message));
    }
    let id = server::project(STORE);
    let mut scopes = all.scopes.iter_mut();
    let scope = scopes.find(|it| it.scope == Scope::Project { id });
    let records = &mut scope.expect("in sight").records;
    records.extend((0..TASKS).map(|ix| Record::Task(task(ix))));
    let step = client.replica.load(&mut client.root, all);
    assert!(step.expect("a sound snapshot").is_changed);
    assert_eq!(client.root.tasks.len() as u64, TASKS);

    let (root, replica) = (&mut client.root, &mut client.replica);
    let nothing = measure("nothing changed", || timed(|| _ = replica.notice(root)));
    let ids = root.task_order.clone();
    let mut round = 0;
    let mut next = || {
        round += 1;
        round
    };
    let field = measure("one field of a task", || {
        let to = [Level::High, Level::Urgent][next() % 2];
        assert!(root.set_task_priority(ids[next() * 7 % ids.len()], to));
        timed(|| _ = replica.notice(root))
    });
    let open = Group::Status(TaskStatus::NotStarted);
    let order = measure("one task from the bottom to the top", || {
        let last = *root.task_order.last().expect("some");
        let first = root.task_order[0];
        root.move_task(last, open, Placement::Before(first));
        timed(|| _ = replica.notice(root))
    });
    let message = measure("one new message", || {
        root.post(chat(GENERAL), "halo").expect("a message");
        timed(|| _ = replica.notice(root))
    });
    let waiting = replica.waiting();
    let mut seq = replica.cursor.0;
    measure(
        "a delivery with one message, and everything still waiting",
        || {
            let mut news = message_at(seq);
            news.position = Position(MESSAGES + seq);
            let delivery = Delivery {
                from: Seq(seq),
                to: Seq(seq + 1),
                records: vec![Record::Message(news)],
                ..Delivery::default()
            };
            seq += 1;
            timed(|| {
                let step = replica.deliver(root, delivery);
                assert!(step.expect("no gap").is_changed);
            })
        },
    );
    println!("{waiting} batches waited");
    let mut bytes = 0;
    measure("the content of the file", || {
        timed(|| bytes = replica.to_bytes().expect("a file").len())
    });
    println!("{bytes} bytes");
    for time in [nothing, field, order, message] {
        assert!(time < MOST, "{time:?} is too much");
    }
}

fn message_at(seq: u64) -> Message {
    Message {
        id: wire::MessageId::new((1 << 42) + seq).expect("an ID"),
        conversation: server::conversation(GENERAL),
        ..message(2)
    }
}
