//! What a rule hears, and what it must not hear. Section 102 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use std::collections::BTreeSet;

use common::{own::*, rules::*, work::*, *};
use inupm_protocol::{
    ChannelField, Command, NewDetails, NewMessage, Outcome, Priority, Repeat, RuleCondition,
    RuleId, RuleTrigger, RunSubject, StageKind, TaskField, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn joins_channel(person: &Person, id: inupm_protocol::ConversationId) -> Command {
    adds(id, person.id)
}

fn ranks(task: inupm_protocol::TaskId, value: Priority) -> Command {
    sets(task, TaskField::Priority { value })
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_word_is_heard_where_somebody_says_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let other = rani.make_channel("lain", false, &[dewi.id]).await;
    let plan = rule_plan(
        in_chat_home(umum),
        RuleTrigger::Words {
            words: vec!["Rusak".to_owned(), "tolong aku".to_owned()],
        },
        vec![tells(rani.id, "Ada")],
    );
    let rule = rani.makes_rule(&plan).await;
    let by_budi = RuleCondition::Author { member: budi.id };
    let only_budi = rani.makes_rule(&only_if(plan.clone(), vec![by_budi])).await;

    let root = dewi.say(umum, "Halo").await;
    let mut expected = Vec::new();
    for body in ["rak RUSAK!", "(tolong aku)", "rusak rusak"] {
        let id = dewi.say(umum, body).await;
        expected.push(of_message(umum, id));
    }
    for body in ["merusakkan", "rusaknya", "tolong", "aku tolong"] {
        dewi.say(umum, body).await;
    }
    dewi.say(other, "rusak").await;
    let reply = NewMessage {
        body: "rusak".to_owned(),
        ..replies(message_id(), umum, root)
    };
    expected.push(RunSubject::Message {
        conversation: umum,
        message: reply.id,
        thread: Some(root),
    });
    dewi.act(Command::SendMessage(reply)).await;
    // An edit says nothing new, neither does a line or passing it on.
    dewi.act(Command::EditMessage {
        message: root,
        body: "rusak".to_owned(),
    })
    .await;
    let renamed = ChannelField::Name {
        value: "rusak".to_owned(),
    };
    rani.act(sets_channel(umum, renamed)).await;
    dewi.act(Command::SendMessage(passes_on(umum, root))).await;
    let with_words = NewMessage {
        body: "ini rusak".to_owned(),
        ..passes_on(umum, root)
    };
    expected.push(of_message(umum, with_words.id));
    dewi.act(Command::SendMessage(with_words)).await;
    // One that waited, and one that somebody took back at once.
    let waiting = budi.plan_words(umum, "nanti rusak").await;
    budi.act(sends_now(waiting)).await;
    expected.push(of_message(umum, waiting));
    let taken = message_id();
    let sent = batch(vec![
        says(taken, umum, "rusak"),
        Command::DeleteMessage { message: taken },
    ]);
    assert_eq!(budi.send(&sent).await.outcome, Outcome::Accepted);
    world.answered().await;
    dewi.act(Command::DeleteMessage { message: root }).await;
    dewi.act(Command::RestoreMessage { message: root }).await;
    world.answered().await;
    assert_eq!(rani.heard(rule).await, expected);
    assert_eq!(rani.heard(only_budi).await, [of_message(umum, waiting)]);

    // What a rule says as Budi, Budi did not say. Another rule hears it still.
    let speaks = rule_plan(
        in_chat_home(umum),
        on_word("mulai"),
        vec![posts(umum, "Rak rusak")],
    );
    budi.makes_rule(&speaks).await;
    dewi.say(umum, "mulai").await;
    world.answered().await;
    assert_eq!(rani.heard(rule).await.len(), expected.len() + 1);
    assert_eq!(rani.heard(only_budi).await.len(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whoever_comes_into_a_channel_is_heard(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let open = rani.make_channel("terbuka", false, &[]).await;
    let plan = |home| {
        let says = vec![posts(home, "Halo {nama} di {tempat}")];
        rule_plan(in_chat_home(home), RuleTrigger::Joined, says)
    };
    let rule = rani.makes_rule(&plan(open)).await;
    let general = rani.makes_rule(&plan(umum)).await;
    budi.act(joins_channel(budi, open)).await;
    budi.act(joins_channel(budi, open)).await;
    rani.act(adds(open, dewi.id)).await;
    world.answered().await;
    let both = [of_person(open, budi.id), of_person(open, dewi.id)];
    assert_eq!(rani.heard(rule).await, both);

    // Gone before it was answered.
    let sent = batch(vec![
        removes(open, budi.id),
        adds(open, budi.id),
        removes(open, budi.id),
    ]);
    assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
    world.answered().await;
    assert_eq!(rani.heard(rule).await, both);
    // Several at once are heard one by one.
    rani.act(removes(open, dewi.id)).await;
    rani.act(Command::AddToChannel {
        conversation: open,
        members: vec![budi.id, dewi.id],
    })
    .await;
    world.answered().await;
    assert_eq!(rani.heard(rule).await.len(), 4);

    // With an invitation, or back in the workspace.
    let key = rani.link_token().await;
    let device = device::known(&world, &mailbox::address("tono")).await;
    let tono = device.person(&device.join(key, "Tono Hadi").await.unwrap());
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;
    rani.act(Command::RestoreMember { member: budi.id }).await;
    world.answered().await;
    assert_eq!(rani.heard(general).await, [of_person(umum, tono.id)]);
    let said = tono.by_rule(general).await;
    let words = said.iter().map(|it| match &it.content {
        inupm_protocol::MessageContent::Text { body, .. } => body.as_str(),
        other => panic!("{other:?}"),
    });
    assert_eq!(words.collect::<Vec<_>>(), ["Halo Tono di #umum"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_status_is_heard_when_a_task_gets_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let stages = rani.sees_project(gudang).await.stages;
    let first = stages[0].id;
    let wanted = new_stage(gudang, StageKind::InProgress, "Dicek");
    let into = new_stage(gudang, StageKind::InProgress, "Diuji");
    let (wanted_id, into_id) = (wanted.id, into.id);
    for new in [wanted, into] {
        rani.act(Command::AddStage(new)).await;
    }
    let hears = |stage| {
        rule_plan(
            in_project_home(gudang),
            RuleTrigger::Stage { stage },
            vec![tells(dewi.id, "{tugas}")],
        )
    };
    let rule = rani.makes_rule(&hears(wanted_id)).await;
    let other = rani.makes_rule(&hears(into_id)).await;
    let start = rani.makes_rule(&hears(first)).await;

    // Made in it, moved in, copied, brought back: none of these.
    let mut made = new_task(gudang, "Rak", rani.id);
    made.stage = wanted_id;
    rani.act(Command::CreateTask(made.clone())).await;
    let task = rani.plan(gudang, "Lampu").await;
    for command in [
        to_stage(made.id, wanted_id),
        Command::DeleteTask { task: made.id },
        Command::RestoreTask { task: made.id },
    ] {
        dewi.act(command).await;
    }
    let guest = rani.plan(kantor, "Meja").await;
    rani.act(moves(guest, kantor, gudang)).await;
    world.answered().await;
    for rule in [rule, other, start] {
        assert_eq!(rani.heard(rule).await, []);
    }

    // Given by a person, and given again after an undo.
    for stage in [wanted_id, wanted_id, first, wanted_id] {
        dewi.act(to_stage(task, stage)).await;
        world.answered().await;
    }
    assert_eq!(rani.heard(rule).await, [of_task(task); 2]);
    assert_eq!(rani.heard(start).await, [of_task(task)]);

    // The next one of a series is a new task.
    let series = rani.plan(gudang, "Sapu").await;
    rani.act(repeats(series, Some(Repeat::Day))).await;
    rani.finish(series).await;
    world.answered().await;
    assert_eq!(rani.heard(start).await, [of_task(task)]);

    // Its status becomes another one, and it means that from now on.
    rani.act(Command::DeleteStage {
        stage: wanted_id,
        into: into_id,
    })
    .await;
    world.answered().await;
    let both = BTreeSet::from([i64::from(made.id), i64::from(task)]);
    let moved = rani.heard(other).await.into_iter().map(|it| match it {
        RunSubject::Task { task } => i64::from(task),
        other => panic!("{other:?}"),
    });
    assert_eq!(moved.collect::<BTreeSet<_>>(), both);
    let was = rani.heard(rule).await.len();
    dewi.act(to_stage(series, into_id)).await;
    world.answered().await;
    let heard = rani.heard(rule).await;
    assert_eq!((heard.len(), heard[was]), (was + 1, of_task(series)));

    // What was true then has to be true now.
    let urgent = rani
        .makes_rule(&only_if(hears(into_id), vec![is_urgent()]))
        .await;
    for (before, after, count) in [
        (Priority::Urgent, Priority::Normal, 0),
        (Priority::Normal, Priority::Urgent, 1),
    ] {
        dewi.act(to_stage(task, first)).await;
        dewi.act(ranks(task, before)).await;
        let sent = batch(vec![to_stage(task, into_id), ranks(task, after)]);
        assert_eq!(dewi.send(&sent).await.outcome, Outcome::Accepted);
        world.answered().await;
        assert_eq!(rani.heard(urgent).await.len(), count);
    }
    // Gone, or gone elsewhere.
    for (nth, command) in [
        Command::DeleteTask { task },
        moves(task, gudang, kantor),
        archives(gudang, true),
    ]
    .into_iter()
    .enumerate()
    {
        dewi.act(to_stage(task, first)).await;
        let sent = batch(vec![to_stage(task, into_id), command]);
        assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
        world.answered().await;
        assert_eq!(rani.heard(urgent).await.len(), 1, "{nth}");
        match nth {
            0 => rani.act(Command::RestoreTask { task }).await,
            1 => rani.act(moves(task, kantor, gudang)).await,
            _ => rani.act(archives(gudang, false)).await,
        };
        world.answered().await;
        assert_eq!(rani.heard(urgent).await.len(), 1, "{nth}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_new_task_is_heard_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let old = rani.plan(gudang, "Lama").await;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Created,
        vec![tells(rani.id, "{tugas}"), makes(gudang, "Cek", rani.id)],
    );
    let rule = rani.makes_rule(&plan).await;
    let urgent = rani.makes_rule(&only_if(plan, vec![is_urgent()])).await;

    // Moved in, changed, and brought back: none of these is new.
    let task = rani.plan(kantor, "Meja").await;
    for command in [
        moves(task, kantor, gudang),
        ranks(old, Priority::Urgent),
        Command::DeleteTask { task: old },
        Command::RestoreTask { task: old },
    ] {
        rani.act(command).await;
    }
    world.answered().await;
    assert_eq!(rani.heard(rule).await, []);

    // What it makes itself is no news to it. What follows in the same batch
    // counts.
    let new = new_task(gudang, "Rak", dewi.id);
    let made = new.id;
    let sent = batch(vec![
        Command::CreateTask(new),
        ranks(made, Priority::Urgent),
    ]);
    assert_eq!(dewi.send(&sent).await.outcome, Outcome::Accepted);
    world.answered().await;
    assert_eq!(rani.heard(rule).await[0], of_task(made));
    assert_eq!(rani.heard(urgent).await, [of_task(made)]);

    // The next one of a series is new as well.
    rani.act(repeats(made, Some(Repeat::Day))).await;
    rani.finish(made).await;
    world.answered().await;
    assert_eq!(rani.heard(urgent).await.len(), 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_tag_is_heard_when_a_task_gets_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let [tag, other, third] = [
        rani.make_tag("Siap", None).await,
        rani.make_tag("Cepat", None).await,
        rani.make_tag("Besar", None).await,
    ];
    let home = in_project_home(gudang);
    let hears = rule_plan(
        home,
        RuleTrigger::Tagged { tag },
        vec![tells(dewi.id, "{tugas}")],
    );
    let rule = rani.makes_rule(&hears).await;
    let with_other = RuleCondition::Tag { tag: other };
    let both = rani
        .makes_rule(&only_if(hears.clone(), vec![with_other]))
        .await;

    let details = NewDetails {
        tags: vec![tag],
        ..NewDetails::default()
    };
    let made = with(gudang, "Rak", rani.id, details);
    rani.act(Command::CreateTask(made.clone())).await;
    dewi.act(tags(made.id, tag, true)).await;
    dewi.act(tags(made.id, other, true)).await;
    world.answered().await;
    assert_eq!(rani.heard(rule).await, []);
    dewi.act(tags(made.id, tag, false)).await;
    dewi.act(tags(made.id, tag, true)).await;
    world.answered().await;
    assert_eq!(rani.heard(rule).await, [of_task(made.id)]);
    assert_eq!(rani.heard(both).await, [of_task(made.id)]);

    // It becomes another one, which says nothing about those that had it.
    let task = rani.plan(gudang, "Lampu").await;
    rani.act(Command::MergeTag { tag, into: third }).await;
    world.answered().await;
    assert_eq!(rani.heard(rule).await.len(), 1);
    dewi.act(tags(task, third, true)).await;
    world.answered().await;
    assert_eq!(rani.heard(rule).await, [of_task(made.id), of_task(task)]);
    // The condition means the one it became as well.
    rani.act(Command::MergeTag {
        tag: other,
        into: third,
    })
    .await;
    dewi.act(tags(task, third, false)).await;
    dewi.act(tags(task, third, true)).await;
    world.answered().await;
    assert_eq!(rani.heard(both).await, [of_task(made.id), of_task(task)]);
    // A tag that is gone is heard by nobody, and holds for nobody.
    rani.act(Command::DeleteTag { tag: third }).await;
    dewi.refused(tags(task, third, true), UNAVAILABLE).await;
    world.answered().await;
    assert_eq!(rani.heard(both).await.len(), 2);
}

/// A rule that saves, sleeps, rests, or stands in an archive.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_that_is_not_awake_hears_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let place = rani.make_channel("kerja", false, &[dewi.id]).await;
    let plan = rule_plan(
        in_chat_home(place),
        on_word("rusak"),
        vec![tells(rani.id, "Ada")],
    );
    let rule = dewi.makes_rule(&plan).await;
    let mut count = 0;
    macro_rules! says {
        ($more:expr) => {
            world.answered().await;
            count += $more;
            assert_eq!(rani.heard(rule).await.len(), count);
        };
    }
    let say = || says(message_id(), place, "rusak");
    // What it heard before it was saved or switched goes.
    for after in [
        vec![changes_rule(rule, &plan)],
        vec![switches(rule, false)],
        vec![switches(rule, true)],
        vec![switches(rule, false), switches(rule, true)],
        vec![deletes_rule(rule)],
        vec![restores_rule(rule)],
        vec![deletes_rule(rule), restores_rule(rule)],
    ] {
        let sent = batch([vec![say()], after].concat());
        assert_eq!(dewi.send(&sent).await.outcome, Outcome::Accepted);
        says!(0);
    }
    dewi.act(say()).await;
    says!(1);
    // An archive lets nobody say a word. It brings nothing with it either.
    let archive = |is_archived| sets_channel(place, ChannelField::Archived { is_archived });
    let sent = batch(vec![say(), archive(true)]);
    assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
    says!(0);
    rani.act(archive(false)).await;
    says!(0);
    // While its person may do nothing it hears nothing, and makes up for
    // nothing when they are back.
    for (away, back) in [
        (
            Command::DeactivateMember { member: dewi.id },
            vec![
                Command::RestoreMember { member: dewi.id },
                adds(place, dewi.id),
            ],
        ),
        (
            goals::gives(dewi.id, inupm_protocol::Access::Guest),
            vec![goals::gives(dewi.id, inupm_protocol::Access::Member)],
        ),
        (removes(place, dewi.id), vec![adds(place, dewi.id)]),
    ] {
        // Also what it heard right before.
        let sent = batch(vec![say(), away, say()]);
        assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
        says!(0);
        rani.do_all(back).await;
        says!(0);
        rani.act(say()).await;
        says!(1);
    }
    // Somebody else who saves it again wakes it.
    rani.act(removes(place, dewi.id)).await;
    rani.act(say()).await;
    says!(0);
    rani.act(changes_rule(rule, &plan)).await;
    says!(0);
    rani.act(say()).await;
    says!(1);
}

/// Only the one that caused it itself does not hear it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_a_rule_does_others_hear(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let word = |it: &str| {
        let deeds = vec![posts(umum, it)];
        rule_plan(in_chat_home(umum), on_word(it), deeds)
    };
    let itself = rani.makes_rule(&word("gema")).await;
    let other = rani.makes_rule(&word("gema")).await;
    rani.say(umum, "gema").await;
    world.answered().await;
    // Each heard the person, the other one that heard the person, and the
    // answer to its own, which ends the circle.
    for rule in [itself, other] {
        let runs = rani.runs(rule).await;
        assert_eq!(runs.len(), 3, "{runs:?}");
        assert_eq!(runs[0].outcome, inupm_protocol::RunOutcome::Stopped);
    }

    // A task that a rule gives a status, in a project that listens.
    let (first, last) = (stage(gudang, 0), stage(gudang, 1));
    let chain = |from, to| {
        rule_plan(
            in_project_home(gudang),
            RuleTrigger::Stage { stage: from },
            vec![puts_in(to)],
        )
    };
    let there = rani.makes_rule(&chain(last, first)).await;
    let back = rani.makes_rule(&chain(first, last)).await;
    let task = rani.plan(gudang, "Rak").await;
    rani.act(to_stage(task, last)).await;
    world.answered().await;
    assert_eq!(rani.runs(there).await.len(), 2);
    assert_eq!(rani.runs(back).await.len(), 1);
    assert_eq!(rani.see(task).await.stage, last);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_chain_has_an_end(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let mut rules: Vec<RuleId> = Vec::new();
    for nth in 0..=limits::RULE_CHAIN + 1 {
        let (word, next) = (format!("kata{nth}"), format!("kata{}", nth + 1));
        let plan = rule_plan(in_chat_home(umum), on_word(&word), vec![posts(umum, &next)]);
        rules.push(rani.makes_rule(&plan).await);
    }
    rani.say(umum, "kata0").await;
    world.answered().await;
    for (nth, rule) in rules.iter().enumerate() {
        let runs = rani.runs(*rule).await;
        let outcome = runs.first().map(|it| it.outcome.clone());
        match nth {
            it if it < limits::RULE_CHAIN => {
                assert!(matches!(
                    outcome,
                    Some(inupm_protocol::RunOutcome::Did { .. })
                ));
            }
            it if it == limits::RULE_CHAIN => {
                assert_eq!(outcome, Some(inupm_protocol::RunOutcome::Stopped));
            }
            _ => assert_eq!(outcome, None),
        }
    }
}
