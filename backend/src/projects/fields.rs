//! What a project asks about its tasks, and what people can choose there.

use std::collections::BTreeSet;

use inupm_protocol::{
    FieldId, FieldKind, FieldTrait, LabelField, NewField, NewOption, OptionId, RecordKey, TaskId,
    limits,
};
use sqlx::FromRow;
use time::OffsetDateTime;

use super::{color, free_name, is_room, label, note_project};
use crate::{
    Result,
    tasks::{List, RESTORE_DAYS, Spot, Workplace, rank_in},
    workspaces::{Change, Step, Stop, word},
};

/// Of one field, with those that were deleted: they stay as long as it does.
const OPTIONS_EVER: usize = 1_000;

#[derive(FromRow)]
struct FieldRow {
    id: i64,
    project_id: i64,
    name: String,
    kind: String,
    is_shown: bool,
    deleted_at: Option<OffsetDateTime>,
}

impl FieldRow {
    /// Also a deleted one.
    async fn find(change: &mut Change<'_>, id: FieldId) -> Step<(Self, Workplace)> {
        let find = "SELECT * FROM fields WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as::<_, Self>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let field = found.ok_or(Stop::UNAVAILABLE)?;
        let project = Workplace::find(change, field.project_id.try_into()?).await?;
        Ok((field, project))
    }

    async fn living(change: &mut Change<'_>, id: FieldId) -> Step<(Self, Workplace)> {
        let found = Self::find(change, id).await?;
        let is_there = found.0.deleted_at.is_none();
        is_there.then_some(found).ok_or(Stop::UNAVAILABLE)
    }
}

/// The name and the kind of a living field, for a value in it.
pub async fn value_field(
    change: &mut Change<'_>,
    project: i64,
    id: FieldId,
) -> Step<Option<(String, FieldKind)>> {
    let find = "
        SELECT name, kind FROM fields
        WHERE workspace_id = $1 AND project_id = $2 AND id = $3 AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (String, String)>(find).bind(change.workspace_id());
    let query = query.bind(project).bind(i64::from(id));
    let found = query.fetch_optional(&mut *change.conn).await?;
    Ok(found
        .map(|(name, kind)| Ok::<_, crate::Error>((name, word(&kind)?)))
        .transpose()?)
}

/// Whether people can choose this in a field now.
pub async fn is_option(change: &mut Change<'_>, field: FieldId, id: OptionId) -> Result<bool> {
    let find = "
        SELECT EXISTS (
            SELECT 1 FROM field_options
            WHERE workspace_id = $1 AND field_id = $2 AND id = $3 AND deleted_at IS NULL
        )
    ";
    let query = sqlx::query_scalar(find).bind(change.workspace_id());
    let query = query.bind(i64::from(field)).bind(i64::from(id));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// The names of the living fields of a project but one.
async fn names(change: &mut Change<'_>, project: i64, except: i64) -> Result<Vec<String>> {
    let names = "
        SELECT name FROM fields
        WHERE workspace_id = $1 AND project_id = $2 AND id <> $3 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(names).bind(change.workspace_id());
    let query = query.bind(project).bind(except);
    Ok(query.fetch_all(&mut *change.conn).await?)
}

/// The same for the options of a field.
async fn option_names(change: &mut Change<'_>, field: i64, except: i64) -> Result<Vec<String>> {
    let names = "
        SELECT name FROM field_options
        WHERE workspace_id = $1 AND field_id = $2 AND id <> $3 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(names).bind(change.workspace_id());
    let query = query.bind(field).bind(except);
    Ok(query.fetch_all(&mut *change.conn).await?)
}

/// Whether two of these names, or one of them and one of the others, are the
/// same whatever their capitals.
async fn is_twice(change: &mut Change<'_>, names: &[String], others: &[String]) -> Result<bool> {
    let twice = "
        SELECT count(DISTINCT folded(name)) < cardinality($1::text[]) OR EXISTS (
            SELECT 1 FROM unnest($2::text[]) AS other
            WHERE folded(other) IN (SELECT folded(name) FROM unnest($1::text[]) AS name)
        )
        FROM unnest($1::text[]) AS name
    ";
    let query = sqlx::query_scalar(twice).bind(names).bind(others);
    Ok(query.fetch_one(&mut *change.conn).await?)
}

async fn are_free(change: &mut Change<'_>, options: &[i64]) -> Result<bool> {
    let used = "
        SELECT EXISTS (
            SELECT 1 FROM field_options WHERE workspace_id = $1 AND id = ANY($2)
        )
    ";
    let query = sqlx::query_scalar::<_, bool>(used).bind(change.workspace_id());
    let is_used = query.bind(options).fetch_one(&mut *change.conn).await?;
    let different: BTreeSet<_> = options.iter().collect();
    Ok(!is_used && different.len() == options.len())
}

pub async fn add(change: &mut Change<'_>, new: &NewField) -> Step {
    let kind = match new.kind {
        FieldKind::Text => "text",
        FieldKind::Number => "number",
        FieldKind::Choice => "choice",
        FieldKind::Date => "date",
        FieldKind::Person => "person",
        FieldKind::Checkbox => "checkbox",
        FieldKind::Unknown => return Err(Stop::UNSUPPORTED),
    };
    let name = label(&new.name)?;
    if new.kind != FieldKind::Choice && !new.options.is_empty() {
        return Err(Stop::INVALID);
    }
    let options = new.options.iter();
    let options = options.map(|it| Ok((i64::from(it.id), label(&it.name)?, color(it.color)?)));
    let options = options.collect::<Step<Vec<_>>>()?;
    let project = Workplace::find(change, new.project).await?;
    let id = i64::from(new.id);
    let is_free = "SELECT NOT EXISTS (SELECT 1 FROM fields WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(is_free).bind(change.workspace_id());
    let is_free: bool = query.bind(id).fetch_one(&mut *change.conn).await?;
    let ids: Vec<_> = options.iter().map(|it| it.0).collect();
    if !is_free || !are_free(change, &ids).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let place = i64::from(project.id);
    let others = names(change, place, id).await?;
    let labels: Vec<_> = options.iter().map(|it| it.1.clone()).collect();
    if is_twice(change, std::slice::from_ref(&name), &others).await?
        || is_twice(change, &labels, &[]).await?
    {
        return Err(Stop::TAKEN);
    }
    is_room(i64::try_from(others.len())?, limits::FIELDS)?;
    if options.len() > limits::OPTIONS {
        return Err(Stop::FULL);
    }
    let rank = rank_in(change, &List::FIELDS, place, Spot::Last, id).await?;
    let insert = "
        INSERT INTO fields (workspace_id, id, project_id, name, kind, is_shown, rank)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id()).bind(id);
    let query = query.bind(place).bind(name).bind(kind);
    let query = query.bind(new.is_shown).bind(rank);
    query.execute(&mut *change.conn).await?;
    let insert = "
        INSERT INTO field_options (workspace_id, field_id, id, name, color, place)
        SELECT $1, $2, id, name, color, nth
        FROM unnest($3::bigint[], $4::text[], $5::bigint[])
            WITH ORDINALITY AS option (id, name, color, nth)
    ";
    let colors: Vec<_> = options.iter().map(|it| it.2).collect();
    let query = sqlx::query(insert).bind(change.workspace_id()).bind(id);
    let query = query.bind(ids).bind(labels).bind(colors);
    query.execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}

fn clean(field: &FieldTrait) -> Step<FieldTrait> {
    Ok(match field {
        FieldTrait::Name { value } => FieldTrait::Name {
            value: label(value)?,
        },
        FieldTrait::Shown { .. } => field.clone(),
        FieldTrait::Unknown => return Err(Stop::UNSUPPORTED),
    })
}

pub async fn set(
    change: &mut Change<'_>,
    id: FieldId,
    to: &FieldTrait,
    only_if: Option<&FieldTrait>,
) -> Step {
    let to = clean(to)?;
    let only_if = only_if.map(clean).transpose()?;
    if only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    let (field, project) = FieldRow::living(change, id).await?;
    let is_shown = field.is_shown;
    let now = match to {
        FieldTrait::Name { .. } => FieldTrait::Name { value: field.name },
        _ => FieldTrait::Shown { is_shown },
    };
    if to == now || only_if.is_some_and(|it| it != now) {
        return Ok(());
    }
    let query = match to {
        FieldTrait::Name { value } => {
            let others = names(change, field.project_id, field.id).await?;
            if is_twice(change, std::slice::from_ref(&value), &others).await? {
                return Err(Stop::TAKEN);
            }
            let update = "UPDATE fields SET name = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            query.bind(field.id).bind(value)
        }
        FieldTrait::Shown { is_shown } => {
            let update = "UPDATE fields SET is_shown = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            query.bind(field.id).bind(is_shown)
        }
        FieldTrait::Unknown => return Err(Stop::UNSUPPORTED),
    };
    query.execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}

pub async fn place(change: &mut Change<'_>, id: FieldId, after: Option<FieldId>) -> Step {
    if after == Some(id) {
        return Err(Stop::INVALID);
    }
    let (field, project) = FieldRow::living(change, id).await?;
    let spot = Spot::After(after.map(i64::from));
    let rank = rank_in(change, &List::FIELDS, field.project_id, spot, field.id).await?;
    let Some(rank) = rank else {
        return Ok(());
    };
    let update = "UPDATE fields SET rank = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(field.id).bind(rank);
    query.execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}

/// The values of a field stay with their tasks, and are out of sight while it is
/// deleted.
async fn note_values(change: &mut Change<'_>, field: &FieldRow, project: &Workplace) -> Step {
    let tasks = "
        SELECT t.id FROM task_values v
            JOIN tasks t ON t.workspace_id = v.workspace_id AND t.id = v.task_id
        WHERE v.workspace_id = $1 AND v.field_id = $2 AND t.project_id = $3
            AND t.deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(tasks).bind(change.workspace_id());
    let query = query.bind(field.id).bind(field.project_id);
    for id in query.fetch_all(&mut *change.conn).await? {
        let id = TaskId::try_from(id)?;
        change.changed(RecordKey::Task { id }, project.scope());
    }
    note_project(change, project);
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: FieldId) -> Step {
    let (field, project) = FieldRow::find(change, id).await?;
    if field.deleted_at.is_some() {
        return Ok(());
    }
    let delete = "UPDATE fields SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(delete)
        .bind(change.workspace_id())
        .bind(field.id);
    query.bind(change.now).execute(&mut *change.conn).await?;
    note_values(change, &field, &project).await
}

pub async fn restore(change: &mut Change<'_>, id: FieldId) -> Step {
    let (field, project) = FieldRow::find(change, id).await?;
    let Some(deleted_at) = field.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    let others = names(change, field.project_id, field.id).await?;
    is_room(i64::try_from(others.len())?, limits::FIELDS)?;
    let name = free_name(change, &field.name, limits::LABEL_NAME, others).await?;
    let restore = "
        UPDATE fields SET deleted_at = NULL, name = $3 WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(restore)
        .bind(change.workspace_id())
        .bind(field.id);
    query.bind(name).execute(&mut *change.conn).await?;
    note_values(change, &field, &project).await
}

pub async fn add_option(change: &mut Change<'_>, field: FieldId, new: &NewOption) -> Step {
    let name = label(&new.name)?;
    let color = color(new.color)?;
    let id = i64::from(new.id);
    let (field, project) = FieldRow::living(change, field).await?;
    if field.kind != "choice" || !are_free(change, &[id]).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let others = option_names(change, field.id, id).await?;
    if is_twice(change, std::slice::from_ref(&name), &others).await? {
        return Err(Stop::TAKEN);
    }
    is_room(i64::try_from(others.len())?, limits::OPTIONS)?;
    let ever = "SELECT count(*) FROM field_options WHERE workspace_id = $1 AND field_id = $2";
    let query = sqlx::query_scalar(ever).bind(change.workspace_id());
    let ever = query.bind(field.id).fetch_one(&mut *change.conn).await?;
    is_room(ever, OPTIONS_EVER)?;
    let insert = "
        INSERT INTO field_options (workspace_id, field_id, id, name, color, place)
        SELECT $1, $2, $3, $4, $5, coalesce(max(place), 0) + 1 FROM field_options
        WHERE workspace_id = $1 AND field_id = $2
    ";
    let query = sqlx::query(insert)
        .bind(change.workspace_id())
        .bind(field.id);
    let query = query.bind(id).bind(name).bind(color);
    query.execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}

#[derive(FromRow)]
struct OptionRow {
    id: i64,
    field_id: i64,
    name: String,
    color: i64,
    deleted_at: Option<OffsetDateTime>,
}

impl OptionRow {
    /// Also a deleted one, but of a field that is there.
    async fn find(change: &mut Change<'_>, id: OptionId) -> Step<(Self, Workplace)> {
        let find = "SELECT * FROM field_options WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as::<_, Self>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let option = found.ok_or(Stop::UNAVAILABLE)?;
        let (_, project) = FieldRow::living(change, option.field_id.try_into()?).await?;
        Ok((option, project))
    }
}

/// Of an option or a tag.
pub(super) fn clean_label(field: &LabelField) -> Step<LabelField> {
    Ok(match field {
        LabelField::Name { value } => LabelField::Name {
            value: label(value)?,
        },
        LabelField::Color { value } => {
            color(*value)?;
            field.clone()
        }
        LabelField::Unknown => return Err(Stop::UNSUPPORTED),
    })
}

pub async fn set_option(
    change: &mut Change<'_>,
    id: OptionId,
    to: &LabelField,
    only_if: Option<&LabelField>,
) -> Step {
    let to = clean_label(to)?;
    let only_if = only_if.map(clean_label).transpose()?;
    if only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    let (option, project) = OptionRow::find(change, id).await?;
    if option.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    let now = match to {
        LabelField::Name { .. } => LabelField::Name { value: option.name },
        _ => LabelField::Color {
            value: option.color.try_into()?,
        },
    };
    if to == now || only_if.is_some_and(|it| it != now) {
        return Ok(());
    }
    let query = match to {
        LabelField::Name { value } => {
            let others = option_names(change, option.field_id, option.id).await?;
            if is_twice(change, std::slice::from_ref(&value), &others).await? {
                return Err(Stop::TAKEN);
            }
            let update = "UPDATE field_options SET name = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            query.bind(option.id).bind(value)
        }
        LabelField::Color { value } => {
            let update = "UPDATE field_options SET color = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            query.bind(option.id).bind(color(value)?)
        }
        LabelField::Unknown => return Err(Stop::UNSUPPORTED),
    };
    query.execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}

pub async fn delete_option(change: &mut Change<'_>, id: OptionId) -> Step {
    let (option, project) = OptionRow::find(change, id).await?;
    if option.deleted_at.is_some() {
        return Ok(());
    }
    let delete = "UPDATE field_options SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(delete)
        .bind(change.workspace_id())
        .bind(option.id);
    query.bind(change.now).execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}

pub async fn restore_option(change: &mut Change<'_>, id: OptionId) -> Step {
    let (option, project) = OptionRow::find(change, id).await?;
    let Some(deleted_at) = option.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    let others = option_names(change, option.field_id, option.id).await?;
    is_room(i64::try_from(others.len())?, limits::OPTIONS)?;
    let name = free_name(change, &option.name, limits::LABEL_NAME, others).await?;
    let restore = "
        UPDATE field_options SET deleted_at = NULL, name = $3
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(restore)
        .bind(change.workspace_id())
        .bind(option.id);
    query.bind(name).execute(&mut *change.conn).await?;
    note_project(change, &project);
    Ok(())
}
