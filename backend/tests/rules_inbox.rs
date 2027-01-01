//! Who sees a rule, and what people see of what it did. Sections 100, 104, and
//! 105 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{goals::gives, inbox::*, rules::*, work::*, *};
use inupm_protocol::{
    Access, ByRule, ChannelField, Command, FoundMessages, InboxFilter, InboxReason, InboxSource,
    InboxSubject, Load, MessageContent, MessageSearch, NewMessage, Posting, Record, RecordKey,
    RuleDeed, RulePlan, RuleTrigger, RunStep, Scope, http, search,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

async fn raw_snapshot(person: &Person) -> String {
    let (status, text) = person.get(&http::snapshot(person.workspace)).await;
    assert_eq!(status, 200);
    text
}

/// One that says a word and lets a rule answer.
async fn sets_off(
    world: &World,
    by: &Person,
    plan: &RulePlan,
) -> (inupm_protocol::RuleId, Vec<RunStep>) {
    let rule = by.makes_rule(plan).await;
    let (RuleTrigger::Words { words }, inupm_protocol::RuleHome::Channel { conversation }) =
        (&plan.trigger, plan.home)
    else {
        panic!("{plan:?}");
    };
    world.rani.say(conversation, &words[0]).await;
    world.answered().await;
    (rule, by.steps(rule).await)
}

/// The home, live, after an absence, and anew. Who does not see it gets the
/// name of the rule with what it did, and nothing else.
#[sqlx::test(migrator = "MIGRATOR")]
async fn only_those_in_its_home_see_a_rule(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let hidden = rani.make_channel("sembunyi", true, &[dewi.id]).await;
    let gudang = rani.project("Gudang").await;
    let before = budi.copy().await;
    let (mut out, mut in_it) = (before.clone(), dewi.copy().await);
    let (mut hears, mut hears_all) = (budi.follow(&out).await, dewi.follow(&in_it).await);
    let other = sari.copy().await;
    let elsewhere = sari.follow(&other).await;

    let plan = RulePlan {
        name: "Penjaga malam".to_owned(),
        ..rule_plan(
            in_chat_home(hidden),
            on_word("rahasia"),
            vec![
                posts(umum, "Untuk semua"),
                makes(gudang, "Tugas biasa", budi.id),
                tells(budi.id, "Untuk Budi"),
            ],
        )
    };
    let plan = only_if(
        plan,
        vec![inupm_protocol::RuleCondition::Author { member: rani.id }],
    );
    let (rule, steps) = sets_off(&world, rani, &plan).await;
    let (gone, _) = {
        let plan = RulePlan {
            name: "Rahasia lama".to_owned(),
            ..rule_plan(
                in_chat_home(hidden),
                on_word("diam"),
                vec![posts(hidden, "rahasia")],
            )
        };
        sets_off(&world, rani, &plan).await
    };
    rani.act(switches(rule, false)).await;
    rani.act(switches(rule, true)).await;
    rani.act(deletes_rule(gone)).await;
    let last = rani.say_seq(umum).await;
    out.follow_to(&mut hears, last).await;
    in_it.follow_to(&mut hears_all, last).await;

    in_it.must_match(dewi).await;
    assert_eq!(in_it.rules().count(), 1);
    assert_eq!(
        in_it.rule(rule).unwrap().last_run,
        Some(dewi.runs(rule).await[0].id)
    );
    assert!(hears_all.heard.contains("Rahasia lama"));

    out.must_match(budi).await;
    assert_eq!(out.rules().count(), 0);
    let mut late = before.clone();
    let mut again = budi.follow(&before).await;
    late.follow_to(&mut again, last).await;
    late.must_match(budi).await;
    let (_, listed) = budi.inbox().await;
    let runs = [
        budi.runs(rule).await,
        budi.runs(gone).await,
        budi.runs(rule_id()).await,
    ];
    assert!(runs.iter().all(Vec::is_empty));
    let texts = [
        hears.heard.clone(),
        again.heard.clone(),
        listed.heard.clone(),
        raw_snapshot(budi).await,
    ];
    for text in &texts {
        for secret in [
            "rahasia",
            "Rahasia lama",
            "runs_as",
            "\"deeds\"",
            &gone.get().to_string(),
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
    assert!(texts[0].contains("Penjaga malam"));
    for text in [elsewhere.heard.clone(), raw_snapshot(sari).await] {
        assert!(!text.contains("Penjaga") && !text.contains("rahasia"));
    }

    // What it did has its name, also once it goes by another one.
    let RunStep::Posted { message, .. } = steps[0] else {
        panic!("{steps:?}");
    };
    let copy = budi.full_copy().await;
    let by = |name: &str| ByRule {
        id: rule,
        name: name.to_owned(),
    };
    assert_eq!(
        copy.message(message).unwrap().rule,
        Some(by("Penjaga malam"))
    );
    let item = budi.told().await.remove(0);
    assert_eq!(
        (item.text.as_str(), item.rule),
        ("Untuk Budi", Some(by("Penjaga malam")))
    );
    let InboxSource::Rule { subject: about, .. } = item.source else {
        panic!("{:?}", item.source);
    };
    assert_eq!(item.source.scope(), Scope::Own);
    assert!(
        matches!(about, inupm_protocol::RunSubject::Message { conversation, .. }
        if conversation == hidden)
    );
    // In and out of its home, live and after an absence.
    for command in [
        adds(hidden, budi.id),
        removes(hidden, budi.id),
        adds(hidden, budi.id),
        sets_channel(hidden, ChannelField::Privacy { is_private: false }),
        removes(hidden, budi.id),
        sets_channel(hidden, ChannelField::Privacy { is_private: true }),
        changes_rule(
            rule,
            &RulePlan {
                home: in_chat_home(umum),
                ..plan.clone()
            },
        ),
        changes_rule(rule, &plan),
    ] {
        rani.act(command).await;
        let last = rani.say_seq(umum).await;
        out.follow_to(&mut hears, last).await;
        out.must_match(budi).await;
        // What it did before it moved stays out of sight, also once it is back.
        let has_it = out.rule(rule).is_some_and(|it| it.last_run.is_some());
        assert_eq!(budi.runs(rule).await.is_empty(), !has_it);
    }
    assert!(out.rule(rule).is_none());
    drop(hears);
    late.follow_to(&mut budi.follow(&late).await, out.cursor)
        .await;
    late.must_match(budi).await;

    // By the name of now, and nobody hears of that.
    let renamed = RulePlan {
        name: "Nama baru".to_owned(),
        ..plan.clone()
    };
    rani.act(changes_rule(rule, &renamed)).await;
    rani.act(deletes_rule(rule)).await;
    let copy = budi.full_copy().await;
    assert_eq!(copy.message(message).unwrap().rule, Some(by("Nama baru")));
    assert_eq!(budi.told().await[0].rule, Some(by("Nama baru")));
    assert_eq!(rani.runs(rule).await, []);
    rani.act(restores_rule(rule)).await;

    // A guest sees what is in a channel of theirs, and may not touch it.
    rani.act(changes_rule(
        rule,
        &RulePlan {
            home: in_chat_home(umum),
            ..renamed
        },
    ))
    .await;
    rani.act(gives(budi.id, Access::Guest)).await;
    assert!(budi.copy().await.rule(rule).is_some());
    assert_eq!(budi.runs(rule).await, []);
    rani.say(umum, "rahasia").await;
    world.answered().await;
    assert_eq!(budi.runs(rule).await.len(), 1);
}

/// Words of a private channel do not come along with a rule that leaves it.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_leaves_its_runs_behind(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let hidden = rani.make_channel("rahasia", true, &[dewi.id]).await;
    let plan = rule_plan(
        in_chat_home(hidden),
        on_word("gaji"),
        vec![posts(hidden, "Dicatat: {pesan}")],
    );
    let rule = rani.makes_rule(&plan).await;
    dewi.say(hidden, "gaji Budi dipotong").await;
    world.answered().await;
    // Another plan in the same place is no reason to forget.
    let plan = rule_plan(plan.home, plan.trigger, vec![tells(dewi.id, "a")]);
    dewi.act(changes_rule(rule, &plan)).await;
    assert_eq!(dewi.runs(rule).await.len(), 1);
    let plan = RulePlan {
        home: in_chat_home(umum),
        ..plan
    };
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let seq = dewi.act(changes_rule(rule, &plan)).await;
    copy.follow_to(&mut live, seq).await;
    for it in [copy.rule(rule), budi.copy().await.rule(rule)] {
        assert_eq!(it.expect("it is here now").last_run, None);
    }
    for person in [budi, dewi] {
        assert_eq!(person.runs(rule).await, []);
    }
    budi.say(umum, "gaji").await;
    world.answered().await;
    assert_eq!(budi.runs(rule).await.len(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_a_rule_said_belongs_to_nobody(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![
            posts(umum, "Lapor ya @semua"),
            posts(umum, "Terima kasih @dewi"),
        ],
    );
    let rani_reads = |copy: &Copy| match copy.records[&RecordKey::ReadMark { conversation: umum }] {
        Record::ReadMark(it) => (it.unread.map_or(0, |it| it.count), it.mentions),
        ref other => panic!("{other:?}"),
    };
    let (rule, steps) = sets_off(&world, rani, &plan).await;
    // Saying something reads what was there, so these two are all.
    assert_eq!(rani_reads(&rani.copy().await).0, 2);
    let RunStep::Posted { message, .. } = steps[0] else {
        panic!("{steps:?}");
    };

    // It is nobody's to edit, and everyone's to delete who may post there.
    let edit = Command::EditMessage {
        message,
        body: "Lain".to_owned(),
    };
    for person in [rani, dewi] {
        person.refused(edit.clone(), UNAVAILABLE).await;
    }
    let (delete, restore) = (
        Command::DeleteMessage { message },
        Command::RestoreMessage { message },
    );
    dewi.act(delete.clone()).await;
    let copy = rani.full_copy().await;
    let is_gone = copy
        .message(message)
        .is_none_or(|it| it.content == MessageContent::Deleted);
    assert!(is_gone);
    budi.act(restore.clone()).await;
    // Where only managers post, only they delete it.
    let posting = |value| sets_channel(umum, ChannelField::Posting { value });
    rani.act(posting(Posting::Managers)).await;
    dewi.refused(delete.clone(), UNAVAILABLE).await;
    rani.act(delete.clone()).await;
    budi.refused(restore.clone(), UNAVAILABLE).await;
    rani.act(posting(Posting::Everyone)).await;
    budi.act(restore.clone()).await;
    world.make_guest(budi).await;
    budi.refused(delete, UNAVAILABLE).await;

    // Rani did not write it, so an answer or a reaction is no news to her.
    let was = rani.news().await.len();
    dewi.act(reacts(message, "👍", true)).await;
    dewi.reply(umum, message).await;
    assert_eq!(rani.news().await.len(), was);
    // Passing it on keeps the name of the rule.
    let passed = passes_on(umum, message);
    let id = passed.id;
    dewi.act(Command::SendMessage(passed)).await;
    let copy = budi.full_copy().await;
    let passed = copy.message(id).unwrap();
    let quote = passed.quote.as_ref().unwrap();
    assert_eq!(
        (quote.author, quote.rule.as_ref().unwrap().id),
        (rani.id, rule)
    );
    assert_eq!((passed.author, passed.rule.as_ref()), (dewi.id, None));
    let twice = NewMessage {
        body: "lagi".to_owned(),
        ..passes_on(umum, id)
    };
    let id = twice.id;
    dewi.act(Command::SendMessage(twice)).await;
    let copy = budi.full_copy().await;
    // Passed on once more, it is still what the rule said.
    let quote = copy.message(id).unwrap().quote.as_ref().unwrap();
    assert_eq!(quote.rule.as_ref().unwrap().id, rule);

    // Found by its words, and not as something that Rani said.
    let find = async |author| {
        let wanted = MessageSearch {
            words: "lapor".to_owned(),
            author,
            ..MessageSearch::default()
        };
        let path = search::search_messages(dewi.workspace);
        let found: FoundMessages = dewi.ask_json(&path, &wanted).await.unwrap();
        found
            .messages
            .into_iter()
            .map(|it| it.id)
            .collect::<Vec<_>>()
    };
    assert!(find(None).await.contains(&message));
    assert_eq!(find(Some(rani.id)).await, []);
}

/// Nothing that a rule changed is an entry of its person, although both did it
/// within five minutes.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_history_keeps_both_apart(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let gudang = rani.project("Gudang").await;
    let tag = rani.make_tag("Siap", None).await;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Tagged { tag },
        vec![puts_in(stage(gudang, 1)), gives_to(budi.id)],
    );
    let rule = rani.makes_rule(&plan).await;
    let task = rani.plan(gudang, "Rak").await;
    rani.act(to_stage(task, stage(gudang, 2))).await;
    rani.act(tags(task, tag, true)).await;
    world.answered().await;
    // Taken back at once: of one person both entries would go.
    rani.act(to_stage(task, stage(gudang, 2))).await;
    let page = rani.look_up(Load::History { task, before: None }).await;
    let mut entries: Vec<_> = page.changes.iter().collect();
    entries.sort_by_key(|it| it.number);
    let by: Vec<_> = entries
        .iter()
        .map(|it| it.rule.as_ref().map(|it| it.id))
        .collect();
    assert_eq!(by, [None, None, None, Some(rule), Some(rule), None]);
    assert!(entries.iter().all(|it| it.by == rani.id));
    assert_eq!(page.count, Some(6));

    // A comment is news for those who take part, and the rule gave Budi that.
    let news = budi.news().await;
    let item = news
        .iter()
        .find(|it| it.reason == InboxReason::Assigned)
        .unwrap();
    assert_eq!((item.from, item.rule.as_ref().unwrap().id), (rani.id, rule));
}

/// A task that a rule made as Rani is none that she made.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_involves_nobody_it_ran_as(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![
            makes(gudang, "Urus", dewi.id),
            makes(gudang, "Milikku", rani.id),
        ],
    );
    let (rule, steps) = sets_off(&world, rani, &plan).await;
    let made: Vec<_> = steps
        .iter()
        .map(|it| match it {
            RunStep::Made { task, .. } => *task,
            other => panic!("{other:?}"),
        })
        .collect();
    budi.comment(made[0], "Kapan?").await;
    let about =
        |task| move |it: &&inupm_protocol::InboxItem| subject(it.source) == about_task(task);
    let news = rani.news().await;
    assert_eq!(news.iter().filter(about(made[0])).count(), 0);
    let mine: Vec<_> = news.iter().filter(about(made[1])).collect();
    assert_eq!(mine.len(), 1, "a rule gave it to her, she did not take it");
    assert_eq!(
        (mine[0].reason, mine[0].from),
        (InboxReason::Assigned, rani.id)
    );
    assert_eq!(mine[0].rule.as_ref().unwrap().id, rule);
    let reasons: Vec<_> = dewi.news().await.iter().map(|it| it.reason).collect();
    assert!(reasons.contains(&InboxReason::Assigned) && reasons.contains(&InboxReason::Comment));
}

/// Somebody asks for approval through a rule, and is asked themselves.
#[sqlx::test(migrator = "MIGRATOR")]
async fn one_can_be_asked_by_ones_own_rule(pool: PgPool) {
    use common::approvals::{about, answers, deletes, no, takes_back, withdraws, yes};
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![asks_for(rani.id, "Boleh?"), asks_for(dewi.id, "Boleh?")],
    );
    let (rule, steps) = sets_off(&world, rani, &plan).await;
    let ids: Vec<_> = steps
        .iter()
        .map(|it| match it {
            RunStep::Asked { approval, .. } => *approval,
            other => panic!("{other:?}"),
        })
        .collect();
    let (mut copy, mut live) = rani.inbox().await;
    for command in [
        yes(ids[0]),
        takes_back(ids[0]),
        no(ids[0], "Nanti"),
        takes_back(ids[0]),
        withdraws(ids[0], true),
        withdraws(ids[0], false),
    ] {
        let seq = rani.act(command).await;
        copy.follow_to(&mut live, seq).await;
        copy.must_match(rani).await;
        let approval = copy.approval(ids[0]).unwrap();
        assert_eq!(approval.rule.as_ref().unwrap().id, rule);
        let items = copy
            .items()
            .filter(|it| subject(it.source) == about(ids[0]));
        assert!(items.count() <= 1);
    }
    // The answer of somebody else is news, from them and from no rule.
    dewi.act(yes(ids[1])).await;
    let news = rani.news().await;
    let item = news
        .iter()
        .find(|it| subject(it.source) == about(ids[1]))
        .unwrap();
    assert_eq!((item.reason, item.from), (InboxReason::Answered, dewi.id));
    assert_eq!(item.rule, None);
    assert_eq!(
        answers(rani.copy().await.approval(ids[1]).unwrap()),
        [Some(true)]
    );
    rani.act(yes(ids[0])).await;
    rani.act(takes_back(ids[0])).await;
    let seq = rani.act(deletes(ids[0])).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(rani).await;
}

/// What a rule tells: one item for each run and person, one row for the rule.
#[sqlx::test(migrator = "MIGRATOR")]
async fn what_a_rule_tells_is_one_row(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let hidden = rani.make_channel("sembunyi", true, &[dewi.id]).await;
    let deed = |person: &Person, text: &str| -> RuleDeed { tells(person.id, text) };
    let plan = rule_plan(
        in_chat_home(hidden),
        on_word("rusak"),
        vec![deed(budi, "Satu"), deed(rani, "Kamu"), deed(budi, "Dua")],
    );
    let (mut copy, mut live) = budi.inbox().await;
    let (rule, _) = sets_off(&world, rani, &plan).await;
    let other = rani.makes_rule(&plan).await;
    dewi.say(hidden, "rusak").await;
    world.answered().await;
    let umum = rani.channel("umum").await;
    macro_rules! follow {
        () => {
            let seq = rani.say_seq(umum).await;
            copy.follow_to(&mut live, seq).await;
            copy.must_match(budi).await;
        };
    }
    follow!();
    let rows = copy.rows(InboxFilter::All);
    let about: Vec<_> = rows.iter().map(|it| (it.about, it.items.len())).collect();
    assert_eq!(
        about
            .iter()
            .copied()
            .collect::<std::collections::HashMap<_, _>>(),
        [
            (InboxSubject::Rule { rule }, 2),
            (InboxSubject::Rule { rule: other }, 1)
        ]
        .into()
    );
    assert!(copy.items().all(|it| it.text == "Satu\nDua" && !it.is_read));
    for filter in [
        InboxFilter::Tasks,
        InboxFilter::Mentions,
        InboxFilter::Later,
    ] {
        assert_eq!(copy.rows(filter), []);
    }
    let counts = copy.counts();
    assert_eq!(
        (counts.all.rows, counts.all.unread, counts.tasks.rows),
        (2, 2, 0)
    );
    assert_eq!(rani.told().await.len(), 3);

    // Read by the row, cleared, put off, and back.
    let first = copy.cursor;
    budi.act(reads(InboxSubject::Rule { rule }, first)).await;
    follow!();
    assert_eq!(copy.counts().all.unread, 1);
    let ids: Vec<_> = copy
        .items()
        .filter(|it| subject(it.source) == InboxSubject::Rule { rule })
        .map(|it| it.id)
        .collect();
    for command in [
        marks(&ids[..1], false, first),
        puts_off(&ids, Some(own::ahead(own::DAY)), first),
        puts_off(&ids, None, first),
        clears(&ids, true, first),
        clears(&ids, false, first),
        clears(&ids, true, first),
    ] {
        budi.act(command).await;
        follow!();
    }
    assert_eq!(copy.counts().all.rows, 1);
    // A new one makes a row once more, without the cleared ones.
    dewi.say(hidden, "rusak").await;
    world.answered().await;
    follow!();
    assert_eq!(copy.rows(InboxFilter::All).len(), 2);
    // The run goes and the rule as well, and what was told stays.
    world.run("DELETE FROM rule_runs").await;
    rani.act(deletes_rule(other)).await;
    follow!();
    assert_eq!(copy.rows(InboxFilter::All).len(), 2);
    assert_eq!(budi.told().await.len(), 3);
}

/// However much a rule told someone, one thing more is not all of it again.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_long_row_is_not_told_again(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![tells(budi.id, "{pesan}"), tells(dewi.id, "{pesan}")],
    );
    let (rule, _) = sets_off(&world, rani, &plan).await;
    world
        .run(
            "INSERT INTO inbox_items (workspace_id, member_id, reason, from_id, at, raised,
                shown_at, rule_id, run_id, told, told_about, is_cleared)
            SELECT workspace_id, member_id, reason, from_id, at - n * interval '1 minute', raised,
                shown_at - n * interval '1 minute', rule_id, 1000000 + n, told, told_about, n > 200
            FROM inbox_items, generate_series(1, 400) n WHERE reason = 'rule'",
        )
        .await;
    let (mut copy, mut live) = budi.inbox().await;
    assert_eq!(copy.items().count(), 201);
    let oldest = copy.items().min_by_key(|it| it.shown_at).unwrap().id;
    let newest = copy.items().max_by_key(|it| it.shown_at).unwrap().id;
    let mut fresh = budi.copy().await;
    let mut live_too = budi.follow(&fresh).await;
    let up_to = copy.cursor;
    dewi.say(umum, "rusak").await;
    world.answered().await;
    budi.act(marks(&[oldest], true, up_to)).await;
    budi.act(clears(&[oldest], true, up_to)).await;
    let seq = budi.act(clears(&[oldest], false, up_to)).await;
    while copy.cursor < seq {
        let delivery = live.delivery().await;
        let items = delivery
            .records
            .iter()
            .filter(|it| matches!(it, Record::InboxItem(_)));
        let count = items.count();
        assert!(count <= 21, "{count} items");
        copy.apply(delivery);
    }
    // Whoever had all of it has all of it still.
    copy.must_match(budi).await;
    assert!(copy.item(oldest).unwrap().is_read);
    assert_eq!(copy.items().count(), 202);
    // Whoever had nothing of it gets the newest along.
    fresh.follow_to(&mut live_too, seq).await;
    assert!(fresh.item(newest).is_some());
    let seq = budi.act(reads(InboxSubject::Rule { rule }, seq)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;
    assert_eq!(copy.counts().all.unread, 0);
}
