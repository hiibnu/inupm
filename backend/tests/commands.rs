//! What each command does, once, and what it refuses.
#![cfg(debug_assertions)]

mod common;

use common::*;
use inupm_protocol::{
    ChatLine, Command, Dates, Day, Due, MemberId, MessageContent, MinuteOfDay, Outcome, Position,
    Priority, RecordKey, Refusal, RefusalReason, Scope, Seq, TaskField, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn texts(copy: &Copy) -> Vec<&str> {
    let messages = copy.messages().into_iter();
    messages
        .filter_map(|it| match &it.content {
            MessageContent::Text { body, .. } => Some(body.as_str()),
            _ => None,
        })
        .collect()
}

fn lines(copy: &Copy) -> Vec<&ChatLine> {
    let messages = copy.messages().into_iter();
    messages
        .filter_map(|it| match &it.content {
            MessageContent::Line { line } => Some(line),
            _ => None,
        })
        .collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_batch_sent_again_counts_once(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let sent = batch(vec![says(message_id(), umum, "Rak sudah datang")]);

    // Before the first answer exists: all of them wait for the same lock.
    let lock = world.hold().await;
    let (answers, ()) = tokio::join!(
        async {
            tokio::join!(
                world.rani.post(&sent),
                world.rani.post(&sent),
                world.rani.post(&sent)
            )
        },
        async {
            world.wait_for_blocked(3).await;
            lock.commit().await.unwrap();
        }
    );
    assert_eq!(answers.0.0, 200);
    assert_eq!(answers.0, answers.1);
    assert_eq!(answers.0, answers.2);

    // Long after it, with something else in between.
    world.dewi.say(umum, "Terima kasih").await;
    assert_eq!(world.rani.post(&sent).await, answers.0);
    let copy = world.rani.copy().await;
    assert_eq!(texts(&copy), ["Rak sudah datang", "Terima kasih"]);
    assert_eq!(copy.cursor, Seq(2));

    // The ID of a batch belongs to the member.
    let same_id = inupm_protocol::Batch {
        id: sent.id,
        commands: vec![says(message_id(), umum, "Sama-sama")],
    };
    assert_eq!(world.dewi.send(&same_id).await.seq, Seq(3));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_refusal_stays_even_if_it_would_work_by_now(pool: PgPool) {
    let world = World::new(pool).await;
    let keuangan = world.rani.channel("keuangan").await;
    let sent = batch(vec![says(message_id(), keuangan, "Halo")]);
    let first = world.budi.post(&sent).await;
    world
        .rani
        .act(Command::AddToChannel {
            conversation: keuangan,
            members: vec![world.budi.id],
        })
        .await;
    assert_eq!(world.budi.post(&sent).await, first);
    world.budi.say(keuangan, "Halo lagi").await;
    assert_eq!(texts(&world.budi.copy().await), ["Halo lagi"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn one_refused_command_takes_back_the_whole_batch(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let gudang = world.rani.project("Gudang").await;
    let before = world.rani.copy().await;
    let sent = batch(vec![
        Command::CreateTask(new_task(gudang, "Pesan rak", world.rani.id)),
        says(message_id(), umum, "Sudah kupesan"),
        Command::DeleteTask { task: task_id() },
        Command::Unknown,
    ]);
    let answer = world.rani.send(&sent).await;
    let refusal = Refusal {
        command: 2,
        reason: UNAVAILABLE,
    };
    assert_eq!(answer.outcome, Outcome::Refused(refusal));
    assert_eq!(answer.seq, before.cursor);
    before.must_match(&world.rani).await;

    // Neither the number nor the position was used up.
    world.rani.say(umum, "Satu").await;
    let task = world.rani.plan(gudang, "Satu").await;
    let copy = world.rani.copy().await;
    assert_eq!(copy.messages()[0].position, Position(1));
    assert_eq!(copy.task(task).unwrap().number, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_changes_nothing_has_no_number(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let message = rani.say(umum, "Halo").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let second = rani.plan(gudang, "Kedua").await;
    let seen = Position(1);
    rani.act(Command::MarkRead {
        conversation: umum,
        seen,
    })
    .await;
    let copy = rani.copy().await;

    let made_and_deleted = new_task(gudang, "Sebentar", rani.id);
    let nothing = vec![
        Command::EditMessage {
            message,
            body: "  Halo \n".to_owned(),
        },
        Command::RestoreMessage { message },
        Command::MarkRead {
            conversation: umum,
            seen: Position(0),
        },
        Command::MarkRead {
            conversation: umum,
            seen,
        },
        sets(task, title(" Pesan   rak ")),
        sets(
            task,
            TaskField::Priority {
                value: Priority::Normal,
            },
        ),
        sets(
            task,
            TaskField::Dates {
                value: Dates::default(),
            },
        ),
        Command::ChangeTask {
            task,
            to: title("Batal"),
            only_if: Some(title("Yang lain")),
        },
        // New tasks without a place come first.
        Command::PlaceTask {
            task: second,
            after: None,
        },
        Command::PlaceTask {
            task,
            after: Some(second),
        },
        Command::RestoreTask { task },
        Command::AddToChannel {
            conversation: umum,
            members: vec![world.dewi.id, rani.id],
        },
    ];
    for command in nothing {
        assert_eq!(rani.act(command.clone()).await, copy.cursor, "{command:?}");
    }
    let id = made_and_deleted.id;
    let sent = batch(vec![
        Command::CreateTask(made_and_deleted),
        Command::DeleteTask { task: id },
    ]);
    assert_eq!(rani.send(&sent).await.seq, copy.cursor);
    copy.must_match(rani).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_message_is_written_changed_deleted_and_back(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let id = rani.say(umum, "  Halo\nsemua ").await;
    world.dewi.say(umum, "Hai").await;
    rani.act(Command::EditMessage {
        message: id,
        body: "Halo".to_owned(),
    })
    .await;
    rani.act(Command::DeleteMessage { message: id }).await;
    assert_eq!(rani.copy().await.messages().len(), 1);
    let edit = Command::EditMessage {
        message: id,
        body: "Lagi".to_owned(),
    };
    assert_eq!(rani.try_to(edit).await, refused(UNAVAILABLE));
    rani.act(Command::RestoreMessage { message: id }).await;

    let copy = rani.copy().await;
    let first = copy.messages()[0];
    assert_eq!(
        (first.id, first.position, first.author),
        (id, Position(1), rani.id)
    );
    let content = MessageContent::Text {
        body: "Halo".to_owned(),
        is_edited: true,
    };
    assert_eq!(first.content, content);

    rani.act(Command::DeleteMessage { message: id }).await;
    world
        .sql(
            "UPDATE messages SET deleted_at = now() - interval '31 days'
            WHERE workspace_id = $1 AND id = $2",
            id,
        )
        .await;
    let restore = Command::RestoreMessage { message: id };
    assert_eq!(rani.try_to(restore).await, refused(UNAVAILABLE));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_holds_what_was_set(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let day = |it| Day::new(it).unwrap();
    let dates = Dates {
        start: Some(day(20_800)),
        due: Some(Due {
            day: day(20_800),
            minute: MinuteOfDay::new(1439),
        }),
    };
    let mut new = new_task(gudang, "Pesan  rak", world.dewi.id);
    new.description = " Dua \n lantai ".to_owned();
    new.dates = dates;
    new.priority = Priority::High;
    let id = new.id;
    rani.act(Command::CreateTask(new)).await;
    let copy = rani.copy().await;
    let task = copy.task(id).unwrap();
    assert_eq!(task.title, "Pesan rak");
    assert_eq!(task.description, "Dua \n lantai");
    assert_eq!((task.dates, task.priority), (dates, Priority::High));
    assert_eq!((task.owner, task.created_by), (world.dewi.id, rani.id));

    let last_day = Dates {
        start: None,
        due: Some(Due {
            day: Day::LAST,
            minute: None,
        }),
    };
    let fields = [
        title("Beli rak"),
        TaskField::Description {
            value: String::new(),
        },
        TaskField::Stage {
            value: stage(gudang, 4),
        },
        TaskField::Priority {
            value: Priority::Urgent,
        },
        TaskField::Owner {
            value: world.budi.id,
        },
        TaskField::Dates { value: last_day },
    ];
    for field in fields {
        world.dewi.act(sets(id, field)).await;
    }
    let copy = rani.copy().await;
    let task = copy.task(id).unwrap();
    assert_eq!(
        (task.title.as_str(), task.description.as_str()),
        ("Beli rak", "")
    );
    assert_eq!((task.stage, task.owner), (stage(gudang, 4), world.budi.id));
    assert_eq!((task.priority, task.dates), (Priority::Urgent, last_day));

    rani.act(Command::DeleteTask { task: id }).await;
    assert!(rani.copy().await.task(id).is_none());
    assert_eq!(
        rani.try_to(sets(id, title("X"))).await,
        refused(UNAVAILABLE)
    );
    rani.act(Command::RestoreTask { task: id }).await;
    assert_eq!(rani.copy().await.task(id), copy.task(id));
    // A number is never given out twice.
    rani.act(Command::DeleteTask { task: id }).await;
    let next = rani.plan(gudang, "Berikut").await;
    assert_eq!(rani.copy().await.task(next).unwrap().number, 2);
    world
        .sql(
            "UPDATE tasks SET deleted_at = now() - interval '31 days'
            WHERE workspace_id = $1 AND id = $2",
            id,
        )
        .await;
    let restore = Command::RestoreTask { task: id };
    assert_eq!(rani.try_to(restore).await, refused(UNAVAILABLE));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_undo_leaves_the_change_of_someone_else(pool: PgPool) {
    let world = World::new(pool).await;
    let gudang = world.rani.project("Gudang").await;
    let task = world.rani.plan(gudang, "Pesan rak").await;
    let priority = |value| TaskField::Priority { value };
    let undo = Command::ChangeTask {
        task,
        to: priority(Priority::Normal),
        only_if: Some(priority(Priority::Urgent)),
    };
    let now = async || world.rani.copy().await.task(task).unwrap().priority;

    world.rani.act(sets(task, priority(Priority::Urgent))).await;
    world.dewi.act(sets(task, priority(Priority::High))).await;
    world.rani.act(undo.clone()).await;
    assert_eq!(now().await, Priority::High);

    world.rani.act(sets(task, priority(Priority::Urgent))).await;
    world.rani.act(undo).await;
    assert_eq!(now().await, Priority::Normal);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_makes_no_sense_is_invalid(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let message = rani.say(umum, "Halo").await;
    let new = new_task(gudang, "Rak", rani.id);
    let backwards = Dates {
        start: Day::new(2),
        due: Day::new(1).map(|day| Due { day, minute: None }),
    };
    let many: Vec<_> = (1..=201).map(|it| MemberId::new(it).unwrap()).collect();
    let invalid = vec![
        says(message_id(), umum, " \n "),
        says(message_id(), umum, "a\0b"),
        says(message_id(), umum, &"é".repeat(limits::MESSAGE + 1)),
        Command::EditMessage {
            message,
            body: String::new(),
        },
        Command::CreateTask(inupm_protocol::NewTask {
            title: " ".to_owned(),
            ..new.clone()
        }),
        Command::CreateTask(inupm_protocol::NewTask {
            dates: backwards,
            ..new.clone()
        }),
        Command::CreateTask(inupm_protocol::NewTask {
            after: Some(new.id),
            ..new.clone()
        }),
        sets(task, title("")),
        sets(task, title(&"x".repeat(limits::TASK_TITLE + 1))),
        sets(task, TaskField::Dates { value: backwards }),
        Command::ChangeTask {
            task,
            to: title("X"),
            only_if: Some(TaskField::Owner { value: rani.id }),
        },
        Command::PlaceTask {
            task,
            after: Some(task),
        },
        Command::AddToChannel {
            conversation: umum,
            members: vec![],
        },
        Command::AddToChannel {
            conversation: umum,
            members: many,
        },
    ];
    for command in invalid {
        let outcome = rani.try_to(command.clone()).await;
        assert_eq!(outcome, refused(INVALID), "{command:?}");
    }
    let unsupported = [
        Command::Unknown,
        sets(task, TaskField::Unknown),
        sets(
            task,
            TaskField::Priority {
                value: Priority::Unknown,
            },
        ),
        Command::CreateTask(inupm_protocol::NewTask {
            priority: Priority::Unknown,
            ..new
        }),
    ];
    for command in unsupported {
        let outcome = rani.try_to(command.clone()).await;
        let expected = refused(RefusalReason::Unsupported);
        assert_eq!(outcome, expected, "{command:?}");
    }
    // The longest text that fits.
    rani.say(umum, &"é".repeat(limits::MESSAGE)).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn tasks_go_where_they_are_put_even_without_room(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let pribadi = rani.project("Pribadi").await;
    let last = rani.plan(gudang, "Akhir").await;
    let hidden = rani.plan(pribadi, "Rahasia").await;
    let first = rani.plan(gudang, "Awal").await;
    let mut dewi = world.dewi.copy().await;
    let mut live = world.dewi.follow(&dewi).await;

    // Always into the same place, until halving the gap finds none.
    let mut expected = vec![first, hidden, last];
    for nth in 0..40 {
        let mut new = new_task(gudang, &format!("Ke-{nth}"), rani.id);
        new.after = Some(first);
        expected.insert(1, new.id);
        rani.act(Command::CreateTask(new)).await;
    }
    let order = |copy: &Copy| copy.tasks().iter().map(|it| it.id).collect::<Vec<_>>();
    let copy = rani.copy().await;
    assert_eq!(order(&copy), expected);
    dewi.follow_to(&mut live, copy.cursor).await;
    dewi.must_match(&world.dewi).await;
    let seen: Vec<_> = expected
        .iter()
        .copied()
        .filter(|it| *it != hidden)
        .collect();
    assert_eq!(order(&dewi), seen);

    // After a deleted one, which keeps its place.
    rani.act(Command::DeleteTask { task: expected[5] }).await;
    rani.act(Command::PlaceTask {
        task: last,
        after: Some(expected[5]),
    })
    .await;
    rani.act(Command::RestoreTask { task: expected[5] }).await;
    expected.retain(|it| *it != last);
    expected.insert(6, last);
    assert_eq!(order(&rani.copy().await), expected);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_channel_always_has_someone_who_leads_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let leave = |member| Command::RemoveFromChannel {
        conversation: umum,
        member,
    };
    let join = |member| Command::AddToChannel {
        conversation: umum,
        members: vec![member],
    };
    let people = async || {
        let copy = rani.copy().await;
        let channel = copy.conversations().find(|it| it.id == umum).unwrap();
        (channel.members.clone(), channel.managers.clone())
    };

    assert_eq!(dewi.try_to(leave(budi.id)).await, refused(UNAVAILABLE));
    rani.act(leave(budi.id)).await;
    rani.act(leave(rani.id)).await;
    assert_eq!(people().await, (vec![dewi.id], vec![dewi.id]));
    budi.act(join(budi.id)).await;
    // Who comes back stands at the end, and does not lead any more.
    rani.act(join(rani.id)).await;
    assert_eq!(people().await.0, [dewi.id, budi.id, rani.id]);
    assert_eq!(people().await.1, [dewi.id]);
    for person in [dewi, budi, rani] {
        person.act(leave(person.id)).await;
    }
    assert_eq!(people().await, (vec![], vec![]));
    budi.act(join(budi.id)).await;
    assert_eq!(people().await, (vec![budi.id], vec![budi.id]));

    let manager = |member| ChatLine::Manager {
        member,
        is_manager: true,
    };
    let expected = [
        ChatLine::Removed { member: budi.id },
        manager(dewi.id),
        ChatLine::Left,
        ChatLine::Joined,
        ChatLine::Joined,
        manager(budi.id),
        ChatLine::Left,
        manager(rani.id),
        ChatLine::Left,
        ChatLine::Left,
        ChatLine::Joined,
    ];
    let copy = budi.copy().await;
    assert_eq!(lines(&copy), expected.iter().collect::<Vec<_>>());
    // Nothing from before is unread.
    let mark = copy
        .records
        .get(&RecordKey::ReadMark { conversation: umum });
    let Some(inupm_protocol::Record::ReadMark(mark)) = mark else {
        panic!("a member has a mark");
    };
    assert_eq!(mark.seen, Position(11));

    // The last one cannot leave a private channel, or nobody could ever open it.
    let keuangan = rani.channel("keuangan").await;
    let leave = |member| Command::RemoveFromChannel {
        conversation: keuangan,
        member,
    };
    dewi.act(leave(dewi.id)).await;
    assert_eq!(rani.try_to(leave(rani.id)).await, refused(UNAVAILABLE));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_command_checks_the_rights(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let pribadi = rani.project("Pribadi").await;
    let message = rani.say(umum, "Halo").await;
    let task = rani.plan(gudang, "Pesan rak").await;
    let add = |members| Command::AddToChannel {
        conversation: umum,
        members,
    };
    let edit = |body: &str| Command::EditMessage {
        message,
        body: body.to_owned(),
    };
    let own = |value| TaskField::Owner { value };

    // Of someone else.
    for command in [
        edit("Bukan aku"),
        Command::DeleteMessage { message },
        Command::RestoreMessage { message },
    ] {
        assert_eq!(dewi.try_to(command).await, refused(UNAVAILABLE));
    }
    // What does not fit.
    let private = rani.plan(pribadi, "Rahasia").await;
    let foreign = [
        sets(private, own(dewi.id)),
        sets(task, own(world.sari.id)),
        sets(
            task,
            TaskField::Stage {
                value: stage(pribadi, 1),
            },
        ),
        Command::CreateTask(new_task(pribadi, "X", dewi.id)),
        add(vec![world.sari.id]),
    ];
    for command in foreign {
        let outcome = rani.try_to(command.clone()).await;
        assert_eq!(outcome, refused(UNAVAILABLE), "{command:?}");
    }

    // Only managers post.
    world
        .sql(
            "UPDATE conversations SET posting = 'managers' WHERE workspace_id = $1 AND id = $2",
            umum,
        )
        .await;
    let post = || says(message_id(), umum, "Boleh?");
    assert_eq!(dewi.try_to(post()).await, refused(UNAVAILABLE));
    rani.act(post()).await;

    // A guest in the channel writes, but brings nobody.
    world
        .sql(
            "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2",
            budi.id,
        )
        .await;
    budi.act(Command::RemoveFromChannel {
        conversation: umum,
        member: budi.id,
    })
    .await;
    assert_eq!(budi.try_to(add(vec![budi.id])).await, refused(UNAVAILABLE));
    rani.act(add(vec![budi.id])).await;
    dewi.act(Command::RemoveFromChannel {
        conversation: umum,
        member: dewi.id,
    })
    .await;
    assert_eq!(budi.try_to(add(vec![dewi.id])).await, refused(UNAVAILABLE));

    // Archived. One shared project always stays open.
    world
        .run(
            "INSERT INTO projects (workspace_id, id, name, prefix)
            SELECT workspace_id, 1, 'Toko', 'TK' FROM projects WHERE name = 'Gudang'",
        )
        .await;
    world
        .sql(
            "UPDATE conversations SET is_archived = true, posting = 'everyone'
            WHERE workspace_id = $1 AND id = $2",
            umum,
        )
        .await;
    world
        .sql(
            "UPDATE projects SET is_archived = true WHERE workspace_id = $1 AND id = $2",
            gudang,
        )
        .await;
    for command in [
        post(),
        edit("Lagi"),
        Command::DeleteMessage { message },
        add(vec![dewi.id]),
        Command::RemoveFromChannel {
            conversation: umum,
            member: rani.id,
        },
        sets(task, title("Lagi")),
        Command::PlaceTask { task, after: None },
        Command::DeleteTask { task },
        Command::RestoreTask { task },
        Command::CreateTask(new_task(gudang, "X", rani.id)),
    ] {
        let outcome = rani.try_to(command.clone()).await;
        assert_eq!(outcome, refused(UNAVAILABLE), "{command:?}");
    }
    // Reading goes on, and a place next to an archived task is still a place.
    rani.act(Command::MarkRead {
        conversation: umum,
        seen: Position(u64::MAX),
    })
    .await;
    rani.act(Command::PlaceTask {
        task: private,
        after: Some(task),
    })
    .await;
    assert!(rani.copy().await.has(Scope::Project { id: gudang }));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn someone_who_left_the_company_never_leads(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let leave = |conversation, member| Command::RemoveFromChannel {
        conversation,
        member,
    };
    let managers = async |person: &Person, id| {
        let copy = person.copy().await;
        let channel = copy.conversations().find(|it| it.id == id).cloned();
        channel.unwrap().managers
    };
    // Dewi came right after Rani in both, and is not in the company any more.
    world
        .sql(
            "UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2",
            dewi.id,
        )
        .await;
    rani.act(leave(umum, rani.id)).await;
    assert_eq!(managers(budi, umum).await, [budi.id]);
    // Nobody could ever open it again.
    let last = rani.try_to(leave(keuangan, rani.id)).await;
    assert_eq!(last, refused(UNAVAILABLE));

    // A channel whose only manager left the company has nobody who leads it.
    world
        .sql(
            "UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2",
            budi.id,
        )
        .await;
    let join = Command::AddToChannel {
        conversation: umum,
        members: vec![rani.id],
    };
    rani.act(join).await;
    assert!(managers(rani, umum).await.contains(&rani.id));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn one_id_with_two_contents_counts_as_the_first(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let one = batch(vec![says(message_id(), umum, "Satu")]);
    let two = inupm_protocol::Batch {
        id: one.id,
        // Would be refused if anyone looked at it.
        commands: vec![says(message_id(), umum, "Dua"), Command::Unknown],
    };
    let lock = world.hold().await;
    let (first, second, ()) = tokio::join!(
        world.rani.post(&one),
        async {
            world.wait_for_blocked(1).await;
            world.rani.post(&two).await
        },
        async {
            world.wait_for_blocked(2).await;
            lock.commit().await.unwrap();
        }
    );
    assert_eq!(first, second);
    assert_eq!(texts(&world.rani.copy().await), ["Satu"]);
}
