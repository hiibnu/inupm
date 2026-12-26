//! Projects and their tasks.

mod commands;
mod order;
mod records;

use inupm_protocol::{Dates, Day, Due, MinuteOfDay, Priority, ProjectId, Scope, Task, TaskId};
use sqlx::FromRow;
use time::{Date, OffsetDateTime};

use crate::{
    Result,
    workspaces::{Change, Step, Stop, timestamp, word},
};

pub use commands::{change, create, delete, place, restore};
pub use records::load;

/// The Julian day of 1 January 1970.
const FIRST_DAY: i32 = 2_440_588;

/// A project that whoever changes something may work in.
struct Workplace {
    id: ProjectId,
    keeper: Option<i64>,
}

impl Workplace {
    async fn find(change: &mut Change<'_>, id: ProjectId) -> Step<Self> {
        let project = "
            SELECT keeper_id FROM projects
            WHERE workspace_id = $1 AND id = $2 AND NOT is_archived
        ";
        let query = sqlx::query_scalar(project).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id));
        let keeper = query.fetch_optional(&mut *change.conn).await?;
        let keeper = keeper.ok_or(Stop::UNAVAILABLE)?;
        if !change.sees(Scope::Project { id }).await? {
            return Err(Stop::UNAVAILABLE);
        }
        Ok(Self { id, keeper })
    }

    fn scope(&self) -> Scope {
        Scope::Project { id: self.id }
    }
}

#[derive(FromRow)]
struct TaskRow {
    id: i64,
    project_id: i64,
    number: i32,
    title: String,
    description: String,
    stage_id: i64,
    priority: String,
    owner_id: i64,
    start_on: Option<Date>,
    due_on: Option<Date>,
    due_minute: Option<i16>,
    rank: i64,
    created_by: i64,
    created_at: OffsetDateTime,
    deleted_at: Option<OffsetDateTime>,
}

impl TaskRow {
    /// Also a deleted one.
    async fn find(change: &mut Change<'_>, id: TaskId) -> Step<(Self, Workplace)> {
        let task = "SELECT * FROM tasks WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as::<_, Self>(task).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id));
        let task = query.fetch_optional(&mut *change.conn).await?;
        let task = task.ok_or(Stop::UNAVAILABLE)?;
        let project = Workplace::find(change, task.project_id.try_into()?).await?;
        Ok((task, project))
    }

    fn dates(&self) -> Result<Dates> {
        let due = |day| {
            let minute = self.due_minute.map(u16::try_from).transpose()?;
            let minute = minute.map(MinuteOfDay::try_from).transpose()?;
            Ok::<_, crate::Error>(Due { day, minute })
        };
        Ok(Dates {
            start: self.start_on.map(day).transpose()?,
            due: self.due_on.map(day).transpose()?.map(due).transpose()?,
        })
    }

    fn record(self) -> Result<Task> {
        Ok(Task {
            id: self.id.try_into()?,
            project: self.project_id.try_into()?,
            number: self.number.try_into()?,
            stage: self.stage_id.try_into()?,
            priority: word(&self.priority)?,
            owner: self.owner_id.try_into()?,
            dates: self.dates()?,
            rank: inupm_protocol::Rank(self.rank),
            created_by: self.created_by.try_into()?,
            created_at: timestamp(self.created_at),
            title: self.title,
            description: self.description,
        })
    }
}

fn day(date: Date) -> Result<Day> {
    Ok(Day::try_from(date.to_julian_day() - FIRST_DAY)?)
}

fn date(day: Day) -> Result<Date> {
    Ok(Date::from_julian_day(day.get() + FIRST_DAY)?)
}

/// The three columns of both dates.
type DateColumns = (Option<Date>, Option<Date>, Option<i16>);

fn columns(dates: Dates) -> Result<DateColumns> {
    let minute = dates.due.and_then(|due| due.minute);
    Ok((
        dates.start.map(date).transpose()?,
        dates.due.map(|due| date(due.day)).transpose()?,
        minute.map(|it| i16::try_from(it.get())).transpose()?,
    ))
}

/// `None` for one that this server does not know.
fn priority_name(priority: Priority) -> Option<&'static str> {
    match priority {
        Priority::Normal => Some("normal"),
        Priority::High => Some("high"),
        Priority::Urgent => Some("urgent"),
        Priority::Unknown => None,
    }
}
