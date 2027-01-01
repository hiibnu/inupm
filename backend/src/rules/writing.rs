//! Commands about rules. Nothing of what a rule does happens here.

use inupm_protocol::{Audited, RecordKey, RuleId, RulePlan, limits};
use sqlx::types::Json;

use super::{Row, clock, columns, may_save, plans, plans::Plan};
use crate::{
    Result, audit,
    projects::is_room,
    tasks::RESTORE_DAYS,
    workspaces::{Change, Step, Stop},
};

fn allowed(is_allowed: bool) -> Step {
    is_allowed.then_some(()).ok_or(Stop::UNAVAILABLE)
}

pub async fn create(change: &mut Change<'_>, id: RuleId, plan: &RulePlan) -> Step {
    let (name, mut stored) = plans::clean(plan)?;
    plans::mean(change, &mut stored);
    allowed(may_save(change, plan.home).await?)?;
    plans::check_reach(change, &stored, plan.home, None).await?;
    let taken = "SELECT EXISTS (SELECT 1 FROM rules WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar::<_, bool>(taken).bind(change.workspace_id());
    let is_taken = query.bind(i64::from(id)).fetch_one(&mut *change.conn);
    allowed(!is_taken.await?)?;
    has_room(change).await?;
    let insert = "
        INSERT INTO rules
            (workspace_id, id, name, conversation_id, project_id, plan, made_by, made_at, runs_as)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $7)
    ";
    let (conversation, project) = columns(plan.home);
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(&name);
    let query = query.bind(conversation.map(i64::from));
    let query = query.bind(project.map(i64::from)).bind(Json(&stored));
    let query = query.bind(i64::from(change.me)).bind(change.now);
    query.execute(&mut *change.conn).await?;
    clock::begin(change, id.into(), &stored.trigger, plan.home).await?;
    change.created(RecordKey::Rule { id }, plan.home.scope());
    let what = Audited::RuleMade {
        rule: id,
        name: Some(name),
    };
    audit::note_rule(change, plan.home.scope(), what).await?;
    Ok(())
}

pub async fn change(change: &mut Change<'_>, id: RuleId, plan: &RulePlan) -> Step {
    let (name, mut stored) = plans::clean(plan)?;
    plans::mean(change, &mut stored);
    let (rule, old) = living(change, id).await?;
    let home = rule.home()?;
    allowed(may_save(change, home).await? && may_save(change, plan.home).await?)?;
    plans::check_reach(change, &stored, plan.home, Some((&old, home))).await?;
    let me = i64::from(change.me);
    let is_same_plan = rule.name == name && home == plan.home && old == stored;
    let update = "
        UPDATE rules SET name = $3, conversation_id = $4, project_id = $5, plan = $6, runs_as = $7,
            last_run_id = CASE WHEN $8 THEN NULL ELSE last_run_id END
        WHERE workspace_id = $1 AND id = $2
    ";
    let has_moved = home != plan.home;
    let (conversation, project) = columns(plan.home);
    let query = sqlx::query(update)
        .bind(change.workspace_id())
        .bind(rule.id);
    let query = query.bind(&name).bind(conversation.map(i64::from));
    let query = query.bind(project.map(i64::from)).bind(Json(&stored));
    let query = query.bind(me).bind(has_moved);
    query.execute(&mut *change.conn).await?;
    if has_moved {
        // They hold words that were only for those in the old home.
        let forget = "DELETE FROM rule_runs WHERE workspace_id = $1 AND rule_id = $2";
        let query = sqlx::query(forget).bind(change.workspace_id());
        query.bind(rule.id).execute(&mut *change.conn).await?;
    }
    clock::begin(change, rule.id, &stored.trigger, plan.home).await?;
    if !is_same_plan || rule.runs_as != me {
        change.moved(rule.key()?, home.scope(), plan.home.scope());
        let what = Audited::RuleChanged {
            rule: id,
            name: Some(name),
        };
        audit::note_rule(change, plan.home.scope(), what).await?;
    }
    Ok(())
}

pub async fn switch(change: &mut Change<'_>, id: RuleId, is_on: bool) -> Step {
    let (rule, plan) = living(change, id).await?;
    let home = rule.home()?;
    allowed(may_save(change, home).await?)?;
    if rule.is_on == is_on {
        return Ok(());
    }
    let update = "UPDATE rules SET is_on = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(rule.id).bind(is_on);
    query.execute(&mut *change.conn).await?;
    clock::begin(change, rule.id, &plan.trigger, home).await?;
    change.changed(rule.key()?, home.scope());
    let what = Audited::RuleSwitched {
        rule: id,
        name: Some(rule.name),
        is_on,
    };
    audit::note_rule(change, home.scope(), what).await?;
    Ok(())
}

/// Somebody has to be able to clear up in an archived home, so seeing it is
/// enough.
pub async fn delete(change: &mut Change<'_>, id: RuleId) -> Step {
    let rule = Row::find(change, id.into()).await?;
    let scope = rule.scope()?;
    allowed(change.sees(scope).await?)?;
    if rule.deleted_at.is_some() {
        return Ok(());
    }
    let update = "UPDATE rules SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(rule.id).bind(change.now);
    query.execute(&mut *change.conn).await?;
    clock::forget_heard(change, rule.id).await?;
    change.removed(rule.key()?, scope);
    let what = Audited::RuleDeleted {
        rule: id,
        name: Some(rule.name),
    };
    audit::note_rule(change, scope, what).await?;
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: RuleId) -> Step {
    let rule = Row::find(change, id.into()).await?;
    let home = rule.home()?;
    allowed(may_save(change, home).await?)?;
    let Some(deleted_at) = rule.deleted_at else {
        return Ok(());
    };
    let Some(Json(plan)) = &rule.plan else {
        return Err(Stop::UNAVAILABLE);
    };
    allowed(change.now - deleted_at <= RESTORE_DAYS)?;
    has_room(change).await?;
    let update = "UPDATE rules SET deleted_at = NULL WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    query.bind(rule.id).execute(&mut *change.conn).await?;
    clock::begin(change, rule.id, &plan.trigger, home).await?;
    change.created(rule.key()?, home.scope());
    let what = Audited::RuleMade {
        rule: id,
        name: Some(rule.name),
    };
    audit::note_rule(change, home.scope(), what).await?;
    Ok(())
}

async fn living(change: &mut Change<'_>, id: RuleId) -> Step<(Row, Plan)> {
    let mut rule = Row::find(change, id.into()).await?;
    let plan = rule.plan.take().filter(|_| rule.deleted_at.is_none());
    let Json(plan) = plan.ok_or(Stop::UNAVAILABLE)?;
    Ok((rule, plan))
}

async fn has_room(change: &mut Change<'_>) -> Step {
    let count = "SELECT count(*) FROM rules WHERE workspace_id = $1 AND deleted_at IS NULL";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let count: Result<i64, _> = query.fetch_one(&mut *change.conn).await;
    is_room(count?, limits::RULES)
}
