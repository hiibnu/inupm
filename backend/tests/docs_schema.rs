//! What the database refuses about documents, and that it takes over the inbox
//! and the messages that an older server stored.

use inupm_server::{MIGRATOR, dev_seed};
use sqlx::{Executor, PgPool, migrate::Migrator};

/// Two people, a channel, a project, and a document in the channel with an
/// older version, a comment on its line, an answer, a message that shows it, and
/// the item of Rani.
const ONE_DOC: &str = "
    INSERT INTO accounts (email) VALUES ('rani@rakit.test'), ('dewi@rakit.test');
    INSERT INTO workspaces (name) VALUES ('Rakit');
    INSERT INTO workspace_counters (workspace_id) SELECT id FROM workspaces;
    INSERT INTO members (workspace_id, account_id, name, access) VALUES
        (2147483648, 1, 'Rani', 'owner'), (2147483648, 2, 'Dewi', 'member');
    INSERT INTO projects (workspace_id, id, name, prefix, keeper_id) VALUES
        (2147483648, 1, 'Gudang', 'GD', NULL);
    INSERT INTO stages (workspace_id, id, project_id, kind, place)
        VALUES (2147483648, 10, 1, 'not_started', 0);
    INSERT INTO conversations (workspace_id, id, kind, name) VALUES
        (2147483648, 5, 'channel', 'umum');
    INSERT INTO tasks (workspace_id, id, project_id, number, title, description, stage_id,
            priority, owner_id, rank, created_by, created_at) VALUES
        (2147483648, 101, 1, 1, 'Rak', '', 10, 'normal', 1, 1, 1, now());
    INSERT INTO docs (workspace_id, id, conversation_id, author_id, number, title, body,
            written_by, from_at, written_at) VALUES
        (2147483648, 1, 5, 1, 2, 'Rapat', 'satu', 1, now(), now()),
        (2147483648, 2, 5, 1, 1, 'Lain', '', 1, now(), now());
    INSERT INTO doc_versions (workspace_id, doc_id, number, title, body, written_by, from_at,
            written_at) VALUES (2147483648, 1, 1, 'Rapat', '', 1, now(), now());
    INSERT INTO doc_comments (workspace_id, id, doc_id, author_id, said_at, body, passage, part)
        VALUES (2147483648, 1, 1, 2, now(), 'Hai', 'satu', 0);
    INSERT INTO doc_answers (workspace_id, comment_id, place, author_id, said_at, body)
        VALUES (2147483648, 1, 1, 1, now(), 'Ya');
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, body,
        shares_doc, doc_id, shared_doc_title)
        VALUES (2147483648, 301, 5, 1, 2, now(), '', true, 1, 'Rapat');
    INSERT INTO inbox_items (workspace_id, member_id, reason, doc_id, doc_comment_id, from_id, at,
        raised, shown_at) VALUES (2147483648, 1, 'doc_comment', 1, 1, 2, now(), 1, now());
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
async fn a_document_makes_sense(pool: PgPool) {
    pool.execute(ONE_DOC).await.unwrap();
    all_refused(
        &pool,
        &[
            ("UPDATE docs SET id = 0 WHERE id = 2", "docs_id_check"),
            (
                "UPDATE docs SET id = 36028797018963968 WHERE id = 2",
                "docs_id_check",
            ),
            ("UPDATE docs SET id = 1 WHERE id = 2", "docs_pkey"),
            ("UPDATE docs SET number = 0", "docs_number_check"),
            (
                "UPDATE docs SET title = repeat('é', 201)",
                "docs_title_check",
            ),
            (
                "UPDATE docs SET body = repeat('é', 100001)",
                "docs_body_check",
            ),
            ("UPDATE docs SET parts_bytes = -1", "docs_parts_bytes_check"),
            ("UPDATE docs SET project_id = 1", "a_doc_has_one_home"),
            (
                "UPDATE docs SET conversation_id = NULL",
                "a_doc_has_one_home",
            ),
            (
                "UPDATE docs SET from_at = written_at + interval '1 second'",
                "a_sitting_ends_after_it_begins",
            ),
            (
                "UPDATE docs SET conversation_id = 6",
                "docs_workspace_id_conversation_id_fkey",
            ),
            (
                "UPDATE docs SET conversation_id = NULL, project_id = 9 WHERE id = 2",
                "docs_workspace_id_project_id_fkey",
            ),
            (
                "UPDATE docs SET author_id = 9",
                "docs_workspace_id_author_id_fkey",
            ),
            (
                "UPDATE docs SET written_by = 9",
                "docs_workspace_id_written_by_fkey",
            ),
            (
                "UPDATE doc_versions SET number = 0",
                "doc_versions_number_check",
            ),
            (
                "INSERT INTO doc_versions SELECT * FROM doc_versions",
                "doc_versions_pkey",
            ),
            (
                "UPDATE doc_versions SET doc_id = 9",
                "doc_versions_workspace_id_doc_id_fkey",
            ),
            (
                "UPDATE doc_versions SET written_by = 9",
                "doc_versions_workspace_id_written_by_fkey",
            ),
        ],
    )
    .await;
    let longest = "UPDATE docs SET title = repeat('é', 200), body = repeat('é', 100000)";
    pool.execute(longest).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_comment_on_one_makes_sense(pool: PgPool) {
    pool.execute(ONE_DOC).await.unwrap();
    all_refused(
        &pool,
        &[
            ("UPDATE doc_comments SET id = 0", "doc_comments_id_check"),
            (
                "UPDATE doc_comments SET id = 36028797018963968",
                "doc_comments_id_check",
            ),
            (
                "INSERT INTO doc_comments (workspace_id, id, doc_id, author_id, said_at, body)
                    VALUES (2147483648, 1, 2, 2, now(), 'Hai')",
                "doc_comments_pkey",
            ),
            (
                "UPDATE doc_comments SET body = ''",
                "doc_comments_body_check",
            ),
            (
                "UPDATE doc_comments SET body = repeat('é', 20001)",
                "doc_comments_body_check",
            ),
            (
                "UPDATE doc_comments SET passage = repeat('é', 2001)",
                "doc_comments_passage_check",
            ),
            (
                "UPDATE doc_comments SET part = -1",
                "doc_comments_part_check",
            ),
            (
                "UPDATE doc_comments SET passage = NULL",
                "only_a_line_has_a_place",
            ),
            (
                "UPDATE doc_comments SET answers_bytes = -1",
                "doc_comments_answers_bytes_check",
            ),
            (
                "INSERT INTO doc_comments (workspace_id, id, doc_id, author_id, said_at, body)
                    VALUES (2147483648, 2, 9, 2, now(), 'Hai')",
                "doc_comments_workspace_id_doc_id_fkey",
            ),
            (
                "UPDATE doc_comments SET author_id = 9",
                "doc_comments_workspace_id_author_id_fkey",
            ),
            (
                "UPDATE doc_comments SET resolved_by = 9",
                "doc_comments_workspace_id_resolved_by_fkey",
            ),
            (
                "UPDATE doc_answers SET place = 0",
                "doc_answers_place_check",
            ),
            ("UPDATE doc_answers SET body = ''", "doc_answers_body_check"),
            (
                "UPDATE doc_answers SET body = repeat('é', 20001)",
                "doc_answers_body_check",
            ),
            (
                "INSERT INTO doc_answers SELECT * FROM doc_answers",
                "doc_answers_pkey",
            ),
            (
                "UPDATE doc_answers SET comment_id = 9",
                "doc_answers_workspace_id_comment_id_fkey",
            ),
            (
                "UPDATE doc_answers SET author_id = 9",
                "doc_answers_workspace_id_author_id_fkey",
            ),
        ],
    )
    .await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn whatever_names_one_makes_sense(pool: PgPool) {
    pool.execute(ONE_DOC).await.unwrap();
    all_refused(
        &pool,
        &[
            (
                "UPDATE messages SET shares_doc = false, doc_id = NULL, shared_doc_title = NULL",
                "a_message_says_something",
            ),
            (
                "UPDATE messages SET emptied_at = now(), deleted_at = now(), body = ''",
                "an_empty_one_holds_nothing",
            ),
            (
                "UPDATE messages SET line = '{\"line\": \"created\"}'",
                "a_line_shows_no_doc",
            ),
            (
                "UPDATE messages SET shares_task = true, task_id = 101, shared_key = 'GD-1',
                    shared_title = 'Rak'",
                "one_thing_is_shared",
            ),
            (
                "UPDATE messages SET shared_doc_title = NULL",
                "a_shared_doc_has_a_name",
            ),
            (
                "UPDATE messages SET doc_id = NULL",
                "a_shared_doc_has_a_name",
            ),
            (
                "UPDATE messages SET shares_doc = false, body = 'Halo'",
                "a_shared_doc_has_a_name",
            ),
            (
                "UPDATE messages SET doc_id = 9",
                "messages_workspace_id_doc_id_fkey",
            ),
            // It goes only after the messages let go of it.
            (
                "DELETE FROM docs WHERE id = 1",
                "messages_workspace_id_doc_id_fkey",
            ),
            (
                "UPDATE inbox_items SET reason = 'comment'",
                "an_item_is_about_one_thing",
            ),
            (
                "UPDATE inbox_items SET message_id = 301",
                "an_item_is_about_one_thing",
            ),
            (
                "UPDATE inbox_items SET doc_id = NULL, doc_comment_id = NULL",
                "an_item_is_about_one_thing",
            ),
            (
                "UPDATE inbox_items SET doc_id = NULL",
                "a_doc_comment_is_on_its_doc",
            ),
            (
                "UPDATE inbox_items SET doc_id = 2",
                "inbox_items_workspace_id_doc_id_doc_comment_id_fkey",
            ),
            (
                // A mention in the same comment is the same item.
                "INSERT INTO inbox_items (workspace_id, member_id, reason, doc_id, doc_comment_id,
                    from_id, at, raised, shown_at)
                    VALUES (2147483648, 1, 'mention', 1, 1, 2, now(), 1, now())",
                "one_item_for_one_thing",
            ),
            (
                "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind, after_id,
                    happened_at)
                    VALUES (2147483648, 1, 0, 'document', 1, 'conversation', 5, now())",
                "events_kind_check",
            ),
        ],
    )
    .await;
    // Both kinds of events are known.
    let events = "INSERT INTO events (workspace_id, seq, ordinal, kind, record_id, after_kind,
            after_id, happened_at) VALUES
        (2147483648, 1, 0, 'doc', 1, 'conversation', 5, now()),
        (2147483648, 1, 1, 'doc_comment', 1, 'conversation', 5, now())";
    pool.execute(events).await.unwrap();
    // A document that went leaves the message, without its name.
    let gone = "UPDATE messages SET doc_id = NULL, shared_doc_title = NULL;
        DELETE FROM docs WHERE id = 1";
    pool.execute(gone).await.unwrap();
    let left = "SELECT (SELECT count(*) FROM doc_versions) + (SELECT count(*) FROM doc_comments)
        + (SELECT count(*) FROM doc_answers) + (SELECT count(*) FROM inbox_items)";
    assert_eq!(number(&pool, left).await, 0);
    let shown = "SELECT count(*) FROM messages WHERE shares_doc AND doc_id IS NULL";
    assert_eq!(number(&pool, shown).await, 1);
}

/// One item of every reason, one of them for something deleted, and messages of
/// every sort.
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
        shares_task, task_id, shared_key, shared_title, asks_approval)
    SELECT m.workspace_id, 400 + n, m.conversation_id, 1010 + n, m.author_id, now(), '', n = 1,
        CASE n WHEN 1 THEN 101 END, CASE n WHEN 1 THEN 'GD-1' END, CASE n WHEN 1 THEN 'Rak' END,
        n = 2
    FROM messages m, generate_series(1, 2) AS n WHERE m.id = 301;
    UPDATE messages SET deleted_at = now() WHERE id = 303;
    INSERT INTO approvals (workspace_id, id, asked_by, asked_at, kind, title, note, is_in_order,
        card_id)
    SELECT workspace_id, 1, id, now(), 'other', 'Rak', '', false, 402 FROM members
    WHERE name = 'Dewi';
    INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
    SELECT workspace_id, 1, id, 1 FROM members WHERE name = 'Rani';
    INSERT INTO inbox_items (workspace_id, member_id, reason, message_id, task_id, comment_id,
        approval_id, from_id, at, raised, shown_at, for_day, is_read)
    SELECT r.workspace_id, r.id, reason, message, task, comment, approval,
        CASE reason WHEN 'due' THEN r.id ELSE d.id END, now(), 1, now(),
        CASE reason WHEN 'due' THEN current_date END, reason = 'reply'
    FROM members r JOIN members d ON d.workspace_id = r.workspace_id AND d.name = 'Dewi',
        (VALUES ('mention', 301, NULL, NULL, NULL), ('reaction', 302, NULL, NULL, NULL),
            ('reply', 303, NULL, NULL, NULL), ('comment', NULL, 101, 71, NULL),
            ('assigned', NULL, 101, NULL, NULL), ('due', NULL, 101, NULL, NULL),
            ('approval', NULL, NULL, NULL, 1))
            AS it (reason, message, task, comment, approval)
    WHERE r.name = 'Rani';
";

#[sqlx::test(migrations = false)]
async fn a_company_without_documents_goes_on(pool: PgPool) {
    let older = MIGRATOR.iter().filter(|it| it.version < 9).cloned();
    let older = Migrator::with_migrations(older.collect());
    older.run(&pool).await.unwrap();
    dev_seed(&pool).await.unwrap();
    pool.execute(OLDER).await.unwrap();
    // By name, because the new view has two columns more.
    let items = "SELECT concat_ws('|', id, member_id, reason, message_id, task_id, comment_id,
            approval_id, conversation_id, project_id, position, is_read, is_living)
        FROM known_items ORDER BY id";
    let classes = "SELECT reason || class FROM inbox_items ORDER BY id";
    let messages =
        "SELECT concat_ws('|', id, body, task_id, shares_task, asks_approval, deleted_at)
        FROM messages ORDER BY id";
    let held = "SELECT concat_ws('|', keeper_id, used_bytes) FROM held_bytes ORDER BY 1";
    let all = [items, classes, messages, held];
    let mut was = Vec::new();
    for sql in all {
        was.push(words(&pool, sql).await);
    }
    assert_eq!(was[0].len(), 7);
    let is_gone = |it: &&String| it.ends_with("|f");
    assert_eq!(was[0].iter().filter(is_gone).count(), 1);
    MIGRATOR.run(&pool).await.unwrap();
    for (sql, was) in all.into_iter().zip(was) {
        assert_eq!(words(&pool, sql).await, was, "{sql}");
    }
    assert_eq!(
        number(&pool, "SELECT count(*) FROM messages WHERE shares_doc").await,
        0
    );
    // What was there once is still there only once, and new ones fit next to it.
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
