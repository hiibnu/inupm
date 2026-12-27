//! What the database refuses about projects, tasks, and what hangs on them, and
//! that it takes over what an older server stored.

use inupm_server::MIGRATOR;
use sqlx::{Executor, PgPool, migrate::Migrator};

/// Three people, a shared project with two tasks and one more, a private one of
/// Rani, and a channel.
const ONE_COMPANY: &str = "
    INSERT INTO accounts (email)
        VALUES ('rani@rakit.test'), ('dewi@rakit.test'), ('budi@rakit.test');
    INSERT INTO workspaces (name) VALUES ('Rakit');
    INSERT INTO workspace_counters (workspace_id) SELECT id FROM workspaces;
    INSERT INTO members (workspace_id, account_id, name, access) VALUES
        (2147483648, 1, 'Rani', 'owner'), (2147483648, 2, 'Dewi', 'member'),
        (2147483648, 3, 'Budi', 'member');
    INSERT INTO projects (workspace_id, id, name, prefix, keeper_id) VALUES
        (2147483648, 1, 'Gudang', 'GD', NULL), (2147483648, 2, 'Pribadi', 'PR', 1),
        (2147483648, 3, 'Toko', 'TK', NULL);
    INSERT INTO stages (workspace_id, id, project_id, kind, place)
        SELECT 2147483648, p.id * 10 + number, p.id, kind, number
        FROM projects p, (VALUES (0, 'not_started'), (1, 'in_progress'), (2, 'in_review'),
            (3, 'blocked'), (4, 'done')) AS standard (number, kind);
    INSERT INTO conversations (workspace_id, id, kind, name) VALUES
        (2147483648, 5, 'channel', 'umum');
    INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            priority, owner_id, rank, created_by, created_at) VALUES
        (2147483648, 101, 1, 1, 'Rak', '', 10, 'normal', 1, 1, 1, now()),
        (2147483648, 102, 1, 2, 'Cat', '', 14, 'normal', 2, 2, 1, now()),
        (2147483648, 103, 1, 3, 'Lampu', '', 10, 'normal', 2, 3, 1, now()),
        (2147483648, 104, 3, 1, 'Kasir', '', 30, 'normal', 2, 4, 1, now()),
        (2147483648, 105, 2, 1, 'Gaji', '', 20, 'normal', 1, 5, 1, now());
";

/// A field of each of two kinds, a tag for everyone, and one of Rani alone.
const SET_UP: &str = "
    INSERT INTO fields (workspace_id, id, project_id, name, kind, is_shown, rank) VALUES
        (2147483648, 31, 1, 'Lokasi', 'text', true, 1),
        (2147483648, 32, 1, 'Wilayah', 'choice', true, 2),
        (2147483648, 33, 1, 'Cabang', 'choice', true, 3);
    INSERT INTO field_options (workspace_id, id, field_id, name, color, place) VALUES
        (2147483648, 41, 32, 'Timur', 1, 1), (2147483648, 42, 33, 'Kota', 1, 1);
    INSERT INTO tags (workspace_id, id, keeper_id, name, color) VALUES
        (2147483648, 21, NULL, 'rak', 1), (2147483648, 22, NULL, 'cat', 2),
        (2147483648, 23, 1, 'rahasia', 3);
    INSERT INTO files (workspace_id, id, uploader_id, purpose, name, size, kind, finished_at)
    VALUES
        (2147483648, 61, 1, 'task', 'a.pdf', 9000000, 'document', now()),
        (2147483648, 62, 1, 'message', 'b.pdf', 500, 'document', now()),
        (2147483648, 63, 1, 'task', 'c.pdf', 500, 'document', NULL),
        (2147483648, 64, 1, 'task', 'd.pdf', 500, 'document', now());
    INSERT INTO comments (workspace_id, id, task_id, position, author_id, sent_at, body) VALUES
        (2147483648, 71, 101, 1, 1, now(), 'Halo'), (2147483648, 72, 102, 1, 2, now(), 'Hai');
";

async fn company(pool: &PgPool) -> sqlx::Result<()> {
    pool.execute(ONE_COMPANY).await?;
    pool.execute(SET_UP).await?;
    Ok(())
}

/// Every statement is stopped by the rule next to it.
async fn all_refused(pool: &PgPool, statements: &[(&'static str, &str)]) {
    for (sql, rule) in statements {
        let error = pool.execute(*sql).await.expect_err(sql);
        let error = error.as_database_error().expect("the database refused");
        assert_eq!(error.constraint().unwrap_or_default(), *rule, "{sql}");
    }
}

async fn number(pool: &PgPool, sql: &'static str) -> sqlx::Result<i64> {
    sqlx::query_scalar(sql).fetch_one(pool).await
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn projects_stay_in_order(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO projects (workspace_id, id, name, prefix)
                VALUES (2147483648, 9, 'Baru', 'GD')",
                "one_project_with_a_prefix",
            ),
            (
                "INSERT INTO projects (workspace_id, id, name, prefix)
                VALUES (2147483648, 9, 'gudang', 'GG')",
                "one_project_with_a_name",
            ),
            (
                "INSERT INTO projects (workspace_id, id, name, prefix)
                VALUES (2147483648, 9, 'Baru', 'PR')",
                "prefixes_stay_apart",
            ),
            (
                "INSERT INTO projects (workspace_id, id, name, prefix, keeper_id)
                VALUES (2147483648, 9, 'Pribadi', 'XX', 2)",
                "prefixes_stay_apart",
            ),
            (
                "INSERT INTO projects (workspace_id, id, name, prefix, keeper_id)
                VALUES (2147483648, 9, 'Pribadi', 'PR', 1)",
                "one_private_project_for_a_person",
            ),
            (
                "UPDATE projects SET is_archived = true WHERE id = 2",
                "a_private_project_stays_open",
            ),
            (
                "UPDATE projects SET prefix = 'XX' WHERE id = 1",
                "keep_what_a_project_is",
            ),
            (
                "UPDATE projects SET keeper_id = 2 WHERE id = 1",
                "keep_what_a_project_is",
            ),
            (
                "UPDATE projects SET is_archived = true WHERE id IN (1, 3)",
                "keep_one_project_open",
            ),
        ],
    )
    .await;
    pool.execute("UPDATE projects SET is_archived = true WHERE id = 1")
        .await?;
    // A name that nobody else sees is no reason to refuse one.
    pool.execute(
        "INSERT INTO projects (workspace_id, id, name, prefix) VALUES
        (2147483648, 9, 'Pribadi', 'PI')",
    )
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn stages_fields_and_tags_make_sense(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    let another = "INSERT INTO stages (workspace_id, id, project_id, kind, name, place)
        VALUES (2147483648, 15, 1, 'done', 'Beres', 5)";
    pool.execute(another).await?;
    pool.execute("UPDATE tags SET merged_into = 22 WHERE id = 21")
        .await?;
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO stages (workspace_id, id, project_id, kind, name, place)
                VALUES (2147483648, 16, 1, 'blocked', 'BERES', 6)",
                "one_stage_with_a_name",
            ),
            (
                "UPDATE stages SET deleted_at = now() WHERE id = 34",
                "keep_stages",
            ),
            (
                "UPDATE stages SET deleted_at = now() WHERE id = 10",
                "a_task_has_a_living_stage",
            ),
            (
                "UPDATE stages SET replaced_by = 10 WHERE id = 11",
                "only_a_deleted_stage_is_replaced",
            ),
            (
                "INSERT INTO fields (workspace_id, id, project_id, name, kind, is_shown, rank)
                VALUES (2147483648, 34, 1, 'lokasi', 'date', true, 4)",
                "one_field_with_a_name",
            ),
            (
                "INSERT INTO field_options (workspace_id, id, field_id, name, color, place)
                VALUES (2147483648, 43, 31, 'Barat', 1, 1)",
                "only_a_choice_has_options",
            ),
            (
                "INSERT INTO field_options (workspace_id, id, field_id, name, color, place)
                VALUES (2147483648, 43, 32, 'TIMUR', 1, 2)",
                "one_option_with_a_name",
            ),
            (
                "INSERT INTO tags (workspace_id, id, name, color) VALUES (2147483648, 24, 'CAT', 1)",
                "one_tag_with_a_name",
            ),
            (
                "UPDATE tags SET merged_into = 21 WHERE id = 22",
                "tags_end_somewhere",
            ),
            (
                "UPDATE tags SET merged_into = 23 WHERE id = 22",
                "a_shared_tag_means_a_shared_one",
            ),
            (
                "UPDATE tags SET keeper_id = 1 WHERE id = 22",
                "a_shared_tag_stays_shared",
            ),
            (
                "UPDATE tags SET deleted_at = now() WHERE id = 21",
                "a_tag_ends_in_one_way",
            ),
        ],
    )
    .await;
    // Someone else's private name takes nothing away, and one that is merged is
    // free again.
    pool.execute(
        "INSERT INTO tags (workspace_id, id, keeper_id, name, color) VALUES
            (2147483648, 24, NULL, 'rahasia', 1), (2147483648, 25, 2, 'rahasia', 1),
            (2147483648, 26, NULL, 'Rak', 1);
        UPDATE stages SET deleted_at = now(), replaced_by = 10 WHERE id = 11;",
    )
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_holds_only_what_fits(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    pool.execute("UPDATE tasks SET whole_id = 101 WHERE id = 102")
        .await?;
    all_refused(
        &pool,
        &[
            // A part has no parts, and both are in one project.
            (
                "UPDATE tasks SET whole_id = 102 WHERE id = 103",
                "a_whole_is_no_part",
            ),
            (
                "UPDATE tasks SET whole_id = 103 WHERE id = 101",
                "a_whole_is_no_part",
            ),
            (
                "UPDATE tasks SET whole_id = 101 WHERE id = 104",
                "a_whole_is_no_part",
            ),
            (
                "UPDATE tasks SET whole_id = 103 WHERE id = 103",
                "a_whole_is_no_part",
            ),
            (
                "UPDATE tasks SET repeat = 'month:32' WHERE id = 101",
                "a_repeat_has_a_day",
            ),
            (
                "UPDATE tasks SET repeat = 'weekdays:128' WHERE id = 101",
                "a_repeat_has_a_day",
            ),
            (
                "INSERT INTO task_values (workspace_id, task_id, field_id, kind, amount)
                VALUES (2147483648, 101, 31, 'number', 5)",
                "a_value_has_the_kind_of_its_field",
            ),
            (
                "INSERT INTO task_values (workspace_id, task_id, field_id, kind, amount)
                VALUES (2147483648, 101, 31, 'text', 5)",
                "a_value_fits_its_kind",
            ),
            (
                "INSERT INTO task_values (workspace_id, task_id, field_id, kind, option_id)
                VALUES (2147483648, 101, 32, 'choice', 42)",
                "an_option_is_one_of_the_field",
            ),
            (
                "INSERT INTO task_steps (workspace_id, id, task_id, text, rank)
                VALUES (2147483648, 51, 101, '', 1)",
                "a_step_says_something",
            ),
        ],
    )
    .await;
    pool.execute(
        "UPDATE tasks SET repeat = 'month:31' WHERE id = 101;
        UPDATE tasks SET repeat = 'weekdays:127' WHERE id = 102;
        INSERT INTO task_values (workspace_id, task_id, field_id, kind, option_id)
            VALUES (2147483648, 101, 32, 'choice', 41);",
    )
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_key_means_one_task_for_good(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    // Together with its part, in one statement.
    pool.execute(
        "UPDATE tasks SET whole_id = 101 WHERE id = 102;
        UPDATE tasks SET project_id = 3, number = id - 99, stage_id = 30 WHERE id IN (101, 102);",
    )
    .await?;
    let keys = "SELECT count(*) FROM task_keys WHERE task_id IN (101, 102)";
    assert_eq!(number(&pool, keys).await?, 4);
    all_refused(
        &pool,
        &[
            // 1 is what the first one was called there.
            (
                "INSERT INTO tasks (workspace_id, id, project_id, number, title, description,
                    stage_id, priority, owner_id, rank, created_by, created_at)
                VALUES (2147483648, 106, 1, 1, 'Baru', '', 10, 'normal', 1, 6, 1, now())",
                "a_key_means_one_task",
            ),
            (
                "UPDATE tasks SET project_id = 1, number = 7, stage_id = 10, whole_id = NULL
                WHERE id = 102",
                "one_number_for_a_task",
            ),
        ],
    )
    .await;
    pool.execute(
        "UPDATE tasks SET project_id = 1, number = 2, stage_id = 10, whole_id = NULL WHERE id = 102",
    )
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_waits_for_itself(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    pool.execute(
        "INSERT INTO task_relations (workspace_id, low_id, high_id, kind) VALUES
            (2147483648, 101, 102, 'low_blocks'), (2147483648, 102, 103, 'low_blocks')",
    )
    .await?;
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
                VALUES (2147483648, 101, 103, 'high_blocks')",
                "nothing_waits_for_itself",
            ),
            (
                "INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
                VALUES (2147483648, 102, 101, 'related')",
                "the_lower_one_is_first",
            ),
            (
                "INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
                VALUES (2147483648, 101, 102, 'related')",
                "one_relation_for_a_pair",
            ),
        ],
    )
    .await;
    // A deleted one holds nothing up, until it wants to come back.
    pool.execute(
        "UPDATE tasks SET deleted_at = now() WHERE id = 102;
        INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
            VALUES (2147483648, 101, 103, 'high_blocks');",
    )
    .await?;
    let back = "UPDATE tasks SET deleted_at = NULL WHERE id = 102";
    all_refused(&pool, &[(back, "nothing_waits_for_itself")]).await;
    pool.execute(
        "BEGIN;
        UPDATE tasks SET deleted_at = NULL WHERE id = 102;
        DELETE FROM task_relations WHERE low_id = 102;
        COMMIT;",
    )
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn private_tasks_are_named_nowhere_else(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    pool.execute(
        "INSERT INTO task_tags (workspace_id, task_id, tag_id, rank)
            VALUES (2147483648, 105, 23, 1), (2147483648, 105, 21, 2);
        INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
            VALUES (2147483648, 101, 104, 'related');
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at,
                body, task_id)
            VALUES (2147483648, 81, 5, 1, 1, now(), 'Rak', 103);",
    )
    .await?;
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
                VALUES (2147483648, 101, 105, 'related')",
                "a_private_task_stays_among_private",
            ),
            (
                "INSERT INTO task_tags (workspace_id, task_id, tag_id, rank)
                VALUES (2147483648, 101, 23, 1)",
                "a_private_tag_stays_private",
            ),
            (
                "UPDATE messages SET task_id = 105 WHERE id = 81",
                "a_private_task_is_never_talked_about",
            ),
            (
                "UPDATE tasks SET project_id = 2, number = 2, stage_id = 20, owner_id = 1
                WHERE id = 103",
                "a_private_task_is_never_talked_about",
            ),
            (
                "UPDATE tasks SET project_id = 2, number = 2, stage_id = 20 WHERE id = 101",
                "a_private_task_stays_among_private",
            ),
            (
                "UPDATE tasks SET project_id = 1, number = 9, stage_id = 10 WHERE id = 105",
                "a_private_tag_stays_private",
            ),
            (
                "UPDATE tasks SET owner_id = 2 WHERE id = 105",
                "a_private_task_has_one_person",
            ),
            (
                "INSERT INTO task_helpers (workspace_id, task_id, member_id)
                VALUES (2147483648, 105, 2)",
                "a_private_task_has_one_person",
            ),
            (
                "INSERT INTO task_steps (workspace_id, id, task_id, text, owner_id, rank)
                VALUES (2147483648, 51, 105, 'Hitung', 2, 1)",
                "a_private_task_has_one_person",
            ),
        ],
    )
    .await;
    // The tag comes along once everyone may know it.
    pool.execute(
        "BEGIN;
        UPDATE tasks SET project_id = 1, number = 9, stage_id = 10 WHERE id = 105;
        UPDATE tags SET keeper_id = NULL WHERE id = 23;
        COMMIT;",
    )
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn comments_and_files_belong_somewhere(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    pool.execute(
        "INSERT INTO task_files (workspace_id, task_id, file_id, place, added_by, added_at)
            VALUES (2147483648, 101, 61, 0, 1, now());
        INSERT INTO task_files (workspace_id, task_id, file_id, place, added_by, added_at, is_copy)
            VALUES (2147483648, 102, 61, 0, 1, now(), true);",
    )
    .await?;
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO comments (workspace_id, id, task_id, position, author_id, sent_at,
                    body, answers_id)
                VALUES (2147483648, 73, 101, 2, 1, now(), 'Ya', 72)",
                "an_answer_stays_on_its_task",
            ),
            (
                "INSERT INTO comments (workspace_id, id, task_id, position, author_id, sent_at, body)
                VALUES (2147483648, 73, 101, 2, 1, now(), '')",
                "a_comment_says_something",
            ),
            (
                "INSERT INTO comment_reactions (workspace_id, comment_id, member_id, emoji, at)
                VALUES (2147483648, 71, 1, 'drawn:angry', now())",
                "an_emoji_has_a_kind",
            ),
            (
                "INSERT INTO task_files (workspace_id, task_id, file_id, place, added_by, added_at)
                VALUES (2147483648, 103, 61, 0, 1, now())",
                "one_task_for_a_file",
            ),
            (
                "INSERT INTO task_files (workspace_id, task_id, file_id, place, added_by, added_at)
                VALUES (2147483648, 101, 62, 1, 1, now())",
                "task_files_workspace_id_file_id_file_use_fkey",
            ),
            (
                "INSERT INTO task_files (workspace_id, task_id, file_id, place, added_by, added_at)
                VALUES (2147483648, 101, 63, 1, 1, now())",
                "task_files_workspace_id_file_id_file_use_fkey",
            ),
            (
                "INSERT INTO task_files (workspace_id, task_id, comment_id, file_id, place,
                    added_by, added_at)
                VALUES (2147483648, 103, 71, 64, 0, 1, now())",
                "a_file_goes_with_its_comment",
            ),
            (
                "DELETE FROM files WHERE id = 61",
                "task_files_workspace_id_file_id_file_use_fkey",
            ),
            (
                "INSERT INTO messages (workspace_id, id, conversation_id, position, author_id,
                    sent_at, body, task_id, shares_task)
                VALUES (2147483648, 81, 5, 1, 1, now(), '', 101, true)",
                "a_shared_task_has_a_name",
            ),
            (
                "INSERT INTO templates (workspace_id, id, project_id, name, plans)
                VALUES (2147483648, 91, 1, 'Cabang', '[]')",
                "a_template_makes_something",
            ),
            (
                "INSERT INTO task_changes (workspace_id, task_id, number, changed_by, changed_at,
                    what)
                VALUES (2147483648, 101, 2, 1, now(), '{}')",
                "a_change_says_what",
            ),
        ],
    )
    .await;
    // The count follows by itself.
    let count = "SELECT comment_count::bigint FROM tasks WHERE id = 101";
    assert_eq!(number(&pool, count).await?, 1);
    pool.execute("UPDATE comments SET deleted_at = now() WHERE id = 71")
        .await?;
    assert_eq!(number(&pool, count).await?, 0);
    pool.execute("DELETE FROM comments WHERE id = 71").await?;
    assert_eq!(number(&pool, count).await?, 0);
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_finished_task_is_followed_once(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    let finished = "SELECT count(*) FROM tasks WHERE finished_at IS NOT NULL";
    assert_eq!(number(&pool, finished).await?, 1, "made as done");
    pool.execute(
        "UPDATE tasks SET stage_id = 14 WHERE id = 101;
        UPDATE tasks SET stage_id = 10 WHERE id = 102;
        INSERT INTO follow_ups (workspace_id, finished_id, next_id, part_ids, repeat)
            VALUES (2147483648, 101, 103, '{}', 'day');",
    )
    .await?;
    let finished = "SELECT id FROM tasks WHERE finished_at IS NOT NULL";
    assert_eq!(number(&pool, finished).await?, 101);
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO follow_ups (workspace_id, finished_id, next_id, part_ids, repeat)
                VALUES (2147483648, 101, 102, '{}', 'day')",
                "one_follow_up_for_a_task",
            ),
            (
                "INSERT INTO follow_ups (workspace_id, finished_id, next_id, part_ids, repeat)
                VALUES (2147483648, 102, 103, '{}', 'day')",
                "one_task_before_the_next",
            ),
        ],
    )
    .await;
    // Opened and finished again.
    pool.execute(
        "UPDATE follow_ups SET is_over = true;
        INSERT INTO follow_ups (workspace_id, finished_id, next_id, part_ids, repeat)
            VALUES (2147483648, 101, 102, '{}', 'day');",
    )
    .await?;
    Ok(())
}

/// Everything that hangs on a task goes with it for good, but a message only
/// loses the task, which has to come first.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_task_goes_with_everything_on_it(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    pool.execute(
        "INSERT INTO task_steps (workspace_id, id, task_id, text, rank)
            VALUES (2147483648, 51, 101, 'Ukur', 1);
        INSERT INTO task_helpers (workspace_id, task_id, member_id) VALUES (2147483648, 101, 2);
        INSERT INTO task_tags (workspace_id, task_id, tag_id, rank) VALUES (2147483648, 101, 21, 1);
        INSERT INTO task_files (workspace_id, task_id, comment_id, file_id, place, added_by,
            added_at) VALUES (2147483648, 101, 71, 61, 0, 1, now());
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at,
                body, task_id, shares_task, shared_key, shared_title)
            VALUES (2147483648, 81, 5, 1, 1, now(), '', 101, true, 'GD-1', 'Rak');",
    )
    .await?;
    let remove = "DELETE FROM tasks WHERE id = 101";
    let holds = "messages_workspace_id_task_id_fkey";
    all_refused(&pool, &[(remove, holds)]).await;
    pool.execute(
        "UPDATE messages SET task_id = NULL, shared_key = NULL, shared_title = NULL
            WHERE task_id = 101;
        DELETE FROM tasks WHERE id = 101;",
    )
    .await?;
    let left = "SELECT (SELECT count(*) FROM comments WHERE task_id = 101)
        + (SELECT count(*) FROM task_files) + (SELECT count(*) FROM task_steps)
        + (SELECT count(*) FROM task_tags) + (SELECT count(*) FROM task_keys WHERE task_id = 101)";
    assert_eq!(number(&pool, left).await?, 0);
    pool.execute("DELETE FROM files WHERE id = 61").await?;
    // Its number stays taken, because the counter only goes up.
    Ok(())
}

/// A database that the servers of steps 1 to 3 filled.
#[sqlx::test(migrations = false)]
async fn what_an_older_server_stored_stays(pool: PgPool) -> Result<(), Box<dyn std::error::Error>> {
    let older = MIGRATOR.iter().filter(|it| it.version < 4).cloned();
    let older: Vec<_> = older.collect();
    assert_eq!(older.len(), 3);
    Migrator::with_migrations(older).run(&pool).await?;
    pool.execute(ONE_COMPANY).await?;
    // Another one, whose first project took what private ones begin with.
    pool.execute(
        "UPDATE tasks SET deleted_at = now() WHERE id = 103;
        INSERT INTO workspaces (name) VALUES ('Lain');
        INSERT INTO workspace_counters (workspace_id) SELECT max(id) FROM workspaces;
        INSERT INTO members (workspace_id, account_id, name, access)
            VALUES (2147483649, 1, 'Rani', 'owner');
        INSERT INTO projects (workspace_id, id, name, prefix)
            VALUES (2147483649, 1, 'Proyek Raya', 'PR');
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
            VALUES (2147483648, 81, 5, 1, 1, now(), 'Halo');
        INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind, after_id,
                happened_at)
            VALUES (2147483648, 1, 0, 'task', 101, 'project', 1, now());
        INSERT INTO commands (workspace_id, member_id, id, seq, answered_at)
            VALUES (2147483648, 1, decode(repeat('ab', 16), 'hex'), 1, now());",
    )
    .await?;
    let epoch = "SELECT encode(epoch, 'hex') FROM server_state";
    let before: String = sqlx::query_scalar(epoch).fetch_one(&pool).await?;
    let rows = "SELECT jsonb_agg(to_jsonb(it) ORDER BY id) FROM (
        SELECT id, project_id, number, title, stage_id, owner_id, rank, created_at, deleted_at
        FROM tasks) AS it";
    let tasks: serde_json::Value = sqlx::query_scalar(rows).fetch_one(&pool).await?;

    MIGRATOR.run(&pool).await?;

    let after: String = sqlx::query_scalar(epoch).fetch_one(&pool).await?;
    assert_ne!(before, after, "every copy loads again");
    let now: serde_json::Value = sqlx::query_scalar(rows).fetch_one(&pool).await?;
    assert_eq!(tasks, now);
    for (sql, expected) in [
        ("SELECT count(*) FROM commands", 1),
        ("SELECT count(*) FROM events", 1),
        ("SELECT count(*) FROM messages", 1),
        ("SELECT count(*) FROM task_keys", 5),
        ("SELECT count(*) FROM task_changes WHERE number = 1", 5),
        ("SELECT sum(last_change)::bigint FROM tasks", 5),
        // Of the private one only its keeper may read.
        ("SELECT task_id FROM task_changes WHERE keeper_id = 1", 105),
        ("SELECT id FROM tasks WHERE finished_at IS NOT NULL", 102),
        // One for everyone, and Rani keeps hers.
        (
            "SELECT count(*) FROM projects WHERE keeper_id IS NOT NULL",
            4,
        ),
        (
            "SELECT id FROM projects WHERE workspace_id = 2147483648 AND keeper_id = 1",
            2,
        ),
        (
            "SELECT count(*) FROM stages s JOIN projects p USING (workspace_id)
            WHERE p.id = s.project_id AND p.keeper_id IS NOT NULL
                AND s.id = p.id * 10 + s.place",
            20,
        ),
        (
            "SELECT count(*) FROM projects WHERE workspace_id = 2147483649
                AND (keeper_id IS NULL AND prefix = 'PR' OR keeper_id > 0 AND prefix = 'PA')",
            2,
        ),
        // The numbers fit what the application can read.
        (
            "SELECT count(*) FROM projects WHERE id >= 1::bigint << 52",
            0,
        ),
    ] {
        assert_eq!(number(&pool, sql).await?, expected, "{sql}");
    }
    Ok(())
}
