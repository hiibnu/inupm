//! What the database refuses about rules, and that it takes over the inbox,
//! the events, and the jobs that an older server stored.

use inupm_server::{MIGRATOR, dev_seed};
use sqlx::{Executor, PgPool, migrate::Migrator};

/// Two people, a channel, a project with a task, a rule in each of both homes,
/// and the item that one of them made for the person it ran as.
const ONE_RULE: &str = r#"
    INSERT INTO accounts (email) VALUES ('rani@rakit.test'), ('dewi@rakit.test');
    INSERT INTO workspaces (name) VALUES ('Rakit');
    INSERT INTO workspace_counters (workspace_id) SELECT id FROM workspaces;
    INSERT INTO members (workspace_id, account_id, name, access) VALUES
        (2147483648, 1, 'Rani', 'owner'), (2147483648, 2, 'Dewi', 'member');
    INSERT INTO conversations (workspace_id, id, kind, name) VALUES
        (2147483648, 1, 'channel', 'umum');
    INSERT INTO projects (workspace_id, id, name, prefix, keeper_id) VALUES
        (2147483648, 1, 'Gudang', 'GD', NULL);
    INSERT INTO stages (workspace_id, id, project_id, kind, place)
        VALUES (2147483648, 10, 1, 'not_started', 0);
    INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            priority, owner_id, rank, created_by, created_at) VALUES
        (2147483648, 101, 1, 1, 'Rak', '', 10, 'normal', 1, 1, 1, now());
    INSERT INTO rules (workspace_id, id, name, conversation_id, project_id, plan, made_by, made_at,
            runs_as) VALUES
        (2147483648, 1, 'Penjaga', 1, NULL, '{"trigger": {"when": "words", "words": ["a"]}}', 1,
            now(), 1),
        (2147483648, 2, 'Lain', NULL, 1, '{"trigger": {"when": "late"}}', 1, now(), 1);
    INSERT INTO rule_runs (workspace_id, rule_id, ran_at, subject, outcome)
        VALUES (2147483648, 1, now(), '{}', '{}');
    INSERT INTO known_late VALUES (2147483648, 2, 101);
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body,
        rule_id) VALUES (2147483648, 1, 1, 1, 1, now(), 'a', 1);
    INSERT INTO inbox_items (workspace_id, member_id, reason, from_id, at, raised, shown_at,
        rule_id, run_id, told, told_about)
        VALUES (2147483648, 1, 'rule', 1, now(), 1, now(), 1, 1, 'Halo', '{}');
"#;

/// Each statement changes one thing about what is there.
async fn all_refused(pool: &PgPool, statements: &[(&'static str, &str)]) {
    for (sql, rule) in statements {
        let error = pool.execute(*sql).await.expect_err(sql);
        let error = error.as_database_error().expect("the database refused");
        assert_eq!(error.constraint().unwrap_or_default(), *rule, "{sql}");
    }
}

async fn words(pool: &PgPool, sql: &'static str) -> Vec<String> {
    sqlx::query_scalar(sql).fetch_all(pool).await.expect(sql)
}

async fn number(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.expect(sql)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_rule_makes_sense(pool: PgPool) {
    pool.execute(ONE_RULE).await.unwrap();
    all_refused(
        &pool,
        &[
            ("UPDATE rules SET id = 0 WHERE id = 2", "rules_id_check"),
            (
                "UPDATE rules SET id = 36028797018963968 WHERE id = 2",
                "rules_id_check",
            ),
            (
                "INSERT INTO rules (workspace_id, id, name, project_id, plan, made_by, made_at,
                    runs_as) SELECT workspace_id, id, name, project_id, plan, made_by, made_at,
                    runs_as FROM rules WHERE id = 2",
                "rules_pkey",
            ),
            ("UPDATE rules SET name = ''", "rules_name_check"),
            (
                "UPDATE rules SET name = repeat('é', 49)",
                "rules_name_check",
            ),
            (
                "UPDATE rules SET project_id = 1 WHERE id = 1",
                "a_rule_has_one_home",
            ),
            (
                "UPDATE rules SET project_id = NULL WHERE id = 2",
                "a_plan_has_a_trigger",
            ),
            ("UPDATE rules SET plan = NULL", "a_rule_has_a_plan"),
            ("UPDATE rules SET plan = '{}'", "a_plan_has_a_trigger"),
            (
                r#"UPDATE rules SET plan = '{"trigger": {"when": "late"}}' WHERE id = 1"#,
                "a_plan_has_a_trigger",
            ),
            (
                r#"UPDATE rules SET plan = '{"trigger": {"when": "created"}}' WHERE id = 1"#,
                "a_plan_has_a_trigger",
            ),
            (
                r#"UPDATE rules SET plan = '{"trigger": {"when": "stage"}}' WHERE id = 1"#,
                "a_plan_has_a_trigger",
            ),
            (
                r#"UPDATE rules SET plan = '{"trigger": {"when": "tagged"}}' WHERE id = 1"#,
                "a_plan_has_a_trigger",
            ),
            (
                r#"UPDATE rules SET plan = '{"trigger": {"when": "joined"}}' WHERE id = 2"#,
                "a_plan_has_a_trigger",
            ),
            (
                r#"UPDATE rules SET plan = '{"trigger": {"when": "words"}}' WHERE id = 2"#,
                "a_plan_has_a_trigger",
            ),
            (
                r#"UPDATE rules SET plan = '{"trigger": {"when": "never"}}'"#,
                "a_plan_has_a_trigger",
            ),
            (
                "UPDATE rules SET conversation_id = 9 WHERE id = 1",
                "rules_workspace_id_conversation_id_fkey",
            ),
            (
                "UPDATE rules SET project_id = 9 WHERE id = 2",
                "rules_workspace_id_project_id_fkey",
            ),
            (
                "UPDATE rules SET made_by = 9",
                "rules_workspace_id_made_by_fkey",
            ),
            (
                "UPDATE rules SET runs_as = 9",
                "rules_workspace_id_runs_as_fkey",
            ),
            (
                "INSERT INTO rule_runs (workspace_id, rule_id, ran_at, subject, outcome)
                    VALUES (2147483648, 9, now(), '{}', '{}')",
                "rule_runs_workspace_id_rule_id_fkey",
            ),
            (
                "INSERT INTO rule_calls (workspace_id, rule_id, subject, chain, heard_at)
                    VALUES (2147483648, 1, '{}', '{1,2,3,4}', now())",
                "rule_calls_chain_check",
            ),
            (
                "INSERT INTO rule_calls (workspace_id, rule_id, subject, chain, heard_at)
                    VALUES (2147483648, 9, '{}', '{}', now())",
                "rule_calls_workspace_id_rule_id_fkey",
            ),
            (
                "INSERT INTO known_late VALUES (2147483648, 2, 101)",
                "known_late_pkey",
            ),
            (
                "INSERT INTO known_late VALUES (2147483648, 9, 101)",
                "known_late_workspace_id_rule_id_fkey",
            ),
            (
                "INSERT INTO known_late VALUES (2147483648, 2, 9)",
                "known_late_workspace_id_task_id_fkey",
            ),
            (
                "INSERT INTO jobs (workspace_id, kind, about, due_at, next_at)
                    VALUES (2147483648, 'never', 1, now(), now())",
                "jobs_kind_check",
            ),
        ],
    )
    .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_a_rule_did_makes_sense(pool: PgPool) {
    pool.execute(ONE_RULE).await.unwrap();
    all_refused(
        &pool,
        &[
            (
                "UPDATE messages SET quote_rule_id = 1",
                "a_quoted_rule_is_in_a_quote",
            ),
            (
                "UPDATE messages SET rule_id = 9",
                "messages_workspace_id_rule_id_fkey",
            ),
            ("UPDATE inbox_items SET told = ''", "inbox_items_told_check"),
            (
                "UPDATE inbox_items SET told = NULL",
                "what_a_rule_tells_is_whole",
            ),
            (
                "UPDATE inbox_items SET told_about = NULL",
                "what_a_rule_tells_is_whole",
            ),
            (
                "UPDATE inbox_items SET run_id = NULL, told = NULL, told_about = NULL",
                "an_item_is_about_one_thing",
            ),
            (
                "UPDATE inbox_items SET task_id = 101",
                "an_item_is_about_one_thing",
            ),
            (
                // Only what a rule tells has a run.
                "UPDATE inbox_items SET reason = 'assigned', task_id = 101",
                "an_item_is_about_one_thing",
            ),
            (
                // Nobody gave it to themselves.
                "INSERT INTO inbox_items (workspace_id, member_id, reason, task_id, from_id, at,
                    raised, shown_at)
                    VALUES (2147483648, 1, 'assigned', 101, 1, now(), 1, now())",
                "nobody_tells_themselves",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, task_id, from_id, at,
                    raised, shown_at, for_day)
                    VALUES (2147483648, 1, 'due', 101, 2, now(), 1, now(), now())",
                "nobody_tells_themselves",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, from_id, at, raised,
                    shown_at, rule_id, run_id, told, told_about)
                    SELECT workspace_id, member_id, reason, from_id, at, 2, shown_at, rule_id,
                        run_id, 'Lain', told_about FROM inbox_items",
                "one_item_for_one_thing",
            ),
            (
                "UPDATE inbox_items SET rule_id = 9",
                "inbox_items_workspace_id_rule_id_fkey",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, before_kind,
                    before_id, after_kind, after_id, happened_at)
                    VALUES (2147483648, 1, 1, 'robot', 1, 'workspace', 1, 'workspace', 1, now())",
                "events_kind_check",
            ),
            (
                "INSERT INTO audit_entries (workspace_id, by_id, at, what)
                    VALUES (2147483648, 1, now(), '{}')",
                "an_entry_says_what",
            ),
            (
                "INSERT INTO audit_entries (workspace_id, by_id, at, what)
                    VALUES (2147483648, 9, now(), '{\"what\": \"founded\"}')",
                "audit_entries_workspace_id_by_id_fkey",
            ),
        ],
    )
    .await;
    // A rule gave it to the person it ran as, and the same run tells two.
    for sql in [
        "INSERT INTO inbox_items (workspace_id, member_id, reason, task_id, from_id, at,
            raised, shown_at, rule_id)
            VALUES (2147483648, 1, 'assigned', 101, 1, now(), 1, now(), 1)",
        "INSERT INTO inbox_items (workspace_id, member_id, reason, from_id, at, raised,
            shown_at, rule_id, run_id, told, told_about)
            VALUES (2147483648, 2, 'rule', 1, now(), 1, now(), 1, 1, 'Halo', '{}')",
    ] {
        pool.execute(sql).await.expect(sql);
    }
    // A rule that has to go takes its items with it, and no message.
    pool.execute("DELETE FROM rules WHERE id = 1")
        .await
        .unwrap();
    assert_eq!(number(&pool, "SELECT count(*) FROM messages").await, 1);
    assert_eq!(number(&pool, "SELECT count(*) FROM inbox_items").await, 0);
    assert_eq!(number(&pool, "SELECT count(*) FROM rule_runs").await, 0);
}

/// Jobs follow the rules and the calls.
#[sqlx::test(migrator = "MIGRATOR")]
async fn jobs_are_kept_in_step(pool: PgPool) {
    pool.execute(ONE_RULE).await.unwrap();
    let jobs = "SELECT kind || about FROM jobs WHERE kind IN ('rule', 'clock') ORDER BY 1";
    for (sql, expected) in [
        (
            "UPDATE rules SET next_at = now() WHERE id = 2",
            vec!["clock2"],
        ),
        ("UPDATE rules SET is_on = false", vec![]),
        ("UPDATE rules SET is_on = true", vec!["clock2"]),
        ("UPDATE rules SET deleted_at = now()", vec![]),
        ("UPDATE rules SET deleted_at = NULL", vec!["clock2"]),
        (
            "INSERT INTO rule_calls (workspace_id, rule_id, subject, chain, heard_at)
                VALUES (2147483648, 1, '{}', '{}', now())",
            vec!["clock2", "rule1"],
        ),
        ("DELETE FROM rules WHERE id = 1", vec!["clock2"]),
        ("UPDATE rules SET next_at = NULL", vec![]),
        ("UPDATE rules SET next_at = now()", vec!["clock2"]),
        ("DELETE FROM rules", vec![]),
    ] {
        pool.execute(sql).await.expect(sql);
        assert_eq!(words(&pool, jobs).await, expected, "{sql}");
    }
}

/// What an older server stored: an item for every reason that it had in the
/// columns that change, events, and a job.
const OLDER: &str = "
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
    SELECT c.workspace_id, 300 + n, c.id, 1000 + n, d.id, now(), 'Halo ' || n
    FROM conversations c JOIN members d ON d.workspace_id = c.workspace_id AND d.name = 'Dewi',
        generate_series(1, 2) AS n
    WHERE c.name = 'umum';
    INSERT INTO reactions (workspace_id, message_id, member_id, emoji, at)
    SELECT workspace_id, 302, id, 'plain:🎉', now() FROM members WHERE name = 'Dewi';
    INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
        owner_id, rank, created_by, created_at, due_on)
    SELECT p.workspace_id, 101, p.id, 1, 'Rak', '', s.id, r.id, 1, r.id, now(), current_date
    FROM projects p JOIN members r ON r.workspace_id = p.workspace_id AND r.name = 'Rani'
        JOIN stages s ON s.workspace_id = p.workspace_id AND s.project_id = p.id AND s.place = 0
    WHERE p.name = 'Gudang';
    INSERT INTO comments (workspace_id, id, task_id, position, author_id, sent_at, body)
    SELECT workspace_id, 71, 101, 1, id, now(), 'Hai' FROM members WHERE name = 'Dewi';
    INSERT INTO task_changes (workspace_id, task_id, number, changed_by, changed_at, what)
    SELECT workspace_id, 101, 1, id, now(), '{\"what\": \"created\"}' FROM members
    WHERE name = 'Rani';
    INSERT INTO goals (workspace_id, id, title, owner_id, year, quarter)
    SELECT workspace_id, 1, 'Cepat', id, 2027, 1 FROM members WHERE name = 'Rani';
    INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
    SELECT workspace_id, 1, 1, id, now(), 'on_track', '' FROM members WHERE name = 'Dewi';
    INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, task_id, comment_id,
        goal_id, check_in_id, from_id, at, raised, shown_at, for_day)
    SELECT r.workspace_id, r.id, reason, message, task, comment, goal, said,
        CASE WHEN reason = 'due' THEN r.id ELSE d.id END, now(), 1, now(),
        CASE WHEN reason = 'due' THEN current_date END
    FROM members r JOIN members d ON d.workspace_id = r.workspace_id AND d.name = 'Dewi',
        (VALUES ('mention', 301, NULL::bigint, NULL::bigint, NULL::bigint, NULL::bigint),
            ('reaction', 302, NULL, NULL, NULL, NULL), ('assigned', NULL, 101, NULL, NULL, NULL),
            ('comment', NULL, 101, 71, NULL, NULL), ('due', NULL, 101, NULL, NULL, NULL),
            ('check_in', NULL, NULL, NULL, 1, 1)) AS it (reason, message, task, comment, goal, said)
    WHERE r.name = 'Rani';
    INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, before_kind, before_id,
        after_kind, after_id, happened_at)
    SELECT workspace_id, 1000000, n, kind, 1, place, 1, place, 1, now()
    FROM goals, (VALUES (0, 'goal', 'goals'), (1, 'task', 'project'),
        (2, 'member', 'workspace')) AS it (n, kind, place);
";

#[sqlx::test(migrations = false)]
async fn a_company_without_rules_goes_on(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 11).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    dev_seed(&pool).await.unwrap();
    pool.execute(OLDER).await.unwrap();
    // By name, because the new view has four columns more.
    let items = "SELECT concat_ws('|', id, member_id, reason, message_id, task_id, comment_id,
            goal_id, check_in_id, conversation_id, project_id, position, is_read, is_living)
        FROM known_items ORDER BY id";
    let messages = "SELECT concat_ws('|', id, author_id, body) FROM messages ORDER BY id";
    let changes = "SELECT concat_ws('|', task_id, number, changed_by, what) FROM task_changes";
    let events = "SELECT concat_ws('|', seq, ordinal, kind, record_id) FROM events
        ORDER BY seq, ordinal";
    let jobs = "SELECT concat_ws('|', kind, about, due_at, tries) FROM jobs ORDER BY 1";
    let held = "SELECT concat_ws('|', keeper_id, used_bytes) FROM held_bytes ORDER BY 1";
    let all = [items, messages, changes, events, jobs, held];
    let mut was = Vec::new();
    for sql in all {
        was.push(words(&pool, sql).await);
    }
    assert_eq!(was[0].len(), 6);
    assert_ne!(was[4], Vec::<String>::new());
    MIGRATOR.run(&pool).await.unwrap();
    for (sql, was) in all.into_iter().zip(was) {
        assert_eq!(words(&pool, sql).await, was, "{sql}");
    }
    let by_rule = "SELECT (SELECT count(rule_id) FROM messages) + (SELECT count(rule_id)
        FROM inbox_items) + (SELECT count(rule_id) FROM task_changes)
        + (SELECT count(*) FROM audit_entries)";
    assert_eq!(number(&pool, by_rule).await, 0);
    // What was there once is still there only once.
    all_refused(
        &pool,
        &[(
            "INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, from_id, at,
                raised, shown_at)
                SELECT workspace_id, member_id, 'reply', message_id, from_id, at, 2, at
                FROM inbox_items WHERE reason = 'mention'",
            "one_item_for_one_thing",
        )],
    )
    .await;
    dev_seed(&pool).await.unwrap();
}
