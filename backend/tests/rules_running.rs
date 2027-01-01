//! As whom a rule acts, how often, and what two servers, a crash, and many
//! tasks at once make of it. Sections 100 and 103 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use std::time::Instant;

use common::{goals::gives, inbox::*, own::*, rules::*, work::*, *};
use inupm_protocol::{
    Access, Command, Outcome, RuleDeed, RuleId, RuleTrigger, RunFailure, RunOutcome, RunStep,
    StageKind, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

fn did(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Did { .. })
}

/// What each rule may reach is what its person reaches now.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_reaches_what_its_person_reaches(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let hidden = rani.make_channel("rahasia", true, &[dewi.id]).await;
    let gudang = rani.project("Gudang").await;
    let own = dewi.project("Pribadi").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![
            posts(hidden, "a"),
            makes(own, "Diam", dewi.id),
            makes(gudang, "Urus", dewi.id),
        ],
    );
    let rule = dewi.makes_rule(&plan).await;
    macro_rules! runs {
        ($expected:expr) => {
            rani.say(umum, "rusak").await;
            world.answered().await;
            let steps = rani.steps(rule).await;
            let why = steps.iter().map(|it| match it {
                RunStep::Failed { why } => Some(*why),
                _ => None,
            });
            assert_eq!(why.collect::<Vec<_>>(), $expected, "{steps:?}");
        };
    }
    runs!([None; 3]);
    // Somebody else saves it unchanged, and it reaches less.
    budi.act(changes_rule(rule, &plan)).await;
    let (chat, project) = (RunFailure::ClosedChat, RunFailure::NoProject);
    runs!([Some(chat), Some(project), None]);
    let made = rani.copy().await;
    let last = made
        .tasks()
        .into_iter()
        .max_by_key(|it| it.number)
        .unwrap()
        .clone();
    assert_eq!(last.created_by, budi.id);
    // Switching it does not make it theirs, and Dewi has it back by saving.
    dewi.act(switches(rule, false)).await;
    dewi.act(switches(rule, true)).await;
    runs!([Some(chat), Some(project), None]);
    dewi.act(changes_rule(rule, &plan)).await;
    runs!([None; 3]);
    rani.act(removes(hidden, dewi.id)).await;
    runs!([Some(chat), None, None]);
    rani.act(adds(hidden, dewi.id)).await;
    runs!([None; 3]);

    // While they are away it rests, and goes on when they are back.
    let count = rani.runs(rule).await.len();
    for (away, back) in [
        (
            gives(dewi.id, Access::Guest),
            gives(dewi.id, Access::Member),
        ),
        (removes(umum, dewi.id), adds(umum, dewi.id)),
    ] {
        rani.act(away).await;
        rani.say(umum, "rusak").await;
        world.answered().await;
        assert_eq!(rani.runs(rule).await.len(), count);
        rani.act(back).await;
    }
    rani.say(umum, "rusak").await;
    world.answered().await;
    assert_eq!(rani.runs(rule).await.len(), count + 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_runs_only_so_often(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let plan = |deed| rule_plan(in_chat_home(umum), on_word("rusak"), vec![deed]);
    let rule = rani.makes_rule(&plan(tells(rani.id, "a"))).await;
    let other = rani.makes_rule(&plan(tells(dewi.id, "a"))).await;
    let most = usize::try_from(limits::RULE_RUNS_A_MINUTE).unwrap();
    let say = |count: usize| {
        batch(
            (0..count)
                .map(|_| says(message_id(), umum, "rusak"))
                .collect(),
        )
    };
    dewi.send(&say(most + 5)).await;
    world.answered().await;
    for rule in [rule, other] {
        let runs = rani.runs(rule).await;
        assert_eq!(runs.len(), most + 1, "one word about it is enough");
        assert_eq!(runs[0].outcome, RunOutcome::Stopped);
        assert!(runs[1..].iter().all(|it| did(&it.outcome)));
    }
    dewi.send(&say(1)).await;
    world.answered().await;
    assert_eq!(rani.runs(rule).await.len(), most + 1);
    assert_eq!(rani.told().await.len(), most);
    // A minute later it may again.
    world
        .run("UPDATE rule_runs SET ran_at = ran_at - interval '61 seconds'")
        .await;
    dewi.send(&say(1)).await;
    world.answered().await;
    assert!(did(&rani.runs(rule).await[0].outcome));
}

/// Two rules that set each other off, and one that hears itself through
/// another, for each kind of trigger that a deed can cause.
#[sqlx::test(migrator = "MIGRATOR")]
async fn circles_end(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let tag = rani.make_tag("Siap", None).await;
    let (first, next) = (stage(gudang, 0), stage(gudang, 1));
    let home = in_project_home(gudang);
    let on_stage = |stage| RuleTrigger::Stage { stage };
    // A status gives a tag, and the tag gives a status, which a third one
    // takes back, which would begin it again.
    let rules = [
        rani.makes_rule(&rule_plan(
            home,
            on_stage(next),
            vec![puts_on(tag), posts(umum, "maju")],
        ))
        .await,
        rani.makes_rule(&rule_plan(
            home,
            RuleTrigger::Tagged { tag },
            vec![puts_in(first)],
        ))
        .await,
        rani.makes_rule(&rule_plan(home, on_stage(first), vec![puts_in(next)]))
            .await,
    ];
    let task = rani.plan(gudang, "Rak").await;
    rani.act(to_stage(task, next)).await;
    world.answered().await;
    let mut counts = Vec::new();
    for rule in rules {
        let runs = rani.runs(rule).await;
        counts.push((runs.len(), did(&runs[0].outcome)));
    }
    assert_eq!(counts, [(2, false), (1, true), (1, true)]);
    assert_eq!(rani.see(task).await.stage, next);
    assert_eq!(rani.by_rule(rules[0]).await.len(), 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn five_hundred_tasks_move_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let gudang = rani.project("Gudang").await;
    let old = new_stage(gudang, StageKind::InProgress, "Lama");
    let into = new_stage(gudang, StageKind::InProgress, "Baru");
    let (old_id, into_id) = (old.id, into.id);
    for new in [old, into] {
        rani.act(Command::AddStage(new)).await;
    }
    for _ in 0..5 {
        let tasks = (0..100).map(|_| {
            let mut new = new_task(gudang, "Rak", dewi.id);
            new.stage = old_id;
            Command::CreateTask(new)
        });
        assert_eq!(
            rani.send(&batch(tasks.collect())).await.outcome,
            Outcome::Accepted
        );
    }
    let tag = rani.make_tag("Pindah", None).await;
    let plan = rule_plan(
        in_project_home(gudang),
        RuleTrigger::Stage { stage: into_id },
        vec![puts_on(tag), tells(rani.id, "a")],
    );
    let mut rules: Vec<RuleId> = Vec::new();
    for _ in 0..3 {
        rules.push(rani.makes_rule(&plan).await);
    }
    let began = Instant::now();
    rani.act(Command::DeleteStage {
        stage: old_id,
        into: into_id,
    })
    .await;
    println!("moved in {:?}", began.elapsed());
    // While they answer, people go on.
    let umum = rani.channel("umum").await;
    let began = Instant::now();
    dewi.say(umum, "Masih jalan?").await;
    println!("said in {:?}", began.elapsed());
    for _ in 0..30 {
        due_at(&world.pool, ahead(0)).await;
        if world.number(WAITING_CALLS).await == 0 {
            break;
        }
    }
    println!("answered in {:?}", began.elapsed());
    assert_eq!(world.number(WAITING_CALLS).await, 0);
    let most = usize::try_from(limits::RULE_RUNS_A_MINUTE).unwrap();
    for rule in rules {
        let runs = rani.runs(rule).await;
        let count = runs.iter().filter(|it| did(&it.outcome)).count();
        // More only if more than a minute went by, which it does not.
        assert_eq!(count, most);
        assert_eq!(runs.len(), most + 1);
    }
    world.counts_every_byte().await;
}

/// Each call is answered once, whoever looks.
#[sqlx::test(migrator = "MIGRATOR")]
async fn two_servers_answer_once(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let gudang = rani.project("Gudang").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![makes(gudang, "Urus", rani.id), tells(rani.id, "a")],
    );
    let rule = rani.makes_rule(&plan).await;
    let options = (*world.pool.connect_options()).clone();
    let another = PgPool::connect_with(options).await.unwrap();
    let messages = (0..30).map(|_| says(message_id(), umum, "rusak"));
    let sent = batch(messages.collect());
    dewi.send(&sent).await;
    let (one, two) = (world.pool.clone(), another.clone());
    let at = ahead(0);
    tokio::join!(due_at(&one, at), due_at(&two, at), due_at(&one, at));
    // The same batch once more is none.
    dewi.send(&sent).await;
    world.answered().await;
    assert_eq!(rani.runs(rule).await.len(), 30);
    assert_eq!(rani.told().await.len(), 30);
    let tasks = "SELECT count(*) FROM tasks WHERE title = 'Urus'";
    assert_eq!(world.number(tasks).await, 30);
    another.close().await;
}

/// The server dies between hearing and answering, and while it answers.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_crash_loses_nothing_and_doubles_nothing(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    let plan = rule_plan(
        in_chat_home(umum),
        on_word("rusak"),
        vec![posts(umum, "Ada")],
    );
    let rule = rani.makes_rule(&plan).await;
    world.stop().await;
    // As a command stores it that was the last thing a server did.
    let message = message_id();
    let heard = "
        WITH place AS (
            UPDATE conversations SET last_position = last_position + 1
            WHERE workspace_id = $1 AND id = $2 RETURNING last_position
        ), said AS (
            INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
            SELECT $1, $3, $2, last_position, $4, now(), 'rusak' FROM place
        )
        INSERT INTO rule_calls (workspace_id, rule_id, subject, chain, heard_at)
        VALUES ($1, $5, $6, '{}', now())
    ";
    let query = sqlx::query(heard).bind(i64::from(rani.workspace));
    let query = query.bind(i64::from(umum)).bind(i64::from(message));
    let query = query.bind(i64::from(dewi.id)).bind(i64::from(rule));
    let subject = serde_json::to_value(of_message(umum, message)).unwrap();
    query.bind(subject).execute(&world.pool).await.unwrap();

    // Another server dies with its answer in hand.
    let held = world.hold().await;
    let pool = world.pool.clone();
    let dying = tokio::spawn(async move {
        inupm_server::run_due(&pool, moment(ahead(0)))
            .await
            .is_err()
    });
    cut(&world).await;
    held.commit().await.unwrap();
    assert!(dying.await.unwrap());
    assert_eq!(world.number(WAITING_CALLS).await, 1);

    world.server_again().await;
    world.until(WAITING_CALLS, 0).await;
    world.answered().await;
    let rani = &world.rani;
    assert_eq!(rani.heard(rule).await, [of_message(umum, message)]);
    assert_eq!(rani.by_rule(rule).await.len(), 1);
}

/// A rule that fails every time, or cannot be read, holds up nobody: neither a
/// person nor the other jobs.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_that_breaks_hurts_nobody(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let plan = |word, text| rule_plan(in_chat_home(umum), on_word(word), vec![posts(umum, text)]);
    let broken = rani.makes_rule(&plan("rusak", "jangan")).await;
    let good = rani.makes_rule(&plan("rusak", "Ada")).await;
    let fail = "
        CREATE FUNCTION fail() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN RAISE 'broken'; END $$;
        CREATE TRIGGER fail BEFORE INSERT ON messages FOR EACH ROW
            WHEN (NEW.body = 'jangan') EXECUTE FUNCTION fail()";
    sqlx::raw_sql(fail).execute(&world.pool).await.unwrap();
    let waiting = dewi.plan_words(umum, "Nanti").await;
    for _ in 0..3 {
        dewi.say(umum, "rusak").await;
    }
    world
        .until(
            "SELECT count(*) FROM jobs WHERE kind = 'rule' AND tries > 0",
            3,
        )
        .await;
    dewi.act(sends_now(waiting)).await;
    world.until("SELECT count(*) FROM rule_calls", 3).await;
    assert_eq!(rani.runs(good).await.len(), 3);
    assert_eq!(rani.runs(broken).await, []);
    // Gone with the rule.
    rani.act(deletes_rule(broken)).await;
    assert_eq!(world.number(WAITING_CALLS).await, 0);
    assert_eq!(
        world
            .number("SELECT count(*) FROM jobs WHERE kind = 'rule'")
            .await,
        0
    );
}

/// As long as a person types a message, whatever number of rules listens.
#[sqlx::test(migrator = "MIGRATOR")]
async fn many_rules_do_not_slow_a_message(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let other = rani.make_channel("lain", false, &[dewi.id]).await;
    let words: Vec<_> = (0..limits::RULE_WORDS)
        .map(|it| format!("kata{it}"))
        .collect();
    let deed = RuleDeed::Tell {
        member: rani.id,
        text: "a".to_owned(),
    };
    let plan = rule_plan(in_chat_home(umum), RuleTrigger::Words { words }, vec![deed]);
    let many = (0..limits::RULES).map(|_| creates_rule(rule_id(), &plan));
    assert_eq!(
        rani.send(&batch(many.collect())).await.outcome,
        Outcome::Accepted
    );
    let long = "tidak ada ".repeat(limits::MESSAGE / 10 - 1);
    let began = Instant::now();
    for _ in 0..5 {
        dewi.say(other, &long).await;
    }
    let without = began.elapsed();
    let began = Instant::now();
    for _ in 0..5 {
        dewi.say(umum, &long).await;
    }
    println!(
        "5 messages: {without:?} without rules, {:?} with 200",
        began.elapsed()
    );
    let began = Instant::now();
    dewi.say(umum, "kata7").await;
    println!("heard by all in {:?}", began.elapsed());
    world.answered().await;
    assert_eq!(world.number("SELECT count(*) FROM rule_runs").await, 200);
    assert_eq!(rani.told().await.len(), limits::RULES);
}

/// However much one command sets off, what waits for its time comes first.
#[sqlx::test(migrator = "MIGRATOR")]
async fn many_calls_hold_up_no_other_job(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (rani, dewi) = (world.rani.clone(), world.dewi.clone());
    let umum = rani.channel("umum").await;
    let word = on_word("rusak");
    let plan = rule_plan(in_chat_home(umum), word, vec![posts(umum, "Ada")]);
    let rule = rani.makes_rule(&plan).await;
    let said = dewi.say(umum, "biasa").await;
    let waiting = dewi.plan_words(umum, "Nanti").await;
    world.stop().await;
    // Long before the message is due.
    let heard = "
        INSERT INTO rule_calls (workspace_id, rule_id, subject, chain, heard_at)
        SELECT $1, $2, $3, '{}', now() FROM generate_series(1, 3000)
    ";
    let query = sqlx::query(heard).bind(i64::from(rani.workspace));
    let subject = serde_json::to_value(of_message(umum, said)).unwrap();
    let query = query.bind(i64::from(rule)).bind(subject);
    query.execute(&world.pool).await.unwrap();
    let began = Instant::now();
    due_at(&world.pool, ahead(2 * DAY)).await;
    println!("3000 calls dropped in {:?}", began.elapsed());
    let before = "
        SELECT count(*) FROM messages
        WHERE rule_id IS NOT NULL AND position < (SELECT position FROM messages WHERE id = $1)
    ";
    let query = sqlx::query_scalar::<_, i64>(before).bind(i64::from(waiting));
    assert_eq!(query.fetch_one(&world.pool).await.unwrap(), 0);
    assert_eq!(world.number(WAITING_CALLS).await, 0);
    let most = i64::from(limits::RULE_RUNS_A_MINUTE);
    assert_eq!(
        world.number("SELECT count(*) FROM rule_runs").await,
        most + 1
    );
}
