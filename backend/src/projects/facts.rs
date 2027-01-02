//! Who a project is for, what kind of work it is, when it should be done, and how
//! people say it goes. Section 112 of `docs/ARCHITECTURE.md`. Guests are told none of it.

use inupm_protocol::{ProjectFacts, ProjectField, ProjectId, RecordKey, Scope};
use time::Date;

use crate::{
    Result,
    goals::status_name,
    tasks::{date, day},
    workspaces::{Change, Step, Stop, word},
};

/// As the columns `client`, `category`, `deadline`, and `health` have them.
pub type Row = (String, String, Option<Date>, Option<String>);

pub fn read((client, category, deadline, health): Row) -> Result<ProjectFacts> {
    Ok(ProjectFacts {
        client,
        category,
        deadline: deadline.map(day).transpose()?,
        health: health.as_deref().map(word).transpose()?,
    })
}

/// `to` is clean, and `only_if` is about the same thing.
pub async fn set(
    change: &mut Change<'_>,
    id: ProjectId,
    to: &ProjectField,
    only_if: Option<&ProjectField>,
) -> Step {
    let find = "
        SELECT client, category, deadline, health FROM projects
        WHERE workspace_id = $1 AND id = $2 AND keeper_id IS NULL AND NOT is_archived
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let found = query.fetch_optional(&mut *change.conn).await?;
    let found = found.filter(|_| !change.is_guest());
    let mut facts = read(found.ok_or(Stop::UNAVAILABLE)?)?;
    let now = facts.now(to).ok_or(Stop::UNSUPPORTED)?;
    if *to == now || only_if.is_some_and(|it| *it != now) {
        return Ok(());
    }
    facts.take(to);
    let update = "
        UPDATE projects SET client = $3, category = $4, deadline = $5, health = $6
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(facts.client);
    let query = query.bind(facts.category);
    let query = query.bind(facts.deadline.map(date).transpose()?);
    let query = query.bind(facts.health.map(status_name).transpose()?);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Project { id }, Scope::Project { id });
    Ok(())
}

/// Sends every project again that says something, after somebody became a guest
/// or is one no more. They forget or learn it that way. Which of them they see
/// is known only after the last command of the batch, so nothing is left out.
pub async fn tell_again(change: &mut Change<'_>) -> Step {
    let find = "
        SELECT id FROM projects
        WHERE workspace_id = $1 AND keeper_id IS NULL
            AND (client <> '' OR category <> '' OR deadline IS NOT NULL OR health IS NOT NULL)
    ";
    let query = sqlx::query_scalar::<_, i64>(find).bind(change.workspace_id());
    for id in query.fetch_all(&mut *change.conn).await? {
        let id = ProjectId::try_from(id)?;
        change.changed(RecordKey::Project { id }, Scope::Project { id });
    }
    Ok(())
}
