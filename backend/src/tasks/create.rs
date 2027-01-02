//! New tasks, with everything that they have from the start.

use std::collections::BTreeSet;

use inupm_protocol::{
    Happened, NewStep, NewTask, Origin, Rank, RecordKey, TaskId, ValueIn, limits,
};

use super::{
    TaskRow, Workplace, clean_repeat, columns,
    commands::{clean_description, clean_title, is_stage, possible},
    files, helpers, history, may_work, order, parts, priority_name, repeat_name, steps, tags,
    values,
};
use crate::{
    Result,
    inbox::{self, Whose},
    projects, rules,
    workspaces::{Change, Step, Stop},
};

/// All of them or none.
pub async fn create_all(change: &mut Change<'_>, new: &[NewTask]) -> Step {
    if new.is_empty() || new.len() > limits::TASKS_AT_ONCE {
        return Err(Stop::INVALID);
    }
    for new in new {
        create(change, new).await?;
    }
    Ok(())
}

/// What a new task has besides its own row, as it is stored.
struct Clean {
    steps: Vec<NewStep>,
    values: Vec<ValueIn>,
    /// The word of the database.
    repeat: Option<String>,
}

fn clean(new: &NewTask) -> Step<Clean> {
    let details = &new.details;
    let repeat = details.repeat.map(clean_repeat).transpose()?;
    let repeat = repeat.and_then(repeat_name);
    let values = details.values.iter().map(|it| {
        let field = it.field;
        let value = values::clean(&it.value)?;
        Ok(ValueIn { field, value })
    });
    let values = values.collect::<Step<Vec<_>>>()?;
    let steps = details.steps.iter().map(steps::clean);
    let steps = steps.collect::<Step<Vec<_>>>()?;
    let fields: BTreeSet<_> = values.iter().map(|it| i64::from(it.field)).collect();
    let ids: BTreeSet<_> = steps.iter().map(|it| i64::from(it.id)).collect();
    let is_twice = fields.len() < values.len() || ids.len() < steps.len();
    if is_twice || [new.after, details.whole].contains(&Some(new.id)) {
        return Err(Stop::INVALID);
    }
    Ok(Clean {
        steps,
        values,
        repeat,
    })
}

/// The first entry of its history. A template of another project counts as
/// none, because its name would tell of that one.
async fn begin(change: &mut Change<'_>, new: &NewTask) -> Result<Happened> {
    let known = match new.details.origin {
        Some(Origin::Task { task }) => {
            let find = "
                SELECT * FROM tasks WHERE workspace_id = $1 AND id = $2 AND deleted_at IS NULL
            ";
            let query = sqlx::query_as::<_, TaskRow>(find).bind(change.workspace_id());
            let found = query.bind(i64::from(task));
            match found.fetch_optional(&mut *change.conn).await? {
                Some(task) if change.sees(task.scope()?).await? => Some(Happened::Copied {
                    of: Some(task.key()?),
                }),
                _ => None,
            }
        }
        Some(Origin::Template { template }) => {
            let name = projects::template_name(change, template, new.project).await?;
            name.map(|name| Happened::FromTemplate { name })
        }
        Some(Origin::Unknown) | None => None,
    };
    Ok(known.unwrap_or(Happened::Created))
}

pub async fn create(change: &mut Change<'_>, new: &NewTask) -> Step {
    let priority = priority_name(new.priority).ok_or(Stop::UNSUPPORTED)?;
    let title = clean_title(&new.title)?;
    let description = clean_description(&new.description)?;
    let (start_on, due_on, due_minute) = columns(possible(new.dates)?)?;
    let clean = clean(new)?;
    let details = &new.details;
    let project = Workplace::find(change, new.project).await?;
    let mut helpers = Vec::new();
    for helper in &details.helpers {
        if !helpers.contains(helper) {
            helpers.push(*helper);
        }
    }
    let owners = clean.steps.iter().filter_map(|it| it.owner);
    let mut people: Vec<_> = owners.chain([new.owner]).chain(helpers.clone()).collect();
    people.sort_unstable();
    people.dedup();
    for person in people {
        if !may_work(change, &project, person).await? {
            return Err(Stop::UNAVAILABLE);
        }
    }
    if !is_stage(change, &project, new.stage).await? {
        return Err(Stop::UNAVAILABLE);
    }
    for it in &clean.values {
        values::check(change, &project, it.field, Some(&it.value)).await?;
    }
    let steps: Vec<_> = clean.steps.iter().map(|it| i64::from(it.id)).collect();
    if !steps.is_empty() && !steps::are_free(change, &steps).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let files = files::check(change, &details.files).await?;
    let whole = match details.whole {
        Some(whole) => Some(parts::open_whole(change, whole, &project).await?),
        None => None,
    };
    if clean.steps.len() > limits::STEPS || helpers.len() > limits::HELPERS {
        return Err(Stop::FULL);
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
             owner_id, start_on, due_on, due_minute, rank, created_by, created_at, finished_at,
             whole_id, repeat)
        SELECT $1, $2, $3, last_number, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $14, $15,
            CASE WHEN (SELECT kind FROM stages WHERE workspace_id = $1 AND id = $6) <> 'done'
                THEN $16 END
        FROM number
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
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
    let query = query.bind(whole.as_ref().map(|it| it.id));
    let query = query.bind(clean.repeat);
    if query.execute(&mut *change.conn).await?.rows_affected() == 0 {
        return Err(Stop::UNAVAILABLE);
    }

    let id = i64::from(new.id);
    helpers::add(change, id, &helpers).await?;
    for (step, nth) in clean.steps.iter().zip(1..) {
        steps::store(change, id, step, nth * Rank::GAP).await?;
    }
    for it in &clean.values {
        values::store(change, id, it.field, Some(&it.value)).await?;
    }
    tags::put_all(change, &project, id, &details.tags).await?;
    files::attach(change, id, None, &files).await?;
    let what = begin(change, new).await?;
    history::note(change, id, what).await?;
    change.created(RecordKey::Task { id: new.id }, project.scope());
    if let Some(whole) = whole {
        note_part(change, new.id, &whole).await?;
    }
    inbox::assigned(change, new.id, new.owner).await?;
    rules::hear_new(change, new.project.into(), &[id]).await?;
    change.has_dated(&[id]);
    Ok(inbox::settle(change, Whose::Tasks(&[id])).await?)
}

/// The whole says that it has another part.
async fn note_part(change: &mut Change<'_>, part: TaskId, whole: &TaskRow) -> Step {
    let (task, _) = TaskRow::living(change, part).await?;
    let part = Some(task.key()?);
    history::note(change, whole.id, Happened::PartAdded { part }).await?;
    Ok(whole.note(change)?)
}
