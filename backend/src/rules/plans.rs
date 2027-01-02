//! What a plan may say. First what holds in any workspace, then what is within
//! reach of whoever saves it.

use std::collections::HashMap;

use inupm_protocol::{
    ConversationId, MemberId, Priority, ProjectId, RuleCondition, RuleDeed, RuleHome, RulePlan,
    RuleTrigger, StageId, TagId, limits,
};
use serde::{Deserialize, Serialize};

use crate::{
    Result,
    chat::Room,
    projects::meanings,
    tasks::Workplace,
    workspaces::{Change, Step, Stop},
};

/// A plan as it is stored, without what has columns of its own.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub trigger: RuleTrigger,
    #[serde(default)]
    pub conditions: Vec<RuleCondition>,
    pub deeds: Vec<RuleDeed>,
}

impl Plan {
    pub fn whole(self, name: String, home: RuleHome) -> RulePlan {
        RulePlan {
            name,
            home,
            trigger: self.trigger,
            conditions: self.conditions,
            deeds: self.deeds,
        }
    }
}

fn valid(is_valid: bool) -> Step {
    is_valid.then_some(()).ok_or(Stop::INVALID)
}

fn reached(is_in_reach: bool) -> Step {
    is_in_reach.then_some(()).ok_or(Stop::UNAVAILABLE)
}

fn line(typed: &str, most: usize) -> Step<String> {
    let line = limits::clean_title(typed);
    valid(!line.is_empty() && limits::fits(&line, most))?;
    Ok(line)
}

fn text(typed: &str) -> Step<String> {
    let text = limits::clean_text(typed);
    valid(!text.is_empty() && limits::fits(text, limits::RULE_TEXT))?;
    Ok(text.to_owned())
}

/// Tidied, if nothing is wrong with it by itself. Returns its name apart.
pub fn clean(plan: &RulePlan) -> Step<(String, Plan)> {
    let name = line(&plan.name, limits::RULE_NAME)?;
    let trigger = clean_trigger(&plan.trigger, plan.home)?;
    let mut has_task = matches!(
        trigger,
        RuleTrigger::Created
            | RuleTrigger::Stage { .. }
            | RuleTrigger::Late
            | RuleTrigger::Tagged { .. }
    );
    let fits = |it: &RuleCondition| match it {
        RuleCondition::Owner { .. } | RuleCondition::Tag { .. } => has_task,
        RuleCondition::Priority { priority } => has_task && *priority != Priority::Unknown,
        RuleCondition::Author { .. } => matches!(trigger, RuleTrigger::Words { .. }),
        RuleCondition::Unknown => false,
    };
    valid(plan.conditions.len() <= limits::RULE_CONDITIONS && plan.conditions.iter().all(fits))?;
    valid((1..=limits::RULE_DEEDS).contains(&plan.deeds.len()))?;
    let mut deeds = Vec::with_capacity(plan.deeds.len());
    for deed in &plan.deeds {
        deeds.push(clean_deed(deed, has_task)?);
        has_task |= matches!(deed, RuleDeed::MakeTask { .. });
    }
    let conditions = plan.conditions.clone();
    Ok((
        name,
        Plan {
            trigger,
            conditions,
            deeds,
        },
    ))
}

fn clean_trigger(trigger: &RuleTrigger, home: RuleHome) -> Step<RuleTrigger> {
    let is_project = matches!(home, RuleHome::Project { .. });
    let is_channel = matches!(home, RuleHome::Channel { .. });
    Ok(match trigger {
        RuleTrigger::Created
        | RuleTrigger::Stage { .. }
        | RuleTrigger::Late
        | RuleTrigger::Tagged { .. }
            if is_project =>
        {
            trigger.clone()
        }
        RuleTrigger::Joined if is_channel => RuleTrigger::Joined,
        RuleTrigger::Words { words } if is_channel => {
            valid((1..=limits::RULE_WORDS).contains(&words.len()))?;
            let words = words.iter().map(|it| line(it, limits::RULE_WORD));
            let words = words.collect::<Step<Vec<_>>>()?;
            valid(words.iter().all(|it| it.contains(char::is_alphanumeric)))?;
            // Heard without regard to capitals, so that makes no other word.
            valid(!crate::goals::is_double(
                words.iter().map(|it| it.to_lowercase()),
            ))?;
            RuleTrigger::Words { words }
        }
        &RuleTrigger::Time { days, minute } if is_project || is_channel => {
            valid((1..=127).contains(&days))?;
            RuleTrigger::Time { days, minute }
        }
        _ => return Err(Stop::INVALID),
    })
}

fn clean_deed(deed: &RuleDeed, has_task: bool) -> Step<RuleDeed> {
    Ok(match deed {
        RuleDeed::Post {
            conversation,
            text: typed,
        } => RuleDeed::Post {
            conversation: *conversation,
            text: text(typed)?,
        },
        RuleDeed::MakeTask {
            project,
            title,
            owner,
        } => RuleDeed::MakeTask {
            project: *project,
            title: line(title, limits::RULE_TITLE)?,
            owner: *owner,
        },
        RuleDeed::Ask { member, title } => RuleDeed::Ask {
            member: *member,
            title: line(title, limits::RULE_TITLE)?,
        },
        RuleDeed::Tell {
            member,
            text: typed,
        } => RuleDeed::Tell {
            member: *member,
            text: text(typed)?,
        },
        RuleDeed::Assign { .. } | RuleDeed::SetStage { .. } | RuleDeed::AddTag { .. }
            if has_task =>
        {
            deed.clone()
        }
        _ => return Err(Stop::INVALID),
    })
}

/// Names everything as the rest of this batch means it.
pub fn mean(change: &Change<'_>, plan: &mut Plan) {
    if let RuleTrigger::Tagged { tag } = &mut plan.trigger {
        *tag = change.meant_tag(*tag);
    }
    for condition in &mut plan.conditions {
        if let RuleCondition::Tag { tag } = condition {
            *tag = change.meant_tag(*tag);
        }
    }
    for deed in &mut plan.deeds {
        match deed {
            RuleDeed::Post { conversation, .. } => *conversation = change.meant(*conversation),
            RuleDeed::AddTag { tag } => *tag = change.meant_tag(*tag),
            _ => {}
        }
    }
}

/// Whether whoever saves it may do all that it does. What `old` names in the
/// same place is not looked at again, or nobody could repair the rest of it.
pub async fn check_reach(
    change: &mut Change<'_>,
    plan: &Plan,
    home: RuleHome,
    old: Option<(&Plan, RuleHome)>,
) -> Step {
    let same_home = old.filter(|it| it.1 == home);
    if same_home.is_none_or(|it| it.0.trigger != plan.trigger) {
        match plan.trigger {
            RuleTrigger::Stage { stage } => check_stage(change, project_in(home), stage).await?,
            RuleTrigger::Tagged { tag } => check_tag(change, tag).await?,
            _ => {}
        }
    }
    let mut people = Vec::new();
    for (ix, condition) in plan.conditions.iter().enumerate() {
        if old.is_some_and(|(old, _)| old.conditions.get(ix) == Some(condition)) {
            continue;
        }
        match condition {
            RuleCondition::Owner { member } | RuleCondition::Author { member } => {
                people.push(*member);
            }
            RuleCondition::Tag { tag } => check_tag(change, *tag).await?,
            RuleCondition::Priority { .. } | RuleCondition::Unknown => {}
        }
    }
    // The project of the task that a deed is about, now and before.
    let mut about = project_in(home);
    let mut about_then = old.and_then(|(_, home)| project_in(home));
    for (ix, deed) in plan.deeds.iter().enumerate() {
        let then = old.and_then(|(old, _)| old.deeds.get(ix));
        if let Some(RuleDeed::MakeTask { project, .. }) = then {
            about_then = Some(*project);
        }
        match deed {
            RuleDeed::Post { conversation, .. } => {
                let is_known = matches!(then, Some(RuleDeed::Post { conversation: it, .. })
                    if it == conversation);
                if !is_known {
                    check_post(change, *conversation).await?;
                }
            }
            RuleDeed::MakeTask { project, owner, .. } => {
                let (place, person) = match then {
                    Some(RuleDeed::MakeTask { project, owner, .. }) => (Some(project), Some(owner)),
                    _ => (None, None),
                };
                if place != Some(project) {
                    Workplace::find(change, *project).await?;
                }
                if person != Some(owner) {
                    people.push(*owner);
                }
                about = Some(*project);
            }
            RuleDeed::SetStage { stage } => {
                if then != Some(deed) || about != about_then {
                    check_stage(change, about, *stage).await?;
                }
            }
            RuleDeed::AddTag { tag } if then != Some(deed) => check_tag(change, *tag).await?,
            RuleDeed::Assign { member } if then != Some(deed) => people.push(*member),
            RuleDeed::Ask { member, .. } | RuleDeed::Tell { member, .. } => {
                let is_known = match then {
                    Some(RuleDeed::Ask { member: it, .. } | RuleDeed::Tell { member: it, .. }) => {
                        it == member
                    }
                    _ => false,
                };
                if !is_known {
                    people.push(*member);
                }
            }
            RuleDeed::AddTag { .. } | RuleDeed::Assign { .. } | RuleDeed::Unknown => {}
        }
    }
    check_people(change, people).await
}

fn project_in(home: RuleHome) -> Option<ProjectId> {
    match home {
        RuleHome::Project { project } => Some(project),
        RuleHome::Channel { .. } | RuleHome::Unknown => None,
    }
}

async fn check_post(change: &mut Change<'_>, conversation: ConversationId) -> Step {
    reached(Room::find(change, conversation).await?.may_post())
}

async fn check_stage(change: &mut Change<'_>, project: Option<ProjectId>, stage: StageId) -> Step {
    let is_there = "
        SELECT EXISTS (
            SELECT 1 FROM stages
            WHERE workspace_id = $1 AND project_id = $2 AND id = $3 AND deleted_at IS NULL
        )
    ";
    let query = sqlx::query_scalar(is_there).bind(change.workspace_id());
    let query = query.bind(project.map(i64::from)).bind(i64::from(stage));
    reached(query.fetch_one(&mut *change.conn).await?)
}

async fn check_tag(change: &mut Change<'_>, tag: TagId) -> Step {
    let tag = i64::from(tag);
    let means = meanings(change, &[tag]).await?;
    reached(means.get(&tag).is_some_and(|it| it.keeper_id.is_none()))
}

/// Also those who do not work here any more.
async fn check_people(change: &mut Change<'_>, mut people: Vec<MemberId>) -> Step {
    people.sort_unstable();
    people.dedup();
    let count = "
        SELECT count(*) = cardinality($2::bigint[]) FROM members
        WHERE workspace_id = $1 AND id = ANY($2)
    ";
    let people: Vec<_> = people.into_iter().map(i64::from).collect();
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    reached(query.bind(people).fetch_one(&mut *change.conn).await?)
}

/// The status that each of these means now: itself, or the one that its tasks
/// got when it was deleted.
pub async fn stage_meanings(change: &mut Change<'_>, stages: &[i64]) -> Result<HashMap<i64, i64>> {
    if stages.is_empty() {
        return Ok(HashMap::new());
    }
    let meanings = "
        WITH RECURSIVE way (of, id) AS (
            SELECT id, id FROM unnest($2::bigint[]) AS id
            UNION
            SELECT way.of, s.replaced_by FROM way
                JOIN stages s ON s.workspace_id = $1 AND s.id = way.id
            WHERE s.replaced_by IS NOT NULL
        )
        SELECT way.of, s.id FROM way JOIN stages s ON s.workspace_id = $1 AND s.id = way.id
        WHERE s.deleted_at IS NULL
    ";
    let query = sqlx::query_as(meanings).bind(change.workspace_id());
    let found = query.bind(stages).fetch_all(&mut *change.conn).await?;
    Ok(found.into_iter().collect())
}
