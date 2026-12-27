//! Tasks that are parts of another one, one level deep.

use inupm_protocol::{Happened, TaskId, limits};

use super::{TaskRow, Workplace, history};
use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

/// The task that this one is a part of, if that one is there.
pub async fn whole_of(change: &mut Change<'_>, task: &TaskRow) -> Result<Option<TaskRow>> {
    let whole = "SELECT * FROM tasks WHERE workspace_id = $1 AND id = $2 AND deleted_at IS NULL";
    let query = sqlx::query_as(whole).bind(change.workspace_id());
    let query = query.bind(task.whole_id);
    Ok(query.fetch_optional(&mut *change.conn).await?)
}

/// In their order.
pub async fn living_parts(change: &mut Change<'_>, whole: i64) -> Result<Vec<TaskRow>> {
    let parts = "
        SELECT * FROM tasks WHERE workspace_id = $1 AND whole_id = $2 AND deleted_at IS NULL
        ORDER BY rank
    ";
    let query = sqlx::query_as(parts).bind(change.workspace_id());
    Ok(query.bind(whole).fetch_all(&mut *change.conn).await?)
}

/// Before a task becomes a part, or leaves its project.
pub async fn let_deleted_go(change: &mut Change<'_>, whole: i64) -> Result<()> {
    let update = "
        UPDATE tasks SET whole_id = NULL
        WHERE workspace_id = $1 AND whole_id = $2 AND deleted_at IS NOT NULL
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    query.bind(whole).execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn has_room(change: &mut Change<'_>, whole: i64) -> Step {
    let parts = living_parts(change, whole).await?.len();
    (parts < limits::PARTS).then_some(()).ok_or(Stop::FULL)
}

async fn set_column(change: &mut Change<'_>, task: i64, whole: Option<i64>) -> Result<()> {
    let update = "UPDATE tasks SET whole_id = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(task);
    query.bind(whole).execute(&mut *change.conn).await?;
    Ok(())
}

/// A task that can get another part now.
pub async fn open_whole(change: &mut Change<'_>, id: TaskId, project: &Workplace) -> Step<TaskRow> {
    let (whole, its) = TaskRow::living(change, id).await?;
    if its.id != project.id || whole_of(change, &whole).await?.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, whole.id).await?;
    if whole.whole_id.is_some() {
        // That one is deleted.
        set_column(change, whole.id, None).await?;
    }
    Ok(whole)
}

/// `task` is there, and `to` is not itself.
pub async fn join(
    change: &mut Change<'_>,
    task: &TaskRow,
    project: &Workplace,
    to: Option<TaskId>,
) -> Step {
    let from = whole_of(change, task).await?;
    let to = match to {
        Some(to) => {
            if !living_parts(change, task.id).await?.is_empty() {
                return Err(Stop::UNAVAILABLE);
            }
            let whole = open_whole(change, to, project).await?;
            let_deleted_go(change, task.id).await?;
            Some(whole)
        }
        None => None,
    };
    set_column(change, task.id, to.as_ref().map(|it| it.id)).await?;
    task.note(change)?;
    if from.is_none() && to.is_none() {
        return Ok(());
    }
    let what = Happened::Whole {
        was_part: from.is_some(),
        is_part: to.is_some(),
        from: from.as_ref().map(TaskRow::key).transpose()?,
        to: to.as_ref().map(TaskRow::key).transpose()?,
    };
    history::note(change, task.id, what).await?;
    let part = Some(task.key()?);
    if let Some(from) = from {
        history::note(change, from.id, Happened::PartRemoved { part }).await?;
        from.note(change)?;
    }
    if let Some(to) = to {
        history::note(change, to.id, Happened::PartAdded { part }).await?;
        to.note(change)?;
    }
    Ok(())
}
