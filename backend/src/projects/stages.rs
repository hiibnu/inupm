//! The statuses of a project.

use inupm_protocol::{NewStage, StageField, StageId, StageKind, StageMark, limits};
use sqlx::FromRow;
use time::OffsetDateTime;

use super::{color, free_name, is_room, label, note_project};
use crate::{
    Result,
    tasks::{RESTORE_DAYS, TaskRow, Workplace, set_stage},
    workspaces::{Change, Step, Stop, word},
};

/// Of one project, with those that were deleted: they stay for good.
const STAGES_EVER: usize = 1_000;

#[derive(Clone, FromRow)]
pub struct StageRow {
    pub id: i64,
    pub project_id: i64,
    pub kind: String,
    pub name: Option<String>,
    color: Option<i64>,
    pub deleted_at: Option<OffsetDateTime>,
    /// What its tasks got when it was deleted.
    pub replaced_by: Option<i64>,
}

impl StageRow {
    /// As it is called now, for the history of a task.
    pub fn mark(&self) -> Result<StageMark> {
        Ok(StageMark {
            id: self.id.try_into()?,
            kind: word(&self.kind)?,
            name: self.name.clone(),
        })
    }

    /// Also a deleted one.
    async fn find(change: &mut Change<'_>, id: StageId) -> Step<(Self, Workplace)> {
        let find = "SELECT * FROM stages WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as::<_, Self>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let stage = found.ok_or(Stop::UNAVAILABLE)?;
        let project = Workplace::find(change, stage.project_id.try_into()?).await?;
        Ok((stage, project))
    }
}

/// All of these projects in their order, also deleted ones.
pub async fn stages_of(change: &mut Change<'_>, projects: &[i64]) -> Result<Vec<StageRow>> {
    let stages = "
        SELECT * FROM stages WHERE workspace_id = $1 AND project_id = ANY($2)
        ORDER BY project_id, place
    ";
    let query = sqlx::query_as(stages).bind(change.workspace_id());
    Ok(query.bind(projects).fetch_all(&mut *change.conn).await?)
}

fn kind_name(kind: StageKind) -> Option<&'static str> {
    match kind {
        StageKind::NotStarted => Some("not_started"),
        StageKind::InProgress => Some("in_progress"),
        StageKind::InReview => Some("in_review"),
        StageKind::Blocked => Some("blocked"),
        StageKind::Done => Some("done"),
        StageKind::Unknown => None,
    }
}

async fn is_taken(change: &mut Change<'_>, project: i64, name: &str, except: i64) -> Result<bool> {
    let taken = "
        SELECT EXISTS (
            SELECT 1 FROM stages
            WHERE workspace_id = $1 AND project_id = $2 AND id <> $4 AND deleted_at IS NULL
                AND folded(name) = folded($3)
        )
    ";
    let query = sqlx::query_scalar(taken).bind(change.workspace_id());
    let query = query.bind(project).bind(name).bind(except);
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Gives every status of a project its place in this order.
async fn arrange(change: &mut Change<'_>, project: i64, order: &[i64]) -> Result<()> {
    let update = "
        UPDATE stages SET place = wanted.nth - 1
        FROM unnest($3::bigint[]) WITH ORDINALITY AS wanted (id, nth)
        WHERE stages.workspace_id = $1 AND stages.project_id = $2 AND stages.id = wanted.id
            AND stages.place <> wanted.nth - 1
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    query
        .bind(project)
        .bind(order)
        .execute(&mut *change.conn)
        .await?;
    Ok(())
}

/// Where something behind `after` stands, which must be there.
fn behind(stages: &[StageRow], after: Option<StageId>) -> Step<usize> {
    let Some(after) = after.map(i64::from) else {
        return Ok(0);
    };
    let mut living = stages.iter();
    let place = living.position(|it| it.id == after && it.deleted_at.is_none());
    Ok(place.ok_or(Stop::UNAVAILABLE)? + 1)
}

pub async fn add(change: &mut Change<'_>, new: &NewStage) -> Step {
    let kind = kind_name(new.kind).ok_or(Stop::UNSUPPORTED)?;
    let name = label(&new.name)?;
    let color = new.color.map(color).transpose()?;
    if new.after == Some(new.id) {
        return Err(Stop::INVALID);
    }
    let project = Workplace::find(change, new.project).await?;
    let id = i64::from(new.id);
    let is_free = "SELECT NOT EXISTS (SELECT 1 FROM stages WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(is_free).bind(change.workspace_id());
    let is_free: bool = query.bind(id).fetch_one(&mut *change.conn).await?;
    let place = i64::from(project.id);
    let stages = stages_of(change, &[place]).await?;
    let nth = behind(&stages, new.after)?;
    if !is_free {
        return Err(Stop::UNAVAILABLE);
    }
    if is_taken(change, place, &name, id).await? {
        return Err(Stop::TAKEN);
    }
    let living = stages.iter().filter(|it| it.deleted_at.is_none()).count();
    is_room(i64::try_from(living)?, limits::STAGES)?;
    is_room(i64::try_from(stages.len())?, STAGES_EVER)?;
    let insert = "
        INSERT INTO stages (workspace_id, id, project_id, kind, name, color, place)
        SELECT $1, $2, $3, $4, $5, $6, max(place) + 1 FROM stages
        WHERE workspace_id = $1 AND project_id = $3
    ";
    let query = sqlx::query(insert).bind(change.workspace_id()).bind(id);
    let query = query.bind(place).bind(kind).bind(name).bind(color);
    query.execute(&mut *change.conn).await?;
    let mut order: Vec<_> = stages.iter().map(|it| it.id).collect();
    order.insert(nth, id);
    arrange(change, place, &order).await?;
    note_project(change, &project);
    Ok(())
}

fn clean(field: &StageField) -> Step<StageField> {
    Ok(match field {
        StageField::Name { value } => StageField::Name {
            value: value.as_deref().map(label).transpose()?,
        },
        StageField::Color { value } => {
            value.map(color).transpose()?;
            field.clone()
        }
        StageField::Unknown => return Err(Stop::UNSUPPORTED),
    })
}

pub async fn set(
    change: &mut Change<'_>,
    id: StageId,
    to: &StageField,
    only_if: Option<&StageField>,
) -> Step {
    let to = clean(to)?;
    let only_if = only_if.map(clean).transpose()?;
    if only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    let (stage, project) = StageRow::find(change, id).await?;
    if stage.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    let now = match to {
        StageField::Name { .. } => StageField::Name { value: stage.name },
        _ => StageField::Color {
            value: stage.color.map(u64::try_from).transpose()?,
        },
    };
    if to == now || only_if.is_some_and(|it| it != now) {
        return Ok(());
    }
    let query = match to {
        StageField::Name { value } => {
            if let Some(name) = &value
                && is_taken(change, stage.project_id, name, stage.id).await?
            {
                return Err(Stop::TAKEN);
            }
            let update = "UPDATE stages SET name = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            query.bind(stage.id).bind(value)
        }
        StageField::Color { value } => {
            let update = "UPDATE stages SET color = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            query.bind(stage.id).bind(value.map(color).transpose()?)
        }
        StageField::Unknown => return Err(Stop::UNSUPPORTED),
    };
    query.execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}

pub async fn place(change: &mut Change<'_>, id: StageId, after: Option<StageId>) -> Step {
    if after == Some(id) {
        return Err(Stop::INVALID);
    }
    let (stage, project) = StageRow::find(change, id).await?;
    let mut stages = stages_of(change, &[stage.project_id]).await?;
    behind(&stages, after)?;
    if stage.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    let living = |stages: &[StageRow]| -> Vec<i64> {
        let living = stages.iter().filter(|it| it.deleted_at.is_none());
        living.map(|it| it.id).collect()
    };
    let before = living(&stages);
    stages.retain(|it| it.id != stage.id);
    let nth = behind(&stages, after)?;
    let project_id = stage.project_id;
    stages.insert(nth, stage);
    if living(&stages) == before {
        return Ok(());
    }
    let order: Vec<_> = stages.iter().map(|it| it.id).collect();
    arrange(change, project_id, &order).await?;
    note_project(change, &project);
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: StageId, into: StageId) -> Step {
    if id == into {
        return Err(Stop::INVALID);
    }
    let (stage, project) = StageRow::find(change, id).await?;
    if stage.deleted_at.is_some() {
        return Ok(());
    }
    let stages = stages_of(change, &[stage.project_id]).await?;
    let living = || stages.iter().filter(|it| it.deleted_at.is_none());
    let is_needed = matches!(stage.kind.as_str(), "not_started" | "done")
        && living().filter(|it| it.kind == stage.kind).count() < 2;
    if is_needed || !living().any(|it| it.id == i64::from(into)) {
        return Err(Stop::UNAVAILABLE);
    }
    let tasks = "SELECT * FROM tasks WHERE workspace_id = $1 AND project_id = $2 AND stage_id = $3";
    let query = sqlx::query_as::<_, TaskRow>(tasks).bind(change.workspace_id());
    let query = query.bind(stage.project_id).bind(stage.id);
    let tasks = query.fetch_all(&mut *change.conn).await?;
    let remember = "
        INSERT INTO stage_leavers (workspace_id, stage_id, task_id, into_id)
        SELECT workspace_id, stage_id, id, $4 FROM tasks
        WHERE workspace_id = $1 AND project_id = $2 AND stage_id = $3
    ";
    let query = sqlx::query(remember).bind(change.workspace_id());
    let query = query.bind(stage.project_id).bind(stage.id);
    query
        .bind(i64::from(into))
        .execute(&mut *change.conn)
        .await?;
    // First, because every task has a status that is there.
    set_stage(change, &tasks, into, Some(stage.id)).await?;
    let delete = "
        UPDATE stages SET deleted_at = $3, replaced_by = $4 WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(delete)
        .bind(change.workspace_id())
        .bind(stage.id);
    let query = query.bind(change.now).bind(i64::from(into));
    query.execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: StageId) -> Step {
    let (stage, project) = StageRow::find(change, id).await?;
    let Some(deleted_at) = stage.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    let stages = stages_of(change, &[stage.project_id]).await?;
    let living = stages.iter().filter(|it| it.deleted_at.is_none());
    is_room(i64::try_from(living.clone().count())?, limits::STAGES)?;
    let others = living.filter_map(|it| it.name.clone()).collect();
    let name = match &stage.name {
        Some(name) => Some(free_name(change, name, limits::LABEL_NAME, others).await?),
        None => None,
    };
    let restore = "
        UPDATE stages SET deleted_at = NULL, replaced_by = NULL, name = $3
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(restore)
        .bind(change.workspace_id())
        .bind(stage.id);
    query.bind(name).execute(&mut *change.conn).await?;
    // Whoever moved on stays there.
    let tasks = "
        SELECT t.* FROM stage_leavers l
            JOIN tasks t ON t.workspace_id = l.workspace_id AND t.id = l.task_id
        WHERE l.workspace_id = $1 AND l.stage_id = $2 AND t.stage_id = l.into_id
    ";
    let query = sqlx::query_as::<_, TaskRow>(tasks).bind(change.workspace_id());
    let tasks = query.bind(stage.id).fetch_all(&mut *change.conn).await?;
    set_stage(change, &tasks, id, None).await?;
    let forget = "DELETE FROM stage_leavers WHERE workspace_id = $1 AND stage_id = $2";
    let query = sqlx::query(forget).bind(change.workspace_id());
    query.bind(stage.id).execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}
