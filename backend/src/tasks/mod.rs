//! Projects and their tasks.

mod changes;
mod commands;
mod comments;
mod create;
mod details;
mod files;
mod forget;
mod helpers;
mod history;
mod lists;
mod moving;
mod order;
mod parts;
mod records;
mod relations;
mod repeating;
mod stage;
mod steps;
mod tags;
mod values;

use inupm_protocol::{
    Command, Dates, Day, Due, Handoff, KeyIn, MemberId, MinuteOfDay, Priority, ProjectId,
    RecordKey, Repeat, Scope, Task, TaskDetails, TaskId, limits,
};
use sqlx::FromRow;
use time::{Date, Duration, OffsetDateTime};

use crate::{
    Error, Result, projects,
    workspaces::{Change, Step, Stop, timestamp, visible, word},
};

pub use changes::{latest, page as history_page};
pub use comments::{load as load_comments, page as comment_page};
pub use details::note_only;
pub use files::are_new as are_new_files;
pub use forget::forget;
pub use lists::{List, Spot, rank_in};
pub use moving::note_living;
pub use records::{Named, living_projects, load, may_be_linked, name_to_share};
pub use stage::set_stage;

/// How long something deleted can come back.
pub const RESTORE_DAYS: Duration = Duration::days(30);

/// The Julian day of 1 January 1970.
const FIRST_DAY: i32 = 2_440_588;

/// Every command about a task and what hangs on it. The others go on to the
/// projects.
pub async fn run(change: &mut Change<'_>, command: &Command) -> Step {
    match command {
        Command::CreateTask(new) => create::create(change, new).await,
        Command::CreateTasks { tasks } => create::create_all(change, tasks).await,
        Command::ChangeTask { task, to, only_if } => {
            commands::change(change, *task, to, only_if.as_ref()).await
        }
        Command::PlaceTask { task, after } => commands::place(change, *task, *after).await,
        Command::DeleteTask { task } => commands::delete(change, *task).await,
        Command::RestoreTask { task } => commands::restore(change, *task).await,
        Command::MoveTask { task, to, from } => moving::move_task(change, *task, *to, *from).await,
        Command::TagTask {
            task,
            tag,
            is_on,
            before,
        } => tags::tag(change, *task, *tag, *is_on, *before).await,
        Command::SetHelper {
            task,
            member,
            is_helping,
        } => helpers::set(change, *task, *member, *is_helping).await,
        Command::Relate {
            task,
            other,
            kind,
            only_if,
        } => relations::relate(change, [*task, *other], *kind, *only_if).await,
        Command::AddStep { task, step, after } => steps::add(change, *task, step, *after).await,
        Command::ChangeStep { step, to, only_if } => {
            steps::set(change, *step, to, only_if.as_ref()).await
        }
        Command::PlaceStep { step, after } => steps::place(change, *step, *after).await,
        Command::DeleteStep { step } => steps::delete(change, *step).await,
        Command::RestoreStep { step } => steps::restore(change, *step).await,
        Command::AddComment(new) => comments::add(change, new).await,
        Command::EditComment { comment, body } => comments::edit(change, *comment, body).await,
        Command::DeleteComment { comment } => comments::delete(change, *comment).await,
        Command::RestoreComment { comment } => comments::restore(change, *comment).await,
        Command::ReactToComment {
            comment,
            emoji,
            is_on,
        } => comments::react(change, *comment, emoji, *is_on).await,
        Command::AddTaskFiles { task, files } => files::add(change, *task, files).await,
        Command::RemoveTaskFile { task, file } => files::remove(change, *task, *file).await,
        Command::RestoreTaskFile { task, file } => files::restore(change, *task, *file).await,
        other => projects::run(change, other).await,
    }
}

/// A project that whoever changes something may work in, or at least sees.
pub struct Workplace {
    pub id: ProjectId,
    /// The only person who sees it.
    pub keeper: Option<i64>,
}

impl Workplace {
    /// Guests work only in their own.
    pub async fn find(change: &mut Change<'_>, id: ProjectId) -> Step<Self> {
        let project = Self::seen(change, id).await?;
        if change.is_guest() && project.keeper.is_none() {
            return Err(Stop::UNAVAILABLE);
        }
        Ok(project)
    }

    /// Where they may say something, as guests may too.
    pub async fn seen(change: &mut Change<'_>, id: ProjectId) -> Step<Self> {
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

    pub fn scope(&self) -> Scope {
        Scope::Project { id: self.id }
    }
}

/// Whether someone can own a task there, help with it, or do a step of it.
pub async fn may_work(
    change: &mut Change<'_>,
    project: &Workplace,
    member: MemberId,
) -> Result<bool> {
    let scopes = [project.scope()].into();
    let visible = visible(change.conn, change.workspace, &[member], Some(&scopes)).await?;
    Ok(visible.sees(member, project.scope()))
}

/// A title, or the text of a step or of a field.
fn line(typed: &str, most: usize) -> Step<String> {
    let line = limits::clean_title(typed);
    if line.is_empty() || !limits::fits(&line, most) {
        return Err(Stop::INVALID);
    }
    Ok(line)
}

#[derive(Clone, FromRow)]
pub struct TaskRow {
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
    whole_id: Option<i64>,
    repeat: Option<String>,
    finished_at: Option<OffsetDateTime>,
    handed_from: Option<i64>,
    handed_to: Option<i64>,
    handed_at: Option<OffsetDateTime>,
    comment_count: i32,
}

impl TaskRow {
    /// Also a deleted one.
    async fn find(change: &mut Change<'_>, id: TaskId) -> Step<(Self, Workplace)> {
        let task = Self::read(change, id).await?;
        let project = Workplace::find(change, task.project_id.try_into()?).await?;
        Ok((task, project))
    }

    async fn read(change: &mut Change<'_>, id: TaskId) -> Step<Self> {
        let task = "SELECT * FROM tasks WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as::<_, Self>(task).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id));
        let task = query.fetch_optional(&mut *change.conn).await?;
        task.ok_or(Stop::UNAVAILABLE)
    }

    /// One that they may say something about.
    async fn seen(change: &mut Change<'_>, id: TaskId) -> Step<(Self, Workplace)> {
        let task = Self::read(change, id).await?;
        let project = Workplace::seen(change, task.project_id.try_into()?).await?;
        let is_there = task.deleted_at.is_none();
        is_there.then_some((task, project)).ok_or(Stop::UNAVAILABLE)
    }

    async fn living(change: &mut Change<'_>, id: TaskId) -> Step<(Self, Workplace)> {
        let found = Self::find(change, id).await?;
        let is_there = found.0.deleted_at.is_none();
        is_there.then_some(found).ok_or(Stop::UNAVAILABLE)
    }

    fn task(&self) -> Result<TaskId> {
        Ok(self.id.try_into()?)
    }

    /// For the history of others.
    fn key(&self) -> Result<KeyIn> {
        Ok(KeyIn {
            project: self.project_id.try_into()?,
            number: self.number.try_into()?,
        })
    }

    fn scope(&self) -> Result<Scope> {
        let id = self.project_id.try_into()?;
        Ok(Scope::Project { id })
    }

    fn note(&self, change: &mut Change<'_>) -> Result<()> {
        change.changed(RecordKey::Task { id: self.task()? }, self.scope()?);
        Ok(())
    }

    fn dates(&self) -> Result<Dates> {
        Ok(Dates {
            start: self.start_on.map(day).transpose()?,
            due: due(self.due_on, self.due_minute)?,
        })
    }

    fn handoff(&self) -> Result<Option<Handoff>> {
        let (Some(from), Some(to), Some(at)) = (self.handed_from, self.handed_to, self.handed_at)
        else {
            return Ok(None);
        };
        Ok(Some(Handoff {
            from: from.try_into()?,
            to: to.try_into()?,
            at: timestamp(at),
        }))
    }

    /// `details` holds what other tables know of it.
    fn record(self, details: TaskDetails) -> Result<Task> {
        let details = TaskDetails {
            whole: self.whole_id.map(TaskId::try_from).transpose()?,
            repeat: self.repeat.as_deref().map(repeat).transpose()?,
            comments: self.comment_count.try_into()?,
            finished_at: self.finished_at.map(timestamp),
            handoff: self.handoff()?,
            ..details
        };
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
            details,
        })
    }
}

pub fn day(date: Date) -> Result<Day> {
    Ok(Day::try_from(date.to_julian_day() - FIRST_DAY)?)
}

pub fn date(day: Day) -> Result<Date> {
    Ok(Date::from_julian_day(day.get() + FIRST_DAY)?)
}

fn due(on: Option<Date>, minute: Option<i16>) -> Result<Option<Due>> {
    let Some(on) = on else {
        return Ok(None);
    };
    let minute = minute.map(u16::try_from).transpose()?;
    let minute = minute.map(MinuteOfDay::try_from).transpose()?;
    Ok(Some(Due {
        day: day(on)?,
        minute,
    }))
}

/// As the table has it: a word, and for some a colon and a number.
fn repeat(stored: &str) -> Result<Repeat> {
    let number = |it: &str| {
        let number = it.parse();
        number.map_err(|_| Error::Bug("a repeat without its number"))
    };
    Ok(match stored.split_once(':') {
        Some(("month", day)) => Repeat::Month { day: number(day)? },
        Some(("weekdays", days)) => Repeat::Weekdays {
            days: number(days)?,
        },
        _ => match stored {
            "day" => Repeat::Day,
            "work_day" => Repeat::WorkDay,
            "week" => Repeat::Week,
            "two_weeks" => Repeat::TwoWeeks,
            _ => return Err(Error::Bug("a repeat that nobody knows")),
        },
    })
}

/// The same the other way round. `None` for one that this server does not know.
fn repeat_name(repeat: Repeat) -> Option<String> {
    Some(match repeat {
        Repeat::Day => "day".to_owned(),
        Repeat::WorkDay => "work_day".to_owned(),
        Repeat::Week => "week".to_owned(),
        Repeat::TwoWeeks => "two_weeks".to_owned(),
        Repeat::Month { day } => format!("month:{day}"),
        Repeat::Weekdays { days } => format!("weekdays:{days}"),
        Repeat::Unknown => return None,
    })
}

/// One that this server can count with.
pub fn clean_repeat(repeat: Repeat) -> Step<Repeat> {
    match repeat {
        Repeat::Unknown => Err(Stop::UNSUPPORTED),
        _ if repeat.is_possible() => Ok(repeat),
        _ => Err(Stop::INVALID),
    }
}

/// The two columns of a day with a minute.
fn due_columns(due: Option<Due>) -> Result<(Option<Date>, Option<i16>)> {
    let minute = due.and_then(|due| due.minute);
    Ok((
        due.map(|due| date(due.day)).transpose()?,
        minute.map(|it| i16::try_from(it.get())).transpose()?,
    ))
}

/// The three columns of both dates.
type DateColumns = (Option<Date>, Option<Date>, Option<i16>);

fn columns(dates: Dates) -> Result<DateColumns> {
    let (due_on, due_minute) = due_columns(dates.due)?;
    Ok((dates.start.map(date).transpose()?, due_on, due_minute))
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
