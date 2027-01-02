//! Removes for good what was deleted long ago. Mostly without an event: nobody
//! can restore it by then, and nothing shows a deleted emoji that a copy still
//! has. Only of tasks, comments,
//! documents, and cards something still stands in other records.

use inupm_protocol::{MemberId, WorkspaceId};
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::{Result, approvals, docs, inbox, own, sync::Events, tasks, workspaces::lock};

/// Messages in one step, so that nobody waits long for the lock.
const STEP: i64 = 500;

/// Replies, and messages that nobody replied to.
const UNANSWERED: &str = "
    SELECT d.id FROM messages d
    WHERE d.workspace_id = $1 AND d.deleted_at < now() - interval '30 days'
        AND NOT EXISTS (
            SELECT 1 FROM messages r WHERE r.workspace_id = $1 AND r.thread_id = d.id
        )
    LIMIT $2
";
/// What is left has replies, so only its place stays.
const EMPTY: &str = "
    WITH emptied AS (
        UPDATE messages SET emptied_at = now(), body = '', file_names = '',
            quote_author_id = NULL, quote_rule_id = NULL, quote_sent_at = NULL, quote_body = NULL,
            source_conversation_id = NULL, source_message_id = NULL, source_thread_id = NULL,
            task_id = NULL, shares_task = false, shared_key = NULL, shared_title = NULL,
            asks_approval = false, shares_doc = false, doc_id = NULL, shared_doc_title = NULL
        WHERE workspace_id = $1 AND id IN (
            SELECT id FROM messages
            WHERE workspace_id = $1 AND emptied_at IS NULL
                AND deleted_at < now() - interval '30 days'
            LIMIT $2
        )
        RETURNING id
    ), files AS (
        DELETE FROM message_files WHERE workspace_id = $1 AND message_id IN (SELECT id FROM emptied)
    ), reactions AS (
        DELETE FROM reactions WHERE workspace_id = $1 AND message_id IN (SELECT id FROM emptied)
    ), pins AS (
        DELETE FROM pins WHERE workspace_id = $1 AND message_id IN (SELECT id FROM emptied)
    ), saved AS (
        DELETE FROM saved_messages
        WHERE workspace_id = $1 AND message_id IN (SELECT id FROM emptied)
    )
    SELECT id FROM emptied
";
/// Emoji that no reaction shows. Their pictures go with the files.
const EMOJI: &str = "
    DELETE FROM emoji e WHERE e.workspace_id = $1 AND e.id IN (
        SELECT d.id FROM emoji d
        WHERE d.workspace_id = $1 AND d.deleted_at < now() - interval '30 days'
            AND NOT EXISTS (
                SELECT 1 FROM reactions r WHERE r.workspace_id = $1 AND r.custom_id = d.id
            )
            AND NOT EXISTS (
                SELECT 1 FROM comment_reactions r
                WHERE r.workspace_id = $1 AND r.custom_id = d.id
            )
        LIMIT $2
    )
";

const STEPS: &str = "
    DELETE FROM task_steps WHERE workspace_id = $1 AND id IN (
        SELECT id FROM task_steps
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
/// With their options and values.
const FIELDS: &str = "
    DELETE FROM fields WHERE workspace_id = $1 AND id IN (
        SELECT id FROM fields
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
const TEMPLATES: &str = "
    DELETE FROM templates WHERE workspace_id = $1 AND id IN (
        SELECT id FROM templates
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";

/// With everything that hangs on them, also items of the inbox.
const GOALS: &str = "
    DELETE FROM goals WHERE workspace_id = $1 AND id IN (
        SELECT id FROM goals
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
const CHECK_INS: &str = "
    DELETE FROM check_ins WHERE workspace_id = $1 AND id IN (
        SELECT id FROM check_ins
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";

/// Its row stays for the name, which what it did still has.
const RULES: &str = "
    WITH emptied AS (
        UPDATE rules SET plan = NULL, next_at = NULL, last_run_id = NULL
        WHERE workspace_id = $1 AND id IN (
            SELECT id FROM rules
            WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days'
                AND plan IS NOT NULL
            LIMIT $2
        )
        RETURNING id
    ), runs AS (
        DELETE FROM rule_runs WHERE workspace_id = $1 AND rule_id IN (SELECT id FROM emptied)
    ), calls AS (
        DELETE FROM rule_calls WHERE workspace_id = $1 AND rule_id IN (SELECT id FROM emptied)
    ), late AS (
        DELETE FROM known_late WHERE workspace_id = $1 AND rule_id IN (SELECT id FROM emptied)
    )
    SELECT id FROM emptied
";

/// As old as `AUDIT_DAYS` of the protocol says.
const AUDIT: &str = "
    DELETE FROM audit_entries WHERE workspace_id = $1 AND id IN (
        SELECT id FROM audit_entries
        WHERE workspace_id = $1 AND at < now() - interval '365 days' LIMIT $2
    )
";

/// People read this month and the twelve before it, which are at most 397 days.
/// The rest is there because their days are not those of UTC.
const ATTENDANCE: &str = "
    DELETE FROM attendance_marks WHERE workspace_id = $1 AND id IN (
        SELECT id FROM attendance_marks
        WHERE workspace_id = $1 AND day < (now() AT TIME ZONE 'UTC')::date - 400 LIMIT $2
    )
";

/// What GitHub sent so long ago it does not send again.
const PUSHES: &str = "
    DELETE FROM github_pushes WHERE workspace_id = $1 AND (hook_id, body_hash) IN (
        SELECT hook_id, body_hash FROM github_pushes
        WHERE workspace_id = $1 AND at < now() - interval '30 days' LIMIT $2
    )
";

const SECTIONS: &str = "
    DELETE FROM sections WHERE workspace_id = $1 AND id IN (
        SELECT id FROM sections
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
const VIEWS: &str = "
    DELETE FROM saved_views WHERE workspace_id = $1 AND id IN (
        SELECT id FROM saved_views
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
const TEAMS: &str = "
    DELETE FROM teams WHERE workspace_id = $1 AND id IN (
        SELECT id FROM teams
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
const DEALS: &str = "
    DELETE FROM deals WHERE workspace_id = $1 AND id IN (
        SELECT id FROM deals
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
/// Deals that had one go on without it.
const CONTACTS: &str = "
    DELETE FROM sales_contacts WHERE workspace_id = $1 AND id IN (
        SELECT id FROM sales_contacts
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
const UPDATES: &str = "
    DELETE FROM project_updates WHERE workspace_id = $1 AND id IN (
        SELECT id FROM project_updates
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
/// Meetings that had one go on without it.
const ROOMS: &str = "
    DELETE FROM meeting_rooms WHERE workspace_id = $1 AND id IN (
        SELECT id FROM meeting_rooms
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";
/// Their files go after this, like all that nothing uses.
const WAITING: &str = "
    DELETE FROM scheduled_messages WHERE workspace_id = $1 AND id IN (
        SELECT id FROM scheduled_messages
        WHERE workspace_id = $1 AND deleted_at < now() - interval '30 days' LIMIT $2
    )
";

/// `tell` hears of each workspace where something happened that people have to
/// hear of.
pub async fn clean(pool: &PgPool, tell: impl Fn(WorkspaceId)) -> Result<()> {
    let old = "
        SELECT workspace_id FROM messages WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM emoji WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM tasks WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM task_steps WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM comments WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM docs WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM doc_comments
            WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM goals WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM check_ins WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM rules
            WHERE deleted_at < now() - interval '30 days' AND plan IS NOT NULL
        UNION SELECT workspace_id FROM fields WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM templates WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM sections WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM saved_views WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM teams WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM deals WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM sales_contacts
            WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM project_updates
            WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM meeting_rooms
            WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM scheduled_messages
            WHERE deleted_at < now() - interval '30 days'
        UNION SELECT workspace_id FROM audit_entries WHERE at < now() - interval '365 days'
        UNION SELECT workspace_id FROM attendance_marks
            WHERE day < (now() AT TIME ZONE 'UTC')::date - 400
        UNION SELECT workspace_id FROM github_pushes WHERE at < now() - interval '30 days'
        UNION SELECT workspace_id FROM chat_choices
        UNION SELECT workspace_id FROM saved_views
        UNION SELECT workspace_id FROM drafts
        UNION SELECT workspace_id FROM inbox_items
            WHERE shown_at < now() - interval '90 days' AND later_until IS NULL
        UNION SELECT workspace_id FROM inbox_items
            GROUP BY workspace_id, member_id HAVING count(*) > 1000
    ";
    let workspaces: Vec<i64> = sqlx::query_scalar(old).fetch_all(pool).await?;
    for workspace in workspaces {
        // One that is busy for too long is no reason to leave all the others.
        if let Err(error) = clean_one(pool, workspace).await {
            tracing::error!(workspace, %error, "what was deleted stays for now");
        }
        tell(workspace.try_into()?);
    }
    Ok(())
}

async fn clean_one(pool: &PgPool, workspace: i64) -> Result<()> {
    // Once a reply is gone, the message above it may be the next one.
    while forget_messages(pool, workspace.try_into()?).await? {}
    while step(pool, workspace, EMPTY).await? {}
    while forget_tasks(pool, workspace.try_into()?).await? {}
    while forget_docs(pool, workspace.try_into()?).await? {}
    for statement in [
        STEPS, FIELDS, TEMPLATES, GOALS, CHECK_INS, RULES, EMOJI, SECTIONS, VIEWS, TEAMS, ROOMS,
        WAITING, DEALS, CONTACTS, UPDATES, AUDIT, ATTENDANCE, PUSHES,
    ] {
        while step(pool, workspace, statement).await? {}
    }
    forget_unseen(pool, workspace.try_into()?).await?;
    forget_items(pool, workspace.try_into()?).await
}

async fn forget_items(pool: &PgPool, workspace: WorkspaceId) -> Result<()> {
    let old = inbox::find_old(pool, workspace).await?;
    for old in old.chunks(usize::try_from(STEP)?) {
        let mut tx = pool.begin().await?;
        let Some(seq) = lock(&mut tx, workspace).await? else {
            return Ok(());
        };
        let mut events = Events::default();
        inbox::forget(&mut tx, workspace, old, &mut events).await?;
        let now = OffsetDateTime::now_utc();
        events.store(&mut tx, workspace, seq, now).await?;
        tx.commit().await?;
    }
    Ok(())
}

async fn forget_messages(pool: &PgPool, workspace: WorkspaceId) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let Some(seq) = lock(&mut tx, workspace).await? else {
        return Ok(false);
    };
    let query = sqlx::query_scalar::<_, i64>(UNANSWERED).bind(i64::from(workspace));
    let old = query.bind(STEP).fetch_all(&mut *tx).await?;
    if old.is_empty() {
        return Ok(false);
    }
    let mut events = Events::default();
    own::forget_of_threads(&mut tx, workspace, &old, &mut events).await?;
    let cards = approvals::Gone::Cards(&old);
    approvals::forget_of(&mut tx, workspace, cards, &mut events).await?;
    let delete = "DELETE FROM messages WHERE workspace_id = $1 AND id = ANY($2)";
    let query = sqlx::query(delete).bind(i64::from(workspace)).bind(old);
    query.execute(&mut *tx).await?;
    let now = OffsetDateTime::now_utc();
    events.store(&mut tx, workspace, seq, now).await?;
    tx.commit().await?;
    Ok(true)
}

/// What members set up about places that they do not see any more. One member
/// for each lock: nobody has much of it.
async fn forget_unseen(pool: &PgPool, workspace: WorkspaceId) -> Result<()> {
    let members = "
        SELECT member_id FROM chat_choices WHERE workspace_id = $1
        UNION SELECT member_id FROM saved_views WHERE workspace_id = $1
        UNION SELECT member_id FROM drafts WHERE workspace_id = $1
    ";
    let query = sqlx::query_scalar::<_, i64>(members).bind(i64::from(workspace));
    for member in query.fetch_all(pool).await? {
        let mut tx = pool.begin().await?;
        let Some(seq) = lock(&mut tx, workspace).await? else {
            return Ok(());
        };
        let now = OffsetDateTime::now_utc();
        let member = MemberId::try_from(member)?;
        let mut events = Events::default();
        own::forget(&mut tx, workspace, member, now, &mut events).await?;
        events.store(&mut tx, workspace, seq, now).await?;
        tx.commit().await?;
    }
    Ok(())
}

async fn forget_tasks(pool: &PgPool, workspace: WorkspaceId) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let Some(seq) = lock(&mut tx, workspace).await? else {
        return Ok(false);
    };
    let now = OffsetDateTime::now_utc();
    let is_more = tasks::forget(&mut tx, workspace, seq, now, STEP).await?;
    tx.commit().await?;
    Ok(is_more)
}

async fn forget_docs(pool: &PgPool, workspace: WorkspaceId) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let Some(seq) = lock(&mut tx, workspace).await? else {
        return Ok(false);
    };
    let now = OffsetDateTime::now_utc();
    let is_more = docs::forget(&mut tx, workspace, seq, now, STEP).await?;
    tx.commit().await?;
    Ok(is_more)
}

/// Returns whether there was anything.
async fn step(pool: &PgPool, workspace: i64, statement: &'static str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    // The same lock as for a batch, so that nobody restores or answers something
    // meanwhile.
    lock(&mut tx, workspace.try_into()?).await?;
    let query = sqlx::query(statement).bind(workspace).bind(STEP);
    let count = query.execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    Ok(count > 0)
}
