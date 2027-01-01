//! Leave: what somebody may ask for beside what they have, and the days on
//! which others see them away. Section 113 of `docs/ARCHITECTURE.md`.

use std::collections::HashMap;

use inupm_protocol::{
    ApprovalId, Away, Day, Leave, LeaveProblem, LeaveType, MemberId, RecordKey, Scope, WorkspaceId,
    limits,
};
use sqlx::PgConnection;

use crate::{
    Result,
    workspaces::{Change, Step, Stop, word},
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
    refuse(leave.problem(&[]))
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
    refuse(leave.problem(&others))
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
