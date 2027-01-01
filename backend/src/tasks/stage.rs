use inupm_protocol::{Happened, StageId};

use super::{TaskRow, history, repeating};
use crate::{
    Error, Result,
    inbox::{self, Whose},
    projects::{StageRow, stages_of},
    rules,
    workspaces::{Change, Step},
};

/// Gives these tasks of one project another status. The only place that does so
/// while they stay in their project, so whatever follows from it belongs here.
/// `leaving` is a status that is about to be deleted, which nothing new gets.
pub async fn set_stage(
    change: &mut Change<'_>,
    tasks: &[TaskRow],
    to: StageId,
    leaving: Option<i64>,
) -> Step {
    let Some(first) = tasks.first() else {
        return Ok(());
    };
    let stages = stages_of(change, &[first.project_id]).await?;
    let mark = |id| {
        let stage = stages.iter().find(|it| it.id == id);
        stage.map_or(Err(Error::Bug("a status of no project")), StageRow::mark)
    };
    let to_mark = mark(to.into())?;
    let ids: Vec<_> = tasks.iter().map(|it| it.id).collect();
    // A trigger takes the time away if the status is not one for finished work.
    let update = "
        UPDATE tasks SET stage_id = $3, finished_at = coalesce(finished_at, $4)
        WHERE workspace_id = $1 AND id = ANY($2)
    ";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(&ids);
    let query = query.bind(i64::from(to)).bind(change.now);
    query.execute(&mut *change.conn).await?;

    let (mut entries, mut moved) = (Vec::new(), Vec::new());
    for task in tasks.iter().filter(|it| it.deleted_at.is_none()) {
        if task.stage_id != i64::from(to) {
            moved.push(task.id);
        }
        let from = mark(task.stage_id)?;
        let to = to_mark.clone();
        entries.push((task.id, Happened::Stage { from, to }));
        task.note(change)?;
    }
    history::note_all(change, entries).await?;
    rules::hear_stage(change, first.project_id, &moved, to).await?;
    change.has_dated(&ids);
    inbox::settle(change, Whose::Tasks(&ids)).await?;
    repeating::follow(change, tasks, &stages, to_mark.kind, leaving).await
}

/// Whoever gives a task a status, or another project, chose it. So it does not
/// go back when a deleted status comes back.
pub async fn forget_leaving(change: &mut Change<'_>, tasks: &[i64]) -> Result<()> {
    let forget = "DELETE FROM stage_leavers WHERE workspace_id = $1 AND task_id = ANY($2)";
    let query = sqlx::query(forget).bind(change.workspace_id());
    query.bind(tasks).execute(&mut *change.conn).await?;
    Ok(())
}
