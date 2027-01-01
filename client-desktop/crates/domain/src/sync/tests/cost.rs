//! What a change costs in a workspace that has seen some years. Run with
//!
//! ```sh
//! cargo test -p inupm-domain --release -- --ignored --nocapture sync::tests::cost
//! ```

use std::time::{Duration, Instant};

use inupm_protocol as wire;
use wire::{
    Dates, Delivery, Message, MessageContent, Position, Priority, Rank, Record, Scope, Seq, Task,
    TaskDetails, TaskId, Timestamp,
};

use super::{
    MORNING, at,
    client::{Client, chat},
    draft,
    server::{self, DEWI, GENERAL, LUNCH, MONEY, RANI, STORE, Server},
};
use crate::{FieldKind, Group, Placement, Priority as Level, ProjectId, TaskStatus, sync::Replica};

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
    Message::new(
        wire::MessageId::new((1 << 40) + ix).expect("an ID"),
        server::conversation(chat),
        Position(ix + 1),
        server::member(if ix.is_multiple_of(3) { RANI } else { DEWI }),
        Timestamp::from_unix_millis(MORNING),
        MessageContent::Text {
            body: format!("Pesan nomor {ix} tentang stok di gudang dan pengiriman besok pagi"),
            is_edited: false,
        },
    )
}

/// As much as a well kept task has: some tags, a helper, steps, values, a part,
/// and a relation.
fn details(ix: u64, tags: &[wire::TagId], fields: &[wire::FieldId]) -> TaskDetails {
    let id = |ix| TaskId::new((1 << 41) + ix).expect("an ID");
    let steps = (0..6).map(|nth| wire::Step {
        id: wire::StepId::new((1 << 43) + ix * 6 + nth).expect("an ID"),
        text: format!("Langkah {nth} untuk rak"),
        is_done: nth < 2,
        owner: None,
        due: None,
    });
    let tag = |nth: u64| tags[usize::try_from(ix + nth).expect("small") % tags.len()];
    let values = fields.iter().map(|field| wire::ValueIn {
        field: *field,
        value: wire::FieldValue::Text {
            value: format!("Isi {ix}"),
        },
    });
    let (group, place) = (ix - ix % 5, ix % 5);
    let relation = match place {
        1 => Some((id(group + 2), wire::RelationKind::Blocks)),
        2 => Some((id(group + 1), wire::RelationKind::BlockedBy)),
        _ => None,
    };
    let relation = relation.map(|(other, kind)| wire::Relation {
        other,
        project: server::project(STORE),
        kind,
    });
    TaskDetails {
        whole: (place > 2).then(|| id(group)),
        helpers: vec![server::member(DEWI)],
        tags: vec![tag(0), tag(1), tag(2)],
        steps: steps.collect(),
        values: values.collect(),
        relations: relation.into_iter().collect(),
        ..TaskDetails::default()
    }
}

fn task(ix: u64, details: TaskDetails) -> Task {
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
        details,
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

/// What the tasks need to have details: tags and fields.
fn set_up(client: &mut Client, server: &mut Server) -> (Vec<wire::TagId>, Vec<wire::FieldId>) {
    client.act(|it| {
        for nth in 0..4 {
            let name = format!("Isian {nth}");
            it.add_field(ProjectId(STORE), &name, FieldKind::Text)
                .expect("free");
        }
        let first = it.create_task(&draft("Pertama", STORE)).expect("made");
        for nth in 0..40 {
            let tag = it.tag_named(&format!("tag {nth}")).expect("free");
            it.set_tagged(first, tag, true);
        }
    });
    client.settle(server);
    let tags: Vec<_> = client.replica.view.tags.keys().copied().collect();
    let fields = client.root.fields(ProjectId(STORE));
    let fields: Vec<_> = fields.filter_map(|it| it.id.on_wire()).collect();
    assert_eq!((tags.len(), fields.len()), (40, 4));
    (tags, fields)
}

#[test]
#[ignore = "a measurement, which means something only in a release build"]
fn one_change_among_many_records() {
    at(0);
    let mut server = Server::with_work();
    let mut client = Client::new(RANI, &server);
    let (tags, fields) = set_up(&mut client, &mut server);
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
    records.extend((0..TASKS).map(|ix| Record::Task(task(ix, details(ix, &tags, &fields)))));
    let step = client.replica.load(&mut client.root, all);
    assert!(step.expect("a sound snapshot").is_changed);
    assert_eq!(client.root.tasks.len() as u64, TASKS + 1);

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
    let step = measure("one step of a task", || {
        let id = ids[next() * 7 % ids.len()];
        assert!(root.add_step(id, "Periksa lagi"));
        timed(|| _ = replica.notice(root))
    });
    let tagged = measure("one tag of a task", || {
        let id = ids[next() * 7 % ids.len()];
        let tag = root.task(id).expect("it").tags[0];
        root.set_tagged(id, tag, false);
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
    for time in [nothing, field, order, step, tagged, message] {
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

fn item_at(ix: u64, raised: u64) -> wire::InboxItem {
    let about = message(ix);
    let at = Timestamp::from_unix_millis(MORNING + i64::try_from(ix).expect("small"));
    wire::InboxItem {
        id: wire::InboxItemId::new((1 << 44) + ix).expect("an ID"),
        reason: wire::InboxReason::Mention,
        source: wire::InboxSource::Message {
            conversation: about.conversation,
            message: about.id,
            thread: None,
        },
        from: server::member(DEWI),
        at,
        raised: Seq(raised),
        shown_at: at,
        later: None,
        is_read: false,
        is_cleared: false,
        rule: None,
        text: String::new(),
    }
}

#[test]
#[ignore = "a measurement, which means something only in a release build"]
fn an_inbox_with_a_thousand_items() {
    const ITEMS: u64 = 1_000;
    at(0);
    let mut server = Server::with_inbox();
    let mut client = Client::new(RANI, &server);
    client.settle(&mut server);
    let mut all = server.snapshot(RANI);
    for ix in 0..MESSAGES {
        let message = message(ix);
        let id = message.conversation;
        let mut scopes = all.scopes.iter_mut();
        let scope = scopes.find(|it| it.scope == Scope::Conversation { id });
        let records = &mut scope.expect("in sight").records;
        records.push(Record::Message(message));
    }
    let step = client.replica.load(&mut client.root, all);
    assert!(step.expect("a sound snapshot").is_changed);
    let (root, replica) = (&mut client.root, &mut client.replica);
    let mut seq = replica.cursor.0;
    let mut bring = |root: &mut _, replica: &mut Replica, items: std::ops::Range<u64>| {
        let raised = seq + 1;
        let records = items.map(|ix| Record::InboxItem(item_at(ix, raised)));
        let delivery = Delivery {
            from: Seq(seq),
            to: Seq(raised),
            records: records.collect(),
            ..Delivery::default()
        };
        seq = raised;
        timed(|| {
            let step = replica.deliver(root, delivery);
            assert!(step.expect("no gap").is_changed);
        })
    };
    println!("all of them at once: {:?}", bring(root, replica, 0..ITEMS));
    let nothing = measure("nothing changed", || timed(|| _ = replica.notice(root)));
    let mut ix = ITEMS;
    measure("a delivery with one item", || {
        ix += 1;
        bring(root, replica, ix - 1..ix)
    });
    let ids: Vec<_> = root.inbox().map(|it| it.id).collect();
    let mut left = ids.iter();
    let read = measure("one item read", || {
        assert!(root.set_inbox_read(*left.next().expect("enough"), true));
        timed(|| _ = replica.notice(root))
    });
    for time in [nothing, read] {
        assert!(time < MOST, "{time:?} is too much");
    }
}

fn doc(ix: u64, body: &str) -> [Record; 2] {
    let id = wire::DocId::new((1 << 45) + ix).expect("an ID");
    let comment = wire::DocCommentId::new((1 << 46) + ix).expect("an ID");
    let home = wire::DocHome::Channel {
        conversation: server::conversation(GENERAL),
    };
    let (author, at) = (server::member(DEWI), Timestamp::from_unix_millis(MORNING));
    let doc = wire::Doc {
        id,
        home,
        author,
        now: wire::DocVersion {
            number: 3,
            title: format!("Panduan {ix}"),
            body: body.into(),
            by: author,
            from: at,
            at,
            restored: None,
        },
        places: vec![wire::DocPlace { comment, part: 1 }],
    };
    let comment = wire::DocComment {
        id: comment,
        doc: id,
        home,
        author,
        at,
        body: "Masih benar?".into(),
        passage: Some("Baris".into()),
        answers: Vec::new(),
        resolved: None,
    };
    [Record::Doc(doc), Record::DocComment(comment)]
}

#[test]
#[ignore = "a measurement, which means something only in a release build"]
fn two_hundred_documents() {
    const DOCS: u64 = 200;
    at(0);
    let mut server = Server::with_docs();
    let mut client = Client::new(RANI, &server);
    client.settle(&mut server);
    let line = "Hitung isi rak lalu tulis hasilnya di sini. ".repeat(4);
    let lines = |count: usize| vec![line.trim_end(); count].join("\n");
    let (usual, longest) = (lines(100), lines(560));
    assert!(longest.len() > 95_000 && longest.len() <= wire::limits::DOC);
    let mut all = server.snapshot(RANI);
    let id = server::conversation(GENERAL);
    let mut scopes = all.scopes.iter_mut();
    let scope = scopes.find(|it| it.scope == Scope::Conversation { id });
    let records = &mut scope.expect("in sight").records;
    records.extend((0..DOCS).flat_map(|ix| doc(ix, if ix == 0 { &longest } else { &usual })));
    let loaded = timed(|| {
        let step = client.replica.load(&mut client.root, all);
        assert!(step.expect("a sound snapshot").is_changed);
    });
    println!("all of them at once: {loaded:?}");

    let (root, replica) = (&mut client.root, &mut client.replica);
    let ids: Vec<_> = root.docs.iter().map(|it| it.id).collect();
    let nothing = measure("nothing changed", || timed(|| _ = replica.notice(root)));
    let mut round = 0;
    let mut write = |name: &str, id: crate::DocId| {
        measure(name, || {
            round += 1;
            let doc = root.doc(id).expect("it");
            let (title, body) = (doc.title().clone(), format!("{} {round}", doc.body()));
            assert!(root.write_doc(id, &title, &body));
            timed(|| _ = replica.notice(root))
        })
    };
    let usual = write("a word in a usual document", ids[1]);
    let longest = write("a word in the longest one", ids[0]);
    println!("{} batches waited", replica.waiting());
    let mut seq = replica.cursor.0;
    measure("a delivery with one document", || {
        let ix = 2 + seq % 100;
        let mut records = doc(ix, &format!("baru {seq}\n{line}"));
        if let Record::Doc(it) = &mut records[0] {
            it.now.number = u32::try_from(seq + 4).expect("small");
        }
        let delivery = Delivery {
            from: Seq(seq),
            to: Seq(seq + 1),
            records: records.into(),
            ..Delivery::default()
        };
        seq += 1;
        timed(|| {
            let step = replica.deliver(root, delivery);
            assert!(step.expect("no gap").is_changed);
        })
    });
    let mut bytes = 0;
    measure("the content of the file", || {
        timed(|| bytes = replica.to_bytes().expect("a file").len())
    });
    println!("{bytes} bytes");
    assert!(nothing < MOST && usual < MOST, "{nothing:?} {usual:?}");
    println!("{longest:?} for the longest");
}

#[test]
#[ignore = "a measurement, which means something only in a release build"]
fn a_thousand_goals() {
    const GOALS: u64 = 1_000;
    const EACH: u64 = 20;
    at(0);
    let mut server = Server::with_goals();
    let mut client = Client::new(RANI, &server);
    client.settle(&mut server);
    let result = |ix| wire::ResultId::new((1 << 46) + ix).expect("an ID");
    let goal = |ix: u64, title: String| {
        Record::Goal(wire::Goal {
            id: wire::GoalId::new((1 << 45) + ix).expect("an ID"),
            title,
            owner: server::member(DEWI),
            quarter: wire::Quarter {
                year: 2027,
                number: 1,
            },
            results: (0..3)
                .map(|nth| wire::KeyResult {
                    id: result(ix * 3 + nth),
                    title: format!("Hasil {nth}"),
                    measure: wire::Measure::Number {
                        from: 0,
                        to: 9_000,
                        unit: "gudang".into(),
                    },
                })
                .collect(),
            projects: vec![server::project(STORE)],
            tasks: Vec::new(),
        })
    };
    let news = |ix: u64| {
        Record::CheckIn(wire::CheckIn {
            id: wire::CheckInId::new((1 << 47) + ix).expect("an ID"),
            goal: wire::GoalId::new((1 << 45) + ix / EACH).expect("an ID"),
            by: server::member(if ix.is_multiple_of(2) { RANI } else { DEWI }),
            at: Timestamp::from_unix_millis(MORNING + i64::try_from(ix).expect("small")),
            status: wire::GoalStatus::OnTrack,
            note: "Hitung isi rak, lalu tulis hasilnya di sini.".into(),
            values: vec![wire::ResultValue {
                result: result(ix / EACH * 3),
                value: 1_000,
            }],
        })
    };
    let mut all = server.snapshot(RANI);
    let mut scopes = all.scopes.iter_mut();
    let scope = scopes.find(|it| it.scope == Scope::Goals);
    let records = &mut scope.expect("in sight").records;
    records.extend((0..GOALS).map(|ix| goal(ix, format!("Target {ix}"))));
    records.extend((0..GOALS * EACH).map(news));
    let loaded = timed(|| {
        let step = client.replica.load(&mut client.root, all);
        assert!(step.expect("a sound snapshot").is_changed);
    });
    println!("all of them at once: {loaded:?}");

    let (root, replica) = (&mut client.root, &mut client.replica);
    let ids: Vec<_> = root.setup.goals.items.iter().map(|it| it.id).collect();
    assert_eq!(ids.len() as u64, GOALS);
    let nothing = measure("nothing changed", || timed(|| _ = replica.notice(root)));
    let message = measure("one new message", || {
        root.post(chat(GENERAL), "halo").expect("a message");
        timed(|| _ = replica.notice(root))
    });
    let mut round = 0;
    let said = measure("one check-in", || {
        round += 1;
        let said = root.check_in(ids[round], crate::GoalStatus::AtRisk, "halo", &[]);
        assert!(said.is_some());
        timed(|| _ = replica.notice(root))
    });
    let titled = measure("one title", || {
        round += 1;
        let mut plan = root.goal(ids[round]).expect("it").plan.clone();
        plan.title = format!("Judul {round}").into();
        assert!(root.save_goal(Some(ids[round]), plan).is_ok());
        timed(|| _ = replica.notice(root))
    });
    println!("{} batches waited", replica.waiting());
    let mut seq = replica.cursor.0;
    measure("a delivery with one goal", || {
        let delivery = Delivery {
            from: Seq(seq),
            to: Seq(seq + 1),
            records: vec![goal(seq % GOALS, format!("Baru {seq}"))],
            ..Delivery::default()
        };
        seq += 1;
        timed(|| _ = replica.deliver(root, delivery).expect("no gap"))
    });
    let mut bytes = 0;
    measure("the content of the file", || {
        timed(|| bytes = replica.to_bytes().expect("a file").len())
    });
    println!("{bytes} bytes");
    for time in [nothing, message, said, titled] {
        assert!(time < MOST, "{time:?} is too much");
    }
}

#[test]
#[ignore = "a measurement, which means something only in a release build"]
fn two_hundred_rules_and_many_messages() {
    const RULES: u64 = 200;
    at(0);
    let mut server = Server::with_rules();
    let mut client = Client::new(RANI, &server);
    client.settle(&mut server);
    let id = |ix: u64| wire::RuleId::new((1 << 45) + ix).expect("an ID");
    let rule = |ix: u64, name: String| wire::Rule {
        id: id(ix),
        plan: wire::RulePlan {
            name,
            home: wire::RuleHome::Channel {
                conversation: server::conversation(GENERAL),
            },
            trigger: wire::RuleTrigger::Words {
                words: vec!["stok".into(), "gudang".into()],
            },
            conditions: Vec::new(),
            deeds: vec![wire::RuleDeed::Post {
                conversation: server::conversation(GENERAL),
                text: "Tolong hitung isi rak, lalu tulis hasilnya.".into(),
            }],
        },
        by: server::member(RANI),
        at: Timestamp::from_unix_millis(MORNING),
        runs_as: server::member(DEWI),
        is_on: true,
        last_run: None,
    };
    let mut all = server.snapshot(RANI);
    for ix in 0..MESSAGES {
        let mut message = message(ix);
        // One in ten is from a rule.
        if ix % 10 == 2 {
            message.rule = Some(wire::ByRule {
                id: id(ix % RULES),
                name: format!("Aturan {}", ix % RULES),
            });
        }
        let conversation = message.conversation;
        let mut scopes = all.scopes.iter_mut();
        let scope = scopes.find(|it| it.scope == Scope::Conversation { id: conversation });
        let records = &mut scope.expect("in sight").records;
        records.push(Record::Message(message));
    }
    let home = server::conversation(GENERAL);
    let mut scopes = all.scopes.iter_mut();
    let scope = scopes.find(|it| it.scope == Scope::Conversation { id: home });
    let records = &mut scope.expect("in sight").records;
    records.extend((0..RULES).map(|ix| Record::Rule(rule(ix, format!("Aturan {ix}")))));
    let loaded = timed(|| {
        let step = client.replica.load(&mut client.root, all);
        assert!(step.expect("a sound snapshot").is_changed);
    });
    println!("all of it at once: {loaded:?}");

    let (root, replica) = (&mut client.root, &mut client.replica);
    let ids: Vec<_> = root.rules().map(|it| it.id).collect();
    assert_eq!(ids.len() as u64, RULES);
    let nothing = measure("nothing changed", || timed(|| _ = replica.notice(root)));
    let message = measure("one new message", || {
        root.post(chat(GENERAL), "halo").expect("a message");
        timed(|| _ = replica.notice(root))
    });
    let mut round = 0;
    let named = measure("one name of a rule", || {
        let id = ids[round % ids.len()];
        round += 1;
        let mut plan = root.rule(id).expect("it").plan.clone();
        plan.name = format!("Aturan baru {round}").into();
        assert!(root.edit_rule(id, &plan).is_ok());
        timed(|| _ = replica.notice(root))
    });
    assert!(replica.waiting() >= 200, "every name became a change");
    let mut seq = replica.cursor.0;
    let mut told = |name: &str, record: &dyn Fn(u64) -> Record| {
        measure(name, || {
            let delivery = Delivery {
                from: Seq(seq),
                to: Seq(seq + 1),
                records: vec![record(seq)],
                ..Delivery::default()
            };
            seq += 1;
            timed(|| _ = replica.deliver(root, delivery).expect("no gap"))
        })
    };
    told(
        "a delivery with one message, and everything waiting",
        &|seq| {
            let mut news = message_at(seq);
            news.position = Position(MESSAGES + seq);
            Record::Message(news)
        },
    );
    told("a delivery with one rule, and everything waiting", &|seq| {
        Record::Rule(rule(seq % RULES, format!("Dari server {seq}")))
    });
    for time in [nothing, message, named] {
        assert!(time < MOST, "{time:?} is too much");
    }
}
