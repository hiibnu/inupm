//! What the database refuses about inboxes, messages that wait, teams, and what
//! members set up for themselves, that jobs and counters follow by themselves,
//! and that it takes over what an older server stored.

use inupm_server::{MIGRATOR, dev_seed};
use sqlx::{Executor, PgPool, migrate::Migrator};

/// Two people, a shared project and a private one of Rani, a task in each, and a
/// channel with a message.
const ONE_COMPANY: &str = "
    INSERT INTO accounts (email) VALUES ('rani@rakit.test'), ('dewi@rakit.test');
    INSERT INTO workspaces (name) VALUES ('Rakit');
    INSERT INTO workspace_counters (workspace_id) SELECT id FROM workspaces;
    INSERT INTO members (workspace_id, account_id, name, access) VALUES
        (2147483648, 1, 'Rani', 'owner'), (2147483648, 2, 'Dewi', 'member');
    INSERT INTO projects (workspace_id, id, name, prefix, keeper_id) VALUES
        (2147483648, 1, 'Gudang', 'GD', NULL), (2147483648, 2, 'Pribadi', 'PR', 1);
    INSERT INTO stages (workspace_id, id, project_id, kind, place)
        SELECT 2147483648, p.id * 10 + number, p.id, kind, number
        FROM projects p, (VALUES (0, 'not_started'), (1, 'in_progress'), (2, 'in_review'),
            (3, 'blocked'), (4, 'done')) AS standard (number, kind);
    INSERT INTO conversations (workspace_id, id, kind, name) VALUES
        (2147483648, 5, 'channel', 'umum');
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
        VALUES (2147483648, 301, 5, 1, 2, now(), 'Halo @Rani');
    INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            priority, owner_id, rank, created_by, created_at, due_on) VALUES
        (2147483648, 101, 1, 1, 'Rak', '', 10, 'normal', 1, 1, 1, now(), '2026-12-24'),
        (2147483648, 102, 2, 1, 'Gaji', '', 20, 'normal', 1, 2, 1, now(), NULL);
    INSERT INTO comments (workspace_id, id, task_id, position, author_id, sent_at, body) VALUES
        (2147483648, 71, 101, 1, 2, now(), 'Hai');
    INSERT INTO files (workspace_id, id, uploader_id, purpose, name, size, kind, finished_at)
    VALUES
        (2147483648, 61, 1, 'message', 'a.pdf', 500, 'document', now()),
        (2147483648, 62, 1, 'message', 'b.pdf', 500, 'document', NULL),
        (2147483648, 63, 1, 'message', 'c.pdf', 500, 'document', now()),
        (2147483648, 64, 1, 'task', 'd.pdf', 500, 'document', now());
    INSERT INTO teams (workspace_id, id, name) VALUES (2147483648, 1, 'gudang');
    INSERT INTO sections (workspace_id, id, member_id, name, rank) VALUES
        (2147483648, 1, 1, 'Klien', 1), (2147483648, 2, 2, 'Klien', 1);
    INSERT INTO scheduled_messages (workspace_id, id, author_id, conversation_id, body, send_at)
        VALUES (2147483648, 401, 1, 5, 'Nanti', '2027-01-04 01:00Z');
    INSERT INTO scheduled_files (workspace_id, scheduled_id, file_id, place)
        VALUES (2147483648, 401, 61, 0);
    INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, from_id, at, raised,
        shown_at) VALUES (2147483648, 1, 'mention', 301, 2, now(), 1, now());
";

async fn all_refused(pool: &PgPool, statements: &[(&'static str, &str)]) {
    for (sql, rule) in statements {
        let error = pool.execute(*sql).await.expect_err(sql);
        let error = error.as_database_error().expect("the database refused");
        assert_eq!(error.constraint().unwrap_or_default(), *rule, "{sql}");
    }
}

async fn number(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.expect(sql)
}

async fn words(pool: &PgPool, sql: &'static str) -> Vec<String> {
    sqlx::query_scalar(sql).fetch_all(pool).await.expect(sql)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_item_is_about_one_thing_and_there_once(pool: PgPool) {
    pool.execute(ONE_COMPANY).await.unwrap();
    all_refused(
        &pool,
        &[
            (
                // A reply to the same words is the same item.
                "INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, from_id, at,
                    raised, shown_at) VALUES (2147483648, 1, 'reply', 301, 2, now(), 1, now())",
                "one_item_for_one_thing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, from_id, at,
                    raised, shown_at) VALUES (2147483648, 2, 'mention', 301, 2, now(), 1, now())",
                "nobody_tells_themselves",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, task_id, from_id, at,
                    raised, shown_at) VALUES (2147483648, 1, 'mention', 101, 2, now(), 1, now())",
                "an_item_is_about_one_thing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, task_id, message_id,
                    from_id, at, raised, shown_at)
                    VALUES (2147483648, 1, 'mention', 101, 301, 2, now(), 1, now())",
                "a_message_is_on_no_task",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, comment_id, from_id, at,
                    raised, shown_at) VALUES (2147483648, 1, 'comment', 71, 2, now(), 1, now())",
                "a_comment_is_on_its_task",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, task_id, from_id, at,
                    raised, shown_at) VALUES (2147483648, 1, 'due', 101, 1, now(), 1, now())",
                "only_dates_are_for_a_day",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, task_id, from_id, at,
                    raised, shown_at) VALUES (2147483648, 1, 'praise', 101, 2, now(), 1, now())",
                "an_item_is_about_one_thing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, task_id, from_id, at,
                    raised, shown_at)
                    VALUES (2147483648, 1, 'missed_call', 101, 2, now(), 1, now())",
                "an_item_is_about_one_thing",
            ),
        ],
    )
    .await;
    // One of each class fits next to it.
    let more = "
        INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, task_id, comment_id,
            from_id, at, raised, shown_at, for_day) VALUES
            (2147483648, 1, 'reaction', 301, NULL, NULL, 2, now(), 1, now(), NULL),
            (2147483648, 1, 'missed_call', 301, NULL, NULL, 2, now(), 1, now(), NULL),
            (2147483648, 1, 'comment', NULL, 101, 71, 2, now(), 1, now(), NULL),
            (2147483648, 1, 'assigned', NULL, 101, NULL, 2, now(), 1, now(), NULL),
            (2147483648, 1, 'due', NULL, 101, NULL, 1, now(), 1, now(), '2026-12-24')
    ";
    pool.execute(more).await.unwrap();
    // What is gone for good takes its items along.
    pool.execute("DELETE FROM comments; DELETE FROM messages")
        .await
        .unwrap();
    let left = words(&pool, "SELECT reason FROM inbox_items ORDER BY reason").await;
    assert_eq!(left, ["assigned", "due"]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_waits_can_always_be_sent_once(pool: PgPool) {
    pool.execute(ONE_COMPANY).await.unwrap();
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO messages (workspace_id, id, conversation_id, position, author_id,
                    sent_at, body) VALUES (2147483648, 401, 5, 2, 1, now(), 'Curi')",
                "keep_waiting_apart",
            ),
            (
                "INSERT INTO scheduled_messages (workspace_id, id, author_id, conversation_id,
                    body, send_at) VALUES (2147483648, 301, 1, 5, 'Lagi', now())",
                "keep_waiting_apart",
            ),
            (
                "INSERT INTO scheduled_messages (workspace_id, id, author_id, conversation_id,
                    body, send_at, thread_id, echo_id)
                    VALUES (2147483648, 402, 1, 5, 'Lagi', now(), 301, 401)",
                "keep_waiting_apart",
            ),
            (
                "INSERT INTO scheduled_messages (workspace_id, id, author_id, conversation_id,
                    body, send_at, echo_id) VALUES (2147483648, 402, 1, 5, 'Lagi', now(), 403)",
                "only_a_waiting_reply_is_echoed",
            ),
            (
                "INSERT INTO message_files (workspace_id, message_id, file_id, place, is_quoted)
                    VALUES (2147483648, 301, 61, 0, false)",
                "keep_waiting_apart",
            ),
            (
                "INSERT INTO scheduled_files (workspace_id, scheduled_id, file_id, place)
                    VALUES (2147483648, 401, 61, 1)",
                "one_waiting_message_for_a_file",
            ),
            (
                // Not whole yet.
                "INSERT INTO scheduled_files (workspace_id, scheduled_id, file_id, place)
                    VALUES (2147483648, 401, 62, 1)",
                "scheduled_files_workspace_id_file_id_file_use_fkey",
            ),
            (
                "INSERT INTO scheduled_files (workspace_id, scheduled_id, file_id, place)
                    VALUES (2147483648, 401, 64, 1)",
                "scheduled_files_workspace_id_file_id_file_use_fkey",
            ),
            (
                // The cleaning cannot take it.
                "DELETE FROM files WHERE id = 61",
                "scheduled_files_workspace_id_file_id_file_use_fkey",
            ),
            (
                "UPDATE scheduled_messages SET problem = 'busy'",
                "scheduled_messages_problem_check",
            ),
        ],
    )
    .await;
    // The moment of sending, as one step.
    let send = "
        DELETE FROM scheduled_messages WHERE id = 401;
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
            VALUES (2147483648, 401, 5, 2, 1, now(), 'Nanti');
        INSERT INTO message_files (workspace_id, message_id, file_id, place, is_quoted)
            VALUES (2147483648, 401, 61, 0, false);
    ";
    pool.execute(send).await.unwrap();
    assert_eq!(
        number(&pool, "SELECT count(*) FROM jobs WHERE kind = 'send'").await,
        0
    );
    all_refused(
        &pool,
        &[(
            "INSERT INTO scheduled_messages (workspace_id, id, author_id, conversation_id, body,
                send_at) VALUES (2147483648, 401, 1, 5, 'Lagi', now())",
            "keep_waiting_apart",
        )],
    )
    .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_someone_sets_up_is_whole_and_their_own(pool: PgPool) {
    pool.execute(ONE_COMPANY).await.unwrap();
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO teams (workspace_id, id, name) VALUES (2147483648, 2, 'GUDANG')",
                "one_team_with_a_name",
            ),
            (
                "INSERT INTO teams (workspace_id, id, name) VALUES (2147483648, 2, 'dua kata')",
                "a_team_has_a_name",
            ),
            (
                "INSERT INTO sections (workspace_id, id, member_id, name, rank)
                    VALUES (2147483648, 3, 1, 'KLIEN', 2)",
                "one_section_with_a_name",
            ),
            (
                "INSERT INTO chat_choices (workspace_id, member_id, conversation_id, section_id)
                    VALUES (2147483648, 1, 5, 2)",
                "only_a_section_of_their_own",
            ),
            (
                "INSERT INTO chat_choices (workspace_id, member_id, conversation_id, attention)
                    VALUES (2147483648, 1, 5, 'loud')",
                "chat_choices_attention_check",
            ),
            (
                "INSERT INTO keywords (workspace_id, member_id, word, place) VALUES
                    (2147483648, 1, 'Diskon', 0), (2147483648, 1, 'diskon', 1)",
                "one_keyword_of_a_kind",
            ),
            (
                "INSERT INTO member_settings (workspace_id, member_id, quiet_days)
                    VALUES (2147483648, 1, 3)",
                "quiet_hours_are_whole",
            ),
            (
                "INSERT INTO saved_views (workspace_id, id, member_id, project_id, conversation_id,
                    name, setup) VALUES (2147483648, 1, 1, 1, 5, 'Saya', 'x')",
                "a_view_is_in_one_place",
            ),
            (
                "INSERT INTO drafts (workspace_id, member_id, version, body, written_at)
                    VALUES (2147483648, 1, 1, 'Halo', now())",
                "a_draft_is_in_one_place",
            ),
            (
                "INSERT INTO drafts (workspace_id, member_id, task_id, version, body, written_at)
                    VALUES (2147483648, 1, 101, 1, '', now())",
                "a_draft_says_something",
            ),
            (
                "INSERT INTO drafts (workspace_id, member_id, task_id, version, body, written_at)
                    VALUES (2147483648, 1, 101, 1, 'a', now()), (2147483648, 1, 101, 2, 'b', now())",
                "one_draft_in_a_place",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind,
                    after_id, member_id, happened_at)
                    VALUES (2147483648, 1, 0, 'settings', 1, 'own', 2, 1, now())",
                "own_is_of_the_member",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind,
                    after_id, happened_at)
                    VALUES (2147483648, 1, 0, 'inbox_item', 1, 'conversation', 5, now())",
                "only_personal_ones_name_a_member",
            ),
        ],
    )
    .await;
    // A section that is removed for good leaves its conversations to the others.
    let filled = "
        INSERT INTO chat_choices (workspace_id, member_id, conversation_id, is_starred, section_id)
            VALUES (2147483648, 1, 5, true, 1);
        DELETE FROM sections WHERE id = 1;
    ";
    pool.execute(filled).await.unwrap();
    let left = "SELECT count(*) FROM chat_choices WHERE section_id IS NULL AND is_starred";
    assert_eq!(number(&pool, left).await, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_job_is_there_exactly_as_long_as_it_is_asked_for(pool: PgPool) {
    pool.execute(ONE_COMPANY).await.unwrap();
    let jobs = "SELECT kind || ' ' || about || ' ' || to_char(due_at AT TIME ZONE 'UTC',
        'YYYY-MM-DD HH24:MI') FROM jobs WHERE kind <> 'dates' ORDER BY kind, about";
    assert_eq!(words(&pool, jobs).await, ["send 401 2027-01-04 01:00"]);
    let later = "
        UPDATE inbox_items SET later_until = '2027-01-05 02:00Z';
        UPDATE jobs SET tries = 2, next_at = due_at + interval '1 hour' WHERE kind = 'send';
        UPDATE scheduled_messages SET send_at = '2027-01-04 03:00Z';
        INSERT INTO member_settings (workspace_id, member_id, quiet_until)
            VALUES (2147483648, 2, '2027-01-01 00:00Z');
    ";
    pool.execute(later).await.unwrap();
    let all = [
        "quiet 2 2027-01-01 00:00",
        "send 401 2027-01-04 03:00",
        "wake 1 2027-01-05 02:00",
    ];
    assert_eq!(words(&pool, jobs).await, all);
    // A new time is a new start.
    let fresh = "SELECT count(*) FROM jobs WHERE tries = 0 AND next_at = due_at";
    assert_eq!(number(&pool, fresh).await, 4);
    let over = "
        UPDATE inbox_items SET later_until = NULL;
        UPDATE scheduled_messages SET problem = 'gone';
        UPDATE member_settings SET quiet_until = NULL;
    ";
    pool.execute(over).await.unwrap();
    assert_eq!(words(&pool, jobs).await, [""; 0]);
    pool.execute("UPDATE scheduled_messages SET problem = NULL, send_at = send_at")
        .await
        .unwrap();
    assert_eq!(words(&pool, jobs).await.len(), 1);
    pool.execute("DELETE FROM scheduled_messages")
        .await
        .unwrap();
    assert_eq!(words(&pool, jobs).await, [""; 0]);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_morning_begins_at_eight_by_the_clock_of_the_workspace(pool: PgPool) {
    pool.execute(ONE_COMPANY).await.unwrap();
    // A new one has nothing to tell before its next morning.
    let next = "SELECT count(*) FROM jobs WHERE kind = 'dates' AND due_at > now()
        AND due_at <= now() + interval '1 day'";
    assert_eq!(number(&pool, next).await, 1);
    let due = "SELECT to_char(due_at AT TIME ZONE 'UTC', 'MM-DD HH24:MI') FROM jobs
        WHERE kind = 'dates'";
    for (offset, at) in [
        (420, "12-25 01:00"),
        (480, "12-25 00:00"),
        (540, "12-24 23:00"),
    ] {
        let update = "UPDATE workspaces SET dates_told_on = '2026-12-24', utc_offset_minutes = $1";
        let query = sqlx::query(update).bind(offset);
        query.execute(&pool).await.unwrap();
        assert_eq!(words(&pool, due).await, [at]);
        // The day changes at 08:00, not at midnight.
        for (seconds, day) in [(-1, "2026-12-24"), (0, "2026-12-25")] {
            let day_of = "SELECT last_morning(due_at + $1 * interval '1 second', $2)::text
                FROM jobs WHERE kind = 'dates'";
            let query = sqlx::query_scalar::<_, String>(day_of);
            let query = query.bind(seconds).bind(offset);
            assert_eq!(query.fetch_one(&pool).await.unwrap(), day);
        }
    }
}

/// What the counters must say, added up from the beginning.
const REAL: &str = "
    SELECT coalesce(string_agg(keeper_id || ':' || bytes, ' ' ORDER BY keeper_id), '') FROM (
        SELECT keeper_id, sum(bytes) AS bytes FROM (
            SELECT coalesce(p.keeper_id, 0) AS keeper_id, t.held_bytes
                + coalesce((SELECT sum(part_bytes('task_steps', to_jsonb(s))) FROM task_steps s
                    WHERE s.task_id = t.id), 0)
                + 80 * (SELECT count(*) FROM task_helpers h WHERE h.task_id = t.id)
                + 80 * (SELECT count(*) FROM task_relations r WHERE t.id IN (r.low_id, r.high_id))
                AS bytes
            FROM tasks t JOIN projects p ON p.id = t.project_id WHERE t.deleted_at IS NULL
            UNION ALL
            SELECT coalesce(p.keeper_id, 0), 200 + 2 * octet_length(plans::text)
            FROM templates t JOIN projects p ON p.id = t.project_id WHERE t.deleted_at IS NULL
            UNION ALL
            SELECT member_id, own_bytes('drafts', to_jsonb(d)) FROM drafts d
            UNION ALL
            SELECT author_id, own_bytes('scheduled_messages', to_jsonb(m)) FROM scheduled_messages m
            UNION ALL
            SELECT member_id, own_bytes('saved_views', to_jsonb(v)) FROM saved_views v
        ) AS every_one GROUP BY keeper_id
    ) AS sums WHERE bytes > 0
";
const COUNTED: &str = "SELECT coalesce(string_agg(keeper_id || ':' || used_bytes, ' '
    ORDER BY keeper_id), '') FROM held_bytes WHERE used_bytes > 0";

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_counters_follow_everything(pool: PgPool) {
    pool.execute(ONE_COMPANY).await.unwrap();
    let steps = [
        "INSERT INTO task_steps (workspace_id, id, task_id, text, rank) VALUES
            (2147483648, 1, 101, 'Ukur \"dinding\"', 1), (2147483648, 2, 102, 'Hitung', 1)",
        "INSERT INTO task_helpers (workspace_id, task_id, member_id) VALUES (2147483648, 101, 2)",
        "INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            priority, owner_id, rank, created_by, created_at)
            VALUES (2147483648, 103, 1, 3, 'Cat', E'a\\nb', 10, 'normal', 1, 3, 1, now())",
        "INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
            VALUES (2147483648, 101, 103, 'related')",
        "UPDATE tasks SET description = repeat(E'\\\\', 5000) WHERE id = 101",
        "UPDATE task_steps SET text = 'Ukur' WHERE id = 1",
        "UPDATE task_steps SET deleted_at = now() WHERE id = 1",
        // While it is deleted, its parts still change.
        "UPDATE tasks SET deleted_at = now() WHERE id = 101",
        "UPDATE task_steps SET deleted_at = NULL WHERE id = 1",
        "UPDATE tasks SET deleted_at = NULL WHERE id = 101",
        "UPDATE tasks SET project_id = 1, stage_id = 10, number = 9 WHERE id = 102",
        "INSERT INTO templates (workspace_id, id, project_id, name, plans)
            VALUES (2147483648, 1, 2, 'Bulanan', '[{\"title\": \"Gaji\"}]')",
        "INSERT INTO drafts (workspace_id, member_id, task_id, version, body, written_at)
            VALUES (2147483648, 2, 101, 1, 'Hampir', now())",
        "UPDATE drafts SET body = 'x', others = '[{\"version\": 1, \"text\": \"Hampir\"}]'",
        "INSERT INTO saved_views (workspace_id, id, member_id, name, setup)
            VALUES (2147483648, 1, 1, 'Saya', 'status=open')",
        "UPDATE saved_views SET deleted_at = now()",
        "UPDATE scheduled_messages SET body = repeat('x', 900)",
        "DELETE FROM drafts",
        "DELETE FROM scheduled_messages",
        "DELETE FROM templates",
        "DELETE FROM tasks",
    ];
    for step in steps {
        pool.execute(step).await.expect(step);
        assert_eq!(
            words(&pool, COUNTED).await,
            words(&pool, REAL).await,
            "{step}"
        );
    }
    assert_eq!(words(&pool, COUNTED).await, [""]);
}

/// One of Dewi, for Rani, about a task and with a card.
const ONE_APPROVAL: &str = "
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body,
        asks_approval) VALUES (2147483648, 302, 5, 2, 2, now(), '', true);
    INSERT INTO approvals (workspace_id, id, asked_by, asked_at, kind, title, note, is_in_order,
        task_id, card_id)
        VALUES (2147483648, 1, 2, now(), 'other', 'Rak', '', false, 101, 302);
    INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
        VALUES (2147483648, 1, 1, 1);
    INSERT INTO inbox_items (workspace_id, member_id, reason, approval_id, from_id, at, raised,
        shown_at) VALUES (2147483648, 1, 'approval', 1, 2, now(), 1, now());
";

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_request_for_approval_makes_sense(pool: PgPool) {
    pool.execute(ONE_COMPANY).await.unwrap();
    pool.execute(ONE_APPROVAL).await.unwrap();
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind)
                    VALUES (2147483648, 1, 2, now(), 'Rak', '', false, 'other')",
                "approvals_pkey",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind)
                    VALUES (2147483648, 0, 2, now(), 'Rak', '', false, 'other')",
                "approvals_id_check",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind)
                    VALUES (2147483648, 36028797018963968, 2, now(), 'Rak', '', false, 'other')",
                "approvals_id_check",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind)
                    VALUES (2147483648, 2, 99, now(), 'Rak', '', false, 'other')",
                "approvals_workspace_id_asked_by_fkey",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'praise')",
                "approvals_kind_check",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, from_day, to_day)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'leave', -1, 5)",
                "approvals_from_day_check",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, from_day, to_day)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'leave', 5, 100001)",
                "approvals_to_day_check",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, from_day, to_day)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'leave', 6, 5)",
                "it_ends_after_it_starts",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, from_day)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'leave', 5)",
                "a_kind_has_its_details",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, amount)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'purchase', 0)",
                "approvals_amount_check",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'purchase')",
                "a_kind_has_its_details",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, amount)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'other', 5)",
                "a_kind_has_its_details",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, amount, from_day, to_day)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'purchase', 5, 5, 5)",
                "a_kind_has_its_details",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, task_id)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'other', 999)",
                "approvals_workspace_id_task_id_fkey",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, card_id)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'other', 999)",
                "approvals_workspace_id_card_id_fkey",
            ),
            (
                "INSERT INTO approvals (workspace_id, id, asked_by, asked_at, title, note, is_in_order, kind, card_id)
                    VALUES (2147483648, 2, 2, now(), 'Rak', '', false, 'other', 302)",
                "one_approval_of_a_card",
            ),
            (
                "UPDATE approvals SET title = ''",
                "approvals_title_check",
            ),
            (
                "UPDATE approvals SET title = repeat('a', 121)",
                "approvals_title_check",
            ),
            (
                "UPDATE approvals SET note = repeat('a', 2001)",
                "approvals_note_check",
            ),
            (
                "UPDATE approvals SET is_withdrawn = true",
                "a_withdrawn_one_does_not_wait",
            ),
            (
                "INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
                    VALUES (2147483648, 1, 1, 2)",
                "approval_people_pkey",
            ),
            (
                "INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
                    VALUES (2147483648, 1, 2, 1)",
                "approval_people_workspace_id_approval_id_place_key",
            ),
            (
                "INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
                    VALUES (2147483648, 1, 2, 0)",
                "approval_people_place_check",
            ),
            (
                "INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
                    VALUES (2147483648, 9, 2, 2)",
                "approval_people_workspace_id_approval_id_fkey",
            ),
            (
                "INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
                    VALUES (2147483648, 1, 99, 2)",
                "approval_people_workspace_id_member_id_fkey",
            ),
            (
                "UPDATE approval_people SET is_yes = true",
                "an_answer_is_whole",
            ),
            (
                "UPDATE approval_people SET is_yes = true, reason = ''",
                "an_answer_is_whole",
            ),
            (
                "UPDATE approval_people SET is_yes = false, reason = '', answered_at = now()",
                "a_no_has_a_reason",
            ),
            (
                "UPDATE approval_people SET is_yes = true, reason = repeat('a', 1001),
                    answered_at = now()",
                "approval_people_reason_check",
            ),
            (
                "UPDATE messages SET asks_approval = false WHERE id = 302",
                "a_message_says_something",
            ),
            (
                "UPDATE messages SET deleted_at = now(), emptied_at = now() WHERE id = 302",
                "an_empty_one_holds_nothing",
            ),
            (
                "UPDATE messages SET body = NULL, line = '{}' WHERE id = 302",
                "a_line_asks_nothing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, approval_id, from_id, at,
                    raised, shown_at)
                    VALUES (2147483648, 1, 'approval', 1, 2, now(), 1, now())",
                "one_item_for_one_thing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, from_id, at, raised, shown_at)
                    VALUES (2147483648, 1, 'approval', 2, now(), 1, now())",
                "an_item_is_about_one_thing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, approval_id, task_id, from_id,
                    at, raised, shown_at)
                    VALUES (2147483648, 1, 'answered', 1, 101, 2, now(), 1, now())",
                "an_item_is_about_one_thing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, approval_id, task_id, from_id,
                    at, raised, shown_at)
                    VALUES (2147483648, 1, 'assigned', 1, 101, 2, now(), 1, now())",
                "an_item_is_about_one_thing",
            ),
            (
                "INSERT INTO inbox_items (workspace_id, member_id, reason, approval_id, from_id, at,
                    raised, shown_at)
                    VALUES (2147483648, 1, 'answered', 9, 2, now(), 1, now())",
                "inbox_items_workspace_id_approval_id_fkey",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind, after_id,
                    happened_at)
                    VALUES (2147483648, 1, 0, 'approval', 1, 'workspace', 1, now())",
                "only_personal_ones_name_a_member",
            ),
        ],
    )
    .await;
    // What it names goes, and it stays. It goes with all that hangs on it.
    pool.execute("DELETE FROM messages; DELETE FROM tasks")
        .await
        .unwrap();
    let named = "SELECT num_nonnulls(task_id, card_id)::bigint FROM approvals";
    assert_eq!(number(&pool, named).await, 0);
    pool.execute("DELETE FROM approvals").await.unwrap();
    let left = "SELECT (SELECT count(*) FROM approval_people)
        + (SELECT count(*) FROM inbox_items)";
    assert_eq!(number(&pool, left).await, 0);
}

/// A text never needs more on the wire than it is counted.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_text_is_counted_at_least_as_large_as_it_is_sent(pool: PgPool) {
    let texts = [
        "",
        "Halo",
        "\"kutip\" \\ \n\t\u{1}\u{1f}\u{7f}",
        "é🙂漢\u{2028}",
    ];
    for text in texts {
        let query = sqlx::query_scalar::<_, i32>("SELECT wire_bytes($1)").bind(text);
        let counted = query.fetch_one(&pool).await.unwrap();
        let sent = serde_json::to_string(text).unwrap().len();
        assert!(usize::try_from(counted).unwrap() >= sent, "{text:?}");
    }
}

#[sqlx::test(migrations = false)]
async fn a_company_of_step_four_goes_on(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 5).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    dev_seed(&pool).await.unwrap();
    let old = "
        INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            owner_id, rank, created_by, created_at, deleted_at, due_on)
        SELECT p.workspace_id, 100 + n, p.id, n, 'Lama ' || n, E'baris\\n\"dua\"', s.id, m.id,
            n * 1000, m.id, now(), CASE WHEN n = 3 THEN now() END, current_date - n
        FROM projects p
            JOIN members m ON m.workspace_id = p.workspace_id AND m.name = 'Rani'
            JOIN stages s ON s.workspace_id = p.workspace_id AND s.project_id = p.id AND s.place = 0,
            generate_series(1, 4) AS n
        WHERE p.name = 'Gudang';
        INSERT INTO task_steps (workspace_id, id, task_id, text, rank, deleted_at)
        SELECT workspace_id, id, id, 'Langkah', 1, CASE WHEN id = 102 THEN now() END FROM tasks;
        INSERT INTO task_helpers (workspace_id, task_id, member_id)
        SELECT t.workspace_id, t.id, m.id FROM tasks t JOIN members m
            ON m.workspace_id = t.workspace_id AND m.name = 'Dewi';
        INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
        SELECT workspace_id, 101, 104, 'related' FROM tasks WHERE id = 101;
        INSERT INTO templates (workspace_id, id, project_id, name, plans)
        SELECT workspace_id, 1, id, 'Bulanan', '[{\"title\": \"Gaji\"}]' FROM projects
        WHERE name = 'Gudang';
        INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind, after_id,
            member_id, happened_at)
        SELECT workspace_id, 1, 0, 'read_mark', 5, 'conversation', 5, id, now() FROM members
        WHERE name = 'Dewi';
    ";
    pool.execute(old).await.unwrap();
    let epoch = "SELECT encode(epoch, 'hex') FROM server_state";
    let was = words(&pool, epoch).await;
    MIGRATOR.run(&pool).await.unwrap();
    // Every copy loads again.
    assert_ne!(words(&pool, epoch).await, was);
    assert_eq!(words(&pool, COUNTED).await, words(&pool, REAL).await);
    assert_ne!(words(&pool, COUNTED).await, [""]);
    // Every workspace tells about dates at once, of the last two days only.
    let mornings = "SELECT count(*) FROM jobs j JOIN workspaces w ON w.id = j.about
        WHERE j.kind = 'dates' AND j.due_at <= now() AND j.due_at > now() - interval '1 day'
            AND w.dates_told_on = last_morning(now(), w.utc_offset_minutes) - 1";
    assert_eq!(number(&pool, mornings).await, 2);
    assert_eq!(number(&pool, "SELECT count(*) FROM events").await, 1);
    // New companies fit next to the old ones.
    dev_seed(&pool).await.unwrap();
    assert_eq!(number(&pool, "SELECT count(*) FROM jobs").await, 4);
}
