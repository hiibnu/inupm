//! What the database refuses about accounts, sessions, and invitations.

use inupm_server::MIGRATOR;
use sqlx::{Executor, PgPool};

const COMPANY: i64 = 2_147_483_648;

/// One workspace with two owners, an admin, and a channel.
const ONE_COMPANY: &str = "
    INSERT INTO accounts (email) VALUES ('rani@rakit.test'), ('dewi@rakit.test'), (NULL);
    INSERT INTO workspaces (name) VALUES ('Rakit');
    INSERT INTO workspace_counters (workspace_id) SELECT id FROM workspaces;
    INSERT INTO members (workspace_id, account_id, name, access) VALUES
        (2147483648, 1, 'Rani', 'owner'), (2147483648, 2, 'Dewi', 'owner'),
        (2147483648, 3, 'Budi', 'admin');
    INSERT INTO conversations (workspace_id, id, kind, name)
        VALUES (2147483648, 5, 'channel', 'umum');
";

/// The name of the rule that stopped a statement, or an empty text.
async fn refused_by(pool: &PgPool, sql: &'static str) -> String {
    let error = pool.execute(sql).await.expect_err(sql);
    let error = error.as_database_error().expect("the database refused");
    error.constraint().unwrap_or_default().to_owned()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_workspace_keeps_an_owner(pool: PgPool) -> sqlx::Result<()> {
    pool.execute(ONE_COMPANY).await?;
    // With another owner everyone may go, and handing over works in any order.
    pool.execute("UPDATE members SET access = 'member' WHERE id = 1")
        .await?;
    pool.execute(
        "BEGIN;
        UPDATE members SET is_active = false WHERE id = 2;
        UPDATE members SET access = 'owner' WHERE id = 1;
        COMMIT;",
    )
    .await?;
    for statement in [
        "UPDATE members SET access = 'admin' WHERE id = 1",
        "UPDATE members SET is_active = false WHERE id = 1",
        "DELETE FROM members WHERE id = 1",
    ] {
        assert_eq!(refused_by(&pool, statement).await, "keep_an_owner");
    }
    // Whoever is no owner is not held.
    pool.execute("UPDATE members SET is_active = false WHERE id = 3")
        .await?;
    pool.execute("DELETE FROM workspaces").await?;
    Ok(())
}

/// Both see the other one as an owner while they write. Whoever commits second
/// looks again after the first.
#[sqlx::test(migrator = "MIGRATOR")]
async fn two_owners_cannot_leave_at_once(pool: PgPool) -> sqlx::Result<()> {
    pool.execute(ONE_COMPANY).await?;
    let (mut first, mut second) = (pool.begin().await?, pool.begin().await?);
    let leave = "UPDATE members SET is_active = false WHERE workspace_id = $1 AND id = $2";
    for (tx, id) in [(&mut first, 1_i64), (&mut second, 2)] {
        let query = sqlx::query(leave).bind(COMPANY).bind(id);
        query.execute(&mut **tx).await?;
    }
    let ends = tokio::join!(first.commit(), second.commit());
    assert_eq!(
        [ends.0.is_ok(), ends.1.is_ok()]
            .iter()
            .filter(|it| **it)
            .count(),
        1
    );
    let owners = "SELECT count(*) FROM members WHERE access = 'owner' AND is_active";
    let owners: i64 = sqlx::query_scalar(owners).fetch_one(&pool).await?;
    assert_eq!(owners, 1);
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_account_is_one_address_and_one_google_identity(pool: PgPool) -> sqlx::Result<()> {
    pool.execute(ONE_COMPANY).await?;
    pool.execute("UPDATE accounts SET google_sub = '1' WHERE id = 1")
        .await?;
    for (statement, rule) in [
        (
            "INSERT INTO accounts (email) VALUES ('rani@rakit.test')",
            "accounts_email_key",
        ),
        (
            "UPDATE accounts SET google_sub = '1' WHERE id = 2",
            "accounts_google_sub_key",
        ),
        (
            "INSERT INTO accounts (email) VALUES ('Rani@rakit.test')",
            "email_address_check",
        ),
        (
            "INSERT INTO accounts (email) VALUES ('rani')",
            "email_address_check",
        ),
        (
            "INSERT INTO accounts (google_sub) VALUES ('2')",
            "accounts_check",
        ),
    ] {
        assert_eq!(refused_by(&pool, statement).await, rule, "{statement}");
    }
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_session_always_ends(pool: PgPool) -> sqlx::Result<()> {
    pool.execute(ONE_COMPANY).await?;
    pool.execute("INSERT INTO sessions (account_id, token_hash) VALUES (1, sha256('a'))")
        .await?;
    let days = "SELECT extract(day FROM expires_at - created_at)::int FROM sessions";
    let days: i32 = sqlx::query_scalar(days).fetch_one(&pool).await?;
    assert_eq!(days, 180);
    refused_by(&pool, "UPDATE sessions SET expires_at = NULL").await;
    refused_by(&pool, "UPDATE sessions SET expires_at = created_at").await;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_attempt_cannot_be_in_a_wrong_state(pool: PgPool) -> sqlx::Result<()> {
    pool.execute(ONE_COMPANY).await?;
    pool.execute(
        "INSERT INTO sign_in_attempts (secret_hash, email_mac, code_mac, wrong_tries)
            VALUES (sha256('a'), sha256('b'), sha256('c'), 5);
        INSERT INTO google_attempts (state_hash, port, tag, verifier_hash)
            VALUES (sha256('a'), 50000, substr(sha256('t'), 1, 16), sha256('v'));",
    )
    .await?;
    for statement in [
        // More tries than there are, and using a void one.
        "UPDATE sign_in_attempts SET wrong_tries = 6",
        "UPDATE sign_in_attempts SET used_at = now()",
        "UPDATE sign_in_attempts SET code_mac = '123456'",
        // A code without an account or before Google answered, and the end
        // before the code.
        "UPDATE google_attempts SET answered_at = now(), code_hash = sha256('c')",
        "UPDATE google_attempts SET account_id = 1, code_hash = sha256('c')",
        "UPDATE google_attempts SET answered_at = now(), finished_at = now()",
        "UPDATE google_attempts SET port = 80",
    ] {
        assert!(
            !refused_by(&pool, statement).await.is_empty(),
            "{statement}"
        );
    }
    pool.execute(
        "UPDATE google_attempts
        SET answered_at = now(), account_id = 1, code_hash = sha256('c'), finished_at = now()",
    )
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_invitation_is_whole(pool: PgPool) -> sqlx::Result<()> {
    pool.execute(ONE_COMPANY).await?;
    pool.execute(
        "INSERT INTO invitations (workspace_id, email, access, invited_by, token_hash)
        VALUES (2147483648, 'sari@lain.test', 'member', 1, sha256('a'))",
    )
    .await?;
    for (statement, rule) in [
        (
            "INSERT INTO invitations (workspace_id, email, access, invited_by, token_hash)
            VALUES (2147483648, 'sari@lain.test', 'member', 1, sha256('b'))",
            "one_waiting_invitation",
        ),
        // A guest without a channel, a member with one, and an owner.
        (
            "UPDATE invitations SET access = 'guest'",
            "invitations_check1",
        ),
        (
            "UPDATE invitations SET conversation_id = 5",
            "invitations_check1",
        ),
        (
            "UPDATE invitations SET access = 'owner'",
            "invitations_access_check",
        ),
        // Accepted by nobody, and by someone although it still waits.
        (
            "UPDATE invitations SET outcome = 'accepted', ended_at = now()",
            "invitations_check3",
        ),
        (
            "UPDATE invitations SET accepted_by = 1",
            "invitations_check3",
        ),
        (
            "UPDATE invitations SET outcome = 'declined'",
            "invitations_check2",
        ),
    ] {
        assert_eq!(refused_by(&pool, statement).await, rule, "{statement}");
    }
    // Once it ended, the address can be invited again.
    pool.execute(
        "UPDATE invitations SET outcome = 'declined', ended_at = now();
        INSERT INTO invitations
            (workspace_id, email, access, conversation_id, invited_by, token_hash)
        VALUES (2147483648, 'sari@lain.test', 'guest', 5, 1, sha256('b'))",
    )
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_workspace_is_founded_once_and_has_one_link(pool: PgPool) -> sqlx::Result<()> {
    pool.execute(ONE_COMPANY).await?;
    pool.execute(
        "INSERT INTO workspaces (name, founder_id, founding_key)
            VALUES ('Dua', 1, substr(sha256('k'), 1, 16));
        INSERT INTO invitation_links (workspace_id, nonce, token_hash, made_by)
            VALUES (2147483648, sha256('n'), sha256('t'), 1);",
    )
    .await?;
    for (statement, rule) in [
        (
            "INSERT INTO workspaces (name, founder_id, founding_key)
            VALUES ('Dua', 1, substr(sha256('k'), 1, 16))",
            "workspaces_founder_id_founding_key_key",
        ),
        (
            "INSERT INTO invitation_links (workspace_id, nonce, token_hash, made_by)
            VALUES (2147483648, sha256('m'), sha256('u'), 1)",
            "invitation_links_pkey",
        ),
        // Rani is no member of the other workspace.
        (
            "INSERT INTO invitation_links (workspace_id, nonce, token_hash, made_by)
            VALUES (2147483649, sha256('m'), sha256('u'), 1)",
            "invitation_links_workspace_id_made_by_fkey",
        ),
    ] {
        assert_eq!(refused_by(&pool, statement).await, rule, "{statement}");
    }
    Ok(())
}
