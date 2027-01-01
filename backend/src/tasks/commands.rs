//! What happens to a task itself.

use inupm_protocol::{Dates, Happened, Priority, RecordKey, StageId, TaskField, TaskId, limits};
use time::OffsetDateTime;

use super::{
    RESTORE_DAYS, TaskRow, Workplace, clean_repeat, columns, history, line, may_work, order, parts,
    priority_name, relations, repeat, repeat_name, repeating,
    stage::{forget_leaving, set_stage},
    values,
};
use crate::{
    inbox::{self, Whose},
    workspaces::{Change, Step, Stop, word},
};

pub async fn change(
    change: &mut Change<'_>,
    id: TaskId,
    to: &TaskField,
    only_if: Option<&TaskField>,
) -> Step {
    let to = clean(to)?;
    let only_if = only_if.map(clean).transpose()?;
    let is_itself = matches!(to, TaskField::Whole { value: Some(it) } if it == id);
    if is_itself || only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    let is_undo = only_if.is_some();
    let (task, project) = TaskRow::living(change, id).await?;
    let now = field_now(change, &task, &to).await?;
    // A whole that is deleted counts as none, but the record still names it.
    let is_named = match only_if {
        Some(TaskField::Whole { value: Some(it) }) => task.whole_id == Some(it.into()),
        _ => false,
    };
    if to == now || !is_named && only_if.is_some_and(|it| it != now) {
        return Ok(());
    }
    let (query, what) = match (to, now) {
        (TaskField::Title { value: to }, TaskField::Title { value: from }) => {
            let update = "UPDATE tasks SET title = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            let query = query.bind(task.id).bind(to.clone());
            (query, Happened::Title { from, to })
        }
        (TaskField::Description { value: to }, TaskField::Description { value: from }) => {
            let update = "UPDATE tasks SET description = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            let query = query.bind(task.id).bind(&to);
            query.execute(&mut *change.conn).await?;
            history::note_description(change, task.id, &from, &to).await?;
            return Ok(task.note(change)?);
        }
        (TaskField::Stage { value }, _) => {
            if !is_stage(change, &project, value).await? {
                return Err(Stop::UNAVAILABLE);
            }
            forget_leaving(change, &[task.id]).await?;
            return set_stage(change, &[task], value, None).await;
        }
        (TaskField::Priority { value: to }, TaskField::Priority { value: from }) => {
            let update = "UPDATE tasks SET priority = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            let query = query.bind(task.id).bind(priority_name(to));
            (query, Happened::Priority { from, to })
        }
        (TaskField::Owner { value: to }, TaskField::Owner { value: from }) => {
            if !may_work(change, &project, to).await? {
                return Err(Stop::UNAVAILABLE);
            }
            let update = "UPDATE tasks SET owner_id = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            let query = query.bind(task.id).bind(i64::from(to));
            (query, Happened::Owner { from, to })
        }
        (TaskField::Dates { value: to }, TaskField::Dates { value: from }) => {
            let (start_on, due_on, due_minute) = columns(to)?;
            let update = "
                UPDATE tasks SET start_on = $3, due_on = $4, due_minute = $5
                WHERE workspace_id = $1 AND id = $2
            ";
            let query = sqlx::query(update).bind(change.workspace_id());
            let query = query.bind(task.id).bind(start_on);
            let query = query.bind(due_on).bind(due_minute);
            (query, Happened::Dates { from, to })
        }
        (TaskField::Whole { value }, _) => {
            return parts::join(change, &task, &project, value).await;
        }
        (TaskField::Value { field, value: to }, TaskField::Value { value: from, .. }) => {
            values::set(change, &task, &project, field, [from, to]).await?;
            return Ok(task.note(change)?);
        }
        (TaskField::Repeat { value: to }, TaskField::Repeat { value: from }) => {
            // What is done handed that on to the next one.
            if to.is_some() && task.finished_at.is_some() {
                return Err(Stop::UNAVAILABLE);
            }
            let update = "UPDATE tasks SET repeat = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            let query = query.bind(task.id).bind(to.and_then(repeat_name));
            (query, Happened::Repeat { from, to })
        }
        _ => return Err(Stop::UNSUPPORTED),
    };
    query.execute(&mut *change.conn).await?;
    let new_owner = match what {
        Happened::Owner { to, .. } if !is_undo => Some(to),
        _ => None,
    };
    let can_be_due = matches!(what, Happened::Owner { .. } | Happened::Dates { .. });
    history::note(change, task.id, what).await?;
    task.note(change)?;
    if let Some(owner) = new_owner {
        inbox::assigned(change, id, owner).await?;
    }
    if can_be_due {
        change.has_dated(&[task.id]);
        inbox::settle(change, Whose::Tasks(&[task.id])).await?;
    }
    Ok(())
}

pub async fn place(change: &mut Change<'_>, id: TaskId, after: Option<TaskId>) -> Step {
    if after == Some(id) {
        return Err(Stop::INVALID);
    }
    let (task, _) = TaskRow::living(change, id).await?;
    let Some(rank) = order::rank_after(change, after, id).await? else {
        return Ok(());
    };
    let update = "UPDATE tasks SET rank = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(task.id).bind(rank);
    query.execute(&mut *change.conn).await?;
    Ok(task.note(change)?)
}

pub async fn delete(change: &mut Change<'_>, id: TaskId) -> Step {
    let (task, project) = TaskRow::find(change, id).await?;
    if task.deleted_at.is_none() {
        set_deleted(change, id, Some(change.now)).await?;
        change.removed(RecordKey::Task { id }, project.scope());
        repeating::note_finished(change, &[task.id]).await?;
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: TaskId) -> Step {
    let (task, project) = TaskRow::find(change, id).await?;
    let Some(deleted_at) = task.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    if let Some(whole) = parts::whole_of(change, &task).await? {
        parts::has_room(change, whole.id).await?;
    }
    set_deleted(change, id, None).await?;
    relations::settle(change, &task).await?;
    change.created(RecordKey::Task { id }, project.scope());
    repeating::settle(change, task.id).await?;
    inbox::settle(change, Whose::Tasks(&[task.id])).await?;
    Ok(repeating::note_finished(change, &[task.id]).await?)
}

/// The value that makes sense in any workspace, as it is stored.
fn clean(field: &TaskField) -> Step<TaskField> {
    Ok(match field {
        TaskField::Title { value } => TaskField::Title {
            value: clean_title(value)?,
        },
        TaskField::Description { value } => TaskField::Description {
            value: clean_description(value)?.to_owned(),
        },
        TaskField::Dates { value } => TaskField::Dates {
            value: possible(*value)?,
        },
        TaskField::Value { field, value } => TaskField::Value {
            field: *field,
            value: value.as_ref().map(values::clean).transpose()?,
        },
        TaskField::Priority {
            value: Priority::Unknown,
        }
        | TaskField::Unknown => return Err(Stop::UNSUPPORTED),
        TaskField::Repeat { value } => TaskField::Repeat {
            value: value.map(clean_repeat).transpose()?,
        },
        TaskField::Stage { .. }
        | TaskField::Priority { .. }
        | TaskField::Owner { .. }
        | TaskField::Whole { .. } => field.clone(),
    })
}

/// What the task holds in the field that `like` is about.
async fn field_now(change: &mut Change<'_>, task: &TaskRow, like: &TaskField) -> Step<TaskField> {
    Ok(match like {
        TaskField::Title { .. } => TaskField::Title {
            value: task.title.clone(),
        },
        TaskField::Description { .. } => TaskField::Description {
            value: task.description.clone(),
        },
        TaskField::Stage { .. } => TaskField::Stage {
            value: task.stage_id.try_into()?,
        },
        TaskField::Priority { .. } => TaskField::Priority {
            value: word(&task.priority)?,
        },
        TaskField::Owner { .. } => TaskField::Owner {
            value: task.owner_id.try_into()?,
        },
        TaskField::Dates { .. } => TaskField::Dates {
            value: task.dates()?,
        },
        TaskField::Whole { .. } => {
            let whole = parts::whole_of(change, task).await?;
            TaskField::Whole {
                value: whole.map(|it| it.task()).transpose()?,
            }
        }
        TaskField::Value { field, .. } => TaskField::Value {
            field: *field,
            value: values::value_now(change, task.id, *field).await?,
        },
        TaskField::Repeat { .. } => TaskField::Repeat {
            value: task.repeat.as_deref().map(repeat).transpose()?,
        },
        TaskField::Unknown => return Err(Stop::UNSUPPORTED),
    })
}

pub fn clean_title(typed: &str) -> Step<String> {
    line(typed, limits::TASK_TITLE)
}

pub fn clean_description(typed: &str) -> Step<&str> {
    let description = limits::clean_text(typed);
    if !limits::fits(description, limits::TASK_DESCRIPTION) {
        return Err(Stop::INVALID);
    }
    Ok(description)
}

pub fn possible(dates: Dates) -> Step<Dates> {
    if dates.is_possible() {
        Ok(dates)
    } else {
        Err(Stop::INVALID)
    }
}

pub async fn is_stage(change: &mut Change<'_>, project: &Workplace, id: StageId) -> Step<bool> {
    let stage = "
        SELECT EXISTS (
            SELECT 1 FROM stages
            WHERE workspace_id = $1 AND project_id = $2 AND id = $3 AND deleted_at IS NULL
        )
    ";
    let query = sqlx::query_scalar(stage).bind(change.workspace_id());
    let query = query.bind(i64::from(project.id)).bind(i64::from(id));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

pub async fn set_deleted(change: &mut Change<'_>, id: TaskId, at: Option<OffsetDateTime>) -> Step {
    let update = "UPDATE tasks SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(at);
    query.execute(&mut *change.conn).await?;
    change.has_dated(&[id.into()]);
    Ok(())
}
