//! Goals of a quarter and what people say about them. The only place that
//! writes them. Sections 95 to 98 of `docs/ARCHITECTURE.md`. A guest is never
//! told that there are any.

mod check_ins;
mod forget;
mod records;
mod writing;

use inupm_protocol::{Command, GoalId, RecordKey, Scope};
use sqlx::FromRow;
use time::OffsetDateTime;

use crate::{
    docs,
    workspaces::{Change, Step, Stop},
};

pub use check_ins::status_name;
pub use forget::forget_of_tasks;
pub use records::load;

/// Every command about a goal. The others go on to the documents.
pub async fn run(change: &mut Change<'_>, command: &Command) -> Step {
    match command {
        // Before anything else is looked at, also whether the command is valid.
        Command::CreateGoal { .. }
        | Command::ChangeGoal { .. }
        | Command::LinkGoalTask { .. }
        | Command::DeleteGoal { .. }
        | Command::RestoreGoal { .. }
        | Command::CheckInGoal { .. }
        | Command::DeleteCheckIn { .. }
        | Command::RestoreCheckIn { .. }
            if change.is_guest() =>
        {
            Err(Stop::UNAVAILABLE)
        }
        Command::CreateGoal {
            id,
            title,
            owner,
            quarter,
            results,
            projects,
        } => {
            let plan = writing::New {
                title,
                owner: *owner,
                quarter: *quarter,
                results,
                projects,
            };
            writing::create(change, *id, plan).await
        }
        Command::ChangeGoal { goal, change: to } => writing::change(change, *goal, to).await,
        Command::LinkGoalTask {
            goal,
            task,
            is_linked,
        } => writing::link(change, *goal, *task, *is_linked).await,
        Command::DeleteGoal { goal } => writing::delete(change, *goal).await,
        Command::RestoreGoal { goal } => writing::restore(change, *goal).await,
        Command::CheckInGoal {
            id,
            goal,
            status,
            note,
            values,
        } => check_ins::add(change, *id, *goal, *status, (note, values)).await,
        Command::DeleteCheckIn { check_in } => check_ins::delete(change, *check_in).await,
        Command::RestoreCheckIn { check_in } => check_ins::restore(change, *check_in).await,
        other => docs::run(change, other).await,
    }
}

/// A goal as commands look at it.
#[derive(FromRow)]
struct Head {
    deleted_at: Option<OffsetDateTime>,
}

impl Head {
    /// Also a deleted one.
    async fn find(change: &mut Change<'_>, id: GoalId) -> Step<Self> {
        let find = "SELECT deleted_at FROM goals WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        found.ok_or(Stop::UNAVAILABLE)
    }

    async fn living(change: &mut Change<'_>, id: GoalId) -> Step<Self> {
        let goal = Self::find(change, id).await?;
        let is_there = goal.deleted_at.is_none();
        is_there.then_some(goal).ok_or(Stop::UNAVAILABLE)
    }
}

fn note(change: &mut Change<'_>, id: GoalId) {
    change.changed(RecordKey::Goal { id }, Scope::Goals);
}

/// Whether a list has something twice.
pub fn is_double<T: Ord>(list: impl IntoIterator<Item = T>) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    !list.into_iter().all(|it| seen.insert(it))
}
