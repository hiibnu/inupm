//! How much a workspace may hold, so that no snapshot gets too large for an
//! application. Section 62 of the contract.
#![cfg(debug_assertions)]

mod common;

use std::time::Instant;

use common::{approvals::*, files::with_files, own::*, work::*, *};
use inupm_protocol::{
    Approval, ApprovalAnswer, ApprovalId, ApprovalKind, Approver, Command, Dates, Day, Draft,
    DraftPlace, Due, FieldKind, FieldValue, File, Handoff, MinuteOfDay, NewMessage, OtherWords,
    Outcome, PictureSize, Rank, Record, Relation, RelationKind, Repeat, SavedView, Scheduled,
    SendProblem, Seq, StageKind, Step, StepField, Task, TaskDetails, TaskField, TaskFile,
    Timestamp, ValueIn, ViewPlace, limits,
};
use inupm_server::MIGRATOR;
use serde::Serialize;
use sqlx::PgPool;

/// What is longest over the wire for its number of characters.
const WORST: [&str; 3] = ["\"", "\u{1}", "🙂"];

fn length(it: &impl Serialize) -> i64 {
    // The comma between two of them.
    let length = serde_json::to_string(it).unwrap().len() + 1;
    i64::try_from(length).unwrap()
}

macro_rules! last {
    ($id:ident) => {
        inupm_protocol::$id::new(inupm_protocol::$id::LIMIT - 1).unwrap()
    };
}

/// Longer than any time that a clock says.
const LATE: Timestamp = Timestamp::from_unix_millis(100_000_000_000_000);

fn largest_file(name: &str) -> File {
    File {
        id: last!(FileId),
        name: name.repeat(limits::FILE_NAME),
        size: u64::MAX,
        picture: Some(PictureSize {
            width: u32::MAX,
            height: u32::MAX,
        }),
    }
}

/// Every fixed size of `0005_own.sql`, with the largest numbers there are.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_is_larger_than_it_is_counted(pool: PgPool) {
    let due = Some(Due {
        day: Day::LAST,
        minute: Some(MinuteOfDay::try_from(1439).unwrap()),
    });
    let details = TaskDetails {
        whole: Some(last!(TaskId)),
        repeat: Some(Repeat::Month { day: 31 }),
        next: Some(last!(TaskId)),
        comments: u32::MAX,
        finished_at: Some(LATE),
        handoff: Some(Handoff {
            from: last!(MemberId),
            to: last!(MemberId),
            at: LATE,
        }),
        only: Some(last!(MemberId)),
        ..TaskDetails::default()
    };
    let task = Record::Task(Task {
        id: last!(TaskId),
        project: last!(ProjectId),
        number: u32::MAX,
        title: String::new(),
        description: String::new(),
        stage: last!(StageId),
        priority: inupm_protocol::Priority::Urgent,
        owner: last!(MemberId),
        dates: Dates {
            start: Some(Day::LAST),
            due,
        },
        rank: Rank(i64::MIN),
        created_by: last!(MemberId),
        created_at: LATE,
        details,
    });
    // What else a task has comes as a part of a list, with a place for its name.
    let names = 200;
    assert!(length(&task) + names <= 1000, "{}", length(&task));
    let relation = Relation {
        other: last!(TaskId),
        project: last!(ProjectId),
        kind: RelationKind::BlockedBy,
    };
    assert!(length(&relation) <= 80, "{}", length(&relation));
    assert!(length(&last!(TagId)) <= 80);

    let count = async |sql: &'static str, words: &str| {
        let query = sqlx::query_scalar::<_, i64>(sql).bind(words);
        query.fetch_one(&pool).await.unwrap()
    };
    for one in WORST {
        let text = one.repeat(100);
        let step = Step {
            id: last!(StepId),
            text: text.clone(),
            is_done: true,
            owner: Some(last!(MemberId)),
            due,
        };
        let sql = "SELECT part_bytes('task_steps', jsonb_build_object('text', $1))::bigint";
        // The database keeps no control character in JSON as one byte.
        assert!(length(&step) <= count(sql, &text).await);
        let value = ValueIn {
            field: last!(FieldId),
            value: FieldValue::Text {
                value: text.clone(),
            },
        };
        let sql = "SELECT part_bytes('task_values', jsonb_build_object('words', $1))::bigint";
        assert!(length(&value) <= count(sql, &text).await);
        let place = ViewPlace::Channel {
            id: last!(ConversationId),
        };
        let view = Record::SavedView(SavedView {
            id: last!(ViewId),
            place,
            name: text.clone(),
            setup: text.clone(),
        });
        let sql = "SELECT own_bytes('saved_views', jsonb_build_object('name', $1, 'setup', $1))";
        assert!(length(&view) <= count(sql, &text).await);
        let others: Vec<_> = (0..5)
            .map(|_| OtherWords {
                version: Seq(u64::MAX),
                text: text.clone(),
            })
            .collect();
        let draft = Record::Draft(Draft {
            place: DraftPlace::Conversation {
                id: last!(ConversationId),
            },
            conversation: Some(last!(ConversationId)),
            version: Seq(u64::MAX),
            text: text.clone(),
            written_at: LATE,
            others: others.clone(),
        });
        let sql = "SELECT own_bytes('drafts', jsonb_build_object('body', $1, 'others', $2::jsonb))";
        let query = sqlx::query_scalar::<_, i64>(sql).bind(&text);
        let query = query.bind(serde_json::to_value(&others).unwrap());
        assert!(length(&draft) <= query.fetch_one(&pool).await.unwrap());
        let waiting = Record::Scheduled(Scheduled {
            message: last!(MessageId),
            conversation: last!(ConversationId),
            thread: Some(last!(MessageId)),
            echo: Some(last!(MessageId)),
            body: text.clone(),
            files: vec![],
            shares: Some(last!(TaskId)),
            at: LATE,
            problem: Some(SendProblem::Closed),
        });
        let sql = "SELECT own_bytes('scheduled_messages', jsonb_build_object('body', $1))";
        let ten = 10 * length(&largest_file("🙂"));
        let counted = count(sql, &text).await;
        assert!(length(&waiting) + ten <= counted, "{ten} {counted}");
    }
    for value in [
        FieldValue::Number { value: i64::MIN },
        FieldValue::Choice {
            option: last!(OptionId),
        },
        FieldValue::Date { day: Day::LAST },
        FieldValue::Person {
            member: last!(MemberId),
        },
        FieldValue::Checked,
    ] {
        let field = last!(FieldId);
        assert!(length(&ValueIn { field, value }) <= 100);
    }
    // No name has a control character.
    for one in ["\"", "🙂"] {
        let file = TaskFile {
            file: largest_file(one),
            by: last!(MemberId),
            at: LATE,
        };
        assert!(length(&file) <= 1400, "{}", length(&file));
    }
}

const SHARED: &str = "SELECT used_bytes FROM held_bytes h WHERE keeper_id = 0 AND used_bytes > 0";

/// The records of the workspace that were counted, as they arrive.
async fn sizes(person: &Person) -> [i64; 2] {
    let snapshot = person.snapshot().await;
    let own = snapshot.scopes.iter().flat_map(|it| &it.records);
    let own: Vec<_> = own.collect();
    let private = own.iter().find_map(|it| match it {
        Record::Project(it) if it.is_private => Some(it.id),
        _ => None,
    });
    let mut sizes = [0; 2];
    for record in own {
        match record {
            Record::Task(it) => sizes[usize::from(Some(it.project) == private)] += length(record),
            Record::Template(it) => {
                sizes[usize::from(Some(it.project) == private)] += length(record);
            }
            Record::Draft(_) | Record::Scheduled(_) | Record::SavedView(_) => {
                sizes[1] += length(record);
            }
            _ => {}
        }
    }
    sizes
}

/// The largest that people can really make.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_arrives_is_not_more_than_what_was_counted(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    for (nth, one) in WORST.into_iter().enumerate() {
        for project in [gudang, own] {
            let field = new_field(project, FieldKind::Text, &format!("Catatan {nth}"), &[]);
            let mut new = new_task(project, &one.repeat(limits::TASK_TITLE), rani.id);
            new.description = one.repeat(5_000);
            let mut step = new_step(&one.repeat(limits::STEP));
            step.owner = Some(rani.id);
            new.details.steps = vec![step.clone()];
            let (field_id, task) = (field.id, new.id);
            let name = "🙂".repeat(limits::FILE_NAME);
            new.details.files = vec![rani.task_file(&name).await];
            rani.act(Command::AddField(field)).await;
            rani.act(Command::CreateTask(new)).await;
            let value = one.repeat(limits::FIELD_TEXT);
            rani.act(fills(task, field_id, Some(FieldValue::Text { value })))
                .await;
            let tag = rani.make_tag(&format!("tag {nth}"), None).await;
            rani.act(tags(task, tag, true)).await;
            rani.act(is_due(task, Some(1), Some(2))).await;
            rani.act(repeats(task, Some(Repeat::WorkDay))).await;
            let mut plan = plan_of(&one.repeat(limits::TASK_TITLE), rani.id);
            plan.description = one.repeat(3_000);
            let template = new_template(project, &format!("Contoh {nth}"), vec![plan]);
            rani.act(Command::SaveTemplate(template)).await;
        }
        let mut files = Vec::new();
        for _ in 0..limits::FILES {
            let name = "🙂".repeat(limits::FILE_NAME);
            files.push(rani.upload_text(&name).await);
        }
        let body = one.repeat(limits::MESSAGE - 1) + "a";
        rani.act(schedules(with_files(umum, &body, &files), ahead(DAY)))
            .await;
        let place = in_chat(rani.make_channel(&format!("k{nth}"), false, &[]).await);
        rani.act(drafts(place, &body, None)).await;
        let other = body[..body.len() - 1].to_owned() + "b";
        rani.act(drafts(place, &other, None)).await;
        let mut view = new_view(ViewPlace::Channel { id: umum }, "Semua");
        view.setup = one.repeat(limits::VIEW_SETUP);
        rani.act(Command::SaveView(view)).await;
    }
    let [shared, private] = sizes(rani).await;
    let counted = world.number(SHARED).await;
    let own = "SELECT used_bytes FROM held_bytes WHERE keeper_id <> 0 AND used_bytes > 0";
    let counted_own = world.number(own).await;
    println!("shared {shared} of {counted}, own {private} of {counted_own}");
    assert!(shared > 100_000 && shared <= counted, "{shared} {counted}");
    assert!(private > 500_000 && private <= counted_own);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_is_room_to_the_last_byte(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    let task = rani.plan(gudang, "Rak").await;
    let private = rani.plan(own, "Rak").await;
    let step = rani.step(task, "Hitung").await;
    // As if the rest were held by others. A task without words takes 1,004.
    let leaves = async |keeper: i64, most: i64, room: i64| {
        let update = "INSERT INTO held_bytes VALUES ($1, $2, $3) ON CONFLICT
            (workspace_id, keeper_id) DO UPDATE SET used_bytes = excluded.used_bytes";
        let query = sqlx::query(update).bind(i64::from(rani.workspace));
        let query = query.bind(keeper).bind(most - room);
        query.execute(&world.pool).await.unwrap();
    };
    let me = i64::from(rani.id);
    let new = |project, length: usize| {
        let mut new = new_task(project, "a", rani.id);
        new.description = "b".repeat(length);
        Command::CreateTask(new)
    };
    for (keeper, most, project) in [
        (0, limits::SHARED_BYTES, gudang),
        (me, limits::OWN_BYTES, own),
    ] {
        leaves(keeper, most, 1105).await;
        rani.refused(new(project, 101), FULL).await;
        let last = new_task(project, "a", rani.id);
        let id = last.id;
        let last = inupm_protocol::NewTask {
            description: "b".repeat(100),
            ..last
        };
        rani.act(Command::CreateTask(last)).await;
        // One byte more, whatever brings it.
        rani.refused(sets(id, title("aa")), FULL).await;
        rani.refused(adds_step(id, new_step("x"), None), FULL).await;
        // Finishing, shortening, and deleting are always possible.
        rani.finish(id).await;
        let value = "b".repeat(99);
        rani.act(sets(id, TaskField::Description { value })).await;
        rani.act(sets(id, title("aa"))).await;
        rani.refused(sets(id, title("aaa")), FULL).await;
        rani.act(Command::DeleteTask { task: id }).await;
        rani.act(new(project, 100)).await;
        rani.refused(Command::RestoreTask { task: id }, FULL).await;
    }

    // Way above it, as a workspace of step 4 can be.
    leaves(0, limits::SHARED_BYTES, -5_000_000).await;
    leaves(me, limits::OWN_BYTES, -5_000_000).await;
    let refuses = async |person: &Person, commands: Vec<Command>| {
        for command in commands {
            person.refused(command, FULL).await;
        }
    };
    let mut copies = new_template(gudang, "Contoh", vec![plan_of("Rak", rani.id)]);
    let template = Command::SaveTemplate(copies.clone());
    copies.project = own;
    let file = rani.task_file("rak.pdf").await;
    refuses(
        rani,
        vec![
            new(gudang, 1),
            sets(task, title("Rak panjang")),
            helps(task, dewi.id, true),
            sets_step(
                step,
                StepField::Text {
                    value: "Hitung lagi".to_owned(),
                },
            ),
            Command::AddTaskFiles {
                task,
                files: vec![file],
            },
            template,
            Command::SaveTemplate(copies),
            // Out of the own ones into the shared ones, and the other way.
            moves(private, own, gudang),
            moves(task, gudang, own),
            drafts(in_chat(umum), "x", None),
            Command::SaveView(new_view(ViewPlace::Mine, "x")),
            schedules(NewMessage::text(message_id(), umum, "x"), ahead(DAY)),
        ],
    )
    .await;
    // What is said is not held, and others have their own room.
    rani.say(umum, "Halo").await;
    rani.comment(task, "Halo").await;
    dewi.act(drafts(in_chat(umum), "x", None)).await;
    let made = dewi.try_to(new(gudang, 1)).await;
    assert_eq!(made, refused(FULL));
    rani.act(sets(task, title("R"))).await;
    rani.act(Command::DeleteStep { step }).await;
    let restore = Command::RestoreStep { step };
    rani.refused(restore, FULL).await;
    rani.act(Command::DeleteTask { task }).await;
    // The whole batch is refused, not only what is too much.
    let both = batch(vec![says(message_id(), umum, "Hilang"), new(gudang, 1)]);
    assert!(matches!(
        rani.send(&both).await.outcome,
        Outcome::Refused(_)
    ));
    let said = "SELECT count(*) FROM messages WHERE body = 'Hilang'";
    assert_eq!(world.number(said).await, 0);
}

/// A long task that repeats is copied by whoever finishes it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn finishing_does_not_go_on_above_the_ceiling(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let own = rani.copy().await;
    let own = own.projects().find(|it| it.is_private).unwrap().id;
    for (keeper, most, project) in [
        (0, limits::SHARED_BYTES, gudang),
        (i64::from(rani.id), limits::OWN_BYTES, own),
    ] {
        let mut new = new_task(project, "Laporan", rani.id);
        new.description = "b".repeat(limits::TASK_DESCRIPTION);
        let mut task = new.id;
        rani.act(Command::CreateTask(new)).await;
        rani.act(repeats(task, Some(Repeat::Day))).await;
        let plain = rani.plan(project, "Biasa").await;
        let update = "UPDATE held_bytes SET used_bytes = $3
            WHERE workspace_id = $1 AND keeper_id = $2";
        let query = sqlx::query(update).bind(i64::from(rani.workspace));
        let query = query.bind(keeper).bind(most);
        query.execute(&world.pool).await.unwrap();
        let used = async || {
            let used =
                "SELECT used_bytes FROM held_bytes WHERE workspace_id = $1 AND keeper_id = $2";
            let query = sqlx::query_scalar::<_, i64>(used).bind(i64::from(rani.workspace));
            query.bind(keeper).fetch_one(&world.pool).await.unwrap()
        };
        let stages = rani.sees_project(project).await.stages;
        let done = stages.iter().find(|it| it.kind == StageKind::Done).unwrap();
        let mut finished = 0;
        while finished < 60 {
            let outcome = rani.try_to(to_stage(task, done.id)).await;
            if outcome != Outcome::Accepted {
                assert_eq!(outcome, refused(FULL));
                break;
            }
            finished += 1;
            task = rani.see(task).await.details.next.unwrap();
        }
        // A full workspace still finishes what repeats, but not for ever.
        assert!((10..60).contains(&finished), "{finished}");
        assert!(used().await <= most + 4 * 1024 * 1024);
        // What does not repeat can always be finished, and this one then too.
        rani.finish(plain).await;
        rani.act(repeats(task, None)).await;
        rani.finish(task).await;
    }
}

/// Everything full at once, for real.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "takes a gigabyte of memory and a minute"]
async fn a_full_workspace_still_fits_into_a_snapshot(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    // 21,010 bytes for each. A quotation mark is one here and two on the wire.
    for part in 0..7 {
        let fill = format!(
            "INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
                owner_id, rank, created_by, created_at)
            SELECT p.workspace_id, {part} * 1000 + n + 100000, p.id, {part} * 1000 + n + 100,
                repeat('a', 6), repeat('b', 20000), p.id * 10, m.id,
                ({part} * 1000 + n) * 1000000::bigint, m.id, now()
            FROM projects p JOIN members m ON m.workspace_id = p.workspace_id AND m.name = 'Rani',
                generate_series(1, 1000) AS n
            WHERE p.name = 'Gudang' AND {part} * 1000 + n <= 6388"
        );
        let fill = sqlx::AssertSqlSafe(fill);
        sqlx::query(fill).execute(&world.pool).await.unwrap();
        sqlx::query("ANALYZE").execute(&world.pool).await.unwrap();
    }
    for statement in [
        // 1,500 private tasks.
        "INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            owner_id, rank, created_by, created_at)
        SELECT p.workspace_id, n + 200000, p.id, n + 100, repeat('a', 6), repeat('b', 20000),
            p.id * 10, p.keeper_id, (n + 100000) * 1000000::bigint, p.keeper_id, now()
        FROM projects p JOIN members m ON m.workspace_id = p.workspace_id AND m.name = 'Rani',
            generate_series(1, 1590) AS n WHERE p.keeper_id = m.id",
        // 300 conversations with 50 long messages each, 300 MB on the wire.
        "INSERT INTO conversations (workspace_id, id, kind, name, is_private)
        SELECT id, 700000 + n, 'channel', 'penuh-' || n, false FROM workspaces,
            generate_series(1, 300) AS n WHERE id = (SELECT min(id) FROM workspaces)",
        "INSERT INTO conversation_members (workspace_id, conversation_id, member_id, place)
        SELECT c.workspace_id, c.id, m.id, 1 FROM conversations c JOIN members m
            ON m.workspace_id = c.workspace_id AND m.name = 'Rani'
        WHERE c.id > 700000 AND c.id < 701000",
        "INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
        SELECT c.workspace_id, 800000 + (c.id - 700000) * 100 + n, c.id, n,
            (SELECT id FROM members m WHERE m.workspace_id = c.workspace_id AND name = 'Rani'),
            now(), repeat('\"', 10000)
        FROM conversations c, generate_series(1, 50) AS n WHERE c.id > 700000 AND c.id < 701000",
        "UPDATE conversations SET last_position = 50 WHERE id > 700000 AND id < 701000",
        "ANALYZE",
    ] {
        let done = sqlx::query(statement).execute(&world.pool).await;
        done.unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    for held in [
        "SELECT max(used_bytes) FROM held_bytes WHERE keeper_id = 0",
        "SELECT max(used_bytes) FROM held_bytes WHERE keeper_id <> 0",
    ] {
        println!("held {}", world.number(held).await);
    }
    let path = inupm_protocol::http::snapshot(rani.workspace);
    let began = Instant::now();
    let (status, body) = rani.get(&path).await;
    println!("snapshot {} bytes in {:?}", body.len(), began.elapsed());
    assert_eq!(status, 200);
    assert!(body.len() < limits::SNAPSHOT_BYTES);
    assert!(body.len() > 220_000_000);
    let more = {
        let mut new = new_task(gudang, "a", rani.id);
        new.description = "b".repeat(100_000);
        Command::CreateTask(new)
    };
    rani.refused(more.clone(), FULL).await;
    for nth in 1..=6 {
        let task = inupm_protocol::TaskId::new(100_000 + nth).unwrap();
        rani.act(Command::DeleteTask { task }).await;
    }
    rani.act(more).await;
}

/// Others decide how much is asked of someone, so no command can be refused for
/// it. What is loaded has an end instead.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_others_ask_does_not_fill_a_snapshot(pool: PgPool) {
    const MOST: i64 = 8 * 1024 * 1024;
    let empty = Record::Approval(Approval {
        id: last!(ApprovalId),
        by: last!(MemberId),
        rule: None,
        at: LATE,
        what: ApprovalKind::Purchase { amount: i64::MAX },
        title: String::new(),
        note: "a".to_owned(),
        files: vec![],
        approvers: vec![],
        is_in_order: true,
        task: Some(last!(TaskId)),
        card: Some(last!(MessageId)),
        is_withdrawn: true,
    });
    assert!(length(&empty) <= 500, "{}", length(&empty));
    let answered = Approver {
        member: last!(MemberId),
        answer: Some(ApprovalAnswer {
            is_yes: false,
            reason: "a".to_owned(),
            at: LATE,
        }),
    };
    assert!(length(&answered) <= 200, "{}", length(&answered));

    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let waiting = dewi.asks(new_approval(&[rani.id, budi.id])).await;
    let mut new = new_approval(&[rani.id, budi.id]);
    new.note = format!("a{}a", "\u{1}".repeat(limits::APPROVAL_NOTE - 2));
    let settled = dewi.asks(new).await;
    for person in [rani, budi] {
        let reason = format!("a{}a", "\u{1}".repeat(limits::APPROVAL_REASON - 2));
        person
            .act(Command::AnswerApproval {
                approval: settled,
                is_yes: true,
                reason,
            })
            .await;
    }
    for copy in [
        "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, kind, title, note,
            is_in_order, is_waiting)
        SELECT workspace_id, n, asked_by, asked_at - n * interval '1 minute', kind, title, note,
            is_in_order, is_waiting
        FROM approvals, generate_series(1, 999) AS n WHERE NOT is_waiting",
        "INSERT INTO approval_people (workspace_id, approval_id, member_id, place, is_yes, reason,
            answered_at)
        SELECT workspace_id, n, member_id, place, is_yes, reason, answered_at
        FROM approval_people, generate_series(1, 999) AS n WHERE is_yes",
        "UPDATE approvals SET asked_at = asked_at - interval '2 days' WHERE is_waiting",
    ] {
        sqlx::query(copy).execute(&world.pool).await.unwrap();
    }
    for person in [rani, dewi] {
        let snapshot = person.snapshot().await;
        let all = snapshot.scopes.iter().flat_map(|it| &it.records);
        let all = all.filter(|it| matches!(it, Record::Approval(_)));
        let size: i64 = all.map(length).sum();
        assert!((MOST * 9 / 10..=MOST).contains(&size), "{size}");
    }
    // First those that wait, then the newest.
    let (mut copy, mut live) = rani.inbox().await;
    let old = ApprovalId::new(999).unwrap();
    assert!(copy.approval(waiting).is_some() && copy.approval(settled).is_some());
    assert!(copy.approval(old).is_none());
    // One that something happens to still comes.
    budi.act(takes_back(old)).await;
    let last = dewi.snapshot().await.seq;
    copy.follow_to(&mut live, last).await;
    assert_eq!(
        answers(copy.approval(old).unwrap()),
        [Some(true), None],
        "the whole of it"
    );
}

/// How long the longest questions to the database take for a snapshot with as
/// many tasks as fit.
#[sqlx::test(migrator = "MIGRATOR")]
#[ignore = "only measures"]
async fn how_long_a_hundred_thousand_tasks_take(pool: PgPool) {
    logs::listen();
    let world = World::new(pool).await;
    let rani = &world.rani;
    // In portions with a look at the table between them, as it grows in life.
    for part in 0..10 {
        for what in [
            "INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
                owner_id, rank, created_by, created_at, last_change)
            SELECT p.workspace_id, i.id, p.id, i.id, 'Periksa rak ' || i.id, 'Hitung ulang.',
                p.id * 10, m.id, i.id * 1000000::bigint, m.id, now(), 6",
            "INSERT INTO task_changes (workspace_id, task_id, number, changed_by, changed_at, what)
            SELECT p.workspace_id, i.id, s, m.id + (i.id + s) % 2 * (i.id % 3) / 2, now(),
                jsonb_build_object('what', 'title', 'from', 'a', 'to', 'b')",
        ] {
            let more = if what.contains("task_changes") {
                ", generate_series(1, 6) AS s"
            } else {
                ""
            };
            let fill = format!(
                "{what} FROM projects p JOIN members m
                    ON m.workspace_id = p.workspace_id AND m.name = 'Rani',
                    generate_series({part} * 10000 + 100001, {part} * 10000 + 110000) AS i (id){more}
                WHERE p.name = 'Gudang'"
            );
            let fill = sqlx::AssertSqlSafe(fill);
            sqlx::query(fill).execute(&world.pool).await.unwrap();
        }
        sqlx::query("ANALYZE").execute(&world.pool).await.unwrap();
    }
    let before = logs::all().len();
    let path = inupm_protocol::http::snapshot(rani.workspace);
    let began = Instant::now();
    let (status, body) = rani.get(&path).await;
    assert_eq!(status, 200);
    println!("snapshot {} bytes in {:?}", body.len(), began.elapsed());
    println!("held {}", world.number(SHARED).await);
    println!("tasks of one person {}", body.matches("\"only\":").count());
    for line in logs::all()[before..].lines() {
        let time = line.split("elapsed_secs=").nth(1);
        let time = time.and_then(|it| it.trim().parse::<f64>().ok());
        if let Some(time) = time.filter(|it| *it > 0.02) {
            let what = line.split("summary=").nth(1).unwrap_or_default();
            println!("{time:.3} s {}", what.chars().take(70).collect::<String>());
        }
    }
}
