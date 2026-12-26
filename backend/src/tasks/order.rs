//! The one order of all tasks in a workspace.

use inupm_protocol::{Rank, RecordKey, Scope, TaskId};

use crate::{
    Error, Result,
    workspaces::{Change, Step, Stop},
};

/// The rank right after a task, or before all of them. `None` if `moving`
/// stands there already.
///
/// The neighbours may be deleted or hidden from whoever asks, who only learns a
/// number.
pub async fn rank_after(
    change: &mut Change<'_>,
    after: Option<TaskId>,
    moving: TaskId,
) -> Step<Option<i64>> {
    if let Some(after) = after {
        let project = "SELECT project_id FROM tasks WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_scalar::<_, i64>(project).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(after));
        let project = query.fetch_optional(&mut *change.conn).await?;
        let id = project.ok_or(Stop::UNAVAILABLE)?.try_into()?;
        if !change.sees(Scope::Project { id }).await? {
            return Err(Stop::UNAVAILABLE);
        }
    }
    let mut gap = Gap::after(change, after).await?;
    if gap.next.is_some_and(|(id, _)| id == i64::from(moving)) {
        return Ok(None);
    }
    if gap.middle().is_none() {
        spread(change).await?;
        gap = Gap::after(change, after).await?;
    }
    let rank = gap.middle();
    let rank = rank.ok_or(Error::Bug("no room between tasks that were spread out"))?;
    Ok(Some(rank.0))
}

struct Gap {
    before: Option<i64>,
    /// The ID and the rank of the task that follows.
    next: Option<(i64, i64)>,
}

impl Gap {
    async fn after(change: &mut Change<'_>, after: Option<TaskId>) -> Result<Self> {
        let workspace = i64::from(change.workspace);
        let before = if let Some(after) = after {
            let rank = "SELECT rank FROM tasks WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query_scalar(rank).bind(workspace);
            let query = query.bind(i64::from(after));
            Some(query.fetch_one(&mut *change.conn).await?)
        } else {
            None
        };
        let next = "
            SELECT id, rank FROM tasks
            WHERE workspace_id = $1 AND ($2::bigint IS NULL OR rank > $2)
            ORDER BY rank LIMIT 1
        ";
        let query = sqlx::query_as(next).bind(workspace).bind(before);
        let next = query.fetch_optional(&mut *change.conn).await?;
        Ok(Self { before, next })
    }

    fn middle(&self) -> Option<Rank> {
        Rank::between(self.before.map(Rank), self.next.map(|(_, rank)| Rank(rank)))
    }
}

/// Gives every task room again, in the same order.
async fn spread(change: &mut Change<'_>) -> Result<()> {
    let update = "
        UPDATE tasks SET rank = spread.nth * $2
        FROM (
            SELECT id, row_number() OVER (ORDER BY rank) AS nth
            FROM tasks WHERE workspace_id = $1
        ) AS spread
        WHERE tasks.workspace_id = $1 AND tasks.id = spread.id
        RETURNING tasks.id, tasks.project_id, tasks.deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64, bool)>(update);
    let query = query.bind(i64::from(change.workspace)).bind(Rank::GAP);
    for (id, project, is_there) in query.fetch_all(&mut *change.conn).await? {
        if is_there {
            let id = TaskId::try_from(id)?;
            let project = project.try_into()?;
            change.changed(RecordKey::Task { id }, Scope::Project { id: project });
        }
    }
    Ok(())
}
