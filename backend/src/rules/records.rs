//! Rules and their runs as readers get them, and their names for everything
//! that they did.

use std::collections::{BTreeSet, HashMap};

use inupm_protocol::{
    ByRule, Record, Rule, RuleId, RuleRun, RunOutcome, RunSubject, Scope, WorkspaceId,
};
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;

use super::{home, plans::Plan};
use crate::{Error, Result, workspaces::timestamp};

/// By the ID of each rule.
pub type Names = HashMap<i64, String>;

/// What rules are called now, also deleted ones: one query for all records of
/// one kind, and none if no rule had to do with them.
pub async fn names(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: impl IntoIterator<Item = i64>,
) -> Result<Names> {
    let ids: BTreeSet<_> = ids.into_iter().collect();
    if ids.is_empty() {
        return Ok(Names::new());
    }
    let names = "SELECT id, name FROM rules WHERE workspace_id = $1 AND id = ANY($2)";
    let query = sqlx::query_as(names).bind(i64::from(workspace));
    let query = query.bind(ids.into_iter().collect::<Vec<_>>());
    Ok(query.fetch_all(conn).await?.into_iter().collect())
}

/// The rule in a column next to whoever it ran as.
pub fn named(names: &Names, id: Option<i64>) -> Result<Option<ByRule>> {
    let Some(id) = id else {
        return Ok(None);
    };
    let name = names.get(&id).ok_or(Error::Bug("a rule without a name"))?;
    Ok(Some(ByRule {
        id: id.try_into()?,
        name: name.clone(),
    }))
}

#[derive(FromRow)]
struct RunRow {
    id: i64,
    ran_at: OffsetDateTime,
    subject: Json<RunSubject>,
    outcome: Json<RunOutcome>,
}

#[derive(FromRow)]
struct RuleRow {
    id: i64,
    name: String,
    conversation_id: Option<i64>,
    project_id: Option<i64>,
    plan: Json<Plan>,
    made_by: i64,
    made_at: OffsetDateTime,
    runs_as: i64,
    is_on: bool,
    last_run_id: Option<i64>,
}

/// These rules, and all of these conversations and projects. Only what is
/// there.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    ids: &[i64],
    [conversations, projects]: [&[i64]; 2],
) -> Result<Vec<Record>> {
    if [ids, conversations, projects]
        .iter()
        .all(|it| it.is_empty())
    {
        return Ok(Vec::new());
    }
    let find = "
        SELECT id, name, conversation_id, project_id, plan, made_by, made_at, runs_as, is_on,
            last_run_id
        FROM rules
        WHERE workspace_id = $1 AND deleted_at IS NULL
            AND (id = ANY($2) OR conversation_id = ANY($3) OR project_id = ANY($4))
        ORDER BY id
    ";
    let query = sqlx::query_as::<_, RuleRow>(find).bind(i64::from(workspace));
    let query = query.bind(ids).bind(conversations).bind(projects);
    let rows = query.fetch_all(conn).await?.into_iter();
    let records = rows.map(|row| {
        let id = RuleId::try_from(row.id)?;
        let home = home(row.conversation_id, row.project_id)?;
        Ok(Record::Rule(Rule {
            id,
            plan: row.plan.0.whole(row.name, home),
            by: row.made_by.try_into()?,
            at: timestamp(row.made_at),
            runs_as: row.runs_as.try_into()?,
            is_on: row.is_on,
            last_run: row.last_run_id.map(TryInto::try_into).transpose()?,
        }))
    });
    records.collect()
}

/// Where a rule is, if it is there.
pub async fn scope_of(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    rule: RuleId,
) -> Result<Option<Scope>> {
    let find = "
        SELECT conversation_id, project_id FROM rules
        WHERE workspace_id = $1 AND id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (Option<i64>, Option<i64>)>(find).bind(i64::from(workspace));
    let found = query.bind(i64::from(rule)).fetch_optional(conn).await?;
    let found = found.map(|(conversation, project)| Ok(home(conversation, project)?.scope()));
    found.transpose()
}

/// All that is kept of what a rule did, the newest first.
pub async fn runs(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    rule: RuleId,
) -> Result<Vec<RuleRun>> {
    let find = "
        SELECT id, ran_at, subject, outcome FROM rule_runs
        WHERE workspace_id = $1 AND rule_id = $2 ORDER BY id DESC
    ";
    let query = sqlx::query_as::<_, RunRow>(find).bind(i64::from(workspace));
    let rows = query.bind(i64::from(rule)).fetch_all(conn).await?;
    let runs = rows.into_iter().map(|row| {
        Ok(RuleRun {
            id: row.id.try_into()?,
            rule,
            at: timestamp(row.ran_at),
            subject: row.subject.0,
            outcome: row.outcome.0,
        })
    });
    runs.collect()
}
