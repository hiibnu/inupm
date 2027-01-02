//! Leave: what somebody may ask for beside what they have, and the days on
//! which others see them away. Section 113 of `docs/ARCHITECTURE.md`.

use std::collections::HashMap;

use inupm_protocol::{
    ApprovalId, Away, Day, Holiday, Leave, LeaveProblem, LeaveRules, LeaveType, MemberId,
    RecordKey, Scope, WorkspaceId, limits,
};
use sqlx::PgConnection;

use crate::{
    Result,
    workspaces::{Change, Step, Stop, is_manager, title, word},
};

/// As the columns `from_day`, `to_day`, and `leave_type` have them.
pub fn read(from: Option<i32>, to: Option<i32>, leave: Option<&str>) -> Result<Option<Leave>> {
    let (Some(from), Some(to)) = (from, to) else {
        return Ok(None);
    };
    Ok(Some(Leave {
        from: Day::try_from(from)?,
        to: Day::try_from(to)?,
        leave: leave.map(word).transpose()?,
    }))
}

/// The word of the database.
pub fn type_word(leave: LeaveType) -> Step<&'static str> {
    Ok(match leave {
        LeaveType::Annual => "annual",
        LeaveType::Sick => "sick",
        LeaveType::Permit => "permit",
        LeaveType::Unpaid => "unpaid",
        LeaveType::Unknown => return Err(Stop::UNSUPPORTED),
    })
}

/// What is wrong with it whatever else the person has.
pub fn is_possible(leave: Leave) -> Step {
    let rules = LeaveRules {
        quota: u32::MAX,
        ..LeaveRules::default()
    };
    refuse(leave.problem(&[], rules))
}

fn refuse(problem: Option<LeaveProblem>) -> Step {
    match problem {
        None => Ok(()),
        Some(LeaveProblem::WrongDays | LeaveProblem::TooLong | LeaveProblem::NoWorkDay) => {
            Err(Stop::INVALID)
        }
        Some(LeaveProblem::Clash) => Err(Stop::TAKEN),
        Some(LeaveProblem::NoneLeft) => Err(Stop::FULL),
    }
}

/// Whether it fits beside the others of its person: those that wait and those
/// that are approved.
pub async fn check(change: &mut Change<'_>, of: MemberId, id: ApprovalId, leave: Leave) -> Step {
    let others = "
        SELECT q.from_day, q.to_day, q.leave_type FROM approvals q
        WHERE q.workspace_id = $1 AND q.asked_by = $2 AND q.id <> $3 AND q.kind = 'leave'
            AND NOT q.is_withdrawn AND NOT EXISTS (
                SELECT 1 FROM approval_people p
                WHERE p.workspace_id = q.workspace_id AND p.approval_id = q.id
                    AND p.is_yes IS false
            )
    ";
    let query = sqlx::query_as::<_, (Option<i32>, Option<i32>, Option<String>)>(others);
    let query = query.bind(change.workspace_id()).bind(i64::from(of));
    let rows = query.bind(i64::from(id)).fetch_all(&mut *change.conn);
    let rows = rows.await?.into_iter();
    let others = rows.filter_map(|(from, to, word)| read(from, to, word.as_deref()).transpose());
    let others = others.collect::<Result<Vec<_>>>()?;
    let quota = "SELECT leave_quota FROM members WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query_scalar::<_, Option<i32>>(quota).bind(change.workspace_id());
    let quota = query
        .bind(i64::from(of))
        .fetch_one(&mut *change.conn)
        .await?;
    let quota = quota.map(u32::try_from).transpose()?;
    let days = holidays(change.conn, change.workspace).await?;
    let days: Vec<_> = days.iter().map(|it| it.day).collect();
    let rules = LeaveRules {
        holidays: &days,
        quota: quota.unwrap_or(limits::ANNUAL_LEAVE),
    };
    refuse(leave.problem(&others, rules))
}

/// The days on which nobody works, the earliest first.
pub async fn holidays(conn: &mut PgConnection, workspace: WorkspaceId) -> Result<Vec<Holiday>> {
    let find = "SELECT day, name FROM holidays WHERE workspace_id = $1 ORDER BY day";
    let query = sqlx::query_as::<_, (i32, String)>(find).bind(i64::from(workspace));
    let rows = query.fetch_all(conn).await?.into_iter();
    rows.map(|(day, name)| {
        let day = Day::try_from(day)?;
        Ok(Holiday { day, name })
    })
    .collect()
}

pub async fn set_holiday(change: &mut Change<'_>, day: Day, name: Option<&str>) -> Step {
    let name = name.map(|it| title(it, limits::HOLIDAY_NAME)).transpose()?;
    if !is_manager(change.access) {
        return Err(Stop::UNAVAILABLE);
    }
    let Some(name) = name else {
        let delete = "DELETE FROM holidays WHERE workspace_id = $1 AND day = $2";
        let query = sqlx::query(delete).bind(change.workspace_id());
        let done = query.bind(day.get()).execute(&mut *change.conn).await?;
        note_rules(change, done.rows_affected());
        return Ok(());
    };
    let others = "SELECT count(*) FROM holidays WHERE workspace_id = $1 AND day <> $2";
    let query = sqlx::query_scalar::<_, i64>(others).bind(change.workspace_id());
    let others = query.bind(day.get()).fetch_one(&mut *change.conn).await?;
    if usize::try_from(others)? >= limits::HOLIDAYS {
        return Err(Stop::FULL);
    }
    let write = "
        INSERT INTO holidays (workspace_id, day, name) VALUES ($1, $2, $3)
        ON CONFLICT (workspace_id, day) DO UPDATE SET name = excluded.name
            WHERE holidays.name <> excluded.name
    ";
    let query = sqlx::query(write).bind(change.workspace_id());
    let query = query.bind(day.get()).bind(name);
    let done = query.execute(&mut *change.conn).await?;
    note_rules(change, done.rows_affected());
    Ok(())
}

fn note_rules(change: &mut Change<'_>, changed: u64) {
    if changed > 0 {
        change.changed(RecordKey::Workspace, Scope::Workspace);
    }
}

pub async fn set_quota(change: &mut Change<'_>, member: MemberId, days: Option<u32>) -> Step {
    if days.is_some_and(|it| it > limits::LEAVE_QUOTA) {
        return Err(Stop::INVALID);
    }
    if !is_manager(change.access) {
        return Err(Stop::UNAVAILABLE);
    }
    let known = "
        SELECT leave_quota FROM members WHERE workspace_id = $1 AND id = $2 AND is_active
    ";
    let query = sqlx::query_scalar::<_, Option<i32>>(known).bind(change.workspace_id());
    let query = query.bind(i64::from(member));
    let known = query.fetch_optional(&mut *change.conn).await?;
    let known = known.ok_or(Stop::UNAVAILABLE)?;
    let days = days.map(i32::try_from).transpose()?;
    if days != known {
        let update = "UPDATE members SET leave_quota = $3 WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query(update).bind(change.workspace_id());
        let query = query.bind(i64::from(member)).bind(days);
        query.execute(&mut *change.conn).await?;
        change.changed(RecordKey::Member { id: member }, Scope::Workspace);
    }
    Ok(())
}

/// Sends everyone again who has a quota of their own, after somebody began or
/// ceased to run the workspace. They learn or forget it that way.
pub async fn tell_quotas_again(change: &mut Change<'_>) -> Step {
    let find = "SELECT id FROM members WHERE workspace_id = $1 AND leave_quota IS NOT NULL";
    let query = sqlx::query_scalar::<_, i64>(find).bind(change.workspace_id());
    for id in query.fetch_all(&mut *change.conn).await? {
        let id = MemberId::try_from(id)?;
        change.changed(RecordKey::Member { id }, Scope::Workspace);
    }
    Ok(())
}

/// The next days on which members are away: all of them, or only some.
pub async fn away(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    members: Option<&[i64]>,
) -> Result<HashMap<i64, Vec<Away>>> {
    let find = "
        SELECT member_id, from_day, to_day FROM leaves_ahead
        WHERE workspace_id = $1 AND ($2::bigint[] IS NULL OR member_id = ANY($2))
        ORDER BY member_id, from_day
    ";
    let query = sqlx::query_as::<_, (i64, i32, i32)>(find).bind(i64::from(workspace));
    let mut away = HashMap::<_, Vec<_>>::new();
    for (member, from, to) in query.bind(members).fetch_all(conn).await? {
        let of = away.entry(member).or_default();
        if of.len() < limits::AWAY {
            of.push(Away {
                from: from.try_into()?,
                to: to.try_into()?,
            });
        }
    }
    Ok(away)
}

/// Sends everyone again who is away soon, after somebody became a guest or is
/// one no more. They forget or learn it that way.
pub async fn tell_away_again(change: &mut Change<'_>) -> Step {
    let find = "SELECT DISTINCT member_id FROM leaves_ahead WHERE workspace_id = $1";
    let query = sqlx::query_scalar::<_, i64>(find).bind(change.workspace_id());
    for id in query.fetch_all(&mut *change.conn).await? {
        let id = MemberId::try_from(id)?;
        change.changed(RecordKey::Member { id }, Scope::Workspace);
    }
    Ok(())
}
