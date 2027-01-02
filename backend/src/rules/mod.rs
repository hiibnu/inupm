//! Rules: when something happens, do something. The only place that writes
//! them, hears for them, and lets them act. Sections 100 to 105 of
//! `docs/ARCHITECTURE.md`.

mod clock;
mod deeds;
mod hearing;
mod plans;
mod records;
mod running;
mod words;
mod writing;

use inupm_protocol::{Command, ConversationId, ProjectId, RecordKey, RuleHome, RuleId, Scope};
use sqlx::{FromRow, types::Json};
use time::OffsetDateTime;

use crate::{
    Error, Result,
    chat::Room,
    goals,
    workspaces::{Change, Step, Stop},
};

pub use clock::{look_at_clock, settle};
pub use hearing::{hear_arrivals, hear_message, hear_new, hear_stage, hear_tag};
pub use records::{Names, load, named, names, runs, scope_of};
pub use running::answer;

/// Every command about a rule. The others go on to the goals.
pub async fn run(change: &mut Change<'_>, command: &Command) -> Step {
    match command {
        // Before anything else is looked at, also whether the plan is valid.
        Command::CreateRule { .. }
        | Command::ChangeRule { .. }
        | Command::SwitchRule { .. }
        | Command::DeleteRule { .. }
        | Command::RestoreRule { .. }
            if change.is_guest() =>
        {
            Err(Stop::UNAVAILABLE)
        }
        Command::CreateRule { id, plan } => writing::create(change, *id, plan).await,
        Command::ChangeRule { rule, plan } => writing::change(change, *rule, plan).await,
        Command::SwitchRule { rule, is_on } => writing::switch(change, *rule, *is_on).await,
        Command::DeleteRule { rule } => writing::delete(change, *rule).await,
        Command::RestoreRule { rule } => writing::restore(change, *rule).await,
        other => goals::run(change, other).await,
    }
}

/// A rule as commands and its own runs look at it.
#[derive(FromRow)]
struct Row {
    id: i64,
    name: String,
    conversation_id: Option<i64>,
    project_id: Option<i64>,
    /// Nothing once a deleted one cannot come back any more.
    plan: Option<Json<plans::Plan>>,
    runs_as: i64,
    is_on: bool,
    deleted_at: Option<OffsetDateTime>,
    is_awake: bool,
}

impl Row {
    /// Also a deleted one.
    async fn find(change: &mut Change<'_>, id: i64) -> Step<Self> {
        let find = "
            SELECT id, name, conversation_id, project_id, plan, runs_as, is_on, deleted_at,
                is_awake
            FROM rules WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as(find).bind(change.workspace_id()).bind(id);
        let found = query.fetch_optional(&mut *change.conn).await?;
        found.ok_or(Stop::UNAVAILABLE)
    }

    fn home(&self) -> Result<RuleHome> {
        home(self.conversation_id, self.project_id)
    }

    fn key(&self) -> Result<RecordKey> {
        let id = RuleId::try_from(self.id)?;
        Ok(RecordKey::Rule { id })
    }

    fn scope(&self) -> Result<Scope> {
        Ok(self.home()?.scope())
    }
}

/// From the two columns, of which one is always there.
fn home(conversation: Option<i64>, project: Option<i64>) -> Result<RuleHome> {
    match (conversation, project) {
        (Some(id), None) => Ok(RuleHome::Channel {
            conversation: id.try_into()?,
        }),
        (None, Some(id)) => Ok(RuleHome::Project {
            project: id.try_into()?,
        }),
        _ => Err(Error::Bug("a rule without one home")),
    }
}

/// The columns of a home, of which one is set.
fn columns(home: RuleHome) -> (Option<ConversationId>, Option<ProjectId>) {
    match home {
        RuleHome::Channel { conversation } => (Some(conversation), None),
        RuleHome::Project { project } => (None, Some(project)),
        RuleHome::Unknown => (None, None),
    }
}

/// Whether whoever changes something may save a rule in this home. A rule rests
/// while the one it runs as may not.
async fn may_save(change: &mut Change<'_>, home: RuleHome) -> Result<bool> {
    if change.is_guest() {
        return Ok(false);
    }
    match home {
        RuleHome::Channel { conversation } => match Room::find(change, conversation).await {
            Ok(room) => Ok(room.is_channel() && room.may_write()),
            Err(Stop::Failed(error)) => Err(error),
            Err(_) => Ok(false),
        },
        RuleHome::Project { project } => {
            let open = "
                SELECT EXISTS (
                    SELECT 1 FROM projects WHERE workspace_id = $1 AND id = $2
                        AND NOT is_archived AND keeper_id IS NULL
                )
            ";
            let query = sqlx::query_scalar(open).bind(change.workspace_id());
            let query = query.bind(i64::from(project));
            let is_open: bool = query.fetch_one(&mut *change.conn).await?;
            Ok(is_open && change.sees(Scope::Project { id: project }).await?)
        }
        RuleHome::Unknown => Ok(false),
    }
}
