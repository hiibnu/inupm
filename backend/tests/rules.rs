//! Who may make and change rules, and what a plan may say. Sections 100 and 101
//! of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{goals::gives, rules::*, work::*, *};
use inupm_protocol::{
    Access, ChannelField, Command, MinuteOfDay, Outcome, Posting, Priority, RuleCondition,
    RuleDeed, RuleHome, RulePlan, RuleTrigger, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

async fn all_refused(person: &Person, commands: Vec<Command>) {
    for command in commands {
        person.refused(command, UNAVAILABLE).await;
    }
}

fn archives_channel(id: inupm_protocol::ConversationId, is_archived: bool) -> Command {
    sets_channel(id, ChannelField::Archived { is_archived })
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everyone_but_guests_changes_every_rule(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    rani.act(gives(dewi.id, Access::Admin)).await;
    for home in [in_chat_home(umum), in_project_home(gudang)] {
        for (maker, other) in [(rani, budi), (dewi, rani), (budi, dewi)] {
            let mut plan = rule_plan(home, at_time(127, 480), vec![tells(rani.id, "Pagi")]);
            let rule = maker.makes_rule(&plan).await;
            let made = rani.copy().await.rule(rule).unwrap().clone();
            assert_eq!(made.plan, plan);
            assert_eq!((made.by, made.runs_as), (maker.id, maker.id));
            assert!(made.is_on && made.last_run.is_none());

            plan.name = "Lain".to_owned();
            other.act(changes_rule(rule, &plan)).await;
            let changed = rani.copy().await.rule(rule).unwrap().clone();
            assert_eq!((changed.by, changed.at), (maker.id, made.at));
            assert_eq!((changed.runs_as, changed.plan), (other.id, plan.clone()));
            // Saving it again changes nothing that anyone sees.
            let was = world.number(RULE_ROWS).await;
            other.act(changes_rule(rule, &plan)).await;
            for is_on in [true, false, false] {
                other.act(switches(rule, is_on)).await;
            }
            assert_eq!(world.number(RULE_ROWS).await, was + 10_000 + 1_000_000);
            assert_eq!(rani.copy().await.rule(rule).unwrap().runs_as, other.id);
            maker.act(switches(rule, true)).await;
            assert_eq!(rani.copy().await.rule(rule).unwrap().runs_as, other.id);

            maker.act(deletes_rule(rule)).await;
            let was = world.number(RULE_ROWS).await;
            maker.act(deletes_rule(rule)).await;
            assert_eq!(world.number(RULE_ROWS).await, was);
            all_refused(
                maker,
                vec![
                    creates_rule(rule, &plan),
                    changes_rule(rule, &plan),
                    switches(rule, false),
                ],
            )
            .await;
            other.act(restores_rule(rule)).await;
            other.act(restores_rule(rule)).await;
            let back = rani.copy().await.rule(rule).unwrap().clone();
            assert_eq!((back.by, back.plan), (maker.id, plan));
        }
    }
    // Who is in another company, and who left.
    let rule = rani.rules().await.remove(0);
    let was = world.number(RULE_ROWS).await;
    for id in [rule.id, rule_id()] {
        all_refused(
            sari,
            vec![
                creates_rule(rule_id(), &rule.plan),
                changes_rule(id, &rule.plan),
                switches(id, false),
                deletes_rule(id),
                restores_rule(id),
            ],
        )
        .await;
    }
    world.make_guest(budi).await;
    for id in [rule.id, rule_id()] {
        // Also what makes no sense, because a guest is not told that.
        let mut wrong = rule.plan.clone();
        wrong.name.clear();
        all_refused(
            budi,
            vec![
                creates_rule(rule_id(), &rule.plan),
                creates_rule(rule_id(), &wrong),
                changes_rule(id, &rule.plan),
                changes_rule(id, &wrong),
                switches(id, true),
                deletes_rule(id),
                restores_rule(id),
            ],
        )
        .await;
    }
    assert_eq!(world.number(RULE_ROWS).await, was);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_home_that_is_closed_has_one_answer(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let hidden = rani.make_channel("rahasia", true, &[dewi.id]).await;
    // Budi sees this one, and is not in it.
    let open = rani.make_channel("terbuka", false, &[dewi.id]).await;
    let direct = budi.start(&[rani.id]).await;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let own = budi.project("Pribadi").await;
    let theirs = rani.copy().await;
    let theirs = theirs.projects().find(|it| it.is_private).unwrap().id;
    let plan = |home| rule_plan(home, at_time(1, 0), vec![tells(rani.id, "Halo")]);
    let mut rules = Vec::new();
    for home in [hidden, open].map(in_chat_home) {
        rules.push((rani.makes_rule(&plan(home)).await, home));
    }
    let mine = budi.makes_rule(&plan(in_chat_home(umum))).await;
    let gone = rani.makes_rule(&plan(in_chat_home(hidden))).await;
    rani.act(deletes_rule(gone)).await;
    let was = world.number(RULE_ROWS).await;

    let closed = [
        in_chat_home(hidden),
        in_chat_home(open),
        in_chat_home(direct),
        in_chat_home(conversation_id()),
        in_project_home(own),
        in_project_home(theirs),
        in_project_home(project_id()),
    ];
    for home in closed {
        let to = plan(home);
        // Each way in, and from a home that is open.
        budi.refused(creates_rule(rule_id(), &to), UNAVAILABLE)
            .await;
        budi.refused(changes_rule(mine, &to), UNAVAILABLE).await;
    }
    for (rule, home) in rules.iter().copied().chain([(rule_id(), closed[0])]) {
        // Out of a home that is closed, and in there.
        for to in [home, in_chat_home(umum), in_project_home(gudang)] {
            budi.refused(changes_rule(rule, &plan(to)), UNAVAILABLE)
                .await;
        }
        budi.refused(switches(rule, false), UNAVAILABLE).await;
        budi.refused(switches(rule, true), UNAVAILABLE).await;
        budi.refused(restores_rule(rule), UNAVAILABLE).await;
        let taken = creates_rule(rule, &plan(in_chat_home(umum)));
        if rules.iter().any(|it| it.0 == rule) {
            budi.refused(taken, UNAVAILABLE).await;
        }
    }
    for command in [
        deletes_rule(rules[0].0),
        deletes_rule(gone),
        restores_rule(gone),
        deletes_rule(rule_id()),
    ] {
        budi.refused(command, UNAVAILABLE).await;
    }
    assert_eq!(world.number(RULE_ROWS).await, was);
    // Seeing its home is enough for this one.
    budi.act(deletes_rule(rules[1].0)).await;
    budi.refused(restores_rule(rules[1].0), UNAVAILABLE).await;
    dewi.act(restores_rule(rules[1].0)).await;

    // An archived home lets a rule only go.
    let in_kantor = rani.makes_rule(&plan(in_project_home(kantor))).await;
    for (archive, rule, home) in [
        (archives_channel(open, true), rules[1].0, in_chat_home(open)),
        (archives(kantor, true), in_kantor, in_project_home(kantor)),
    ] {
        rani.act(archive).await;
        let was = world.number(RULE_ROWS).await;
        all_refused(
            rani,
            vec![
                creates_rule(rule_id(), &plan(home)),
                changes_rule(rule, &plan(home)),
                changes_rule(rule, &plan(in_chat_home(umum))),
                changes_rule(mine, &plan(home)),
                switches(rule, false),
                restores_rule(rule),
            ],
        )
        .await;
        assert_eq!(world.number(RULE_ROWS).await, was);
        rani.act(deletes_rule(rule)).await;
        rani.refused(restores_rule(rule), UNAVAILABLE).await;
    }
    rani.act(archives(kantor, false)).await;
    rani.act(restores_rule(in_kantor)).await;

    // Whoever may only read along may not post there, but may make a rule.
    let managers = ChannelField::Posting {
        value: Posting::Managers,
    };
    rani.act(sets_channel(umum, managers)).await;
    budi.act(changes_rule(mine, &plan(in_chat_home(umum))))
        .await;
    let mut posting = plan(in_chat_home(umum));
    posting.deeds = vec![posts(umum, "Halo")];
    budi.refused(changes_rule(mine, &posting), UNAVAILABLE)
        .await;
    rani.act(changes_rule(mine, &posting)).await;
    // It is there already, so that the rest can be changed.
    posting.name = "Diperbaiki".to_owned();
    budi.act(changes_rule(mine, &posting)).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_plan_makes_sense(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let (chat, project) = (in_chat_home(umum), in_project_home(gudang));
    let tag = rani.make_tag("Siap", None).await;
    let first = stage(gudang, 0);
    let say = || vec![posts(umum, "Halo")];
    let words = |words: &[&str]| RuleTrigger::Words {
        words: words.iter().map(|it| (*it).to_owned()).collect(),
    };
    let good = rule_plan(chat, on_word("rusak"), say());
    let named = |name: &str| RulePlan {
        name: name.to_owned(),
        ..good.clone()
    };
    let does = |deeds| rule_plan(chat, on_word("rusak"), deeds);
    let many: Vec<_> = (0..=limits::RULE_WORDS).map(|it| it.to_string()).collect();
    let many: Vec<_> = many.iter().map(String::as_str).collect();
    let on_task = [
        RuleCondition::Owner { member: rani.id },
        is_urgent(),
        RuleCondition::Tag { tag },
    ];
    let by = RuleCondition::Author { member: rani.id };
    let late = || rule_plan(project, RuleTrigger::Late, say());
    let needs_task = [gives_to(rani.id), puts_in(first), puts_on(tag)];
    let mut bad = vec![
        named(""),
        named(" \n "),
        named(&"é".repeat(limits::RULE_NAME + 1)),
        named("a\0"),
        RulePlan {
            home: RuleHome::Unknown,
            ..good.clone()
        },
        rule_plan(chat, RuleTrigger::Unknown, say()),
        rule_plan(chat, words(&[]), say()),
        rule_plan(chat, words(&many), say()),
        rule_plan(chat, on_word("  "), say()),
        rule_plan(chat, on_word("?!"), say()),
        rule_plan(chat, on_word("a\0"), say()),
        rule_plan(chat, on_word(&"a".repeat(limits::RULE_WORD + 1)), say()),
        rule_plan(chat, words(&["rusak", "rusak "]), say()),
        rule_plan(chat, words(&["rusak", "RUSAK"]), say()),
        rule_plan(chat, at_time(0, 0), say()),
        rule_plan(chat, at_time(128, 0), say()),
        // Each trigger in the other home.
        rule_plan(chat, RuleTrigger::Late, say()),
        rule_plan(chat, RuleTrigger::Created, say()),
        rule_plan(chat, RuleTrigger::Stage { stage: first }, say()),
        rule_plan(chat, RuleTrigger::Tagged { tag }, say()),
        rule_plan(project, on_word("rusak"), say()),
        rule_plan(project, RuleTrigger::Joined, say()),
        does(vec![]),
        does(vec![tells(rani.id, "a"); limits::RULE_DEEDS + 1]),
        does(vec![RuleDeed::Unknown]),
        only_if(good.clone(), vec![by; limits::RULE_CONDITIONS + 1]),
        only_if(good.clone(), vec![RuleCondition::Unknown]),
        only_if(late(), vec![by]),
        only_if(rule_plan(chat, RuleTrigger::Joined, say()), vec![by]),
        only_if(
            late(),
            vec![RuleCondition::Priority {
                priority: Priority::Unknown,
            }],
        ),
    ];
    for condition in on_task {
        bad.push(only_if(good.clone(), vec![condition]));
        let clock = rule_plan(project, at_time(1, 1), say());
        bad.push(only_if(clock, vec![condition]));
    }
    for deed in needs_task.clone() {
        bad.push(does(vec![deed.clone(), makes(gudang, "Rak", rani.id)]));
        bad.push(rule_plan(project, at_time(1, 1), vec![deed]));
    }
    let long = |most: usize| "é".repeat(most + 1);
    for text in ["", " \n", "a\0", &long(limits::RULE_TEXT)] {
        bad.push(does(vec![posts(umum, text)]));
        bad.push(does(vec![tells(rani.id, text)]));
    }
    for title in ["", " ", "a\0", &long(limits::RULE_TITLE)] {
        bad.push(does(vec![makes(gudang, title, rani.id)]));
        bad.push(does(vec![asks_for(rani.id, title)]));
    }
    let rule = rani.makes_rule(&good).await;
    let was = world.number(RULE_ROWS).await;
    for plan in &bad {
        rani.refused(creates_rule(rule_id(), plan), INVALID).await;
        // Whether it is there or not.
        rani.refused(changes_rule(rule, plan), INVALID).await;
        rani.refused(changes_rule(rule_id(), plan), INVALID).await;
    }
    // A number without a meaning does not even arrive.
    assert!(MinuteOfDay::try_from(1440).is_err());
    assert_eq!(world.number(RULE_ROWS).await, was);
    rani.act(deletes_rule(rule)).await;

    // The most of everything, cleaned like everywhere else.
    let whole = |most: usize| format!(" {} ", "é".repeat(most));
    let many: Vec<_> = (0..limits::RULE_WORDS)
        .map(|it| format!(" kata  {it:03}{} ", "é".repeat(limits::RULE_WORD - 8)))
        .collect();
    let many: Vec<_> = many.iter().map(String::as_str).collect();
    let mut full = rule_plan(
        chat,
        words(&many),
        vec![
            posts(umum, &whole(limits::RULE_TEXT)),
            makes(gudang, &whole(limits::RULE_TITLE), rani.id),
            puts_in(first),
        ],
    );
    full.name = whole(limits::RULE_NAME);
    full.conditions = vec![by, by];
    let rule = rani.makes_rule(&full).await;
    let kept = rani.copy().await.rule(rule).unwrap().plan.clone();
    assert_eq!(kept.name, "é".repeat(limits::RULE_NAME));
    let RuleTrigger::Words { words } = &kept.trigger else {
        panic!("{kept:?}");
    };
    assert!(words[0].starts_with("kata 000é") && words.len() == limits::RULE_WORDS);
    assert_eq!(kept.deeds[0], posts(umum, whole(limits::RULE_TEXT).trim()));
    assert_eq!(kept.conditions, full.conditions);
    for trigger in [
        RuleTrigger::Late,
        RuleTrigger::Tagged { tag },
        RuleTrigger::Stage { stage: first },
    ] {
        let plan = rule_plan(project, trigger, needs_task.to_vec());
        for pair in on_task.windows(2) {
            rani.makes_rule(&only_if(plan.clone(), pair.to_vec())).await;
        }
    }
    for trigger in [at_time(127, 1439), RuleTrigger::Joined] {
        rani.makes_rule(&rule_plan(chat, trigger, say())).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_plan_reaches_what_its_sender_reaches(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let hidden = rani.make_channel("rahasia", true, &[dewi.id]).await;
    let open = rani.make_channel("terbuka", false, &[dewi.id]).await;
    let old = budi.make_channel("lama", false, &[dewi.id]).await;
    let gudang = rani.project("Gudang").await;
    let kantor = rani.make_project("Kantor", "KT").await;
    let shelf = rani.make_project("Gudang lama", "GL").await;
    let own = budi.project("Pribadi").await;
    let theirs = dewi.project("Pribadi").await;
    let tag = rani.make_tag("Siap", None).await;
    let [private, hers] = [
        budi.make_tag("Saya", Some(own)).await,
        dewi.make_tag("Dia", Some(theirs)).await,
    ];
    let lost = rani.make_tag("Hilang", None).await;
    rani.act(Command::DeleteTag { tag: lost }).await;
    budi.act(archives_channel(old, true)).await;
    rani.act(archives(shelf, true)).await;
    let direct = budi.start(&[dewi.id]).await;
    let others = rani.start(&[dewi.id]).await;
    let home = in_project_home(gudang);
    let late = |deeds| rule_plan(home, RuleTrigger::Late, deeds);
    let listens = |trigger| rule_plan(home, trigger, vec![tells(rani.id, "a")]);
    let good = late(vec![posts(umum, "a")]);
    let mut out = vec![
        listens(RuleTrigger::Stage {
            stage: stage(kantor, 0),
        }),
        listens(RuleTrigger::Stage { stage: stage_id() }),
        late(vec![tells(sari.id, "a")]),
        late(vec![asks_for(sari.id, "a")]),
        late(vec![gives_to(sari.id)]),
        late(vec![makes(gudang, "a", sari.id)]),
        only_if(good.clone(), vec![RuleCondition::Owner { member: sari.id }]),
        late(vec![puts_in(stage(kantor, 0))]),
        // The task that it makes is somewhere else.
        late(vec![makes(kantor, "a", rani.id), puts_in(stage(gudang, 0))]),
    ];
    for place in [hidden, open, old, others, conversation_id()] {
        out.push(late(vec![posts(place, "a")]));
    }
    for place in [shelf, theirs, project_id()] {
        out.push(late(vec![makes(place, "a", budi.id)]));
    }
    for tag in [private, hers, lost, tag_id()] {
        out.push(listens(RuleTrigger::Tagged { tag }));
        out.push(late(vec![puts_on(tag)]));
        out.push(only_if(good.clone(), vec![RuleCondition::Tag { tag }]));
    }
    let rule = budi.makes_rule(&good).await;
    let was = world.number(RULE_ROWS).await;
    for plan in &out {
        budi.refused(creates_rule(rule_id(), plan), UNAVAILABLE)
            .await;
        budi.refused(changes_rule(rule, plan), UNAVAILABLE).await;
    }
    assert_eq!(world.number(RULE_ROWS).await, was);
    for plan in [
        late(vec![posts(direct, "a"), makes(own, "a", budi.id)]),
        late(vec![
            puts_in(stage(gudang, 0)),
            makes(kantor, "a", rani.id),
            puts_in(stage(kantor, 0)),
        ]),
        late(vec![makes(own, "a", budi.id), puts_in(stage(own, 0))]),
        listens(RuleTrigger::Tagged { tag }),
    ] {
        budi.makes_rule(&plan).await;
    }

    // Somebody who sees more left it there. Everyone may mend the rest.
    let full = late(vec![
        posts(hidden, "a"),
        makes(gudang, "a", rani.id),
        puts_on(tag),
    ]);
    let full = only_if(full, vec![is_urgent(), RuleCondition::Tag { tag }]);
    let rule = dewi.makes_rule(&full).await;
    rani.act(Command::DeleteTag { tag }).await;
    let mut mended = full.clone();
    mended.name = "Diperbaiki".to_owned();
    mended.deeds[0] = posts(hidden, "b");
    mended.deeds[1] = makes(gudang, "b", budi.id);
    budi.act(changes_rule(rule, &mended)).await;
    // In another place it is something new.
    let mut moved = mended.clone();
    moved.deeds.swap(0, 2);
    budi.refused(changes_rule(rule, &moved), UNAVAILABLE).await;
    let mut moved = mended.clone();
    moved.conditions.swap(0, 1);
    budi.refused(changes_rule(rule, &moved), UNAVAILABLE).await;
    let mut other = mended.clone();
    other.deeds[1] = posts(hidden, "b");
    budi.refused(changes_rule(rule, &other), UNAVAILABLE).await;

    // A status belongs to one project, so it does not come along.
    let status = rule_plan(
        home,
        RuleTrigger::Stage {
            stage: stage(gudang, 0),
        },
        vec![puts_in(stage(gudang, 1))],
    );
    let rule = budi.makes_rule(&status).await;
    let mut away = status.clone();
    away.home = in_project_home(kantor);
    budi.refused(changes_rule(rule, &away), UNAVAILABLE).await;
    away.trigger = RuleTrigger::Late;
    budi.refused(changes_rule(rule, &away), UNAVAILABLE).await;
    away.deeds = vec![puts_in(stage(kantor, 1))];
    budi.act(changes_rule(rule, &away)).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn there_are_only_so_many_rules(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let plan = rule_plan(in_chat_home(umum), on_word("a"), vec![posts(umum, "b")]);
    let one = rani.makes_rule(&plan).await;
    let fill = "
        INSERT INTO rules (workspace_id, id, name, conversation_id, plan, made_by, made_at, runs_as)
        SELECT workspace_id, 100 + n, name, conversation_id, plan, made_by, made_at, runs_as
        FROM rules, generate_series(2, $1) AS n WHERE id = $2
    ";
    let query = sqlx::query(fill).bind(i32::try_from(limits::RULES).unwrap());
    let query = query.bind(i64::from(one));
    query.execute(&world.pool).await.unwrap();
    rani.refused(creates_rule(rule_id(), &plan), FULL).await;
    rani.act(deletes_rule(one)).await;
    let last = rani.makes_rule(&plan).await;
    rani.refused(restores_rule(one), FULL).await;
    // What is there can still be changed, and hears all of it.
    rani.act(switches(last, false)).await;
    rani.act(changes_rule(last, &plan)).await;
    rani.act(deletes_rule(last)).await;
    rani.act(restores_rule(one)).await;
    world.counts_every_byte().await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_batch_is_done_once_and_as_a_whole(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![tells(dewi.id, "a")],
    );
    let id = rule_id();
    // It hears what the rest of its own batch says.
    let sent = batch(vec![
        creates_rule(id, &plan),
        says(message_id(), umum, "Rak rusak"),
    ]);
    let first = rani.send(&sent).await;
    for _ in 0..3 {
        assert_eq!(rani.send(&sent).await, first);
    }
    world.answered().await;
    assert_eq!(rani.runs(id).await.len(), 1);
    assert_eq!(rani.rules().await.len(), 1);
    // Two people make one with the same number at once.
    let taken = rule_id();
    let answers = at_once(
        &world,
        (rani, creates_rule(taken, &plan)),
        (dewi, creates_rule(taken, &plan)),
    )
    .await;
    assert_eq!(accepted(&answers), 1);
    assert_eq!(answers[1].outcome, refused(UNAVAILABLE));
    // The last save stays.
    let [one, two] = ["Satu", "Dua"].map(|name| RulePlan {
        name: name.to_owned(),
        ..plan.clone()
    });
    let answers = at_once(
        &world,
        (rani, changes_rule(taken, &one)),
        (dewi, changes_rule(taken, &two)),
    )
    .await;
    assert_eq!(accepted(&answers), 2);
    let copy = rani.copy().await;
    let now = copy.rule(taken).unwrap();
    assert!(
        matches!(
            (now.plan.name.as_str(), now.runs_as),
            ("Satu", by) if by == rani.id
        ) || (now.plan.name.as_str(), now.runs_as) == ("Dua", dewi.id)
    );

    // A batch that is refused was never heard.
    let refused = batch(vec![
        says(message_id(), umum, "Lagi rusak"),
        switches(rule_id(), true),
    ]);
    let answer = rani.send(&refused).await;
    assert!(matches!(answer.outcome, Outcome::Refused(it) if it.command == 1));
    world.answered().await;
    assert_eq!(rani.runs(id).await.len(), 1);

    // A tag that another one has already means that one in the plan.
    let tag = rani.make_tag("Siap", None).await;
    let gudang = rani.project("Gudang").await;
    let meant = tag_id();
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Tagged { tag: meant },
        vec![puts_on(meant)],
    );
    let plan = only_if(plan, vec![RuleCondition::Tag { tag: meant }]);
    let id = rule_id();
    let sent = batch(vec![
        creates_tag(meant, "siap", None),
        creates_rule(id, &plan),
    ]);
    assert_eq!(rani.send(&sent).await.outcome, Outcome::Accepted);
    let kept = rani.copy().await.rule(id).unwrap().plan.clone();
    assert_eq!(kept.trigger, RuleTrigger::Tagged { tag });
    assert_eq!(kept.deeds, [puts_on(tag)]);
    assert_eq!(kept.conditions, [RuleCondition::Tag { tag }]);
}
