//! Tasks that can be made again. What a template names can be gone by the time
//! someone uses it, which is up to the application.

use std::collections::{BTreeSet, HashSet};

use inupm_protocol::{
    Day, FieldValue, NewTemplate, PlannedStep, Priority, ProjectId, Record, RecordKey, TagId,
    TaskPlan, Template, TemplateId, ValueIn, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use super::{free_name, is_room, title};
use crate::{
    Result,
    tasks::{RESTORE_DAYS, Workplace, clean_repeat},
    workspaces::{Change, Step, Stop},
};

#[derive(FromRow)]
struct TemplateRow {
    id: i64,
    project_id: i64,
    name: String,
    deleted_at: Option<OffsetDateTime>,
}

impl TemplateRow {
    /// Also a deleted one.
    async fn find(change: &mut Change<'_>, id: TemplateId) -> Step<(Self, Workplace)> {
        let find = "
            SELECT id, project_id, name, deleted_at FROM templates
            WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as::<_, Self>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let template = found.ok_or(Stop::UNAVAILABLE)?;
        let project = Workplace::find(change, template.project_id.try_into()?).await?;
        Ok((template, project))
    }
}

/// The names of the living templates of a project but one.
async fn names(change: &mut Change<'_>, project: i64, except: i64) -> Result<Vec<String>> {
    let names = "
        SELECT name FROM templates
        WHERE workspace_id = $1 AND project_id = $2 AND id <> $3 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(names).bind(change.workspace_id());
    let query = query.bind(project).bind(except);
    Ok(query.fetch_all(&mut *change.conn).await?)
}

async fn is_taken(change: &mut Change<'_>, project: i64, name: &str, except: i64) -> Result<bool> {
    let taken = "
        SELECT EXISTS (
            SELECT 1 FROM templates
            WHERE workspace_id = $1 AND project_id = $2 AND id <> $3 AND deleted_at IS NULL
                AND folded(name) = folded($4)
        )
    ";
    let query = sqlx::query_scalar(taken).bind(change.workspace_id());
    let query = query.bind(project).bind(except).bind(name);
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// A text of a plan as a task would have it, counted into `all`.
fn text(typed: String, most: usize, all: &mut usize) -> Step<String> {
    if !limits::fits(&typed, most) {
        return Err(Stop::INVALID);
    }
    *all += typed.chars().count();
    Ok(typed)
}

fn line(typed: &str, most: usize, all: &mut usize) -> Step<String> {
    text(title(typed, most)?, most, all)
}

/// Days that a calendar can still count to.
fn is_day(after: u32) -> bool {
    i32::try_from(after).is_ok_and(|it| it <= Day::LAST.get())
}

fn clean_values(values: &[ValueIn], all: &mut usize) -> Step<Vec<ValueIn>> {
    let fields: BTreeSet<_> = values.iter().map(|it| i64::from(it.field)).collect();
    if fields.len() < values.len() {
        return Err(Stop::INVALID);
    }
    let values = values.iter().map(|it| {
        let value = match &it.value {
            FieldValue::Text { value } => FieldValue::Text {
                value: line(value, limits::FIELD_TEXT, all)?,
            },
            FieldValue::Unknown => return Err(Stop::UNSUPPORTED),
            other => other.clone(),
        };
        let field = it.field;
        Ok(ValueIn { field, value })
    });
    values.collect()
}

/// The plans as they are stored.
fn clean(plans: &[TaskPlan]) -> Step<Vec<TaskPlan>> {
    if plans.is_empty() || plans.len() > limits::TASKS_AT_ONCE {
        return Err(Stop::INVALID);
    }
    let mut all = 0;
    let mut cleaned = Vec::<TaskPlan>::new();
    for plan in plans {
        let is_whole = |it: u32| {
            let whole = usize::try_from(it).ok().and_then(|it| cleaned.get(it));
            whole.is_some_and(|it| it.whole.is_none())
        };
        let steps = plan.steps.iter().filter_map(|it| it.due);
        let mut days = plan.start.into_iter();
        let is_possible = plan.whole.is_none_or(is_whole)
            && plan.due.into_iter().chain(steps).all(|it| is_day(it.after))
            && days.all(|it| is_day(it) && plan.due.is_none_or(|due| it <= due.after))
            && plan.helpers.len() <= limits::HELPERS
            && plan.tags.len() <= limits::TASK_TAGS
            && plan.steps.len() <= limits::STEPS
            && plan.values.len() <= limits::FIELDS;
        if !is_possible {
            return Err(Stop::INVALID);
        }
        if plan.priority == Priority::Unknown {
            return Err(Stop::UNSUPPORTED);
        }
        let steps = plan.steps.iter().map(|it| {
            Ok(PlannedStep {
                text: line(&it.text, limits::STEP, &mut all)?,
                ..it.clone()
            })
        });
        let steps = steps.collect::<Step<Vec<_>>>()?;
        let description = limits::clean_text(&plan.description).to_owned();
        cleaned.push(TaskPlan {
            // It can be blank, as that of a task.
            title: text(
                limits::clean_title(&plan.title),
                limits::TASK_TITLE,
                &mut all,
            )?,
            description: text(description, limits::TASK_DESCRIPTION, &mut all)?,
            values: clean_values(&plan.values, &mut all)?,
            repeat: plan.repeat.map(clean_repeat).transpose()?,
            steps,
            ..plan.clone()
        });
        if all > limits::TEMPLATE_TEXTS {
            return Err(Stop::INVALID);
        }
    }
    Ok(cleaned)
}

/// Leaves out the tags that not everyone in the project knows.
async fn keep_known_tags(
    change: &mut Change<'_>,
    project: &Workplace,
    plans: &mut [TaskPlan],
) -> Result<()> {
    let known = "
        SELECT id FROM tags
        WHERE workspace_id = $1 AND id = ANY($2) AND (keeper_id IS NULL OR keeper_id = $3)
    ";
    for plan in &mut *plans {
        for tag in &mut plan.tags {
            *tag = change.meant_tag(*tag);
        }
    }
    let wanted = plans.iter().flat_map(|it| &it.tags);
    let wanted: Vec<_> = wanted.copied().map(i64::from).collect();
    let query = sqlx::query_scalar::<_, i64>(known).bind(change.workspace_id());
    let query = query.bind(wanted).bind(project.keeper);
    let known = query.fetch_all(&mut *change.conn).await?.into_iter();
    let known = known.map(|it| Ok(it.try_into()?));
    let known = known.collect::<Result<HashSet<TagId>>>()?;
    for plan in plans {
        plan.tags.retain(|it| known.contains(it));
    }
    Ok(())
}

pub async fn save(change: &mut Change<'_>, new: &NewTemplate) -> Step {
    let name = title(&new.name, limits::TEMPLATE_NAME)?;
    let mut plans = clean(&new.plans)?;
    let project = Workplace::find(change, new.project).await?;
    let id = i64::from(new.id);
    let is_free = "
        SELECT NOT EXISTS (SELECT 1 FROM templates WHERE workspace_id = $1 AND id = $2)
    ";
    let query = sqlx::query_scalar::<_, bool>(is_free).bind(change.workspace_id());
    if !query.bind(id).fetch_one(&mut *change.conn).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let place = i64::from(project.id);
    if is_taken(change, place, &name, id).await? {
        return Err(Stop::TAKEN);
    }
    let others = names(change, place, id).await?;
    is_room(i64::try_from(others.len())?, limits::TEMPLATES)?;
    keep_known_tags(change, &project, &mut plans).await?;
    let insert = "
        INSERT INTO templates (workspace_id, id, project_id, name, plans)
        VALUES ($1, $2, $3, $4, $5)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id()).bind(id);
    let query = query.bind(place).bind(name).bind(Json(plans));
    query.execute(&mut *change.conn).await?;
    change.created(RecordKey::Template { id: new.id }, project.scope());
    Ok(())
}

pub async fn rename(
    change: &mut Change<'_>,
    id: TemplateId,
    name: &str,
    only_if: Option<&str>,
) -> Step {
    let name = title(name, limits::TEMPLATE_NAME)?;
    let only_if = only_if.map(limits::clean_title);
    let (template, project) = TemplateRow::find(change, id).await?;
    if template.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    if template.name == name || only_if.is_some_and(|it| it != template.name) {
        return Ok(());
    }
    if is_taken(change, template.project_id, &name, template.id).await? {
        return Err(Stop::TAKEN);
    }
    let update = "UPDATE templates SET name = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(template.id).bind(name);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Template { id }, project.scope());
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: TemplateId) -> Step {
    let (template, project) = TemplateRow::find(change, id).await?;
    if template.deleted_at.is_some() {
        return Ok(());
    }
    let delete = "UPDATE templates SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(delete).bind(change.workspace_id());
    let query = query.bind(template.id).bind(change.now);
    query.execute(&mut *change.conn).await?;
    change.removed(RecordKey::Template { id }, project.scope());
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: TemplateId) -> Step {
    let (template, project) = TemplateRow::find(change, id).await?;
    let Some(deleted_at) = template.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    let others = names(change, template.project_id, template.id).await?;
    is_room(i64::try_from(others.len())?, limits::TEMPLATES)?;
    let name = free_name(change, &template.name, limits::TEMPLATE_NAME, others).await?;
    let restore = "
        UPDATE templates SET deleted_at = NULL, name = $3 WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(restore).bind(change.workspace_id());
    let query = query.bind(template.id).bind(name);
    query.execute(&mut *change.conn).await?;
    change.created(RecordKey::Template { id }, project.scope());
    Ok(())
}

/// What a living template of this project is called.
pub async fn name(
    change: &mut Change<'_>,
    id: TemplateId,
    project: ProjectId,
) -> Result<Option<String>> {
    let name = "
        SELECT name FROM templates
        WHERE workspace_id = $1 AND id = $2 AND project_id = $3 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(name).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(project));
    Ok(query.fetch_optional(&mut *change.conn).await?)
}

/// These templates, and every one in these projects.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    templates: &[i64],
    projects: &[i64],
) -> Result<Vec<Record>> {
    if templates.is_empty() && projects.is_empty() {
        return Ok(Vec::new());
    }
    let query = "
        SELECT id, project_id, name, plans FROM templates
        WHERE workspace_id = $1 AND (id = ANY($2) OR project_id = ANY($3)) AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64, String, Json<Vec<TaskPlan>>)>(query);
    let query = query.bind(i64::from(workspace));
    let query = query.bind(templates).bind(projects);
    let rows = query.fetch_all(conn).await?.into_iter();
    let records = rows.map(|(id, project, name, Json(plans))| {
        Ok(Record::Template(Template {
            id: id.try_into()?,
            project: project.try_into()?,
            name,
            plans,
        }))
    });
    records.collect()
}
