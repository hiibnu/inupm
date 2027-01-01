//! What a rule does, how each of it fails, and which words it writes. Section
//! 103 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{goals::gives, inbox::*, own::*, rules::*, work::*, *};
use inupm_protocol::{
    Access, ApprovalKind, ChannelField, Command, ConversationId, InboxReason, MemberId, Message,
    MessageContent, NewDetails, Posting, Repeat, RuleDeed, RuleId, RuleTrigger, RunFailure,
    RunOutcome, RunStep, RunSubject, TaskField, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn body(message: &Message) -> &str {
    match &message.content {
        MessageContent::Text { body, .. } => body,
        other => panic!("{other:?}"),
    }
}

/// What a rule in a channel does once somebody says a word.
async fn does(
    world: &World,
    by: &Person,
    place: ConversationId,
    deeds: &[RuleDeed],
) -> Vec<RunStep> {
    let said = format!("kata{}", fresh());
    let plan = rule_plan(in_chat_home(place), on_word(&said), deeds.to_vec());
    let rule = by.makes_rule(&plan).await;
    world.rani.say(place, &said).await;
    world.answered().await;
    by.steps(rule).await
}

fn with_owner(task: inupm_protocol::TaskId, value: MemberId) -> Command {
    sets(task, TaskField::Owner { value })
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn each_deed_fails_in_its_own_way(pool: PgPool) {
    use RunFailure::{AlreadySo, ClosedChat, NoPerson, NoProject, NoStage, NoTag, NoTask, Other};
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let old = rani.make_channel("lama", false, &[dewi.id]).await;
    let quiet = rani.make_channel("kabar", false, &[dewi.id]).await;
    let left = rani.make_channel("keluar", false, &[dewi.id]).await;
    let gudang = rani.project("Gudang").await;
    let shelf = rani.make_project("Lama", "LM").await;
    let own = dewi.project("Pribadi").await;
    let tag = rani.make_tag("Hilang", None).await;
    let first = stage(gudang, 0);

    // Everything is there when the rule is saved, and not when it runs.
    let mut waiting = Vec::new();
    for (word, deeds) in [
        (
            "satu",
            vec![posts(old, "a"), posts(quiet, "a"), posts(left, "a")],
        ),
        (
            "dua",
            vec![
                makes(shelf, "a", rani.id),
                puts_in(stage(shelf, 0)),
                puts_on(tag),
            ],
        ),
        (
            "tiga",
            vec![
                makes(gudang, "a", budi.id),
                gives_to(rani.id),
                tells(budi.id, "a"),
            ],
        ),
        (
            "empat",
            vec![makes(gudang, "a", rani.id), gives_to(budi.id), puts_on(tag)],
        ),
        (
            "lima",
            vec![
                makes(gudang, "a", rani.id),
                gives_to(rani.id),
                puts_in(first),
            ],
        ),
        ("enam", vec![asks_for(budi.id, "a"), tells(rani.id, "a")]),
        // One owner for ever. What a word fills in may be nothing at all.
        ("tujuh", vec![makes(own, "a", dewi.id), gives_to(rani.id)]),
        (
            "delapan",
            vec![posts(umum, "{tugas}"), makes(gudang, "{owner}", rani.id)],
        ),
        (
            "sembilan",
            vec![asks_for(rani.id, " {tugas} "), tells(rani.id, "{task}")],
        ),
    ] {
        let plan = rule_plan(in_chat_home(umum), on_word(word), deeds);
        waiting.push((word, dewi.makes_rule(&plan).await));
    }
    let posting = ChannelField::Posting {
        value: Posting::Managers,
    };
    rani.do_all(vec![
        sets_channel(old, ChannelField::Archived { is_archived: true }),
        sets_channel(quiet, posting),
        removes(left, dewi.id),
        archives(shelf, true),
        Command::DeleteTag { tag },
        Command::DeactivateMember { member: budi.id },
    ])
    .await;
    let rows = "SELECT (SELECT count(*) FROM tasks) + 1000 * (SELECT count(*) FROM approvals)";
    let was = world.number(rows).await;
    let failures: [&[Option<RunFailure>]; 9] = [
        &[Some(ClosedChat); 3],
        &[Some(NoProject), Some(NoTask), Some(NoTask)],
        &[Some(NoPerson), Some(NoTask), Some(NoPerson)],
        &[None, Some(NoPerson), Some(NoTag)],
        &[None, Some(AlreadySo), Some(AlreadySo)],
        &[Some(NoPerson), None],
        &[None, Some(NoPerson)],
        &[Some(Other); 2],
        &[Some(Other); 2],
    ];
    for ((word, rule), expected) in waiting.into_iter().zip(failures) {
        rani.say(umum, word).await;
        world.answered().await;
        let steps = dewi.steps(rule).await;
        let why = steps.iter().map(|it| match it {
            RunStep::Failed { why } => Some(*why),
            _ => None,
        });
        assert_eq!(why.collect::<Vec<_>>(), expected, "{word}: {steps:?}");
    }
    // Only three tasks, and nothing of what failed.
    assert_eq!(world.number(rows).await, was + 3);

    // A status of another project than that of the task.
    let kantor = rani.make_project("Kantor", "KT").await;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Stage {
            stage: stage(gudang, 1),
        },
        vec![
            makes(kantor, "a", rani.id),
            puts_in(stage(kantor, 1)),
            puts_in(stage(kantor, 1)),
        ],
    );
    let rule = rani.makes_rule(&plan).await;
    let task = rani.plan(gudang, "Rak").await;
    for (is_archived, failures) in [
        (false, [None, None, Some(AlreadySo)]),
        // About the task of the trigger, if the first one fails.
        (true, [Some(NoProject), Some(NoStage), Some(NoStage)]),
    ] {
        rani.act(archives(kantor, is_archived)).await;
        rani.act(to_stage(task, stage(gudang, 0))).await;
        rani.act(to_stage(task, stage(gudang, 1))).await;
        world.answered().await;
        let steps = rani.steps(rule).await;
        for (step, why) in steps.iter().zip(failures) {
            match why {
                Some(why) => assert_eq!(*step, fails(why)),
                None => assert!(!matches!(step, RunStep::Failed { .. }), "{steps:?}"),
            }
        }
    }
    // A tag too many is neither missing nor there.
    let full: Vec<_> = (0..limits::TASK_TAGS)
        .map(|nth| creates_tag(tag_id(), &format!("t{nth}"), None))
        .collect();
    assert_eq!(
        rani.send(&batch(full.clone())).await.outcome,
        inupm_protocol::Outcome::Accepted
    );
    let on = full.iter().map(|it| match it {
        Command::CreateTag { id, .. } => tags(task, *id, true),
        other => panic!("{other:?}"),
    });
    assert_eq!(
        rani.send(&batch(on.collect())).await.outcome,
        inupm_protocol::Outcome::Accepted
    );
    let more = rani.make_tag("Lebih", None).await;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Stage {
            stage: stage(gudang, 2),
        },
        vec![puts_on(more), gives_to(dewi.id)],
    );
    let rule = rani.makes_rule(&plan).await;
    rani.act(to_stage(task, stage(gudang, 2))).await;
    world.answered().await;
    let assigned = RunStep::Assigned { task, to: dewi.id };
    assert_eq!(rani.steps(rule).await, [fails(Other), assigned]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_comes_from_the_message(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let own = dewi.project("Pribadi").await;
    let tag = rani.make_tag("Siap", None).await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![
            makes(gudang, "Urus {pesan}", rani.id),
            puts_in(stage(gudang, 1)),
            puts_on(tag),
        ],
    );
    let rule = dewi.makes_rule(&plan).await;
    let heard = rani.say(umum, "Rak\nrusak").await;
    world.answered().await;
    let steps = rani.steps(rule).await;
    let RunStep::Made {
        task,
        title,
        project,
        owner,
    } = &steps[0]
    else {
        panic!("{steps:?}");
    };
    assert_eq!(
        (title.as_str(), *project, *owner),
        ("Urus Rak rusak", gudang, rani.id)
    );
    let moved = RunStep::Moved {
        task: *task,
        to: stage(gudang, 1),
    };
    assert_eq!(steps[1..], [moved, RunStep::Tagged { task: *task, tag }]);
    let made = rani.see(*task).await;
    assert_eq!(
        (made.stage, made.details.tags),
        (stage(gudang, 1), vec![tag])
    );
    let copy = rani.full_copy().await;
    let shown = copy.message(heard).unwrap().task.as_ref().unwrap();
    assert_eq!(shown.task, *task);
    let said = rani.by_rule(rule).await;
    assert_eq!((said.len(), body(&said[0])), (1, ""));
    assert_eq!(said[0].task.as_ref().unwrap().task, *task);
    assert!(said[0].shares_task);

    // One that shows a task already keeps it, and another rule makes its own.
    let other = rani.plan(gudang, "Lama").await;
    let id = message_id();
    let sent = batch(vec![says(id, umum, "lagi rusak"), links(id, Some(other))]);
    rani.send(&sent).await;
    world.answered().await;
    assert!(matches!(rani.steps(rule).await[0], RunStep::Made { .. }));
    let copy = rani.full_copy().await;
    assert_eq!(copy.message(id).unwrap().task.as_ref().unwrap().task, other);

    // A private task shows up nowhere, and belongs to whoever sees it.
    let deeds = [
        makes(own, "Diam", dewi.id),
        posts(umum, "ada {tugas} {pemilik}"),
    ];
    let steps = does(&world, dewi, umum, &deeds).await;
    let RunStep::Made { task, .. } = &steps[0] else {
        panic!("{steps:?}");
    };
    assert!(dewi.sees_task(*task).await);
    assert!(!rani.sees_task(*task).await);
    let copy = rani.full_copy().await;
    let told = copy.messages();
    assert!(
        told.iter()
            .all(|it| it.task.as_ref().is_none_or(|it| it.task != *task))
    );
    // What the author wrote into the post, the post says.
    assert_eq!(body(told.last().unwrap()), "ada PR-1 Diam Dewi");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn words_are_filled_in_and_call_nobody_else(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![
            makes(gudang, "{pesan}", budi.id),
            posts(
                umum,
                "{tugas} @{pemilik} | {message} | {nama} | {place} | {apa}",
            ),
        ],
    );
    let rule = rani.makes_rule(&plan).await;
    dewi.say(umum, "@kanal @semua @dewi rusak {tempat} {pemilik}")
        .await;
    world.answered().await;
    let steps = rani.steps(rule).await;
    let RunStep::Posted { text, message, .. } = &steps[1] else {
        panic!("{steps:?}");
    };
    // What was filled in is never looked at again.
    let filled = "@kanal @semua @dewi rusak {tempat} {pemilik}";
    assert_eq!(
        *text,
        format!("GD-1 {filled} @Budi | {filled} | Dewi | #umum | {{apa}}")
    );
    let called = |items: Vec<inupm_protocol::InboxItem>| {
        let about = about_thread(*message);
        items.iter().any(|it| subject(it.source) == about)
    };
    assert!(called(budi.news().await));
    assert!(!called(dewi.news().await));
    assert!(!called(rani.news().await));
    // What stands in the plan calls everyone, also the one it runs as.
    let steps = does(&world, rani, umum, &[posts(umum, "@kanal {pesan}")]).await;
    let RunStep::Posted { message, .. } = &steps[0] else {
        panic!("{steps:?}");
    };
    for person in [rani, dewi, budi] {
        let news = person.news().await;
        let item = news
            .iter()
            .find(|it| subject(it.source) == about_thread(*message));
        let item = item.expect("everyone is called");
        assert_eq!((item.reason, item.from), (InboxReason::Mention, rani.id));
        assert!(item.rule.is_some());
    }

    // The words of a task, its owner, and the project.
    let hears = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Stage {
            stage: stage(gudang, 1),
        },
        vec![tells(rani.id, "{task}|{owner}|{name}|{message}|{place}")],
    );
    let rule = rani.makes_rule(&hears).await;
    let task = rani.plan(gudang, "Judul {pesan}").await;
    rani.act(with_owner(task, dewi.id)).await;
    rani.act(to_stage(task, stage(gudang, 1))).await;
    world.answered().await;
    let text = "GD-2 Judul {pesan}|Dewi|||Gudang";
    assert_eq!(rani.steps(rule).await, [told(rani.id, text)]);
    // The name of now, also of a rule that spoke.
    let hears = rule_plan(
        in_chat_home(umum),
        on_word("halo"),
        vec![tells(rani.id, "{nama}")],
    );
    let rule = rani.makes_rule(&hears).await;
    does(&world, dewi, umum, &[posts(umum, "halo")]).await;
    assert_eq!(rani.steps(rule).await, [told(rani.id, "Penjaga")]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn long_texts_are_cut(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let plan = |deeds| rule_plan(in_chat_home(umum), on_word("rusak"), deeds);
    let first = plan(vec![
        makes(gudang, "{pesan}", rani.id),
        posts(umum, "{pesan}{pesan}"),
        tells(rani.id, "{pesan}"),
    ]);
    let second = plan(vec![
        asks_for(dewi.id, "{pesan}"),
        tells(rani.id, "{pesan}"),
        tells(rani.id, "{pesan}"),
    ]);
    let rules = [
        rani.makes_rule(&first).await,
        rani.makes_rule(&second).await,
    ];
    let long = format!("rusak {}", "é".repeat(limits::MESSAGE - 6));
    dewi.say(umum, &long).await;
    world.answered().await;
    let cut = |most: usize| format!("{}…", long.chars().take(most - 1).collect::<String>());
    let steps = rani.steps(rules[0]).await;
    let RunStep::Made { title, task, .. } = &steps[0] else {
        panic!("{steps:?}");
    };
    assert_eq!(*title, cut(limits::TASK_TITLE));
    assert_eq!(rani.see(*task).await.title, *title);
    let RunStep::Posted { text, message, .. } = &steps[1] else {
        panic!("{steps:?}");
    };
    assert_eq!(*text, cut(limits::MESSAGE));
    let copy = dewi.full_copy().await;
    assert_eq!(body(copy.message(*message).unwrap()), text);
    assert_eq!(steps[2], told(rani.id, &cut(limits::RULE_TEXT)));
    let steps = rani.steps(rules[1]).await;
    let RunStep::Asked {
        title, approval, ..
    } = &steps[0]
    else {
        panic!("{steps:?}");
    };
    assert_eq!(*title, cut(limits::APPROVAL_TITLE));
    assert_eq!(dewi.copy().await.approval(*approval).unwrap().title, *title);
    let one = cut(limits::RULE_TEXT);
    let texts: Vec<_> = rani.told().await.into_iter().map(|it| it.text).collect();
    assert!(texts.contains(&one) && texts.contains(&format!("{one}\n{one}")));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_request_is_about_a_task_that_they_see(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    rani.act(gives(budi.id, Access::Guest)).await;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Stage {
            stage: stage(gudang, 1),
        },
        vec![
            asks_for(dewi.id, "Boleh {tugas}?"),
            asks_for(budi.id, "Boleh?"),
            asks_for(rani.id, "Boleh?"),
        ],
    );
    let rule = rani.makes_rule(&plan).await;
    let task = dewi.plan(gudang, "Rak").await;
    dewi.act(to_stage(task, stage(gudang, 1))).await;
    world.answered().await;
    let copy = rani.copy().await;
    let steps = rani.steps(rule).await;
    for (step, (person, about)) in
        steps
            .iter()
            .zip([(dewi, Some(task)), (budi, None), (rani, Some(task))])
    {
        let RunStep::Asked {
            approval, member, ..
        } = step
        else {
            panic!("{steps:?}");
        };
        assert_eq!(*member, person.id);
        let asked = copy.approval(*approval).unwrap();
        assert_eq!(
            (asked.by, asked.what, asked.task),
            (rani.id, ApprovalKind::Other, about)
        );
        assert_eq!(asked.rule.as_ref().unwrap().id, rule);
        let news = person.news().await;
        let items: Vec<_> = news
            .iter()
            .filter(|it| subject(it.source) == approvals::about(*approval))
            .collect();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].reason, InboxReason::Approval);
        assert_eq!(items[0].rule.as_ref().unwrap().id, rule);
    }
}

/// Finishing one of a series through a rule makes the next one, and an error
/// of the database takes back everything that the run did.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_run_is_whole_and_has_all_consequences(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let umum = rani.channel("umum").await;
    let tag = rani.make_tag("Siap", None).await;
    let done = rani.sees_project(gudang).await.stages.last().unwrap().id;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Tagged { tag },
        vec![
            puts_in(done),
            posts(umum, "Selesai {tugas}"),
            tells(dewi.id, "Selesai"),
        ],
    );
    let rule = rani.makes_rule(&plan).await;
    let details = NewDetails {
        repeat: Some(Repeat::Day),
        ..NewDetails::default()
    };
    let new = with(gudang, "Sapu", dewi.id, details);
    rani.act(Command::CreateTask(new.clone())).await;

    let broken = "
        CREATE FUNCTION fail() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN RAISE 'not now'; END $$;
        CREATE TRIGGER fail BEFORE INSERT ON rule_runs FOR EACH ROW EXECUTE FUNCTION fail()";
    sqlx::raw_sql(broken).execute(&world.pool).await.unwrap();
    let before = world.number("SELECT count(*) FROM messages").await;
    dewi.act(tags(new.id, tag, true)).await;
    world
        .until(
            "SELECT count(*) FROM jobs WHERE kind = 'rule' AND tries = 1",
            1,
        )
        .await;
    assert_eq!(rani.see(new.id).await.stage, new.stage);
    assert_eq!(world.number("SELECT count(*) FROM messages").await, before);
    assert_eq!(dewi.told().await, []);
    // Nobody waits for it, and nothing else does.
    let other = rani.plan(gudang, "Lampu").await;
    dewi.act(to_stage(other, done)).await;
    let whole = sqlx::raw_sql("DROP TRIGGER fail ON rule_runs");
    whole.execute(&world.pool).await.unwrap();
    due_at(&world.pool, ahead(3 * 60 * SECOND)).await;
    world.answered().await;
    assert_eq!(rani.heard(rule).await, [of_task(new.id)]);
    assert_eq!(rani.see(new.id).await.stage, done);
    assert_eq!(dewi.told().await.len(), 1);
    let copy = rani.copy().await;
    let next = copy.tasks();
    let next = next.iter().find(|it| it.title == "Sapu" && it.id != new.id);
    assert_eq!(next.unwrap().details.tags, [tag]);
    assert_eq!(rani.by_rule(rule).await.len(), 1);
}

/// Everything that a rule in a channel knows, by what set it off.
#[sqlx::test(migrator = "MIGRATOR")]
async fn the_newest_runs_stay(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![tells(rani.id, "a")],
    );
    let rule: RuleId = rani.makes_rule(&plan).await;
    let ids: Vec<_> = (0..limits::RULE_RUNS + 2).map(|_| message_id()).collect();
    for part in ids.chunks(30) {
        let said = part.iter().map(|it| says(*it, umum, "rusak")).collect();
        rani.send(&batch(said)).await;
        world.answered().await;
        world
            .run("UPDATE rule_runs SET ran_at = ran_at - interval '2 minutes'")
            .await;
    }
    let runs = dewi.runs(rule).await;
    assert_eq!(runs.len(), limits::RULE_RUNS);
    assert!(runs.is_sorted_by_key(|it| std::cmp::Reverse(it.id)));
    let first = of_message(umum, ids[2]);
    assert!(matches!(first, RunSubject::Message { .. }));
    assert_eq!(runs.last().unwrap().subject, first);
    assert!(
        runs.iter()
            .all(|it| matches!(it.outcome, RunOutcome::Did { .. }))
    );
    assert_eq!(dewi.rules().await[0].last_run, Some(runs[0].id));
    assert_eq!(rani.told().await.len(), ids.len());
}

/// Somebody is called like a word that calls everyone.
#[sqlx::test(migrator = "MIGRATOR")]
async fn no_name_calls_everyone(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![posts(umum, "Halo @{nama}"), posts(umum, "@kanal: {nama}")],
    );
    let rule = rani.makes_rule(&plan).await;
    // With two of them the first name is nobody's.
    for (rename, is_called) in [
        (
            "UPDATE members SET name = 'Kanal Satu' WHERE name = 'Dewi'",
            true,
        ),
        (
            "UPDATE members SET name = 'Kanal Dua' WHERE name = 'Budi'",
            false,
        ),
        (
            "UPDATE members SET name = 'Sini' || id WHERE name = 'Kanal Dua'",
            true,
        ),
        (
            "UPDATE members SET name = 'Sini ' || id WHERE name <> 'Rani'",
            false,
        ),
    ] {
        world.run(rename).await;
        dewi.say(umum, "rusak").await;
        world.answered().await;
        let steps = rani.steps(rule).await;
        // As when a person types it, the one who has that name comes first.
        let typed = if is_called {
            [false, true, false]
        } else {
            [true; 3]
        };
        for (step, expected) in steps.iter().zip([[false, is_called, false], typed]) {
            let RunStep::Posted { message, .. } = step else {
                panic!("{steps:?}");
            };
            let mut called = Vec::new();
            for person in [rani, dewi, budi] {
                let news = person.news().await;
                let about = about_thread(*message);
                called.push(news.iter().any(|it| subject(it.source) == about));
            }
            assert_eq!(called, expected, "{rename}");
        }
    }
}

/// The words of a message that a rule repeats call nobody, also not once
/// somebody replies to the rule.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_reply_to_a_rule_calls_no_one_else(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![posts(umum, "Dicatat: {pesan}")],
    );
    let rule = rani.makes_rule(&plan).await;
    dewi.say(umum, "rusak @kanal").await;
    world.answered().await;
    let steps = rani.steps(rule).await;
    let [RunStep::Posted { message, .. }] = steps[..] else {
        panic!("{steps:?}");
    };
    dewi.reply(umum, message).await;
    let follow = "SELECT member_id FROM thread_marks WHERE thread_id = $1 AND is_involved";
    let follow = sqlx::query_scalar::<_, i64>(follow).bind(i64::from(message));
    let follow = follow.fetch_all(&world.pool).await.unwrap();
    assert_eq!(follow, [i64::from(dewi.id)]);
}

/// What a rule asks for takes no room from whoever it runs as.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_has_room_of_its_own_to_ask(pool: PgPool) {
    use common::approvals::{asks, new_approval};
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("izin"),
        vec![asks_for(dewi.id, "Boleh?")],
    );
    let rule = rani.makes_rule(&plan).await;
    let asked = async || {
        dewi.say(umum, "izin").await;
        world.answered().await;
        matches!(rani.steps(rule).await[..], [RunStep::Asked { .. }])
    };
    assert!(asked().await);
    let fill = "WITH more AS (
            INSERT INTO approvals (workspace_id, id, asked_by, asked_at, kind, title, note,
                is_in_order, rule_id)
            SELECT workspace_id, n, asked_by, now(), 'other', 'Isi', '', false, rule_id
            FROM approvals, generate_series(1, 999) n
            RETURNING workspace_id, id
        ) INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
        SELECT more.workspace_id, more.id, member_id, place FROM more, approval_people";
    world.run(fill).await;
    assert!(!asked().await, "{} wait", limits::APPROVALS);
    assert_eq!(rani.steps(rule).await, [fails(RunFailure::Other)]);
    rani.act(asks(&new_approval(&[dewi.id]))).await;
    // Another rule of hers, and this one once somebody answered.
    let steps = does(&world, rani, umum, &[asks_for(dewi.id, "Boleh?")]).await;
    assert!(matches!(steps[..], [RunStep::Asked { .. }]), "{steps:?}");
    world
        .run("UPDATE approvals SET is_waiting = false, is_withdrawn = true WHERE title = 'Isi'")
        .await;
    assert!(asked().await);
}
