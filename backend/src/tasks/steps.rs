use inupm_protocol::{Due, Happened, MemberId, NewStep, StepField, StepId, TaskId, limits};
use sqlx::FromRow;
use time::{Date, OffsetDateTime};

use super::{
    List, RESTORE_DAYS, Spot, TaskRow, Workplace, due, due_columns, history, line, may_work,
    rank_in,
};
use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

#[derive(FromRow)]
struct StepRow {
    id: i64,
    task_id: i64,
    text: String,
    is_done: bool,
    owner_id: Option<i64>,
    due_on: Option<Date>,
    due_minute: Option<i16>,
    deleted_at: Option<OffsetDateTime>,
}

impl StepRow {
    /// Also a deleted one, but of a task that is there.
    async fn find(change: &mut Change<'_>, id: StepId) -> Step<(Self, TaskRow, Workplace)> {
        let find = "SELECT * FROM task_steps WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as::<_, Self>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let step = found.ok_or(Stop::UNAVAILABLE)?;
        let (task, project) = TaskRow::living(change, step.task_id.try_into()?).await?;
        Ok((step, task, project))
    }

    async fn living(change: &mut Change<'_>, id: StepId) -> Step<(Self, TaskRow, Workplace)> {
        let found = Self::find(change, id).await?;
        let is_there = found.0.deleted_at.is_none();
        is_there.then_some(found).ok_or(Stop::UNAVAILABLE)
    }

    fn owner(&self) -> Result<Option<MemberId>> {
        Ok(self.owner_id.map(TryInto::try_into).transpose()?)
    }

    fn due(&self) -> Result<Option<Due>> {
        due(self.due_on, self.due_minute)
    }
}

/// The step as it is stored, if its owner fits.
pub async fn check(change: &mut Change<'_>, project: &Workplace, new: &NewStep) -> Step {
    match new.owner {
        Some(owner) if !may_work(change, project, owner).await? => Err(Stop::UNAVAILABLE),
        _ => Ok(()),
    }
}

pub fn clean(new: &NewStep) -> Step<NewStep> {
    Ok(NewStep {
        text: line(&new.text, limits::STEP)?,
        ..new.clone()
    })
}

/// Whether nothing has any of these IDs yet.
pub async fn are_free(change: &mut Change<'_>, ids: &[i64]) -> Result<bool> {
    let free = "
        SELECT NOT EXISTS (SELECT 1 FROM task_steps WHERE workspace_id = $1 AND id = ANY($2))
    ";
    let query = sqlx::query_scalar(free).bind(change.workspace_id());
    Ok(query.bind(ids).fetch_one(&mut *change.conn).await?)
}

/// Without looking at anything.
pub async fn store(change: &mut Change<'_>, task: i64, new: &NewStep, rank: i64) -> Result<()> {
    let insert = "
        INSERT INTO task_steps
            (workspace_id, id, task_id, text, owner_id, due_on, due_minute, rank)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
    ";
    let (due_on, due_minute) = due_columns(new.due)?;
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(new.id)).bind(task).bind(&new.text);
    let query = query.bind(new.owner.map(i64::from));
    let query = query.bind(due_on).bind(due_minute).bind(rank);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

async fn has_room(change: &mut Change<'_>, task: &TaskRow) -> Step {
    let count = "
        SELECT count(*) FROM task_steps
        WHERE workspace_id = $1 AND task_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(count).bind(change.workspace_id());
    let count = query.bind(task.id).fetch_one(&mut *change.conn).await?;
    let has_room = usize::try_from(count).is_ok_and(|it| it < limits::STEPS);
    has_room.then_some(()).ok_or(Stop::FULL)
}

pub async fn add(
    change: &mut Change<'_>,
    task: TaskId,
    new: &NewStep,
    after: Option<StepId>,
) -> Step {
    let new = clean(new)?;
    if after == Some(new.id) {
        return Err(Stop::INVALID);
    }
    let (task, project) = TaskRow::living(change, task).await?;
    check(change, &project, &new).await?;
    let id = i64::from(new.id);
    if !are_free(change, &[id]).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let spot = Spot::After(after.map(i64::from));
    let rank = rank_in(change, &List::STEPS, task.id, spot, id).await?;
    let rank = rank.ok_or(Stop::UNAVAILABLE)?;
    has_room(change, &task).await?;
    store(change, task.id, &new, rank).await?;
    let (step, text) = (new.id, new.text);
    history::note(change, task.id, Happened::StepAdded { step, text }).await?;
    Ok(task.note(change)?)
}

fn clean_field(field: &StepField) -> Step<StepField> {
    Ok(match field {
        StepField::Text { value } => StepField::Text {
            value: line(value, limits::STEP)?,
        },
        StepField::Unknown => return Err(Stop::UNSUPPORTED),
        other => other.clone(),
    })
}

pub async fn set(
    change: &mut Change<'_>,
    id: StepId,
    to: &StepField,
    only_if: Option<&StepField>,
) -> Step {
    let to = clean_field(to)?;
    let only_if = only_if.map(clean_field).transpose()?;
    if only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    let (row, task, project) = StepRow::living(change, id).await?;
    let (owner, due) = (row.owner()?, row.due()?);
    let now = match to {
        StepField::Text { .. } => StepField::Text {
            value: row.text.clone(),
        },
        StepField::Done { .. } => StepField::Done {
            is_done: row.is_done,
        },
        StepField::Owner { .. } => StepField::Owner { value: owner },
        StepField::Due { .. } | StepField::Unknown => StepField::Due { value: due },
    };
    if to == now || only_if.is_some_and(|it| it != now) {
        return Ok(());
    }
    let (step, text) = (id, row.text);
    let (query, what) = match to {
        StepField::Text { value } => {
            let update = "UPDATE task_steps SET text = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            let query = query.bind(row.id).bind(value.clone());
            let (from, to) = (text, value);
            (query, Happened::StepRenamed { step, from, to })
        }
        StepField::Done { is_done } => {
            let update = "UPDATE task_steps SET is_done = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            let what = if is_done {
                Happened::StepDone { step, text }
            } else {
                Happened::StepReopened { step, text }
            };
            (query.bind(row.id).bind(is_done), what)
        }
        StepField::Owner { value } => {
            if let Some(owner) = value
                && !may_work(change, &project, owner).await?
            {
                return Err(Stop::UNAVAILABLE);
            }
            let update = "UPDATE task_steps SET owner_id = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            let what = Happened::StepOwner {
                step,
                text,
                from: owner,
                to: value,
            };
            (query.bind(row.id).bind(value.map(i64::from)), what)
        }
        StepField::Due { value } => {
            let update = "
                UPDATE task_steps SET due_on = $3, due_minute = $4
                WHERE workspace_id = $1 AND id = $2
            ";
            let (due_on, due_minute) = due_columns(value)?;
            let query = sqlx::query(update).bind(change.workspace_id());
            let what = Happened::StepDue {
                step,
                text,
                from: due,
                to: value,
            };
            (query.bind(row.id).bind(due_on).bind(due_minute), what)
        }
        StepField::Unknown => return Err(Stop::UNSUPPORTED),
    };
    query.execute(&mut *change.conn).await?;
    history::note(change, task.id, what).await?;
    Ok(task.note(change)?)
}

pub async fn place(change: &mut Change<'_>, id: StepId, after: Option<StepId>) -> Step {
    if after == Some(id) {
        return Err(Stop::INVALID);
    }
    let (step, task, _) = StepRow::living(change, id).await?;
    let spot = Spot::After(after.map(i64::from));
    let Some(rank) = rank_in(change, &List::STEPS, task.id, spot, step.id).await? else {
        return Ok(());
    };
    let update = "UPDATE task_steps SET rank = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(step.id).bind(rank);
    query.execute(&mut *change.conn).await?;
    Ok(task.note(change)?)
}

pub async fn delete(change: &mut Change<'_>, id: StepId) -> Step {
    let (row, task, _) = StepRow::find(change, id).await?;
    if row.deleted_at.is_some() {
        return Ok(());
    }
    let delete = "UPDATE task_steps SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(delete).bind(change.workspace_id()).bind(row.id);
    query.bind(change.now).execute(&mut *change.conn).await?;
    let (step, text) = (id, row.text);
    history::note(change, task.id, Happened::StepRemoved { step, text }).await?;
    Ok(task.note(change)?)
}

pub async fn restore(change: &mut Change<'_>, id: StepId) -> Step {
    let (row, task, project) = StepRow::find(change, id).await?;
    let Some(deleted_at) = row.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, &task).await?;
    // The task may have become private while it was gone.
    let restore = "
        UPDATE task_steps SET deleted_at = NULL,
            owner_id = CASE WHEN $3::bigint IS NULL OR owner_id = $3 THEN owner_id END
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(restore)
        .bind(change.workspace_id())
        .bind(row.id);
    let query = query.bind(project.keeper);
    query.execute(&mut *change.conn).await?;
    let (step, text) = (id, row.text);
    history::note(change, task.id, Happened::StepAdded { step, text }).await?;
    Ok(task.note(change)?)
}
