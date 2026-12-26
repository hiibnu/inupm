use inupm_protocol::{
    Dates, MemberId, NewTask, Priority, RecordKey, StageId, TaskField, TaskId, limits,
};
use time::{Duration, OffsetDateTime};

use super::{TaskRow, Workplace, columns, order, priority_name};
use crate::workspaces::{Change, Step, Stop};

/// How long something deleted can come back.
const RESTORE_DAYS: Duration = Duration::days(30);

pub async fn create(change: &mut Change<'_>, new: &NewTask) -> Step {
    let priority = priority_name(new.priority).ok_or(Stop::UNSUPPORTED)?;
    let title = clean_title(&new.title)?;
    let description = clean_description(&new.description)?;
    let (start_on, due_on, due_minute) = columns(possible(new.dates)?)?;
    if new.after == Some(new.id) {
        return Err(Stop::INVALID);
    }
    let project = Workplace::find(change, new.project).await?;
    if !is_stage(change, &project, new.stage).await?
        || !may_own(change, &project, new.owner).await?
    {
        return Err(Stop::UNAVAILABLE);
    }
    let rank = order::rank_after(change, new.after, new.id).await?;
    // Without a task of this ID yet, it cannot stand in its place already.
    let rank = rank.ok_or(Stop::UNAVAILABLE)?;
    let insert = "
        WITH free AS (
            SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM tasks WHERE workspace_id = $1 AND id = $2)
        ), number AS (
            UPDATE projects SET last_number = last_number + 1
            WHERE workspace_id = $1 AND id = $3 AND EXISTS (SELECT 1 FROM free)
            RETURNING last_number
        )
        INSERT INTO tasks
            (workspace_id, id, project_id, number, title, description, stage_id, priority,
             owner_id, start_on, due_on, due_minute, rank, created_by, created_at)
        SELECT $1, $2, $3, last_number, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14
        FROM number
    ";
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(new.id)).bind(i64::from(new.project));
    let query = query
        .bind(title)
        .bind(description)
        .bind(i64::from(new.stage));
    let query = query.bind(priority).bind(i64::from(new.owner));
    let query = query
        .bind(start_on)
        .bind(due_on)
        .bind(due_minute)
        .bind(rank);
    let query = query.bind(i64::from(change.me)).bind(change.now);
    if query.execute(&mut *change.conn).await?.rows_affected() == 0 {
        return Err(Stop::UNAVAILABLE);
    }
    change.created(RecordKey::Task { id: new.id }, project.scope());
    Ok(())
}

pub async fn change(
    change: &mut Change<'_>,
    id: TaskId,
    to: &TaskField,
    only_if: Option<&TaskField>,
) -> Step {
    let to = clean(to)?;
    let only_if = only_if.map(clean).transpose()?;
    if only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    let (task, project) = TaskRow::find(change, id).await?;
    if task.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    let now = field_now(&task, &to)?;
    if to == now || only_if.is_some_and(|it| it != now) {
        return Ok(());
    }
    let workspace = i64::from(change.workspace);
    let query = match to {
        TaskField::Title { value } => {
            let update = "UPDATE tasks SET title = $3 WHERE workspace_id = $1 AND id = $2";
            sqlx::query(update)
                .bind(workspace)
                .bind(task.id)
                .bind(value)
        }
        TaskField::Description { value } => {
            let update = "UPDATE tasks SET description = $3 WHERE workspace_id = $1 AND id = $2";
            sqlx::query(update)
                .bind(workspace)
                .bind(task.id)
                .bind(value)
        }
        TaskField::Stage { value } => {
            if !is_stage(change, &project, value).await? {
                return Err(Stop::UNAVAILABLE);
            }
            let update = "UPDATE tasks SET stage_id = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(workspace).bind(task.id);
            query.bind(i64::from(value))
        }
        TaskField::Priority { value } => {
            let update = "UPDATE tasks SET priority = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(workspace).bind(task.id);
            query.bind(priority_name(value))
        }
        TaskField::Owner { value } => {
            if !may_own(change, &project, value).await? {
                return Err(Stop::UNAVAILABLE);
            }
            let update = "UPDATE tasks SET owner_id = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(workspace).bind(task.id);
            query.bind(i64::from(value))
        }
        TaskField::Dates { value } => {
            let (start_on, due_on, due_minute) = columns(value)?;
            let update = "
                UPDATE tasks SET start_on = $3, due_on = $4, due_minute = $5
                WHERE workspace_id = $1 AND id = $2
            ";
            let query = sqlx::query(update).bind(workspace).bind(task.id);
            query.bind(start_on).bind(due_on).bind(due_minute)
        }
        TaskField::Unknown => return Err(Stop::UNSUPPORTED),
    };
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Task { id }, project.scope());
    Ok(())
}

pub async fn place(change: &mut Change<'_>, id: TaskId, after: Option<TaskId>) -> Step {
    if after == Some(id) {
        return Err(Stop::INVALID);
    }
    let (task, project) = TaskRow::find(change, id).await?;
    if task.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    let Some(rank) = order::rank_after(change, after, id).await? else {
        return Ok(());
    };
    let update = "UPDATE tasks SET rank = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(task.id).bind(rank);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Task { id }, project.scope());
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: TaskId) -> Step {
    let (task, project) = TaskRow::find(change, id).await?;
    if task.deleted_at.is_none() {
        set_deleted(change, id, Some(change.now)).await?;
        change.removed(RecordKey::Task { id }, project.scope());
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
    set_deleted(change, id, None).await?;
    change.created(RecordKey::Task { id }, project.scope());
    Ok(())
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
        TaskField::Priority {
            value: Priority::Unknown,
        }
        | TaskField::Unknown => return Err(Stop::UNSUPPORTED),
        TaskField::Stage { .. } | TaskField::Priority { .. } | TaskField::Owner { .. } => {
            field.clone()
        }
    })
}

/// What the task holds in the field that `like` is about.
fn field_now(task: &TaskRow, like: &TaskField) -> Step<TaskField> {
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
            value: crate::workspaces::word(&task.priority)?,
        },
        TaskField::Owner { .. } => TaskField::Owner {
            value: task.owner_id.try_into()?,
        },
        TaskField::Dates { .. } => TaskField::Dates {
            value: task.dates()?,
        },
        TaskField::Unknown => return Err(Stop::UNSUPPORTED),
    })
}

fn clean_title(typed: &str) -> Step<String> {
    let title = limits::clean_title(typed);
    if title.is_empty() || !limits::fits(&title, limits::TASK_TITLE) {
        return Err(Stop::INVALID);
    }
    Ok(title)
}

fn clean_description(typed: &str) -> Step<&str> {
    let description = limits::clean_text(typed);
    if !limits::fits(description, limits::TASK_DESCRIPTION) {
        return Err(Stop::INVALID);
    }
    Ok(description)
}

fn possible(dates: Dates) -> Step<Dates> {
    if dates.is_possible() {
        Ok(dates)
    } else {
        Err(Stop::INVALID)
    }
}

async fn is_stage(change: &mut Change<'_>, project: &Workplace, id: StageId) -> Step<bool> {
    let stage = "
        SELECT EXISTS (
            SELECT 1 FROM stages
            WHERE workspace_id = $1 AND project_id = $2 AND id = $3 AND deleted_at IS NULL
        )
    ";
    let query = sqlx::query_scalar(stage).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(project.id)).bind(i64::from(id));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

async fn may_own(change: &mut Change<'_>, project: &Workplace, member: MemberId) -> Step<bool> {
    let member = i64::from(member);
    if project.keeper.is_some_and(|keeper| keeper != member) {
        return Ok(false);
    }
    let active = "
        SELECT EXISTS (SELECT 1 FROM members WHERE workspace_id = $1 AND id = $2 AND is_active)
    ";
    let query = sqlx::query_scalar(active).bind(i64::from(change.workspace));
    Ok(query.bind(member).fetch_one(&mut *change.conn).await?)
}

async fn set_deleted(change: &mut Change<'_>, id: TaskId, at: Option<OffsetDateTime>) -> Step {
    let update = "UPDATE tasks SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(at);
    query.execute(&mut *change.conn).await?;
    Ok(())
}
