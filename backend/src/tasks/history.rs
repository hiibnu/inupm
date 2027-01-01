//! Writes down what happened to a task. Reading it, and what a reader may see
//! of it, is something else: here every other task is named.

use std::collections::{BTreeSet, HashMap};

use inupm_protocol::{Happened, KeyIn, limits};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, types::Json};
use time::{Duration, OffsetDateTime};

use crate::{Error, Result, workspaces::Change};

/// Where a stored entry has the ID of the task that a key belongs to.
const TASK: &str = "task";
/// Where one about the description has the digest of what was there before, to
/// find out that someone took it back.
const WAS: &str = "was";

/// The last entry of a task, and what a new one needs to know.
#[derive(FromRow)]
struct Last {
    id: i64,
    /// The highest number that an entry of it ever had.
    counted: i32,
    /// Whose private task it is now.
    keeper_now: Option<i64>,
    number: Option<i32>,
    changed_by: Option<i64>,
    rule_id: Option<i64>,
    changed_at: Option<OffsetDateTime>,
    what: Option<Json<Value>>,
    keeper_id: Option<i64>,
}

/// What two changes in a row amount to.
#[derive(Debug, PartialEq)]
enum Sum {
    Both,
    One(Happened),
    Nothing,
}

type Tasks = HashMap<KeyIn, i64>;

pub async fn note(change: &mut Change<'_>, task: i64, what: Happened) -> Result<()> {
    note_all(change, vec![(task, what)]).await
}

/// At most one entry for each task. The keys in them must be stored already.
pub async fn note_all(change: &mut Change<'_>, entries: Vec<(i64, Happened)>) -> Result<()> {
    let entries = entries.into_iter().map(|(task, what)| (task, what, None));
    write(change, entries.collect()).await
}

pub async fn note_description(
    change: &mut Change<'_>,
    task: i64,
    from: &str,
    to: &str,
) -> Result<()> {
    let what = Happened::Description {
        had_some: !from.is_empty(),
        has_some: !to.is_empty(),
    };
    let texts = Texts {
        was: digest(from),
        is: digest(to),
    };
    write(change, vec![(task, what, Some(texts))]).await
}

struct Texts {
    was: String,
    is: String,
}

fn digest(text: &str) -> String {
    let mut out = String::new();
    for byte in Sha256::digest(text) {
        for half in [byte >> 4, byte & 15] {
            out.extend(char::from_digit(half.into(), 16));
        }
    }
    out
}

/// Joins each with the last entry of its task if someone had second thoughts.
async fn write(
    change: &mut Change<'_>,
    entries: Vec<(i64, Happened, Option<Texts>)>,
) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let ids: Vec<_> = entries.iter().map(|it| it.0).collect();
    let mut lasts = last_entries(change, &ids).await?;
    let mut keys = BTreeSet::new();
    for (_, what, _) in &entries {
        collect_keys(&serde_json::to_value(what)?, &mut keys)?;
    }
    for it in lasts.values().filter_map(|it| it.what.as_ref()) {
        collect_keys(&it.0, &mut keys)?;
    }
    let tasks = tasks_of(change, &keys).await?;

    let mut gone = Vec::new();
    let mut gone_numbers = Vec::new();
    let mut new = New::default();
    let mut handed = Vec::new();
    for (task, what, texts) in entries {
        let last = lasts.remove(&task);
        let last = last.ok_or(Error::Bug("a history of no task, or twice"))?;
        let mut is_owner = matches!(what, Happened::Owner { .. });
        let mut was = texts.as_ref().map(|it| it.was.clone());
        let sum = match last.recent(change) {
            Some(Json(stored)) => {
                let before = serde_json::from_value::<Happened>(stored.clone())?;
                is_owner |= matches!(before, Happened::Owner { .. });
                let earlier = stored.get(WAS).and_then(Value::as_str);
                let sum = match (&texts, earlier) {
                    (Some(texts), Some(earlier)) if texts.is == earlier => Sum::Nothing,
                    _ => then(&before, &what, &tasks),
                };
                if sum != Sum::Both && texts.is_some() {
                    was = earlier.map(ToOwned::to_owned);
                }
                sum
            }
            None => Sum::Both,
        };
        if sum != Sum::Both {
            gone.push(task);
            gone_numbers.push(last.number);
        }
        let what = match sum {
            Sum::Both => Some(what),
            Sum::One(sum) => Some(sum),
            Sum::Nothing => None,
        };
        if let Some(what) = what {
            let mut what = serde_json::to_value(what)?;
            name_tasks(&mut what, &tasks)?;
            if let (Some(was), Some(what)) = (was, what.as_object_mut()) {
                what.insert(WAS.to_owned(), was.into());
            }
            new.tasks.push(task);
            new.numbers.push(last.counted + 1);
            new.whats.push(what);
            new.keepers.push(last.keeper_now);
        }
        if is_owner {
            handed.push(task);
        }
    }
    let delete = "
        DELETE FROM task_changes c USING unnest($2::bigint[], $3::integer[]) AS gone (task, number)
        WHERE c.workspace_id = $1 AND c.task_id = gone.task AND c.number = gone.number
    ";
    let query = sqlx::query(delete).bind(change.workspace_id());
    let query = query.bind(gone).bind(gone_numbers);
    query.execute(&mut *change.conn).await?;
    new.store(change).await?;
    tell_handoffs(change, &handed).await
}

async fn last_entries(change: &mut Change<'_>, tasks: &[i64]) -> Result<HashMap<i64, Last>> {
    let last = "
        SELECT t.id, t.last_change AS counted, p.keeper_id AS keeper_now, c.number, c.changed_by,
            c.rule_id, c.changed_at, c.what, c.keeper_id
        FROM tasks t
            JOIN projects p ON p.workspace_id = t.workspace_id AND p.id = t.project_id
            LEFT JOIN LATERAL (
                SELECT * FROM task_changes c
                WHERE c.workspace_id = t.workspace_id AND c.task_id = t.id
                ORDER BY c.number DESC LIMIT 1
            ) c ON true
        WHERE t.workspace_id = $1 AND t.id = ANY($2)
    ";
    let query = sqlx::query_as::<_, Last>(last).bind(change.workspace_id());
    let lasts = query.bind(tasks).fetch_all(&mut *change.conn).await?;
    Ok(lasts.into_iter().map(|it| (it.id, it)).collect())
}

impl Last {
    /// The entry, if what the same person does now can still belong to it.
    fn recent(&self, change: &Change<'_>) -> Option<&Json<Value>> {
        let is_mine = self.changed_by == Some(change.me.into()) && self.rule_id == change.rule_id();
        let limit = Duration::minutes(limits::HISTORY_MERGE);
        let is_new = self.changed_at.is_some_and(|at| change.now - at <= limit);
        let is_same = self.keeper_id == self.keeper_now;
        self.what.as_ref().filter(|_| is_mine && is_new && is_same)
    }
}

/// One array for each column.
#[derive(Default)]
struct New {
    tasks: Vec<i64>,
    numbers: Vec<i32>,
    whats: Vec<Value>,
    keepers: Vec<Option<i64>>,
}

impl New {
    async fn store(self, change: &mut Change<'_>) -> Result<()> {
        let insert = "
            WITH new AS (
                SELECT * FROM unnest($2::bigint[], $3::integer[], $4::jsonb[], $5::bigint[])
                    AS new (task, number, what, keeper)
            ), counted AS (
                UPDATE tasks SET last_change = new.number FROM new
                WHERE tasks.workspace_id = $1 AND tasks.id = new.task
            )
            INSERT INTO task_changes
                (workspace_id, task_id, number, changed_by, changed_at, what, keeper_id,
                    rule_id)
            SELECT $1, task, number, $6, $7, what, keeper, $8 FROM new
        ";
        let query = sqlx::query(insert).bind(change.workspace_id());
        let query = query.bind(self.tasks).bind(self.numbers);
        let query = query.bind(self.whats).bind(self.keepers);
        let query = query.bind(i64::from(change.me)).bind(change.now);
        let query = query.bind(change.rule_id());
        query.execute(&mut *change.conn).await?;
        Ok(())
    }
}

/// Keeps the last change of the owner with the task, for whoever never opens
/// its history.
async fn tell_handoffs(change: &mut Change<'_>, tasks: &[i64]) -> Result<()> {
    if tasks.is_empty() {
        return Ok(());
    }
    let update = "
        UPDATE tasks SET handed_from = last.from_id, handed_to = last.to_id,
            handed_at = last.changed_at
        FROM unnest($2::bigint[]) AS changed (id)
            LEFT JOIN LATERAL (
                SELECT (c.what ->> 'from')::bigint AS from_id, (c.what ->> 'to')::bigint AS to_id,
                    c.changed_at
                FROM task_changes c
                WHERE c.workspace_id = $1 AND c.task_id = changed.id AND c.what ->> 'what' = 'owner'
                ORDER BY c.number DESC LIMIT 1
            ) last ON true
        WHERE tasks.workspace_id = $1 AND tasks.id = changed.id
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    query.bind(tasks).execute(&mut *change.conn).await?;
    Ok(())
}

/// The key that this object is, if it is one.
pub fn key_in(value: &Value) -> Result<Option<KeyIn>> {
    let is_key = value.get("project").is_some() && value.get("number").is_some();
    Ok(is_key
        .then(|| serde_json::from_value(value.clone()))
        .transpose()?)
}

/// Every key stands right below the entry.
fn collect_keys(what: &Value, keys: &mut BTreeSet<KeyIn>) -> Result<()> {
    for value in what.as_object().into_iter().flat_map(|it| it.values()) {
        keys.extend(key_in(value)?);
    }
    Ok(())
}

fn name_tasks(what: &mut Value, tasks: &Tasks) -> Result<()> {
    for value in what
        .as_object_mut()
        .into_iter()
        .flat_map(|it| it.values_mut())
    {
        if let Some(key) = key_in(value)? {
            let task = tasks.get(&key).ok_or(Error::Bug("a key of no task"))?;
            if let Some(value) = value.as_object_mut() {
                value.insert(TASK.to_owned(), (*task).into());
            }
        }
    }
    Ok(())
}

async fn tasks_of(change: &mut Change<'_>, keys: &BTreeSet<KeyIn>) -> Result<Tasks> {
    if keys.is_empty() {
        return Ok(Tasks::new());
    }
    let projects: Vec<_> = keys.iter().map(|it| i64::from(it.project)).collect();
    let numbers = keys.iter().map(|it| i32::try_from(it.number));
    let numbers = numbers.collect::<Result<Vec<_>, _>>()?;
    let tasks = "
        SELECT k.project_id, k.number, k.task_id
        FROM task_keys k JOIN unnest($2::bigint[], $3::integer[]) AS wanted (project, number)
            ON k.project_id = wanted.project AND k.number = wanted.number
        WHERE k.workspace_id = $1
    ";
    let query = sqlx::query_as::<_, (i64, i32, i64)>(tasks).bind(change.workspace_id());
    let query = query.bind(projects).bind(numbers);
    let rows = query.fetch_all(&mut *change.conn).await?.into_iter();
    let tasks = rows.map(|(project, number, task)| {
        let key = KeyIn {
            project: project.try_into()?,
            number: number.try_into()?,
        };
        Ok((key, task))
    });
    tasks.collect()
}

fn sum(is_back: bool, what: Happened) -> Sum {
    if is_back {
        Sum::Nothing
    } else {
        Sum::One(what)
    }
}

/// As `ChangeKind::then` in the domain.
fn then(old: &Happened, new: &Happened, tasks: &Tasks) -> Sum {
    use Happened as H;
    /// The same thing twice: from what it was before both to what it is now.
    macro_rules! joined {
        ($from:expr, $to:expr, $kind:ident { $($more:ident),* }) => {{
            let (from, to) = ($from.clone(), $to.clone());
            sum(from == to, H::$kind { $($more: $more.clone(),)* from, to })
        }};
    }
    match (old, new) {
        (H::Title { from, .. }, H::Title { to, .. }) => joined!(from, to, Title {}),
        (H::Stage { from, .. }, H::Stage { to, .. }) => {
            let (from, to) = (from.clone(), to.clone());
            sum(from.id == to.id, H::Stage { from, to })
        }
        (H::Priority { from, .. }, H::Priority { to, .. }) => joined!(from, to, Priority {}),
        (H::Owner { from, .. }, H::Owner { to, .. }) => joined!(from, to, Owner {}),
        (H::Dates { from, .. }, H::Dates { to, .. }) => joined!(from, to, Dates {}),
        (H::Helpers { from, .. }, H::Helpers { to, .. }) => joined!(from, to, Helpers {}),
        (H::Repeat { from, .. }, H::Repeat { to, .. }) => joined!(from, to, Repeat {}),
        // Whether it is as before was told by the digests.
        (H::Description { had_some, .. }, H::Description { has_some, .. }) => {
            Sum::One(H::Description {
                had_some: *had_some,
                has_some: *has_some,
            })
        }
        (H::Tagged { tag: old, .. }, H::Untagged { tag: new, .. })
        | (H::Untagged { tag: old, .. }, H::Tagged { tag: new, .. })
            if old == new =>
        {
            Sum::Nothing
        }
        (
            H::Value {
                field: old, from, ..
            },
            H::Value {
                field, name, to, ..
            },
        ) if old == field => joined!(from, to, Value { field, name }),
        _ => then_in_steps(old, new).unwrap_or_else(|| then_among_tasks(old, new, tasks)),
    }
}

/// The same for one step.
fn then_in_steps(old: &Happened, new: &Happened) -> Option<Sum> {
    use Happened as H;
    Some(match (old, new) {
        (
            H::StepRenamed {
                step: old, from, ..
            },
            H::StepRenamed { step, to, .. },
        ) if old == step => {
            let (step, from, to) = (*step, from.clone(), to.clone());
            sum(from == to, H::StepRenamed { step, from, to })
        }
        (H::StepAdded { step: old, .. }, H::StepRenamed { step, to, .. }) if old == step => {
            let (step, text) = (*step, to.clone());
            Sum::One(H::StepAdded { step, text })
        }
        (
            H::StepOwner {
                step: old, from, ..
            },
            H::StepOwner { step, text, to, .. },
        ) if old == step => {
            let (step, text, from, to) = (*step, text.clone(), *from, *to);
            sum(
                from == to,
                H::StepOwner {
                    step,
                    text,
                    from,
                    to,
                },
            )
        }
        (
            H::StepDue {
                step: old, from, ..
            },
            H::StepDue { step, text, to, .. },
        ) if old == step => {
            let (step, text, from, to) = (*step, text.clone(), *from, *to);
            sum(
                from == to,
                H::StepDue {
                    step,
                    text,
                    from,
                    to,
                },
            )
        }
        (H::StepDone { step: old, .. }, H::StepReopened { step: new, .. })
        | (H::StepReopened { step: old, .. }, H::StepDone { step: new, .. })
        | (H::StepAdded { step: old, .. }, H::StepRemoved { step: new, .. })
        | (H::StepRemoved { step: old, .. }, H::StepAdded { step: new, .. })
            if old == new =>
        {
            Sum::Nothing
        }
        _ => return None,
    })
}

/// The same for what a task has to do with others, which are the same if they
/// are the same task, whatever its key was.
fn then_among_tasks(old: &Happened, new: &Happened, tasks: &Tasks) -> Sum {
    use Happened as H;
    let task = |key: &Option<KeyIn>| key.as_ref().and_then(|it| tasks.get(it));
    match (old, new) {
        (H::PartAdded { part: old }, H::PartRemoved { part: new })
        | (H::PartRemoved { part: old }, H::PartAdded { part: new })
            if task(old) == task(new) =>
        {
            Sum::Nothing
        }
        (H::Whole { was_part, from, .. }, H::Whole { is_part, to, .. }) => {
            let what = H::Whole {
                was_part: *was_part,
                is_part: *is_part,
                from: *from,
                to: *to,
            };
            sum(task(from) == task(to), what)
        }
        (H::Project { from, .. }, H::Project { to, .. }) => {
            let (from, to) = (*from, *to);
            sum(from == to, H::Project { from, to })
        }
        (
            H::Relation {
                other: old, from, ..
            },
            H::Relation { other, to, .. },
        ) if task(&Some(*old)) == task(&Some(*other)) => {
            let (other, from, to) = (*other, *from, *to);
            sum(from == to, H::Relation { other, from, to })
        }
        _ => Sum::Both,
    }
}
