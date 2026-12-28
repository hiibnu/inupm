//! What the database refuses by itself, whatever the code above it does.

use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// Two workspaces with one member each, and a project with one stage in the
/// first.
const TWO_COMPANIES: &str = "
    INSERT INTO accounts DEFAULT VALUES;
    INSERT INTO accounts DEFAULT VALUES;
    INSERT INTO workspaces (name) VALUES ('One'), ('Two');
    INSERT INTO workspace_counters (workspace_id) SELECT id FROM workspaces;
    INSERT INTO members (workspace_id, account_id, name)
        VALUES (2147483648, 1, 'Rani'), (2147483649, 2, 'Dewi');
    INSERT INTO projects (workspace_id, id, name, prefix) VALUES (2147483648, 7, 'Gudang', 'PG');
    INSERT INTO stages (workspace_id, id, project_id, kind, place)
        VALUES (2147483648, 70, 7, 'not_started', 0);
";

const TASK: &str = "
    INSERT INTO tasks (workspace_id, id, project_id, number, title, stage_id, owner_id, rank,
        created_by, created_at)
    VALUES ($1, $2, 7, $3, 'Pesan rak', 70, $4, $5, 1, now())
";

async fn add_task(pool: &PgPool, values: [i64; 4]) -> sqlx::Result<()> {
    let [workspace, id, owner, rank] = values;
    let number = i32::try_from(id).expect("a small number");
    let query = sqlx::query(TASK).bind(workspace).bind(id).bind(number);
    query.bind(owner).bind(rank).execute(pool).await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_points_into_another_company(pool: PgPool) -> sqlx::Result<()> {
    sqlx::raw_sql(TWO_COMPANIES).execute(&pool).await?;
    add_task(&pool, [2_147_483_648, 1, 1, 0]).await?;

    let foreign_owner = add_task(&pool, [2_147_483_648, 2, 2, 1]).await;
    let foreign_project = add_task(&pool, [2_147_483_649, 3, 2, 2]).await;

    for refused in [foreign_owner, foreign_project] {
        let error = refused.expect_err("it belongs to another company");
        let error = error.as_database_error().expect("the database refused");
        assert!(error.is_foreign_key_violation(), "{error}");
    }
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn ranks_can_be_spread_out_in_one_statement(pool: PgPool) -> sqlx::Result<()> {
    sqlx::raw_sql(TWO_COMPANIES).execute(&pool).await?;
    for rank in 0..5 {
        add_task(&pool, [2_147_483_648, rank + 1, 1, rank]).await?;
    }
    let spread = "
        UPDATE tasks SET rank = spread.rank
        FROM (
            SELECT id, row_number() OVER (ORDER BY rank) AS rank
            FROM tasks WHERE workspace_id = $1
        ) AS spread
        WHERE workspace_id = $1 AND tasks.id = spread.id
    ";
    sqlx::query(spread)
        .bind(2_147_483_648_i64)
        .execute(&pool)
        .await?;
    let order: Vec<(i64, i64)> = sqlx::query_as("SELECT id, rank FROM tasks ORDER BY rank")
        .fetch_all(&pool)
        .await?;
    assert_eq!(order, [(1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]);
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_database_has_one_epoch(pool: PgPool) -> sqlx::Result<()> {
    let epoch: Vec<u8> = sqlx::query_scalar("SELECT epoch FROM server_state")
        .fetch_one(&pool)
        .await?;
    assert!(inupm_protocol::Epoch::try_from(epoch.as_slice()).is_ok());
    let another = sqlx::query("INSERT INTO server_state (epoch) VALUES ($1)")
        .bind(epoch)
        .execute(&pool)
        .await;
    assert!(another.is_err());
    Ok(())
}

/// Rani calls in a channel with Budi, both of the first workspace.
const A_CALL: &str = "
    INSERT INTO accounts DEFAULT VALUES;
    INSERT INTO members (workspace_id, account_id, name) VALUES (2147483648, 3, 'Budi');
    INSERT INTO conversations (workspace_id, id, kind, name, is_private)
        VALUES (2147483648, 5, 'channel', 'umum', false);
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, line)
        VALUES (2147483648, 9, 5, 1, 1, now(), '{\"line\": \"call\"}'),
            (2147483648, 10, 5, 2, 1, now(), '{\"line\": \"call\"}'),
            (2147483648, 11, 5, 3, 1, now(), '{\"line\": \"left\"}');
";

const BEGIN: &str = "
    INSERT INTO calls (workspace_id, id, conversation_id, begun_by, room, state, begun_at,
        running_at)
    VALUES (2147483648, $1, 5, 1, decode(md5($1::text), 'hex'), $2, now(),
        CASE WHEN $2 = 'running' THEN now() END)
";

const COME: &str = "
    INSERT INTO call_people (workspace_id, call_id, member_id, stay, first_at, came_at)
    VALUES (2147483648, $1, $2, $3, now(), now())
";

async fn call(pool: &PgPool, id: i64, state: &str, people: &[i64]) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    let query = sqlx::query(BEGIN).bind(id).bind(state);
    query.execute(&mut *tx).await?;
    for member in people {
        let query = sqlx::query(COME).bind(id).bind(member);
        query.bind(id * 10 + member).execute(&mut *tx).await?;
    }
    tx.commit().await
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_call_lives_as_long_as_somebody_is_in_it(pool: PgPool) -> sqlx::Result<()> {
    sqlx::raw_sql(TWO_COMPANIES).execute(&pool).await?;
    sqlx::raw_sql(A_CALL).execute(&pool).await?;
    let refused = |done: sqlx::Result<()>, by: &str| {
        let error = done.expect_err("it makes no sense");
        let error = error.as_database_error().expect("the database refused");
        assert_eq!(error.constraint(), Some(by), "{error}");
    };
    let act = async |sql: &'static str| sqlx::raw_sql(sql).execute(&pool).await.map(|_| ());

    refused(call(&pool, 9, "running", &[]).await, "keep_calls");
    call(&pool, 9, "ringing", &[1]).await?;
    let jobs = "SELECT count(*) FROM jobs WHERE kind = 'ring' AND about = 9";
    let rings = async || sqlx::query_scalar::<_, i64>(jobs).fetch_one(&pool).await;
    assert_eq!(rings().await?, 1);
    refused(call(&pool, 10, "ringing", &[3]).await, "one_live_call");

    act("UPDATE calls SET state = 'running', running_at = now()").await?;
    assert_eq!(rings().await?, 0);
    let gone = act("UPDATE call_people SET left_at = now()").await;
    refused(gone, "keep_calls");
    let over = act("UPDATE calls SET state = 'talked', ended_at = now()").await;
    refused(over, "keep_calls");
    act("
        BEGIN;
        UPDATE call_people SET left_at = now();
        UPDATE calls SET state = 'talked', ended_at = now();
        COMMIT;
    ")
    .await?;
    call(&pool, 10, "running", &[1, 3]).await?;

    act(
        "UPDATE messages SET reply_count = 1, last_reply_position = 4, last_reply_at = now()
        WHERE id = 9",
    )
    .await?;
    act("DELETE FROM messages WHERE id IN (9, 10)").await?;
    let left = "SELECT (SELECT count(*) FROM calls) + (SELECT count(*) FROM call_people)";
    let left = sqlx::query_scalar::<_, i64>(left).fetch_one(&pool).await?;
    assert_eq!(left, 0);
    Ok(())
}

/// Two meetings in the channel of `A_CALL`, and one in another.
const MEETINGS: &str = "
    INSERT INTO conversations (workspace_id, id, kind, name, is_private)
        VALUES (2147483648, 6, 'channel', 'gudang', false);
    INSERT INTO messages (workspace_id, id, conversation_id, position, author_id, sent_at, line)
        VALUES (2147483648, 20, 5, 4, 1, now(), '{\"line\": \"meeting\"}'),
            (2147483648, 21, 5, 5, 1, now(), '{\"line\": \"meeting\"}'),
            (2147483648, 22, 6, 1, 1, now(), '{\"line\": \"meeting\"}');
    INSERT INTO meetings (workspace_id, id, conversation_id, planned_by, title, note, starts_at,
        ends_at)
    SELECT 2147483648, id, conversation_id, 1, 'Rapat', '', now(), now() + interval '30 minutes'
        FROM messages WHERE id >= 20;
";

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_meeting_makes_sense_and_has_one_call(pool: PgPool) -> sqlx::Result<()> {
    for sql in [TWO_COMPANIES, A_CALL, MEETINGS] {
        sqlx::raw_sql(sql).execute(&pool).await?;
    }
    for wrong in [
        "UPDATE meetings SET title = '' WHERE id = 20",
        "UPDATE meetings SET title = repeat('a', 81) WHERE id = 20",
        "UPDATE meetings SET note = repeat('a', 2001) WHERE id = 20",
        "UPDATE meetings SET ends_at = starts_at WHERE id = 20",
        "UPDATE meetings SET ends_at = starts_at + interval '90 seconds' WHERE id = 20",
        "UPDATE meetings SET ends_at = starts_at + interval '1441 minutes' WHERE id = 20",
        "UPDATE meetings SET conversation_id = 6 WHERE id = 20",
        "UPDATE meetings SET planned_by = 2 WHERE id = 20",
        "INSERT INTO meeting_people VALUES (2147483648, 20, 2, 1)",
    ] {
        let done = sqlx::raw_sql(wrong).execute(&pool).await;
        let error = done.expect_err(wrong);
        assert!(error.as_database_error().is_some(), "{wrong}: {error}");
    }

    let of = async |id: i64, meeting: &'static str| {
        let mut tx = pool.begin().await?;
        let query = sqlx::query(BEGIN).bind(id).bind("running");
        query.execute(&mut *tx).await?;
        let query = sqlx::query(COME)
            .bind(id)
            .bind(if id == 9 { 1_i64 } else { 3 });
        query.bind(id).execute(&mut *tx).await?;
        sqlx::raw_sql(meeting).execute(&mut *tx).await?;
        tx.commit().await
    };
    let refused = |done: sqlx::Result<()>, by: &str| {
        let error = done.expect_err("it makes no sense");
        let error = error.as_database_error().expect("the database refused");
        assert_eq!(error.constraint(), Some(by), "{error}");
    };
    of(9, "UPDATE calls SET meeting_id = 20 WHERE id = 9").await?;
    let second = of(10, "UPDATE calls SET meeting_id = 20 WHERE id = 10").await;
    refused(second, "one_live_call_of_a_meeting");
    let elsewhere = of(10, "UPDATE calls SET meeting_id = 22 WHERE id = 10").await;
    assert!(elsewhere.is_err());
    let rings = "UPDATE calls SET meeting_id = 21, state = 'ringing', running_at = NULL
        WHERE id = 10";
    refused(of(10, rings).await, "a_meeting_never_rings");
    // That of the conversation itself beside it.
    call(&pool, 10, "running", &[3]).await?;
    refused(call(&pool, 11, "running", &[]).await, "one_live_call");
    Ok(())
}
