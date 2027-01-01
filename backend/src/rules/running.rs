//! How a rule answers what it heard: in a change of its own, as whoever saved it
//! last.

use inupm_protocol::{RunOutcome, RunSubject, limits};
use serde::Serialize;
use sqlx::types::Json;

use super::{Row, clock, deeds, may_save, words::About};
use crate::{
    Result, inbox,
    workspaces::{Acting, Change, Step},
};

/// Why a rule was kept from acting.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stopped {
    /// It would go round in a circle, or through too many rules.
    Circle,
    TooOften,
}

/// As it is stored. `why` is only for the server, and no reader looks at it.
#[derive(Serialize)]
struct Stored<'a> {
    #[serde(flatten)]
    outcome: &'a RunOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<Stopped>,
}

type Call = (i64, Json<RunSubject>, Vec<i64>);

/// Answers one call, which goes with that.
pub async fn answer(change: &mut Change<'_>, call: i64) -> Step {
    let take = "
        DELETE FROM rule_calls WHERE workspace_id = $1 AND id = $2
        RETURNING rule_id, subject, chain
    ";
    let query = sqlx::query_as::<_, Call>(take).bind(change.workspace_id());
    let query = query.bind(call);
    let (rule, Json(subject), mut chain) = query.fetch_one(&mut *change.conn).await?;
    let rule = Row::find(change, rule).await?;
    let (Some(Json(plan)), true) = (&rule.plan, rule.is_awake) else {
        return Ok(());
    };
    let home = rule.home()?;
    if !may_save(change, home).await? {
        return Ok(());
    }
    let Some(about) = About::find(change, home, subject).await? else {
        return Ok(());
    };
    if !about.holds(change, &plan.conditions).await? {
        return Ok(());
    }
    let why = if chain.contains(&rule.id) || chain.len() >= limits::RULE_CHAIN {
        Some(Stopped::Circle)
    } else if is_too_often(change, rule.id).await? {
        Some(Stopped::TooOften)
    } else {
        None
    };
    if let Some(why) = why {
        if !was_stopped(change, rule.id, why).await? {
            note_run(change, &rule, subject, &RunOutcome::Stopped, Some(why)).await?;
        }
        if matches!(why, Stopped::TooOften) {
            // All that it heard up to now would end here, one after the other.
            clock::forget_heard(change, rule.id).await?;
        }
        return Ok(());
    }
    chain.push(rule.id);
    change.acting = Some(Acting { id: rule.id, chain });
    let (steps, told) = deeds::act(change, home, &plan.deeds, &about).await?;
    let run = note_run(change, &rule, subject, &RunOutcome::Did { steps }, None).await?;
    Ok(inbox::told_by_rule(change, run, subject, &told).await?)
}

async fn is_too_often(change: &mut Change<'_>, rule: i64) -> Result<bool> {
    let count = "
        SELECT count(*) >= $4 FROM rule_runs
        WHERE workspace_id = $1 AND rule_id = $2 AND ran_at > $3 - interval '1 minute'
    ";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let query = query.bind(rule).bind(change.now);
    let query = query.bind(i64::from(limits::RULE_RUNS_A_MINUTE));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Whether a run says so already, for the same reason and not long ago.
async fn was_stopped(change: &mut Change<'_>, rule: i64, why: Stopped) -> Result<bool> {
    let was_stopped = "
        SELECT EXISTS (
            SELECT 1 FROM rule_runs
            WHERE workspace_id = $1 AND rule_id = $2 AND ran_at > $3 - interval '1 minute'
                AND outcome -> 'why' = $4
        )
    ";
    let query = sqlx::query_scalar(was_stopped).bind(change.workspace_id());
    let query = query.bind(rule).bind(change.now).bind(Json(why));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Writes a run down, and forgets the oldest ones. Returns its ID.
async fn note_run(
    change: &mut Change<'_>,
    rule: &Row,
    subject: RunSubject,
    outcome: &RunOutcome,
    why: Option<Stopped>,
) -> Result<i64> {
    let insert = "
        INSERT INTO rule_runs (workspace_id, rule_id, ran_at, subject, outcome)
        VALUES ($1, $2, $3, $4, $5) RETURNING id
    ";
    let query = sqlx::query_scalar(insert).bind(change.workspace_id());
    let query = query.bind(rule.id).bind(change.now).bind(Json(subject));
    let query = query.bind(Json(Stored { outcome, why }));
    let run: i64 = query.fetch_one(&mut *change.conn).await?;
    let last = "UPDATE rules SET last_run_id = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(last).bind(change.workspace_id());
    query
        .bind(rule.id)
        .bind(run)
        .execute(&mut *change.conn)
        .await?;
    let forget = "
        DELETE FROM rule_runs WHERE workspace_id = $1 AND rule_id = $2 AND id <= (
            SELECT id FROM rule_runs WHERE workspace_id = $1 AND rule_id = $2
            ORDER BY id DESC OFFSET $3 LIMIT 1
        )
    ";
    let query = sqlx::query(forget).bind(change.workspace_id());
    let query = query.bind(rule.id).bind(i64::try_from(limits::RULE_RUNS)?);
    query.execute(&mut *change.conn).await?;
    change.changed(rule.key()?, rule.scope()?);
    Ok(run)
}
