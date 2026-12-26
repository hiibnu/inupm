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
