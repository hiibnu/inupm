//! Rules from their plan to what they did. Sections 100 to 105 of
//! `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{inbox::*, own::*, rules::*, work::*, *};
use inupm_protocol::{
    Command, InboxReason, InboxSubject, Message, MessageContent, MinuteOfDay, RefusalReason,
    RuleCondition, RuleDeed, RuleHome, RuleTrigger, RunFailure, RunOutcome, RunStep, Timestamp,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_word_makes_a_task_and_says_so(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let home = RuleHome::Channel { conversation: umum };
    let deeds = vec![
        RuleDeed::MakeTask {
            project: gudang,
            title: "Urus {pesan}".to_owned(),
            owner: dewi.id,
        },
        RuleDeed::Post {
            conversation: umum,
            text: "@{pemilik} tolong {tugas}".to_owned(),
        },
        tells(rani.id, "Ada {tugas}"),
    ];
    let mut unknown = rule_plan(home, on_word("rusak"), deeds.clone());
    unknown.deeds[1] = RuleDeed::AddTag { tag: tag_id() };
    let id = rule_id();
    let refused = Command::CreateRule { id, plan: unknown };
    rani.refused(refused, RefusalReason::Unavailable).await;
    let rule = rani
        .makes_rule(&rule_plan(home, on_word("rusak"), deeds))
        .await;
    assert_eq!(dewi.rules().await.len(), 1);

    dewi.say(umum, "Semua baik").await;
    world.answered().await;
    assert_eq!(rani.runs(rule).await, []);

    let heard = dewi.say(umum, "Rak rusak").await;
    world.answered().await;
    let steps = dewi.steps(rule).await;
    let [
        RunStep::Made { task, .. },
        RunStep::Posted { message, .. },
        RunStep::Told { text, .. },
    ] = &steps[..]
    else {
        panic!("{steps:?}");
    };
    assert_eq!(text, "Ada GD-1 Urus Rak rusak");
    let made = dewi.see(*task).await;
    assert_eq!(
        (made.title.as_str(), made.owner),
        ("Urus Rak rusak", dewi.id)
    );
    let copy = dewi.full_copy().await;
    assert_eq!(
        copy.message(heard).unwrap().task.as_ref().unwrap().task,
        *task
    );
    let said = copy.message(*message).unwrap();
    assert_eq!(said.author, rani.id);
    assert_eq!(said.rule.as_ref().unwrap().name, "Penjaga");
    assert!(rani.by_rule(rule).await.len() >= 2);

    // The person it ran as hears of it, although they are its author.
    let (copy, _) = rani.inbox().await;
    let told = copy.items().find(|it| it.reason == InboxReason::Rule);
    let told = told.unwrap();
    assert_eq!(subject(told.source), InboxSubject::Rule { rule });
    assert_eq!(
        (told.text.as_str(), told.from),
        ("Ada GD-1 Urus Rak rusak", rani.id)
    );
    let (copy, _) = dewi.inbox().await;
    let reasons: Vec<_> = copy.items().map(|it| it.reason).collect();
    assert!(reasons.contains(&InboxReason::Mention), "{reasons:?}");
    assert!(reasons.contains(&InboxReason::Assigned), "{reasons:?}");
    let last = rani.rules().await[0].last_run;
    assert_eq!(last, Some(rani.runs(rule).await[0].id));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_status_and_a_tag_are_heard_and_go_on(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let home = RuleHome::Project { project: gudang };
    let tag = rani.make_tag("Siap", None).await;
    let stages = rani.sees_project(gudang).await.stages;
    let (first, last) = (stages[0].id, stages[stages.len() - 1].id);
    let when = RuleTrigger::Stage { stage: last };
    let plan = rule_plan(home, when, vec![puts_on(tag)]);
    let adds_tag = rani.makes_rule(&plan).await;
    let mut back = rule_plan(
        home,
        RuleTrigger::Tagged { tag },
        vec![
            RuleDeed::SetStage { stage: first },
            RuleDeed::Assign { member: dewi.id },
        ],
    );
    back.conditions = vec![RuleCondition::Owner { member: dewi.id }];
    let back = dewi.makes_rule(&back).await;

    let task = new_task(gudang, "Rak", dewi.id);
    dewi.act(Command::CreateTask(task.clone())).await;
    world.answered().await;
    assert_eq!(rani.runs(adds_tag).await, []);
    dewi.act(to_stage(task.id, last)).await;
    world.answered().await;
    assert_eq!(
        rani.steps(adds_tag).await,
        [RunStep::Tagged { task: task.id, tag }]
    );
    let steps = rani.steps(back).await;
    let why = RunFailure::AlreadySo;
    let moved = RunStep::Moved {
        task: task.id,
        to: first,
    };
    assert_eq!(steps, [moved, RunStep::Failed { why }]);
    assert_eq!(rani.see(task.id).await.stage, first);

    // Nobody runs as a guest, and nothing is made up for later.
    rani.act(tags(task.id, tag, false)).await;
    world.make_guest(dewi).await;
    rani.act(tags(task.id, tag, true)).await;
    world.answered().await;
    assert_eq!(rani.runs(back).await.len(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_clock_tells_once(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let gudang = rani.project("Gudang").await;
    let home = RuleHome::Project { project: gudang };
    let day = told_day(&world).await;
    let old = rani.plan(gudang, "Lama").await;
    rani.act(is_due(old, None, Some(day - 3))).await;
    let text = vec![tells(rani.id, "{tugas} terlambat")];
    let late = rani
        .makes_rule(&rule_plan(home, RuleTrigger::Late, text))
        .await;
    let when = RuleTrigger::Time {
        days: 127,
        minute: MinuteOfDay::try_from(480).unwrap(),
    };
    let plan = rule_plan(home, when, vec![tells(rani.id, "Pagi")]);
    let daily = rani.makes_rule(&plan).await;
    let task = rani.plan(gudang, "Rak").await;
    rani.act(is_due(task, None, Some(day + 1))).await;
    world.answered().await;
    assert!(rani.runs(late).await.is_empty(), "what was late is no news");

    for (later, count) in [(1, [0, 1]), (2, [1, 2]), (5, [1, 2])] {
        // The last one is a day of which the morning passed unseen.
        let morning = morning_of(&world, day + later).await;
        let hours = if later == 5 { 17 } else { 0 };
        let at = morning.unix_millis() + hours * 3600 * SECOND;
        for _ in 0..3 {
            due_at(&world.pool, Timestamp::from_unix_millis(at)).await;
        }
        let runs = [rani.runs(late).await.len(), rani.runs(daily).await.len()];
        assert_eq!(runs, count, "{later}");
    }
    let text = "GD-2 Rak terlambat".to_owned();
    assert_eq!(
        rani.steps(late).await,
        [RunStep::Told {
            member: rani.id,
            text
        }]
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_fails_leaves_nothing_and_a_guest_makes_none(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gone = rani.make_channel("sementara", false, &[dewi.id]).await;
    let home = RuleHome::Channel { conversation: umum };
    let says = |text: &str, conversation| RuleDeed::Post {
        conversation,
        text: text.to_owned(),
    };
    let deeds = vec![says("Satu", gone), says("rusak juga", umum)];
    let rule = dewi
        .makes_rule(&rule_plan(home, on_word("rusak"), deeds))
        .await;
    let plan = rule_plan(home, on_word("juga"), vec![says("rusak", umum)]);
    let other = rani.makes_rule(&plan).await;
    let archive = inupm_protocol::ChannelField::Archived { is_archived: true };
    rani.act(sets_channel(gone, archive)).await;
    rani.say(umum, "rusak").await;
    world.answered().await;
    let runs = rani.runs(rule).await;
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(runs[0].outcome, RunOutcome::Stopped);
    let RunOutcome::Did { steps } = &runs[1].outcome else {
        panic!("{runs:?}");
    };
    let why = RunFailure::ClosedChat;
    assert_eq!(steps[0], RunStep::Failed { why });
    assert!(matches!(steps[1], RunStep::Posted { .. }));
    assert_eq!(rani.runs(other).await.len(), 1);

    let plan = rani.rules().await.remove(0).plan;
    world.make_guest(dewi).await;
    let id = rule_id();
    for command in [
        Command::CreateRule {
            id,
            plan: plan.clone(),
        },
        Command::ChangeRule { rule, plan },
        Command::DeleteRule { rule: other },
    ] {
        dewi.refused(command, RefusalReason::Unavailable).await;
    }
    rani.act(Command::DeleteRule { rule }).await;
    assert_eq!(rani.rules().await.len(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everyone_has_the_same_rules(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let hidden = rani.make_channel("rahasia", true, &[dewi.id]).await;
    let gudang = rani.project("Gudang").await;
    let mut all = Vec::new();
    for person in [rani, dewi, budi] {
        let copy = person.copy().await;
        let live = person.follow(&copy).await;
        all.push((person, copy, live));
    }
    let asks = RuleDeed::Ask {
        member: rani.id,
        title: "Boleh?".to_owned(),
    };
    let says = RuleDeed::Post {
        conversation: umum,
        text: "@semua lihat".to_owned(),
    };
    let makes = RuleDeed::MakeTask {
        project: gudang,
        title: "Urus".to_owned(),
        owner: rani.id,
    };
    let home = RuleHome::Channel { conversation: umum };
    let mut plan = rule_plan(home, on_word("rusak"), vec![asks, says, makes]);
    let rule = rani.makes_rule(&plan.clone()).await;
    macro_rules! all_match {
        () => {
            world.answered().await;
            let seq = rani.say_seq(umum).await;
            for (person, copy, live) in &mut all {
                copy.follow_to(live, seq).await;
                copy.must_match(person).await;
            }
        };
    }
    all_match!();
    dewi.say(umum, "rusak").await;
    all_match!();
    let steps = rani.steps(rule).await;
    assert!(matches!(steps[0], RunStep::Asked { .. }), "{steps:?}");

    // What a rule said is unread for its person, and anyone may delete it.
    let said = rani.by_rule(rule).await;
    let is_post = |it: &&Message| matches!(&it.content, MessageContent::Text { body, .. } if body == "@semua lihat");
    let said = said.iter().find(is_post).unwrap().id;
    let edit = Command::EditMessage {
        message: said,
        body: "Lain".to_owned(),
    };
    rani.refused(edit, RefusalReason::Unavailable).await;
    budi.act(reacts(said, "👍", true)).await;
    budi.act(Command::DeleteMessage { message: said }).await;
    all_match!();
    budi.act(Command::RestoreMessage { message: said }).await;
    all_match!();

    plan.home = RuleHome::Channel {
        conversation: hidden,
    };
    let to = Command::ChangeRule { rule, plan };
    budi.refused(to.clone(), RefusalReason::Unavailable).await;
    dewi.act(to).await;
    all_match!();
    assert_eq!(budi.rules().await, []);
    assert_eq!(dewi.rules().await[0].runs_as, dewi.id);
    rani.act(removes(hidden, dewi.id)).await;
    all_match!();
    assert_eq!(dewi.rules().await, []);
    // It rests now, without a word about it, and its run stayed behind.
    rani.say(hidden, "rusak").await;
    all_match!();
    assert_eq!(rani.runs(rule).await, []);
    assert_eq!(dewi.runs(rule).await, []);
    rani.act(Command::DeleteRule { rule }).await;
    all_match!();
    rani.act(Command::RestoreRule { rule }).await;
    all_match!();
    rani.act(Command::SwitchRule { rule, is_on: false }).await;
    all_match!();
    assert!(!rani.rules().await[0].is_on);
}
