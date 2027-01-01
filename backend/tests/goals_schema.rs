//! What the database refuses about goals, and that it takes over the inbox and
//! the events that an older server stored.

use inupm_server::{MIGRATOR, dev_seed};
use sqlx::{Executor, PgPool, migrate::Migrator};

/// Two people, two projects, a task, and a goal with two results, a check-in
/// with a value, and the item of Rani. Another goal has only a result.
const ONE_GOAL: &str = "
    INSERT INTO accounts (email) VALUES ('rani@rakit.test'), ('dewi@rakit.test');
    INSERT INTO workspaces (name) VALUES ('Rakit');
    INSERT INTO workspace_counters (workspace_id) SELECT id FROM workspaces;
    INSERT INTO members (workspace_id, account_id, name, access) VALUES
        (2147483648, 1, 'Rani', 'owner'), (2147483648, 2, 'Dewi', 'member');
    INSERT INTO projects (workspace_id, id, name, prefix, keeper_id) VALUES
        (2147483648, 1, 'Gudang', 'GD', NULL), (2147483648, 2, 'Kantor', 'KT', NULL);
    INSERT INTO stages (workspace_id, id, project_id, kind, place)
        VALUES (2147483648, 10, 1, 'not_started', 0);
    INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            priority, owner_id, rank, created_by, created_at) VALUES
        (2147483648, 101, 1, 1, 'Rak', '', 10, 'normal', 1, 1, 1, now());
    INSERT INTO goals (workspace_id, id, title, owner_id, year, quarter) VALUES
        (2147483648, 1, 'Lebih cepat', 1, 2027, 1), (2147483648, 2, 'Lain', 1, 2000, 4);
    INSERT INTO goal_results (workspace_id, goal_id, id, title, from_value, to_value, unit) VALUES
        (2147483648, 1, 1, 'Kirim', 0, 1000, 'kotak'), (2147483648, 1, 2, 'Tugas', NULL, NULL, ''),
        (2147483648, 2, 3, 'Lain', 5, -5, '');
    INSERT INTO goal_projects VALUES (2147483648, 1, 2);
    INSERT INTO goal_tasks VALUES (2147483648, 1, 101);
    INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
        VALUES (2147483648, 1, 1, 2, now(), 'on_track', '');
    INSERT INTO check_in_values (workspace_id, goal_id, check_in_id, result_id, value)
        VALUES (2147483648, 1, 1, 1, 500);
    INSERT INTO inbox_items (workspace_id, member_id, reason, goal_id, check_in_id, from_id, at,
        raised, shown_at) VALUES (2147483648, 1, 'check_in', 1, 1, 2, now(), 1, now());
";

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
async fn a_goal_makes_sense(pool: PgPool) {
    pool.execute(ONE_GOAL).await.unwrap();
    all_refused(
        &pool,
        &[
            ("UPDATE goals SET id = 0 WHERE id = 2", "goals_id_check"),
            (
                "UPDATE goals SET id = 36028797018963968 WHERE id = 2",
                "goals_id_check",
            ),
            (
                "INSERT INTO goals (workspace_id, id, title, owner_id, year, quarter)
                    VALUES (2147483648, 2, 'Lain', 1, 2027, 1)",
                "goals_pkey",
            ),
            ("UPDATE goals SET title = ''", "goals_title_check"),
            (
                "UPDATE goals SET title = repeat('é', 121)",
                "goals_title_check",
            ),
            ("UPDATE goals SET year = 1999", "goals_year_check"),
            ("UPDATE goals SET year = 3000", "goals_year_check"),
            ("UPDATE goals SET quarter = 0", "goals_quarter_check"),
            ("UPDATE goals SET quarter = 5", "goals_quarter_check"),
            (
                "UPDATE goals SET parts_bytes = -1",
                "goals_parts_bytes_check",
            ),
            (
                "UPDATE goals SET owner_id = 9",
                "goals_workspace_id_owner_id_fkey",
            ),
            (
                "INSERT INTO goals (workspace_id, id, title, owner_id, year, quarter)
                    VALUES (5, 9, 'Lain', 1, 2027, 1)",
                "goals_workspace_id_fkey",
            ),
            (
                "UPDATE goal_results SET id = 0 WHERE id = 3",
                "goal_results_id_check",
            ),
            (
                "UPDATE goal_results SET id = 36028797018963968 WHERE id = 3",
                "goal_results_id_check",
            ),
            (
                // Also one of another goal.
                "INSERT INTO goal_results (workspace_id, goal_id, id, title)
                    VALUES (2147483648, 2, 1, 'Lain')",
                "goal_results_pkey",
            ),
            (
                "UPDATE goal_results SET title = ''",
                "goal_results_title_check",
            ),
            (
                "UPDATE goal_results SET title = repeat('é', 121)",
                "goal_results_title_check",
            ),
            (
                "UPDATE goal_results SET unit = repeat('é', 41) WHERE id = 1",
                "goal_results_unit_check",
            ),
            (
                "UPDATE goal_results SET to_value = from_value WHERE id = 1",
                "a_number_goes_somewhere",
            ),
            (
                "UPDATE goal_results SET from_value = NULL WHERE id = 3",
                "a_number_goes_somewhere",
            ),
            (
                "UPDATE goal_results SET to_value = NULL WHERE id = 3",
                "a_number_goes_somewhere",
            ),
            (
                "UPDATE goal_results SET unit = 'kg' WHERE id = 2",
                "a_number_goes_somewhere",
            ),
            (
                "INSERT INTO goal_results (workspace_id, goal_id, id, title)
                    VALUES (2147483648, 9, 9, 'Lain')",
                "goal_results_workspace_id_goal_id_fkey",
            ),
        ],
    )
    .await;
    let longest = "UPDATE goals SET title = repeat('é', 120), year = 2999;
        UPDATE goal_results SET title = repeat('é', 120), unit = repeat('é', 40),
            from_value = -9223372036854775808, to_value = 9223372036854775807 WHERE id = 1";
    pool.execute(longest).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_hangs_on_one_makes_sense(pool: PgPool) {
    pool.execute(ONE_GOAL).await.unwrap();
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO goal_projects SELECT * FROM goal_projects",
                "goal_projects_pkey",
            ),
            (
                "UPDATE goal_projects SET goal_id = 9",
                "goal_projects_workspace_id_goal_id_fkey",
            ),
            (
                "UPDATE goal_projects SET project_id = 9",
                "goal_projects_workspace_id_project_id_fkey",
            ),
            (
                "INSERT INTO goal_tasks SELECT * FROM goal_tasks",
                "goal_tasks_pkey",
            ),
            (
                "UPDATE goal_tasks SET goal_id = 9",
                "goal_tasks_workspace_id_goal_id_fkey",
            ),
            (
                "UPDATE goal_tasks SET task_id = 9",
                "goal_tasks_workspace_id_task_id_fkey",
            ),
            // It goes only after the goals let go of it.
            (
                "DELETE FROM tasks WHERE id = 101",
                "goal_tasks_workspace_id_task_id_fkey",
            ),
            (
                "INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
                    VALUES (2147483648, 0, 1, 2, now(), 'behind', '')",
                "check_ins_id_check",
            ),
            (
                "INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
                    VALUES (2147483648, 36028797018963968, 1, 2, now(), 'behind', '')",
                "check_ins_id_check",
            ),
            (
                "INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
                    VALUES (2147483648, 1, 2, 2, now(), 'at_risk', '')",
                "check_ins_pkey",
            ),
            (
                "UPDATE check_ins SET status = 'unknown'",
                "check_ins_status_check",
            ),
            (
                "UPDATE check_ins SET note = repeat('é', 2001)",
                "check_ins_note_check",
            ),
            (
                "INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
                    VALUES (2147483648, 2, 9, 2, now(), 'at_risk', '')",
                "check_ins_workspace_id_goal_id_fkey",
            ),
            (
                "UPDATE check_ins SET by_id = 9",
                "check_ins_workspace_id_by_id_fkey",
            ),
            (
                "INSERT INTO check_in_values SELECT * FROM check_in_values",
                "check_in_values_pkey",
            ),
            (
                "UPDATE check_in_values SET check_in_id = 9",
                "check_in_values_workspace_id_goal_id_check_in_id_fkey",
            ),
            (
                // The result of another goal.
                "UPDATE check_in_values SET result_id = 3",
                "check_in_values_workspace_id_goal_id_result_id_fkey",
            ),
        ],
    )
    .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_item_about_one_makes_sense(pool: PgPool) {
    pool.execute(ONE_GOAL).await.unwrap();
    all_refused(
        &pool,
        &[
            (
                "UPDATE inbox_items SET reason = 'mention'",
                "an_item_is_about_one_thing",
            ),
            (
                "UPDATE inbox_items SET task_id = 101",
                "an_item_is_about_one_thing",
            ),
            (
                "UPDATE inbox_items SET goal_id = NULL, check_in_id = NULL",
                "an_item_is_about_one_thing",
            ),
            (
                "UPDATE inbox_items SET reason = 'assigned', task_id = 101",
                "an_item_is_about_one_thing",
            ),
            (
                "UPDATE inbox_items SET goal_id = NULL",
                "a_check_in_is_about_its_goal",
            ),
            (
                "UPDATE inbox_items SET goal_id = 2",
                "inbox_items_workspace_id_goal_id_check_in_id_fkey",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, goal_id, check_in_id,
                    from_id, at, raised, shown_at)
                    VALUES (2147483648, 1, 'check_in', 1, 1, 2, now(), 2, now())",
                "one_item_for_one_thing",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind, after_id,
                    happened_at)
                    VALUES (2147483648, 1, 0, 'target', 1, 'goals', 2147483648, now())",
                "events_kind_check",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind, after_id,
                    happened_at)
                    VALUES (2147483648, 1, 0, 'goal', 1, 'goal', 1, now())",
                "events_after_kind_check",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, before_kind,
                    before_id, happened_at)
                    VALUES (2147483648, 1, 0, 'goal', 1, 'goal', 1, now())",
                "events_before_kind_check",
            ),
        ],
    )
    .await;
    // Both kinds of events are known.
    let events = "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind,
            after_id, happened_at) VALUES
        (2147483648, 1, 0, 'goal', 1, 'goals', 2147483648, now()),
        (2147483648, 1, 1, 'check_in', 1, 'goals', 2147483648, now())";
    pool.execute(events).await.unwrap();
    // An item is there while both are.
    let living = "SELECT count(*) FROM known_items WHERE is_living AND goal_id = 1";
    for (sql, count) in [
        ("UPDATE goals SET deleted_at = now()", 0),
        ("UPDATE goals SET deleted_at = NULL", 1),
        ("UPDATE check_ins SET deleted_at = now()", 0),
        ("UPDATE check_ins SET deleted_at = NULL", 1),
    ] {
        pool.execute(sql).await.unwrap();
        assert_eq!(number(&pool, living).await, count, "{sql}");
    }
}

/// As deliveries and the cleaning ask for them. One table too many in the view,
/// and the database reads every item for that.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_few_items_are_found_without_reading_all(pool: PgPool) {
    pool.execute(ONE_GOAL).await.unwrap();
    let many = "
        INSERT INTO check_ins (workspace_id, id, goal_id, by_id, said_at, status, note)
        SELECT 2147483648, n, 1, 2, now(), 'on_track', '' FROM generate_series(2, 5000) AS n;
        INSERT INTO inbox_items (workspace_id, member_id, reason, goal_id, check_in_id, from_id,
            at, raised, shown_at)
        SELECT 2147483648, 1, 'check_in', 1, n, 2, now(), 1, now()
        FROM generate_series(2, 5000) AS n;
        ANALYZE";
    pool.execute(many).await.unwrap();
    for sql in [
        "EXPLAIN SELECT * FROM known_items WHERE workspace_id = 2147483648 AND id IN (
            SELECT id FROM inbox_items
            WHERE workspace_id = 2147483648 AND goal_id = 1 AND check_in_id = 7
            UNION SELECT id FROM inbox_items WHERE workspace_id = 2147483648 AND id = 8)",
        "EXPLAIN SELECT k.* FROM known_items k
            JOIN unnest('{7,8}'::bigint[], '{now,now}'::timestamptz[]) AS old (id, shown_at)
            ON k.id = old.id AND k.shown_at = old.shown_at
        WHERE k.workspace_id = 2147483648",
    ] {
        let plan = words(&pool, sql).await.join("\n");
        assert!(!plan.contains("Seq Scan on inbox_items"), "{plan}");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn all_of_it_goes_with_the_goal(pool: PgPool) {
    pool.execute(ONE_GOAL).await.unwrap();
    let held = "SELECT used_bytes FROM held_bytes WHERE keeper_id = 0";
    let was = number(&pool, held).await;
    // A project takes only its links along.
    pool.execute("DELETE FROM projects WHERE id = 2")
        .await
        .unwrap();
    assert_eq!(number(&pool, held).await, was - 20);
    assert_eq!(number(&pool, "SELECT count(*) FROM goals").await, 2);
    pool.execute("DELETE FROM goals WHERE id = 1")
        .await
        .unwrap();
    let left = "SELECT (SELECT count(*) FROM goal_projects) + (SELECT count(*) FROM goal_tasks)
        + (SELECT count(*) FROM check_ins) + (SELECT count(*) FROM check_in_values)
        + (SELECT count(*) FROM inbox_items)";
    assert_eq!(number(&pool, left).await, 0);
    assert_eq!(number(&pool, "SELECT count(*) FROM goal_results").await, 1);
    let of_two = "SELECT 600 + wire_bytes('Lain') * 2 + wire_bytes('') + (
        SELECT held_bytes FROM tasks WHERE id = 101)::bigint";
    assert_eq!(number(&pool, held).await, number(&pool, of_two).await);
}

/// One item of every reason, one of them for something deleted, and an event in
/// each sort of place.
const OLDER: &str = "
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
    SELECT c.workspace_id, 300 + n, c.id, 1000 + n, d.id, now(), 'Halo ' || n
    FROM conversations c JOIN members d ON d.workspace_id = c.workspace_id AND d.name = 'Dewi',
        generate_series(1, 3) AS n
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
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body,
        asks_approval)
    SELECT workspace_id, 402, conversation_id, 1012, author_id, now(), '', true
    FROM messages WHERE id = 301;
    UPDATE messages SET deleted_at = now() WHERE id = 303;
    INSERT INTO approvals (workspace_id, id, asked_by, asked_at, kind, title, note, is_in_order,
        card_id)
    SELECT workspace_id, 1, id, now(), 'other', 'Rak', '', false, 402 FROM members
    WHERE name = 'Dewi';
    INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
    SELECT workspace_id, 1, id, 1 FROM members WHERE name = 'Rani';
    INSERT INTO docs (workspace_id, id, conversation_id, author_id, number, title, body,
        written_by, from_at, written_at)
    SELECT workspace_id, 1, conversation_id, author_id, 1, 'Rapat', 'satu', author_id, now(), now()
    FROM messages WHERE id = 301;
    INSERT INTO doc_comments (workspace_id, id, doc_id, author_id, said_at, body)
    SELECT workspace_id, 1, 1, author_id, now(), 'Hai' FROM docs;
    INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, task_id, comment_id,
        approval_id, doc_id, doc_comment_id, from_id, at, raised, shown_at, for_day, is_read)
    SELECT r.workspace_id, r.id, reason, message, task, comment, approval, doc, doc,
        CASE reason WHEN 'due' THEN r.id ELSE d.id END, now(), 1, now(),
        CASE reason WHEN 'due' THEN current_date END, reason = 'reply'
    FROM members r JOIN members d ON d.workspace_id = r.workspace_id AND d.name = 'Dewi',
        (VALUES ('mention', 301, NULL, NULL, NULL, NULL),
            ('reaction', 302, NULL, NULL, NULL, NULL), ('reply', 303, NULL, NULL, NULL, NULL),
            ('comment', NULL, 101, 71, NULL, NULL), ('assigned', NULL, 101, NULL, NULL, NULL),
            ('due', NULL, 101, NULL, NULL, NULL), ('approval', NULL, NULL, NULL, 1, NULL),
            ('doc_comment', NULL, NULL, NULL, NULL, 1))
            AS it (reason, message, task, comment, approval, doc)
    WHERE r.name = 'Rani';
    INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, before_kind, before_id,
        after_kind, after_id, happened_at)
    SELECT workspace_id, 1000000, n, kind, 1, place, 1, place, 1, now()
    FROM docs, (VALUES (0, 'doc', 'conversation'), (1, 'task', 'project'),
        (2, 'member', 'workspace')) AS it (n, kind, place);
";

#[sqlx::test(migrations = false)]
async fn a_company_without_goals_goes_on(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 10).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    dev_seed(&pool).await.unwrap();
    pool.execute(OLDER).await.unwrap();
    // By name, because the new view has two columns more.
    let items = "SELECT concat_ws('|', id, member_id, reason, message_id, task_id, comment_id,
            approval_id, doc_id, doc_comment_id, conversation_id, project_id, position, is_read,
            is_living)
        FROM known_items ORDER BY id";
    let classes = "SELECT reason || class FROM inbox_items ORDER BY id";
    let events = "SELECT concat_ws('|', seq, ordinal, kind, record_id, before_kind, after_kind)
        FROM events ORDER BY seq, ordinal";
    let held = "SELECT concat_ws('|', keeper_id, used_bytes) FROM held_bytes ORDER BY 1";
    let all = [items, classes, events, held];
    let mut was = Vec::new();
    for sql in all {
        was.push(words(&pool, sql).await);
    }
    assert_eq!(was[0].len(), 8);
    let is_gone = |it: &&String| it.ends_with("|f");
    assert_eq!(was[0].iter().filter(is_gone).count(), 1);
    MIGRATOR.run(&pool).await.unwrap();
    for (sql, was) in all.into_iter().zip(was) {
        assert_eq!(words(&pool, sql).await, was, "{sql}");
    }
    // What was there once is still there only once.
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, from_id, at,
                    raised, shown_at)
                    SELECT workspace_id, member_id, 'reply', message_id, from_id, at, 2, at
                    FROM inbox_items WHERE reason = 'mention'",
                "one_item_for_one_thing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, doc_id, doc_comment_id,
                    from_id, at, raised, shown_at)
                    SELECT workspace_id, member_id, 'mention', doc_id, doc_comment_id, from_id, at,
                        2, at
                    FROM inbox_items WHERE reason = 'doc_comment'",
                "one_item_for_one_thing",
            ),
        ],
    )
    .await;
    dev_seed(&pool).await.unwrap();
}
