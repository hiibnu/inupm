//! What the database refuses about chats, files, and what belongs to them, and
//! that it takes over what an older server stored.

use inupm_domain::Query;
use inupm_server::MIGRATOR;
use sqlx::{Executor, PgPool, migrate::Migrator};

/// Three people, a channel, and a message with a reply that stands in the
/// channel too.
const ONE_COMPANY: &str = "
    INSERT INTO accounts (email)
        VALUES ('rani@rakit.test'), ('dewi@rakit.test'), ('budi@rakit.test');
    INSERT INTO workspaces (name) VALUES ('Rakit');
    INSERT INTO workspace_counters (workspace_id) SELECT id FROM workspaces;
    INSERT INTO members (workspace_id, account_id, name, access) VALUES
        (2147483648, 1, 'Rani', 'owner'), (2147483648, 2, 'Dewi', 'member'),
        (2147483648, 3, 'Budi', 'member');
    INSERT INTO conversations (workspace_id, id, kind, name) VALUES
        (2147483648, 5, 'channel', 'umum'), (2147483648, 6, 'channel', 'gudang');
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body)
        VALUES (2147483648, 20, 5, 1, 1, now(), 'Halo'), (2147483648, 30, 6, 1, 1, now(), 'Rak');
";
const REPLY: &str = "
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body,
            thread_id, echo_id)
        VALUES (2147483648, 21, 5, 2, 2, now(), 'Hai', 20, 22);
";
/// A whole file for a message, one for a photo, and one that is still coming.
const FILES: &str = "
    INSERT INTO files (workspace_id, id, uploader_id, purpose, name, size, kind, format, width,
            height, finished_at) VALUES
        (2147483648, 1, 1, 'message', 'Rak.PDF', 9000000, 'document', NULL, NULL, NULL, now()),
        (2147483648, 2, 1, 'photo', 'a.png', 1000, 'picture', 'png', 256, 256, now()),
        (2147483648, 3, 1, 'message', 'b.pdf', 500, 'document', NULL, NULL, NULL, NULL),
        (2147483648, 4, 1, 'emoji', 'c.png', 500, 'picture', 'png', 64, 64, now());
";

async fn company(pool: &PgPool) -> sqlx::Result<()> {
    for sql in [ONE_COMPANY, REPLY, FILES] {
        pool.execute(sql).await?;
    }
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
async fn a_chat_keeps_its_people(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    pool.execute(
        "BEGIN;
        INSERT INTO conversations (workspace_id, id, kind, name, is_private, low_member_id,
                high_member_id)
            VALUES (2147483648, 7, 'direct', '', true, 1, 2);
        INSERT INTO conversations (workspace_id, id, kind, name, is_private)
            VALUES (2147483648, 8, 'group', '', true);
        INSERT INTO conversation_members (workspace_id, conversation_id, member_id, place)
            VALUES (2147483648, 7, 1, 1), (2147483648, 7, 2, 2), (2147483648, 8, 1, 1),
                (2147483648, 8, 2, 2), (2147483648, 8, 3, 3);
        COMMIT;",
    )
    .await?;
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO conversations (workspace_id, id, kind, name, is_private,
                    low_member_id, high_member_id)
                VALUES (2147483648, 9, 'direct', '', true, 1, 2)",
                "one_direct_for_a_pair",
            ),
            (
                "INSERT INTO conversations (workspace_id, id, kind, name, is_private,
                    low_member_id, high_member_id)
                VALUES (2147483648, 9, 'direct', '', true, 2, 1)",
                "a_direct_one_has_two",
            ),
            (
                "INSERT INTO conversations (workspace_id, id, kind, name, is_private,
                    low_member_id)
                VALUES (2147483648, 9, 'direct', '', true, 1)",
                "a_direct_one_has_two",
            ),
            // Nobody in it.
            (
                "INSERT INTO conversations (workspace_id, id, kind, name, is_private)
                VALUES (2147483648, 9, 'group', '', true)",
                "keep_company",
            ),
            (
                "INSERT INTO conversation_members (workspace_id, conversation_id, member_id, place)
                VALUES (2147483648, 7, 3, 3)",
                "keep_company",
            ),
            (
                "UPDATE conversation_members SET member_id = 3
                WHERE conversation_id = 7 AND member_id = 2",
                "keep_company",
            ),
            (
                "DELETE FROM conversation_members WHERE conversation_id = 8 AND member_id > 1",
                "keep_company",
            ),
            (
                "UPDATE conversation_members SET is_manager = true WHERE conversation_id = 8",
                "keep_company",
            ),
            (
                "UPDATE conversations SET is_private = false WHERE id = 8",
                "only_a_channel_can_be_set_up",
            ),
            (
                "UPDATE conversations SET name = 'x' WHERE id = 8",
                "only_a_channel_has_a_name",
            ),
            (
                "UPDATE conversations SET name = '' WHERE id = 5",
                "only_a_channel_has_a_name",
            ),
            (
                "UPDATE conversations SET name = 'umum' WHERE id = 6",
                "one_open_channel_with_a_name",
            ),
        ],
    )
    .await;
    // Two stay, and a private name is nobody's business.
    pool.execute("DELETE FROM conversation_members WHERE conversation_id = 8 AND member_id = 3")
        .await?;
    pool.execute("UPDATE conversations SET name = 'umum', is_private = true WHERE id = 6")
        .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_thread_is_one_deep_and_counted(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    all_refused(
        &pool,
        &[
            // A reply to a reply, to a message somewhere else, and to itself.
            (
                "INSERT INTO messages (workspace_id, id, conversation_id, position, author_id,
                    sent_at, body, thread_id)
                VALUES (2147483648, 23, 5, 3, 2, now(), 'x', 21)",
                "a_thread_begins_with_no_reply",
            ),
            (
                "INSERT INTO messages (workspace_id, id, conversation_id, position, author_id,
                    sent_at, body, thread_id)
                VALUES (2147483648, 23, 5, 3, 2, now(), 'x', 30)",
                "a_thread_begins_with_no_reply",
            ),
            (
                "UPDATE messages SET thread_id = 30 WHERE id = 20",
                "a_thread_begins_with_no_reply",
            ),
            (
                "UPDATE messages SET echo_id = 22 WHERE id = 20",
                "only_a_reply_is_echoed",
            ),
            (
                "UPDATE messages SET echo_id = 21 WHERE id = 21",
                "an_echo_has_its_own_name",
            ),
            (
                "INSERT INTO messages (workspace_id, id, conversation_id, position, author_id,
                    sent_at, body, thread_id, echo_id)
                VALUES (2147483648, 23, 5, 3, 2, now(), 'x', 20, 22)",
                "one_message_for_an_echo",
            ),
            (
                "UPDATE messages SET body = NULL, line = '{\"line\": \"joined\"}' WHERE id = 21",
                "a_line_is_only_a_line",
            ),
            (
                "UPDATE messages SET body = '' WHERE id = 20",
                "a_message_says_something",
            ),
            (
                "UPDATE messages SET emptied_at = now() WHERE id = 20",
                "an_empty_one_holds_nothing",
            ),
            (
                "UPDATE messages SET quote_author_id = 1 WHERE id = 20",
                "a_quote_is_whole",
            ),
            (
                "UPDATE messages SET reply_count = 0 WHERE id = 20",
                "replies_have_a_last_one",
            ),
        ],
    )
    .await;
    let count = "SELECT reply_count::bigint FROM messages WHERE id = 20";
    assert_eq!(number(&pool, count).await?, 1);
    pool.execute("UPDATE messages SET deleted_at = now() WHERE id = 21")
        .await?;
    assert_eq!(number(&pool, count).await?, 0);
    pool.execute("UPDATE messages SET deleted_at = NULL WHERE id = 21")
        .await?;
    let last = "SELECT last_reply_position FROM messages WHERE id = 20 AND reply_count = 1";
    assert_eq!(number(&pool, last).await?, 2);

    pool.execute(
        "INSERT INTO thread_marks (workspace_id, member_id, thread_id, conversation_id,
            is_involved, seen_position) VALUES (2147483648, 1, 20, 5, true, 0)",
    )
    .await?;
    all_refused(
        &pool,
        &[
            (
                "UPDATE thread_marks SET is_involved = false",
                "a_mark_has_a_reason",
            ),
            (
                "INSERT INTO thread_marks (workspace_id, member_id, thread_id, conversation_id,
                    is_involved, seen_position) VALUES (2147483648, 1, 21, 5, true, 0)",
                "thread_marks_workspace_id_conversation_id_thread_id_thread_fkey",
            ),
            (
                "INSERT INTO pins (workspace_id, message_id, conversation_id, pinned_by, at)
                VALUES (2147483648, 20, 6, 1, now())",
                "pins_workspace_id_conversation_id_message_id_fkey",
            ),
        ],
    )
    .await;
    // The words go for good, and the place stays for the reply.
    pool.execute(
        "UPDATE messages SET deleted_at = now(), body = '', emptied_at = now() WHERE id = 20",
    )
    .await?;
    pool.execute("DELETE FROM messages WHERE id = 21").await?;
    pool.execute("DELETE FROM messages WHERE id = 20").await?;
    assert_eq!(number(&pool, "SELECT count(*) FROM thread_marks").await?, 0);
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_file_is_whole_before_it_is_used(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    let used = "SELECT used_bytes FROM file_storage";
    assert_eq!(number(&pool, used).await?, 9_002_000);
    pool.execute(
        "INSERT INTO message_files (workspace_id, message_id, file_id, place, is_quoted)
            VALUES (2147483648, 20, 1, 0, false), (2147483648, 21, 1, 0, true);
        UPDATE members SET photo_id = 2 WHERE id = 1;
        INSERT INTO emoji (workspace_id, id, name, file_id, added_by)
            VALUES (2147483648, 1, 'rakit', 4, 1);
        INSERT INTO reactions (workspace_id, message_id, member_id, emoji, custom_id, at) VALUES
            (2147483648, 20, 1, 'custom:1', 1, now()), (2147483648, 20, 1, 'plain:🎉', NULL, now()),
            (2147483648, 20, 1, 'drawn:agree', NULL, now());
        INSERT INTO blobs (workspace_id, name, size) VALUES (2147483648, repeat('a', 32), 500);
        INSERT INTO file_parts (workspace_id, file_id, number, hash, blob)
            VALUES (2147483648, 3, 0, sha256('a'), repeat('a', 32));",
    )
    .await?;
    all_refused(
        &pool,
        &[
            // Not there yet, for something else, and in a second message.
            (
                "INSERT INTO message_files (workspace_id, message_id, file_id, place, is_quoted)
                VALUES (2147483648, 20, 3, 1, false)",
                "message_files_workspace_id_file_id_file_use_fkey",
            ),
            (
                "INSERT INTO message_files (workspace_id, message_id, file_id, place, is_quoted)
                VALUES (2147483648, 20, 2, 1, false)",
                "message_files_workspace_id_file_id_file_use_fkey",
            ),
            (
                "INSERT INTO message_files (workspace_id, message_id, file_id, place, is_quoted)
                VALUES (2147483648, 30, 1, 0, false)",
                "one_message_for_a_file",
            ),
            (
                "UPDATE message_files SET removed_at = now() WHERE is_quoted",
                "a_quote_keeps_its_files",
            ),
            (
                "UPDATE members SET photo_id = 1 WHERE id = 1",
                "a_photo_is_one",
            ),
            (
                "UPDATE members SET photo_id = 2 WHERE id = 2",
                "one_member_for_a_photo",
            ),
            (
                "UPDATE members SET status_until = now() WHERE id = 2",
                "an_end_needs_a_status",
            ),
            // In use.
            (
                "DELETE FROM files WHERE id = 1",
                "message_files_workspace_id_file_id_file_use_fkey",
            ),
            ("DELETE FROM files WHERE id = 2", "a_photo_is_one"),
            ("DELETE FROM blobs", "file_parts_blob_fkey"),
            ("UPDATE files SET size = 1 WHERE id = 3", "keep_a_size"),
            (
                "UPDATE files SET format = 'png' WHERE id = 3",
                "a_picture_has_a_size",
            ),
            (
                "UPDATE files SET width = 1025 WHERE id = 2",
                "a_photo_is_small",
            ),
            (
                "INSERT INTO files (workspace_id, id, uploader_id, purpose, name, size, kind)
                VALUES (2147483648, 9, 1, 'emoji', 'a.png', 524289, 'picture')",
                "a_photo_is_small",
            ),
            (
                "INSERT INTO reactions (workspace_id, message_id, member_id, emoji, custom_id, at)
                VALUES (2147483648, 20, 2, 'custom:2', 1, now())",
                "an_emoji_has_a_kind",
            ),
            (
                "INSERT INTO reactions (workspace_id, message_id, member_id, emoji, at)
                VALUES (2147483648, 20, 2, 'drawn:angry', now())",
                "an_emoji_has_a_kind",
            ),
        ],
    )
    .await;
    pool.execute("UPDATE emoji SET deleted_at = now()").await?;
    pool.execute(
        "INSERT INTO files (workspace_id, id, uploader_id, purpose, name, size, kind, format,
                width, height, finished_at)
            VALUES (2147483648, 5, 1, 'emoji', 'd.png', 500, 'picture', 'png', 64, 64, now());
        INSERT INTO emoji (workspace_id, id, name, file_id, added_by)
            VALUES (2147483648, 2, 'rakit', 5, 1);",
    )
    .await?;
    all_refused(
        &pool,
        &[(
            "UPDATE emoji SET deleted_at = NULL WHERE id = 1",
            "one_emoji_with_a_name",
        )],
    )
    .await;
    pool.execute("DELETE FROM files WHERE id = 3").await?;
    assert_eq!(number(&pool, used).await?, 9_002_000);
    // Its object is still in the folder, and still known.
    assert_eq!(number(&pool, "SELECT count(*) FROM blobs").await?, 1);
    Ok(())
}

/// The other half is `Query` in the domain, which folds what someone looks for.
#[sqlx::test(migrator = "MIGRATOR")]
async fn words_are_folded_like_the_application_does(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    for text in [
        "İstanbul ΟΔΟΣ ὈΔΥΣΣΕΎΣ",
        "STRASSE Straße",
        "ÀÉÎ Ǆ",
        "100%_\\ Ａ",
    ] {
        let folded: String = sqlx::query_scalar("SELECT folded($1)")
            .bind(text)
            .fetch_one(&pool)
            .await?;
        for word in Query::new(text).words() {
            assert!(folded.contains(word), "{word} in {folded}");
        }
    }
    pool.execute("UPDATE messages SET file_names = 'Isi RAK.pdf' WHERE id = 20")
        .await?;
    let found = "SELECT id FROM messages WHERE searched LIKE '%isi rak%' AND deleted_at IS NULL";
    assert_eq!(number(&pool, found).await?, 20);
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn answers_and_events_are_whole(pool: PgPool) -> sqlx::Result<()> {
    company(&pool).await?;
    all_refused(
        &pool,
        &[
            (
                "INSERT INTO commands (workspace_id, member_id, id, seq, refused_command,
                    refused_reason, answered_at, replaced)
                VALUES (2147483648, 1, substr(sha256('a'), 1, 16), 0, 0, 'taken', now(), '[]')",
                "only_an_accepted_one_replaces",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind,
                    after_id, happened_at)
                VALUES (2147483648, 1, 0, 'saved', 20, 'conversation', 5, now())",
                "only_personal_ones_name_a_member",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, member_id,
                    after_kind, after_id, happened_at)
                VALUES (2147483648, 1, 0, 'pin', 20, 1, 'conversation', 5, now())",
                "only_personal_ones_name_a_member",
            ),
        ],
    )
    .await;
    Ok(())
}

/// A database that an older server filled goes on, with everything in it.
#[sqlx::test(migrations = false)]
async fn what_an_older_server_stored_stays(pool: PgPool) -> sqlx::Result<()> {
    let older = MIGRATOR.iter().filter(|it| it.version < 3).cloned();
    Migrator::with_migrations(older.collect())
        .run(&pool)
        .await?;
    pool.execute(ONE_COMPANY).await?;
    pool.execute(
        "INSERT INTO conversation_members
                (workspace_id, conversation_id, member_id, place, is_manager)
            VALUES (2147483648, 5, 1, 1, true), (2147483648, 5, 2, 2, false);
        INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at,
                line)
            VALUES (2147483648, 23, 5, 2, 1, now(), '{\"line\": \"joined\"}');
        UPDATE messages SET deleted_at = now() WHERE id = 30;
        INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, member_id, after_kind,
                after_id, happened_at)
            VALUES (2147483648, 1, 0, 'read_mark', 5, 1, 'conversation', 5, now()),
                (2147483648, 1, 1, 'message', 20, NULL, 'conversation', 5, now());
        INSERT INTO commands (workspace_id, member_id, id, seq, refused_command, refused_reason,
                answered_at)
            VALUES (2147483648, 1, substr(sha256('a'), 1, 16), 1, 0, 'invalid', now());",
    )
    .await?;
    MIGRATOR.run(&pool).await?;

    let plain = "SELECT count(*) FROM messages WHERE NOT is_reply AND reply_count = 0";
    assert_eq!(number(&pool, plain).await?, 3);
    let found = "SELECT id FROM messages WHERE searched LIKE '%halo%'";
    assert_eq!(number(&pool, found).await?, 20);
    let lines = "SELECT id FROM messages WHERE searched IS NULL";
    assert_eq!(number(&pool, lines).await?, 23);
    let open = "SELECT count(*) FROM members WHERE availability = 'open' AND photo_id IS NULL";
    assert_eq!(number(&pool, open).await?, 3);
    // And it can be used like a new one.
    pool.execute("UPDATE messages SET deleted_at = NULL WHERE id = 30")
        .await?;
    pool.execute(
        "INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at,
            body, thread_id) VALUES (2147483648, 24, 5, 3, 2, now(), 'Hai', 20)",
    )
    .await?;
    Ok(())
}
