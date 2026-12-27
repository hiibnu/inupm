//! What tasks have to do with each other.

use inupm_protocol::{Happened, RelationIs, RelationKind, TaskId, limits};

use super::{TaskRow, details::relation_kind, history};
use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

/// The two of a pair as the table has them, the lower one first.
fn pair(one: i64, other: i64) -> (i64, i64) {
    (one.min(other), one.max(other))
}

/// What `other` is to `task`.
async fn kind_now(change: &mut Change<'_>, task: i64, other: i64) -> Result<Option<RelationKind>> {
    let (low, high) = pair(task, other);
    let kind = "
        SELECT kind FROM task_relations WHERE workspace_id = $1 AND low_id = $2 AND high_id = $3
    ";
    let query = sqlx::query_scalar::<_, String>(kind).bind(change.workspace_id());
    let query = query.bind(low).bind(high);
    let kind = query.fetch_optional(&mut *change.conn).await?;
    let kind = kind.map(|it| relation_kind(&it)).transpose()?;
    Ok(kind.map(|it| if task == low { it } else { it.opposite() }))
}

/// Whether `blocker` waits for `waiting` already, along whatever is there but
/// what these two are to each other.
async fn closes_circle(change: &mut Change<'_>, waiting: i64, blocker: i64) -> Result<bool> {
    let (low, high) = pair(waiting, blocker);
    let reach = "
        WITH RECURSIVE waits (id) AS (
            SELECT $3::bigint
            UNION
            SELECT blocker.id
            FROM waits
                CROSS JOIN LATERAL (
                    SELECT high_id AS id FROM task_relations
                    WHERE workspace_id = $1 AND low_id = waits.id AND kind = 'high_blocks'
                        AND (low_id, high_id) <> ($4, $5)
                    UNION ALL
                    SELECT low_id FROM task_relations
                    WHERE workspace_id = $1 AND high_id = waits.id AND kind = 'low_blocks'
                        AND (low_id, high_id) <> ($4, $5)
                ) AS blocker
                JOIN tasks t ON t.workspace_id = $1 AND t.id = blocker.id AND t.deleted_at IS NULL
        )
        SELECT EXISTS (SELECT 1 FROM waits WHERE id = $2)
    ";
    let query = sqlx::query_scalar(reach).bind(change.workspace_id());
    let query = query.bind(waiting).bind(blocker).bind(low).bind(high);
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Whether one of these has no room for another relation to a task that is
/// there.
async fn is_full(change: &mut Change<'_>, tasks: [i64; 2]) -> Result<bool> {
    let most = "
        SELECT max(count) FROM (
            SELECT count(*) FROM unnest($2::bigint[]) AS one (id)
                JOIN task_relations r ON r.workspace_id = $1 AND one.id IN (r.low_id, r.high_id)
                JOIN tasks t ON t.workspace_id = $1 AND t.deleted_at IS NULL
                    AND t.id = r.low_id + r.high_id - one.id
            GROUP BY one.id
        ) AS counts
    ";
    let query = sqlx::query_scalar::<_, Option<i64>>(most).bind(change.workspace_id());
    let most = query.bind(&tasks[..]).fetch_one(&mut *change.conn).await?;
    Ok(usize::try_from(most.unwrap_or(0))? >= limits::RELATIONS)
}

async fn remove(change: &mut Change<'_>, task: i64, other: i64) -> Result<()> {
    let (low, high) = pair(task, other);
    let delete = "
        DELETE FROM task_relations WHERE workspace_id = $1 AND low_id = $2 AND high_id = $3
    ";
    let query = sqlx::query(delete).bind(change.workspace_id());
    let query = query.bind(low).bind(high);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// `tasks` are the one that is changed, and the one that `kind` is about.
pub async fn relate(
    change: &mut Change<'_>,
    tasks: [TaskId; 2],
    kind: Option<RelationKind>,
    only_if: Option<RelationIs>,
) -> Step {
    let kinds = [kind, only_if.and_then(|it| it.kind)];
    if kinds.contains(&Some(RelationKind::Unknown)) {
        return Err(Stop::UNSUPPORTED);
    }
    if tasks[0] == tasks[1] {
        return Err(Stop::INVALID);
    }
    let (task, its) = TaskRow::living(change, tasks[0]).await?;
    let (other, theirs) = TaskRow::living(change, tasks[1]).await?;
    if its.keeper != theirs.keeper {
        return Err(Stop::UNAVAILABLE);
    }
    let now = kind_now(change, task.id, other.id).await?;
    if kind == now || only_if.is_some_and(|it| it.kind != now) {
        return Ok(());
    }
    let is_circle = match kind {
        Some(RelationKind::BlockedBy) => closes_circle(change, task.id, other.id).await?,
        Some(RelationKind::Blocks) => closes_circle(change, other.id, task.id).await?,
        _ => false,
    };
    if is_circle {
        return Err(Stop::UNAVAILABLE);
    }
    if let Some(kind) = kind {
        if now.is_none() && is_full(change, [task.id, other.id]).await? {
            return Err(Stop::FULL);
        }
        let (low, high) = pair(task.id, other.id);
        // Told from the lower one.
        let kind = if task.id == low {
            kind
        } else {
            kind.opposite()
        };
        let kind = match kind {
            RelationKind::BlockedBy => "high_blocks",
            RelationKind::Blocks => "low_blocks",
            RelationKind::Related | RelationKind::Unknown => "related",
        };
        let upsert = "
            INSERT INTO task_relations (workspace_id, low_id, high_id, kind)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (workspace_id, low_id, high_id) DO UPDATE SET kind = excluded.kind
        ";
        let query = sqlx::query(upsert).bind(change.workspace_id());
        let query = query.bind(low).bind(high).bind(kind);
        query.execute(&mut *change.conn).await?;
    } else {
        remove(change, task.id, other.id).await?;
    }
    let seen = |other: &TaskRow, [from, to]: [Option<RelationKind>; 2]| {
        let other = other.key()?;
        Ok::<_, crate::Error>(Happened::Relation { other, from, to })
    };
    let back = [now, kind].map(|it| it.map(RelationKind::opposite));
    let entries = vec![
        (task.id, seen(&other, [now, kind])?),
        (other.id, seen(&task, back)?),
    ];
    history::note_all(change, entries).await?;
    task.note(change)?;
    Ok(other.note(change)?)
}

/// After a task came back: what was decided while it was gone is newer, so what
/// would close a circle with it goes.
pub async fn settle(change: &mut Change<'_>, task: &TaskRow) -> Result<()> {
    let others = "
        SELECT t.* FROM task_relations r
            JOIN tasks t ON t.workspace_id = r.workspace_id AND t.id = r.low_id + r.high_id - $2
        WHERE r.workspace_id = $1 AND $2 IN (r.low_id, r.high_id) AND r.kind <> 'related'
            AND t.deleted_at IS NULL
        ORDER BY t.id
    ";
    let query = sqlx::query_as::<_, TaskRow>(others).bind(change.workspace_id());
    let others = query.bind(task.id).fetch_all(&mut *change.conn).await?;
    for other in others {
        let kind = kind_now(change, task.id, other.id).await?;
        let is_circle = if kind == Some(RelationKind::BlockedBy) {
            closes_circle(change, task.id, other.id).await?
        } else {
            closes_circle(change, other.id, task.id).await?
        };
        if is_circle {
            remove(change, task.id, other.id).await?;
            other.note(change)?;
        }
    }
    Ok(())
}
