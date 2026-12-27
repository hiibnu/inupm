//! What a task says in the fields of its project.

use inupm_protocol::{FieldId, FieldValue, Happened, SaidIn, limits};
use sqlx::FromRow;
use time::Date;

use super::{TaskRow, Workplace, date, day, history, line, may_work};
use crate::{
    Error, Result,
    projects::{is_option, value_field},
    workspaces::{Change, Step, Stop},
};

#[derive(FromRow)]
pub struct ValueRow {
    pub task_id: i64,
    pub field_id: i64,
    words: Option<String>,
    amount: Option<i64>,
    option_id: Option<i64>,
    day: Option<Date>,
    person_id: Option<i64>,
}

impl TryFrom<ValueRow> for FieldValue {
    type Error = Error;

    fn try_from(row: ValueRow) -> Result<Self> {
        Ok(if let Some(value) = row.words {
            Self::Text { value }
        } else if let Some(value) = row.amount {
            Self::Number { value }
        } else if let Some(option) = row.option_id {
            let option = option.try_into()?;
            Self::Choice { option }
        } else if let Some(on) = row.day {
            Self::Date { day: day(on)? }
        } else if let Some(member) = row.person_id {
            let member = member.try_into()?;
            Self::Person { member }
        } else {
            Self::Checked
        })
    }
}

/// The value that makes sense in any project, as it is stored.
pub fn clean(value: &FieldValue) -> Step<FieldValue> {
    Ok(match value {
        FieldValue::Text { value } => FieldValue::Text {
            value: line(value, limits::FIELD_TEXT)?,
        },
        FieldValue::Unknown => return Err(Stop::UNSUPPORTED),
        other => other.clone(),
    })
}

/// Nothing of another project that the task was in: whether a change fits what
/// is there would tell what it is.
pub async fn value_now(
    change: &mut Change<'_>,
    task: i64,
    field: FieldId,
) -> Result<Option<FieldValue>> {
    let find = "
        SELECT v.* FROM task_values v
            JOIN tasks t ON t.workspace_id = v.workspace_id AND t.id = v.task_id
            JOIN fields f ON f.workspace_id = v.workspace_id AND f.id = v.field_id
                AND f.project_id = t.project_id
        WHERE v.workspace_id = $1 AND v.task_id = $2 AND v.field_id = $3
    ";
    let query = sqlx::query_as::<_, ValueRow>(find).bind(change.workspace_id());
    let query = query.bind(task).bind(i64::from(field));
    let row = query.fetch_optional(&mut *change.conn).await?;
    row.map(FieldValue::try_from).transpose()
}

/// Whether a value can be put into a field now, and what the field is called.
/// `INVALID` if it is of another kind.
pub async fn check(
    change: &mut Change<'_>,
    project: &Workplace,
    field: FieldId,
    value: Option<&FieldValue>,
) -> Step<String> {
    let found = value_field(change, project.id.into(), field).await?;
    let (name, kind) = found.ok_or(Stop::UNAVAILABLE)?;
    if value.is_some_and(|it| it.kind() != kind) {
        return Err(Stop::INVALID);
    }
    let fits = match value {
        Some(FieldValue::Choice { option }) => is_option(change, field, *option).await?,
        Some(FieldValue::Person { member }) => may_work(change, project, *member).await?,
        _ => true,
    };
    fits.then_some(name).ok_or(Stop::UNAVAILABLE)
}

/// Without looking at anything.
pub async fn store(
    change: &mut Change<'_>,
    task: i64,
    field: FieldId,
    value: Option<&FieldValue>,
) -> Result<()> {
    let Some(value) = value else {
        let delete = "
            DELETE FROM task_values WHERE workspace_id = $1 AND task_id = $2 AND field_id = $3
        ";
        let query = sqlx::query(delete).bind(change.workspace_id());
        let query = query.bind(task).bind(i64::from(field));
        query.execute(&mut *change.conn).await?;
        return Ok(());
    };
    let mut row = ValueRow {
        task_id: task,
        field_id: field.into(),
        words: None,
        amount: None,
        option_id: None,
        day: None,
        person_id: None,
    };
    match value {
        FieldValue::Text { value } => row.words = Some(value.clone()),
        FieldValue::Number { value } => row.amount = Some(*value),
        FieldValue::Choice { option } => row.option_id = Some((*option).into()),
        FieldValue::Date { day } => row.day = Some(date(*day)?),
        FieldValue::Person { member } => row.person_id = Some((*member).into()),
        FieldValue::Checked | FieldValue::Unknown => {}
    }
    let upsert = "
        INSERT INTO task_values
            (workspace_id, task_id, field_id, kind, words, amount, option_id, day, person_id)
        SELECT $1, $2, id, kind, $4, $5, $6, $7, $8 FROM fields WHERE workspace_id = $1 AND id = $3
        ON CONFLICT (workspace_id, task_id, field_id) DO UPDATE
        SET words = excluded.words, amount = excluded.amount, option_id = excluded.option_id,
            day = excluded.day, person_id = excluded.person_id
    ";
    let query = sqlx::query(upsert).bind(change.workspace_id());
    let query = query.bind(row.task_id).bind(row.field_id);
    let query = query.bind(row.words).bind(row.amount).bind(row.option_id);
    let query = query.bind(row.day).bind(row.person_id);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// A value with the name that its option has now, also a deleted one.
async fn said(change: &mut Change<'_>, value: Option<FieldValue>) -> Result<Option<SaidIn>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let option = if let FieldValue::Choice { option } = &value {
        let name = "SELECT name FROM field_options WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_scalar(name).bind(change.workspace_id());
        let query = query.bind(i64::from(*option));
        query.fetch_optional(&mut *change.conn).await?
    } else {
        None
    };
    Ok(Some(SaidIn { value, option }))
}

/// After every check of the task itself.
pub async fn set(
    change: &mut Change<'_>,
    task: &TaskRow,
    project: &Workplace,
    field: FieldId,
    [from, to]: [Option<FieldValue>; 2],
) -> Step {
    let name = check(change, project, field, to.as_ref()).await?;
    store(change, task.id, field, to.as_ref()).await?;
    let from = said(change, from).await?;
    let to = said(change, to).await?;
    let what = Happened::Value {
        field,
        name,
        from,
        to,
    };
    Ok(history::note(change, task.id, what).await?)
}
