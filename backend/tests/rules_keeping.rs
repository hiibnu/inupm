//! How much room rules take, and what stays of them for good. Sections 45, 62,
//! and 100 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{rules::*, work::*, *};
use inupm_protocol::{
    Command, MinuteOfDay, Record, Rule, RuleCondition, RuleDeed, RuleHome, RulePlan, RuleTrigger,
    RunFailure, RunStep, Scope, Timestamp, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// What is longest over the wire for its number of characters.
const WORST: [&str; 4] = ["\"", "\u{1}", "🙂", "\\"];
const SHARED: &str = "SELECT coalesce(sum(used_bytes), 0)::bigint FROM held_bytes
    WHERE keeper_id = 0";

fn length(it: &Record) -> i64 {
    // The comma between two of them.
    i64::try_from(serde_json::to_string(it).unwrap().len() + 1).unwrap()
}

macro_rules! last {
    ($id:ident) => {
        inupm_protocol::$id::new(inupm_protocol::$id::LIMIT - 1).unwrap()
    };
}

/// The longest rules of each shape, with the largest numbers there are.
fn largest(one: &str) -> Vec<RulePlan> {
    let chat = last!(ConversationId);
    let member = last!(MemberId);
    let text = one.repeat(limits::RULE_TEXT);
    let title = one.repeat(limits::RULE_TITLE);
    let plan = |home, trigger, condition, deed: RuleDeed| RulePlan {
        name: one.repeat(limits::RULE_NAME),
        home,
        trigger,
        conditions: vec![condition; limits::RULE_CONDITIONS],
        deeds: vec![deed; limits::RULE_DEEDS],
    };
    let words = vec![one.repeat(limits::RULE_WORD); limits::RULE_WORDS];
    let by = RuleCondition::Author { member };
    let about = RuleCondition::Tag { tag: last!(TagId) };
    let in_chat = in_chat_home(chat);
    let in_project = in_project_home(last!(ProjectId));
    let minute = MinuteOfDay::try_from(1439).unwrap();
    vec![
        plan(
            in_chat,
            RuleTrigger::Words { words },
            by,
            posts(chat, &text),
        ),
        plan(
            in_project,
            RuleTrigger::Tagged { tag: last!(TagId) },
            about,
            tells(member, &text),
        ),
        plan(
            in_project,
            RuleTrigger::Stage {
                stage: last!(StageId),
            },
            about,
            makes(last!(ProjectId), &title, member),
        ),
        plan(
            in_project,
            RuleTrigger::Late,
            about,
            asks_for(member, &title),
        ),
        plan(
            in_chat,
            RuleTrigger::Time { days: 127, minute },
            by,
            gives_to(member),
        ),
        plan(in_chat, RuleTrigger::Joined, by, puts_in(last!(StageId))),
    ]
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_is_larger_than_it_is_counted(pool: PgPool) {
    for plan in WORST.into_iter().flat_map(largest) {
        let stored = serde_json::json!({
            "trigger": plan.trigger, "conditions": plan.conditions, "deeds": plan.deeds,
        });
        // The same as the generated column.
        let counted = "SELECT 400 + wire_bytes($1) + octet_length($2::jsonb::text)";
        let query = sqlx::query_scalar::<_, i32>(counted).bind(&plan.name);
        let counted = query.bind(stored).fetch_one(&pool).await.unwrap();
        let sent = length(&Record::Rule(Rule {
            id: last!(RuleId),
            plan,
            by: last!(MemberId),
            at: Timestamp::from_unix_millis(100_000_000_000_000),
            runs_as: last!(MemberId),
            is_on: false,
            last_run: Some(last!(RunId)),
        }));
        assert!(sent <= i64::from(counted), "{sent} {counted}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn every_byte_is_counted(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    rani.plan(gudang, "Rak").await;
    let before = world.number(SHARED).await;
    let mut all = Vec::new();
    for one in WORST {
        let words: Vec<_> = (0..limits::RULE_WORDS)
            .map(|nth| format!("{nth}{}", one.repeat(limits::RULE_WORD - 2)))
            .collect();
        let deed = posts(umum, &one.repeat(limits::RULE_TEXT));
        let mut plan = rule_plan(
            in_chat_home(umum),
            RuleTrigger::Words { words },
            vec![deed; limits::RULE_DEEDS],
        );
        plan.name = one.repeat(limits::RULE_NAME);
        let rule = rani.makes_rule(&plan).await;
        world.counts_every_byte().await;
        for command in [
            switches(rule, false),
            deletes_rule(rule),
            deletes_rule(rule),
            restores_rule(rule),
            switches(rule, true),
            changes_rule(
                rule,
                &rule_plan(
                    in_project_home(gudang),
                    at_time(1, 1),
                    vec![tells(dewi.id, one)],
                ),
            ),
            changes_rule(rule, &plan),
        ] {
            dewi.act(command).await;
            world.counts_every_byte().await;
        }
        all.push(rule);
    }
    let counted = world.number(SHARED).await - before;
    let scopes = rani.snapshot().await.scopes;
    let here = scopes
        .into_iter()
        .find(|it| it.scope == Scope::Conversation { id: umum });
    let records = here.unwrap().records;
    let rules = records.iter().filter(|it| matches!(it, Record::Rule(_)));
    let sent: i64 = rules.map(length).sum();
    assert!(sent > 60_000 && sent <= counted, "{sent} {counted}");
    println!("{sent} of {counted}");
    for rule in all {
        rani.act(deletes_rule(rule)).await;
    }
    assert_eq!(world.number(SHARED).await, before);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn above_the_ceiling_only_less_is_possible(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let plan = |text: &str| {
        let deeds = vec![makes(gudang, "Urus", rani.id), posts(umum, text)];
        rule_plan(in_chat_home(umum), on_word("rusak"), deeds)
    };
    let rule = rani.makes_rule(&plan("abc")).await;
    let gone = rani.makes_rule(&plan("abc")).await;
    rani.act(deletes_rule(gone)).await;
    let leaves = async |room: i64| {
        let update = "UPDATE held_bytes SET used_bytes = $1 WHERE workspace_id = $2
            AND keeper_id = 0";
        let query = sqlx::query(update).bind(limits::SHARED_BYTES - room);
        let query = query.bind(i64::from(rani.workspace));
        assert_eq!(query.execute(&world.pool).await.unwrap().rows_affected(), 1);
    };
    for room in [0, -5_000_000] {
        leaves(room).await;
        let was = world.number(RULE_ROWS).await;
        for command in [
            creates_rule(rule_id(), &plan("a")),
            changes_rule(rule, &plan("abcd")),
            restores_rule(gone),
        ] {
            rani.refused(command, FULL).await;
        }
        assert_eq!(world.number(RULE_ROWS).await, was);
        rani.act(changes_rule(rule, &plan("xyz"))).await;
        rani.act(changes_rule(rule, &plan("ab"))).await;
        rani.do_all(vec![switches(rule, false), switches(rule, true)])
            .await;
        // A rule has no more room than a person, and does the rest.
        let tasks = "SELECT count(*) FROM tasks";
        let before = world.number(tasks).await;
        rani.say(umum, "rusak").await;
        world.answered().await;
        let steps = rani.steps(rule).await;
        assert_eq!(steps[0], fails(RunFailure::Other));
        assert!(matches!(steps[1], RunStep::Posted { .. }), "{steps:?}");
        assert_eq!(world.number(tasks).await, before);
        leaves(1_000_000).await;
        rani.act(changes_rule(rule, &plan("abc"))).await;
    }
    leaves(1).await;
    rani.refused(changes_rule(rule, &plan("abcde")), FULL).await;
    rani.act(changes_rule(rule, &plan("abcd"))).await;
    leaves(-5_000_000).await;
    rani.act(deletes_rule(rule)).await;
}

const OLD: &str = "SELECT count(*) FROM rules
    WHERE deleted_at < now() - interval '30 days' AND plan IS NOT NULL";

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_the_name_stays_for_good(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let named = |name: &str, plan: RulePlan| RulePlan {
        name: name.to_owned(),
        ..plan
    };
    let words = |text| {
        let deeds = vec![
            posts(umum, text),
            makes(gudang, text, dewi.id),
            tells(dewi.id, text),
        ];
        rule_plan(in_chat_home(umum), on_word("rusak"), deeds)
    };
    let gone = rani.makes_rule(&named("Lama sekali", words("Ada"))).await;
    let recent = rani.makes_rule(&named("Baru saja", words("Juga"))).await;
    let home: RuleHome = in_project_home(gudang);
    let late = rani
        .makes_rule(&rule_plan(
            home,
            RuleTrigger::Late,
            vec![tells(dewi.id, "a")],
        ))
        .await;
    let task = rani.plan(gudang, "Rak").await;
    rani.act(is_due(task, None, Some(20_000))).await;
    rani.say(umum, "rusak").await;
    world.until("SELECT count(*) FROM known_late", 1).await;
    world.answered().await;
    let said = rani.by_rule(gone).await[0].id;
    let all = [gone, late, recent];
    for rule in all {
        rani.act(deletes_rule(rule)).await;
    }
    let back = "UPDATE rules SET deleted_at = now() - interval '31 days'
        WHERE workspace_id = $1 AND id = $2";
    world.sql(back, gone).await;
    world.sql(back, late).await;
    // Too late by now, whether it is cleaned up or not.
    rani.refused(restores_rule(gone), UNAVAILABLE).await;
    let (copy, live) = dewi.inbox().await;
    drop(live);

    world.restart().await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    world.until(OLD, 0).await;
    for (sql, count) in [
        ("SELECT count(*) FROM rules", 3),
        ("SELECT count(*) FROM rules WHERE plan IS NOT NULL", 1),
        ("SELECT count(*) FROM rules WHERE next_at IS NOT NULL", 0),
        ("SELECT count(*) FROM rule_runs", 1),
        ("SELECT count(*) FROM known_late", 0),
        (
            "SELECT count(*) FROM jobs WHERE kind IN ('rule', 'clock')",
            0,
        ),
    ] {
        assert_eq!(world.number(sql).await, count, "{sql}");
    }
    for rule in [gone, late] {
        for command in [
            creates_rule(rule, &words("Lagi")),
            changes_rule(rule, &words("Lagi")),
            switches(rule, true),
            restores_rule(rule),
        ] {
            rani.refused(command, UNAVAILABLE).await;
        }
        assert_eq!(rani.runs(rule).await, []);
    }
    // Everything that it did still says so.
    let now = rani.full_copy().await;
    let name = |it: &Option<inupm_protocol::ByRule>| it.as_ref().map(|it| it.name.clone());
    let lasting = Some("Lama sekali".to_owned());
    assert_eq!(name(&now.message(said).unwrap().rule), lasting);
    let items = dewi.news().await;
    assert!(items.iter().filter(|it| name(&it.rule) == lasting).count() >= 2);
    let mut live = dewi.follow(&copy).await;
    let mut copy = copy;
    copy.follow_to(&mut live, rani.say_seq(umum).await).await;
    copy.must_match(dewi).await;
    world.counts_every_byte().await;
    rani.act(restores_rule(recent)).await;
    assert_eq!(rani.runs(recent).await.len(), 1);
    rani.act(Command::SendMessage(passes_on(umum, said))).await;
}
