//! That nobody ever learns of what they may not see.
#![cfg(debug_assertions)]

mod common;

use common::*;
use inupm_protocol::{
    Answer, Command, ConversationId, MessageId, Position, ProjectId, TaskId, http,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// Everything that can be asked about a place, a message, and a task.
fn probes(
    conversation: ConversationId,
    message: MessageId,
    project: ProjectId,
    task: TaskId,
    me: &Person,
    mine: TaskId,
) -> Vec<Command> {
    vec![
        says(message_id(), conversation, "Halo"),
        Command::EditMessage {
            message,
            body: "Halo".to_owned(),
        },
        Command::DeleteMessage { message },
        Command::RestoreMessage { message },
        Command::MarkRead {
            conversation,
            seen: Position(1),
        },
        Command::AddToChannel {
            conversation,
            members: vec![me.id],
        },
        Command::RemoveFromChannel {
            conversation,
            member: me.id,
        },
        Command::CreateTask(new_task(project, "Halo", me.id)),
        sets(task, title("Halo")),
        Command::ChangeTask {
            task,
            to: title("Halo"),
            only_if: Some(title("Rahasia")),
        },
        Command::PlaceTask { task, after: None },
        Command::PlaceTask {
            task: mine,
            after: Some(task),
        },
        Command::DeleteTask { task },
        Command::RestoreTask { task },
    ]
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn hidden_and_missing_look_the_same(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let keuangan = rani.channel("keuangan").await;
    let umum = rani.channel("umum").await;
    let pribadi = rani.project("Pribadi").await;
    let gudang = rani.project("Gudang").await;
    let message = rani.say(keuangan, "Rahasia gaji").await;
    let task = rani.plan(pribadi, "Rahasia").await;
    let mine = budi.plan(gudang, "Biasa").await;
    let sari_channel = world.sari.channel("umum").await;
    let sari_project = world.sari.project("Lain").await;
    let sari_message = world.sari.say(sari_channel, "Rahasia dagang").await;
    let sari_task = world.sari.plan(sari_project, "Rahasia dagang").await;
    let truth = rani.copy().await;

    let missing = probes(
        ConversationId::new(1).unwrap(),
        message_id(),
        ProjectId::new(1).unwrap(),
        task_id(),
        budi,
        mine,
    );
    let hidden = probes(keuangan, message, pribadi, task, budi, mine);
    let foreign = probes(
        sari_channel,
        sari_message,
        sari_project,
        sari_task,
        budi,
        mine,
    );
    for ((missing, hidden), foreign) in missing.into_iter().zip(hidden).zip(foreign) {
        // The same batch ID each time would only repeat the first answer.
        let mut answers = Vec::new();
        for command in [missing, hidden, foreign] {
            let sent = batch(vec![command.clone()]);
            let (status, body) = budi.post(&sent).await;
            assert_eq!(status, 200);
            let answer: Answer = serde_json::from_str(&body).unwrap();
            assert_eq!(answer.outcome, refused(UNAVAILABLE), "{command:?}");
            answers.push(body.replace(&sent.id.to_string(), ""));
        }
        assert_eq!(answers[0], answers[1]);
        assert_eq!(answers[0], answers[2]);
    }

    // An ID that is taken by something hidden, visible, or deleted.
    let visible = rani.say(umum, "Halo").await;
    let deleted = rani.say(umum, "Hilang").await;
    rani.act(Command::DeleteMessage { message: deleted }).await;
    for id in [message, visible, deleted] {
        let taken = says(id, umum, "Halo");
        assert_eq!(budi.try_to(taken).await, refused(UNAVAILABLE));
    }
    for id in [task, mine] {
        let mut taken = new_task(gudang, "Halo", budi.id);
        taken.id = id;
        let taken = Command::CreateTask(taken);
        assert_eq!(budi.try_to(taken).await, refused(UNAVAILABLE));
    }
    // An ID of another company is free, so it says nothing.
    budi.act(says(sari_message, umum, "Halo")).await;
    let mut free = new_task(gudang, "Halo", budi.id);
    free.id = sari_task;
    budi.act(Command::CreateTask(free)).await;

    // A member of another company, a member who does not exist, and someone
    // who left are one and the same.
    dewi.act(Command::RemoveFromChannel {
        conversation: umum,
        member: dewi.id,
    })
    .await;
    world
        .sql(
            "UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2",
            dewi.id,
        )
        .await;
    for member in [
        world.sari.id,
        inupm_protocol::MemberId::new(1 << 39).unwrap(),
        dewi.id,
    ] {
        let add = Command::AddToChannel {
            conversation: umum,
            members: vec![member],
        };
        assert_eq!(rani.try_to(add).await, refused(UNAVAILABLE));
        let own = inupm_protocol::TaskField::Owner { value: member };
        assert_eq!(rani.try_to(sets(mine, own)).await, refused(UNAVAILABLE));
    }

    // And nothing of what was hidden has changed.
    let now = rani.copy().await;
    for hidden in [
        inupm_protocol::RecordKey::Message { id: message },
        inupm_protocol::RecordKey::Task { id: task },
        inupm_protocol::RecordKey::Conversation { id: keuangan },
    ] {
        assert_eq!(now.records.get(&hidden), truth.records.get(&hidden));
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_hidden_is_ever_sent(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi, sari) = (&world.rani, &world.budi, &world.sari);
    let keuangan = rani.channel("keuangan").await;
    let pribadi = rani.project("Pribadi").await;
    let umum = rani.channel("umum").await;
    // Everyone has a private project, so that its first name would say nothing.
    world
        .sql(
            "UPDATE projects SET name = 'RAHASIA Rani' WHERE workspace_id = $1 AND id = $2",
            pribadi,
        )
        .await;
    // Budi may see the channel, but not that it belongs to a private project.
    world
        .sql(
            "UPDATE conversations SET project_id = $2 WHERE workspace_id = $1 AND name = 'umum'",
            pribadi,
        )
        .await;
    let budi_copy = budi.copy().await;
    let sari_copy = sari.copy().await;
    let mut budi_live = budi.follow(&budi_copy).await;
    let mut sari_live = sari.follow(&sari_copy).await;

    let message = rani.say(keuangan, "RAHASIA gaji").await;
    let task = rani.plan(pribadi, "RAHASIA rencana").await;
    rani.act(Command::EditMessage {
        message,
        body: "RAHASIA gaji baru".to_owned(),
    })
    .await;
    rani.act(sets(task, title("RAHASIA lagi"))).await;
    rani.act(Command::MarkRead {
        conversation: keuangan,
        seen: Position(1),
    })
    .await;
    rani.act(Command::RemoveFromChannel {
        conversation: keuangan,
        member: world.dewi.id,
    })
    .await;
    rani.act(Command::DeleteMessage { message }).await;
    let gone = rani.plan(pribadi, "RAHASIA sebentar").await;
    rani.act(Command::DeleteTask { task: gone }).await;
    rani.act(Command::MarkRead {
        conversation: umum,
        seen: Position(1),
    })
    .await;
    // Touches the channel that is linked to the hidden project.
    let last = rani
        .act(Command::RemoveFromChannel {
            conversation: umum,
            member: world.dewi.id,
        })
        .await;
    let mut copy = budi_copy.clone();
    copy.follow_to(&mut budi_live, last).await;
    copy.must_match(budi).await;
    let mut late = budi.follow(&budi_copy).await;
    let mut late_copy = budi_copy.clone();
    late_copy.follow_to(&mut late, last).await;

    let own = sari.say(sari.channel("umum").await, "Halo").await;
    let mut copy = sari_copy;
    copy.follow_to(&mut sari_live, inupm_protocol::Seq(1)).await;
    assert!(copy.records.len() > 3 && own.get() > 0);

    let (_, budi_snapshot) = budi.get(&http::snapshot(budi.workspace)).await;
    let (_, sari_snapshot) = sari.get(&http::snapshot(sari.workspace)).await;
    let mut secrets = vec!["RAHASIA".to_owned(), "keuangan".to_owned()];
    let hidden = [keuangan.get(), pribadi.get(), message.get()];
    secrets.extend(hidden.map(|id| id.to_string()));
    secrets.extend([task.get(), gone.get()].map(|id| id.to_string()));
    for heard in [
        &budi_live.heard,
        &late.heard,
        &budi_snapshot,
        &sari_live.heard,
        &sari_snapshot,
    ] {
        assert!(heard.len() > 200);
        for secret in &secrets {
            assert!(!heard.contains(secret), "{secret} in {heard}");
        }
    }
    for of_rakit in ["Rani", "Gudang", &rani.workspace.to_string()] {
        assert!(!sari_snapshot.contains(of_rakit));
        assert!(!sari_live.heard.contains(of_rakit));
    }

    // The one who keeps it is told of the project of the channel.
    let copy = rani.copy().await;
    let channel = copy.conversations().find(|it| it.id == umum).unwrap();
    assert_eq!(channel.project, Some(pribadi));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn events_and_answers_hold_no_content(pool: PgPool) {
    let world = World::new(pool).await;
    let umum = world.rani.channel("umum").await;
    let gudang = world.rani.project("Gudang").await;
    let message = world.rani.say(umum, "ISI pesan").await;
    let task = world.rani.plan(gudang, "ISI tugas").await;
    world.rani.act(sets(task, title("ISI baru"))).await;
    world
        .rani
        .act(Command::EditMessage {
            message,
            body: "ISI lain".to_owned(),
        })
        .await;
    let kept = "
        SELECT string_agg(line, ' ') FROM (
            SELECT to_jsonb(events)::text AS line FROM events
            UNION ALL SELECT to_jsonb(commands)::text FROM commands
        ) AS lines
    ";
    let kept: String = sqlx::query_scalar(kept)
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert!(kept.contains(&message.to_string()) && kept.contains(&task.to_string()));
    assert!(!kept.contains("ISI"));
    let columns = "
        SELECT count(*) FROM information_schema.columns
        WHERE table_name = 'events' AND data_type NOT IN
            ('bigint', 'integer', 'timestamp with time zone')
            AND column_name NOT IN ('kind', 'before_kind', 'after_kind')
    ";
    let others: i64 = sqlx::query_scalar(columns)
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(others, 0);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_was_deleted_before_someone_came_stays_unknown(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let keuangan = rani.channel("keuangan").await;
    let mut copy = budi.copy().await;
    let kept = rani.say(keuangan, "Selamat datang").await;
    let secret = rani.say(keuangan, "Jangan bilang Budi").await;
    rani.act(Command::DeleteMessage { message: secret }).await;
    let add = Command::AddToChannel {
        conversation: keuangan,
        members: vec![budi.id],
    };
    let last = rani.act(add).await;

    // He was away the whole time and catches up in one piece.
    let mut live = budi.follow(&copy).await;
    copy.follow_to(&mut live, last).await;
    assert!(live.heard.contains(&kept.to_string()));
    assert!(!live.heard.contains(&secret.to_string()));
    copy.must_match(budi).await;
}

/// Rani takes Dewi out again and again, and only writes while she is out. Dewi
/// follows on two connections and loads snapshots all the time.
#[sqlx::test(migrator = "MIGRATOR")]
async fn coming_and_going_opens_no_gap(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let start = dewi.copy().await;
    let is_over = std::sync::atomic::AtomicBool::new(false);
    let over = || is_over.load(std::sync::atomic::Ordering::SeqCst);

    let writing = async {
        let mut hidden = Vec::new();
        for turn in 0..25 {
            rani.act(Command::RemoveFromChannel {
                conversation: keuangan,
                member: dewi.id,
            })
            .await;
            let secret = rani.say(keuangan, &format!("rahasia {turn}")).await;
            rani.act(Command::DeleteMessage { message: secret }).await;
            hidden.push(secret);
            rani.act(Command::AddToChannel {
                conversation: keuangan,
                members: vec![dewi.id],
            })
            .await;
            rani.say(keuangan, &format!("terbuka {turn}")).await;
        }
        is_over.store(true, std::sync::atomic::Ordering::SeqCst);
        hidden
    };
    let noise = async {
        while !over() {
            budi.say(umum, "Halo").await;
        }
    };
    let loading = async {
        let mut heard = String::new();
        while !over() {
            heard.push_str(&dewi.get(&http::snapshot(dewi.workspace)).await.1);
        }
        heard
    };
    let following = async |again: bool| {
        let mut copy = start.clone();
        let mut heard = String::new();
        let mut live = dewi.follow(&copy).await;
        while !over() {
            let last = dewi.say_seq(umum).await;
            copy.follow_to(&mut live, last).await;
            if again {
                heard.push_str(&live.heard);
                live = dewi.follow(&copy).await;
            }
        }
        let last = dewi.say_seq(umum).await;
        copy.follow_to(&mut live, last).await;
        heard.push_str(&live.heard);
        (copy, live, heard)
    };
    let (hidden, (), loaded, first, second) =
        tokio::join!(writing, noise, loading, following(false), following(true));
    let last = rani.say_seq(umum).await;
    for (mut copy, mut live, heard) in [first, second] {
        copy.follow_to(&mut live, last).await;
        copy.must_match(dewi).await;
        for heard in [&heard, &live.heard, &loaded] {
            assert!(!heard.contains("rahasia"));
            for id in &hidden {
                assert!(!heard.contains(&id.to_string()));
            }
        }
        assert!(heard.contains("terbuka"));
    }
}
