//! When people began, paused, and ended their work. Section 114 of
//! `docs/ARCHITECTURE.md`. No event tells of it: a history is only for whom it
//! is about, and managers ask for today.

use inupm_protocol::{
    Access, Attendance, AttendanceToday, Attending, Day, MemberId, WorkDay, WorkMark, WorkState,
    WorkspaceId, attendance::state_after, limits,
};
use sqlx::PgConnection;
use time::{Date, Duration, OffsetDateTime};

use crate::{
    Result,
    api::{App, Reader, Refused},
    tasks::{date, day},
    workspaces::{access_of, check_manager, lock, moment, timestamp, word},
};

const READ_ONLY: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";

/// Guests do not work here.
async fn check(conn: &mut PgConnection, reader: Reader) -> Result<(), Refused> {
    let access = access_of(conn, reader).await?;
    let access = access.filter(|it| *it != Access::Guest);
    access.map(|_| ()).ok_or(Refused::Unavailable)
}

async fn day_of(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    at: OffsetDateTime,
) -> Result<Date> {
    let day = "
        SELECT ($2::timestamptz AT TIME ZONE 'UTC' + utc_offset_minutes * interval '1 minute')::date
        FROM workspaces WHERE id = $1
    ";
    let query = sqlx::query_scalar(day).bind(i64::from(workspace));
    Ok(query.bind(at).fetch_one(conn).await?)
}

fn mark(at: OffsetDateTime, state: &str) -> Result<WorkMark> {
    Ok(WorkMark {
        at: timestamp(at),
        state: word(state)?,
    })
}

/// Of some days from the first to the last, or of the latest ones.
pub async fn own(
    app: &App,
    reader: Reader,
    days: Option<(Day, Day)>,
) -> Result<Attendance, Refused> {
    if let Some((first, last)) = days
        && !(0..limits::ATTENDANCE_DAYS).contains(&(last.get() - first.get()))
    {
        return Err(Refused::MALFORMED);
    }
    let mut tx = app.pool.begin_with(READ_ONLY).await?;
    check(&mut tx, reader).await?;
    let now = moment(&mut tx).await?;
    let today = day_of(&mut tx, reader.workspace, now).await?;
    let (first, last) = match days {
        Some((first, last)) => (date(first)?, date(last)?),
        None => (
            today - Duration::days((limits::ATTENDANCE_DAYS - 1).into()),
            today,
        ),
    };
    let find = "
        SELECT day, at, state FROM attendance_marks
        WHERE workspace_id = $1 AND member_id = $2 AND day BETWEEN $3 AND $4
        ORDER BY day DESC, id
    ";
    let query = sqlx::query_as::<_, (Date, OffsetDateTime, String)>(find);
    let query = query.bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(reader.member));
    let query = query.bind(first).bind(last);
    let rows = query.fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let mut days: Vec<WorkDay> = Vec::new();
    for (on, at, state) in rows {
        let (on, mark) = (day(on)?, mark(at, &state)?);
        match days.last_mut().filter(|it| it.day == on) {
            Some(last) => last.marks.push(mark),
            None => days.push(WorkDay {
                day: on,
                marks: vec![mark],
            }),
        }
    }
    Ok(Attendance {
        now: timestamp(now),
        today: day(today)?,
        days,
    })
}

/// Whoever is that already stays it, so asking twice does no harm.
pub async fn attend(app: &App, reader: Reader, to: WorkState) -> Result<Attendance, Refused> {
    let to_word = match to {
        WorkState::Working => "working",
        WorkState::Break => "break",
        WorkState::Outside => "outside",
        WorkState::Off => "off",
        WorkState::Unknown => return Err(Refused::MALFORMED),
    };
    let turn = app.turn(reader.workspace).await?;
    let mut tx = app.pool.begin().await?;
    lock(&mut tx, reader.workspace)
        .await?
        .ok_or(Refused::Unavailable)?;
    check(&mut tx, reader).await?;
    let now = moment(&mut tx).await?;
    let today = day_of(&mut tx, reader.workspace, now).await?;
    let find = "
        SELECT at, state FROM attendance_marks
        WHERE workspace_id = $1 AND member_id = $2 AND day = $3 ORDER BY id
    ";
    let query = sqlx::query_as::<_, (OffsetDateTime, String)>(find);
    let query = query.bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(reader.member)).bind(today);
    let marks = query.fetch_all(&mut *tx).await?;
    let marks = marks.iter().map(|(at, state)| mark(*at, state));
    let marks = marks.collect::<Result<Vec<_>>>()?;
    let from = state_after(&marks);
    if from != to {
        if !from.allows(to) {
            return Err(Refused::Changed);
        }
        // Going home always works, so that nobody stays at work for that.
        if marks.len() >= limits::ATTENDANCE_MARKS && to != WorkState::Off {
            return Err(Refused::TooMany(None));
        }
        let insert = "
            INSERT INTO attendance_marks (workspace_id, member_id, day, at, state)
            VALUES ($1, $2, $3, $4, $5)
        ";
        let query = sqlx::query(insert).bind(i64::from(reader.workspace));
        let query = query.bind(i64::from(reader.member)).bind(today);
        query.bind(now).bind(to_word).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    drop(turn);
    own(app, reader, None).await
}

/// Everybody who checked in today. Nothing else of anybody is ever told.
pub async fn today(app: &App, reader: Reader) -> Result<AttendanceToday, Refused> {
    let mut tx = app.pool.begin_with(READ_ONLY).await?;
    check_manager(&mut tx, reader).await?;
    let now = moment(&mut tx).await?;
    let today = day_of(&mut tx, reader.workspace, now).await?;
    let find = "
        SELECT a.member_id, a.at, a.state FROM attendance_marks a
        JOIN members m ON m.workspace_id = a.workspace_id AND m.id = a.member_id
        WHERE a.workspace_id = $1 AND a.day = $2 AND m.is_active AND m.access <> 'guest'
        ORDER BY a.member_id, a.id
    ";
    let query = sqlx::query_as::<_, (i64, OffsetDateTime, String)>(find);
    let query = query.bind(i64::from(reader.workspace)).bind(today);
    let rows = query.fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let mut people: Vec<Attending> = Vec::new();
    for (member, at, state) in rows {
        let (member, mark) = (MemberId::try_from(member)?, mark(at, &state)?);
        match people.last_mut().filter(|it| it.member == member) {
            Some(last) => last.marks.push(mark),
            None => people.push(Attending {
                member,
                marks: vec![mark],
            }),
        }
    }
    Ok(AttendanceToday {
        now: timestamp(now),
        people,
    })
}
