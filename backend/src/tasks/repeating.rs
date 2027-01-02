//! Work that comes back. Finishing a task makes the next one, and only here, so
//! that two people who finish it at once do not make two.

use std::collections::HashMap;

use inupm_domain as domain;
use inupm_protocol::{Day, Happened, MemberId, RecordKey, Repeat, Scope, StageKind, TaskId};
use time::{Date, Duration, UtcOffset};

use super::{
    TaskRow, commands::set_deleted, day, history, moving::note_living, order, parts, repeat, tags,
};
use crate::{
    Error, Result,
    inbox::{self, Whose},
    projects::{StageRow, meanings},
    rules,
    workspaces::{Change, Step, visible, word},
};

/// What follows after `tasks` got a status of the kind `to`. The rows hold the
/// one before. `leaving` is a status that is about to be deleted.
pub async fn follow(
    change: &mut Change<'_>,
    tasks: &[TaskRow],
    stages: &[StageRow],
    to: StageKind,
    leaving: Option<i64>,
) -> Step {
    let mut first = stages
        .iter()
        .filter(|it| it.kind == "not_started" && it.deleted_at.is_none() && Some(it.id) != leaving);
    let first = first.next().map(|it| it.id);
    for task in tasks.iter().filter(|it| it.deleted_at.is_none()) {
        let from = stages.iter().find(|it| it.id == task.stage_id);
        let from = from.ok_or(Error::Bug("a status of no project"))?;
        change.in_time()?;
        let was_done = word::<StageKind>(&from.kind)? == StageKind::Done;
        match (was_done, to == StageKind::Done) {
            (false, true) => {
                if let Some(stored) = &task.repeat {
                    let first = first.ok_or(Error::Bug("no status for new work"))?;
                    make_next(change, task, stored, first).await?;
                }
            }
            (true, false) => take_next_back(change, task).await?,
            _ => {}
        }
    }
    Ok(())
}

/// The rule that the application shows people is the one that is used here.
fn rule(repeat: Repeat) -> Result<domain::Repeat> {
    Ok(match repeat {
        Repeat::Day => domain::Repeat::Daily,
        Repeat::WorkDay => domain::Repeat::WorkDays,
        Repeat::Week => domain::Repeat::Weekly,
        Repeat::TwoWeeks => domain::Repeat::Fortnightly,
        Repeat::Month { day } => domain::Repeat::Monthly(day.into()),
        Repeat::Weekdays { days } => {
            let days = (0..7).filter(|day| days & 1 << day != 0);
            let days = domain::Weekdays::new(days);
            domain::Repeat::On(days.ok_or(Error::Bug("a repeat on no day"))?)
        }
        Repeat::Unknown => return Err(Error::Bug("a repeat that nobody knows")),
    })
}

/// The day of the series that comes after `old` and is not over yet. What was
/// missed is not made up for.
fn next_day(repeat: Repeat, old: Day, today: Day) -> Result<i32> {
    let first = Day::FIRST_IN_APP.get();
    let in_app = |day: Day| u32::try_from((day.get() - first).max(0));
    let rule = rule(repeat)?;
    let today = in_app(today)?;
    let mut day = rule.next_after(in_app(old)?);
    while day < today {
        day = rule.next_after(day);
    }
    Ok(first + i32::try_from(day)?)
}

async fn today(change: &mut Change<'_>) -> Result<Date> {
    let offset = "SELECT utc_offset_minutes FROM workspaces WHERE id = $1";
    let query = sqlx::query_scalar::<_, i16>(offset).bind(change.workspace_id());
    let minutes = query.fetch_one(&mut *change.conn).await?;
    let offset = UtcOffset::from_whole_seconds(i32::from(minutes) * 60)?;
    Ok(change.now.to_offset(offset).date())
}

async fn make_next(change: &mut Change<'_>, task: &TaskRow, stored: &str, stage: i64) -> Step {
    let today = today(change).await?;
    let old = task.due_on.unwrap_or(today);
    let next_on = next_day(repeat(stored)?, day(old)?, day(today)?)?;
    let later = Duration::days((next_on - day(old)?.get()).into());

    let mut plan = vec![task.clone()];
    plan.extend(parts::living_parts(change, task.id).await?);
    let mut ids = Vec::new();
    for _ in &plan {
        ids.push(TaskId::from(change.tools.mint.next(change.now)?));
    }
    let next = ids[0];
    insert(change, &plan, &ids, stage, later).await?;
    copy_details(change, &plan, &ids, later).await?;

    let after = Some(task.key()?);
    let mut entries = vec![(next.into(), Happened::Repeated { after })];
    for (part, id) in plan.iter().zip(&ids).skip(1) {
        let of = Some(part.key()?);
        entries.push(((*id).into(), Happened::Copied { of }));
    }
    history::note_all(change, entries).await?;

    // A row that still counts is of a series that someone began again by hand.
    // What came of the one before goes on by itself.
    let forget = "
        DELETE FROM follow_ups WHERE workspace_id = $1 AND finished_id = $2 AND NOT is_over
    ";
    let query = sqlx::query(forget).bind(change.workspace_id());
    query.bind(task.id).execute(&mut *change.conn).await?;
    let remember = "
        WITH handed AS (UPDATE tasks SET repeat = NULL WHERE workspace_id = $1 AND id = $2)
        INSERT INTO follow_ups (workspace_id, finished_id, next_id, part_ids, repeat)
        VALUES ($1, $2, $3, $4, $5)
    ";
    let part_ids: Vec<_> = ids.iter().skip(1).copied().map(i64::from).collect();
    let query = sqlx::query(remember).bind(change.workspace_id());
    let query = query.bind(task.id).bind(i64::from(next)).bind(part_ids);
    query.bind(stored).execute(&mut *change.conn).await?;

    for id in &ids {
        change.created(RecordKey::Task { id: *id }, task.scope()?);
    }
    // As with a duplicate, however many parts there are: nobody could finish
    // the task otherwise.
    if let Some(whole) = parts::whole_of(change, task).await? {
        let (next, _) = TaskRow::living(change, next).await?;
        let part = Some(next.key()?);
        history::note(change, whole.id, Happened::PartAdded { part }).await?;
        whole.note(change)?;
    }
    let ids: Vec<_> = ids.into_iter().map(i64::from).collect();
    rules::hear_new(change, task.project_id, &ids).await?;
    change.has_dated(&ids);
    Ok(inbox::settle(change, Whose::Tasks(&ids)).await?)
}

/// Everybody who can work on tasks there.
async fn who_sees(change: &mut Change<'_>, scope: Scope) -> Result<Vec<i64>> {
    let members = "SELECT id FROM members WHERE workspace_id = $1 AND is_active";
    let query = sqlx::query_scalar::<_, i64>(members).bind(change.workspace_id());
    let members = query.fetch_all(&mut *change.conn).await?;
    let members = members.into_iter().map(MemberId::try_from);
    let members = members.collect::<Result<Vec<_>, _>>()?;
    let scopes = [scope].into();
    let visible = visible(change.conn, change.workspace, &members, Some(&scopes)).await?;
    let seeing = members.into_iter().filter(|it| visible.sees(*it, scope));
    Ok(seeing.map(i64::from).collect())
}

/// The next tasks themselves, each one behind the one before it, and the first
/// one behind the finished one. Whoever does not see the project any more gives way
/// to the one who finished it.
async fn insert(
    change: &mut Change<'_>,
    plan: &[TaskRow],
    ids: &[TaskId],
    stage: i64,
    later: Duration,
) -> Step {
    let count = "
        UPDATE projects SET last_number = last_number + $3 WHERE workspace_id = $1 AND id = $2
        RETURNING last_number - $3
    ";
    let query = sqlx::query_scalar::<_, i32>(count).bind(change.workspace_id());
    let query = query
        .bind(plan[0].project_id)
        .bind(i32::try_from(ids.len())?);
    let mut number = query.fetch_one(&mut *change.conn).await?;
    let people = who_sees(change, plan[0].scope()?).await?;
    let mut before = plan[0].task()?;
    for (nth, (old, id)) in plan.iter().zip(ids).enumerate() {
        number += 1;
        let rank = order::rank_after(change, Some(before), *id).await?;
        let rank = rank.ok_or(Error::Bug("a task that was not made yet has a place"))?;
        before = *id;
        let insert = "
            INSERT INTO tasks
                (workspace_id, id, project_id, number, title, description, stage_id, priority,
                 owner_id, start_on, due_on, due_minute, rank, created_by, created_at, whole_id,
                 repeat)
            SELECT t.workspace_id, $3, t.project_id, $4, t.title, t.description, $5, t.priority,
                coalesce(m.id, $6), $7, $8, t.due_minute, $9, $6, $10, coalesce($11, t.whole_id),
                CASE WHEN $11::bigint IS NULL THEN t.repeat END
            FROM tasks t LEFT JOIN members m
                ON m.workspace_id = t.workspace_id AND m.id = t.owner_id AND m.id = ANY($12)
            WHERE t.workspace_id = $1 AND t.id = $2
        ";
        let is_next = nth == 0;
        let start_on = put_off(old.start_on, later)?;
        let mut due_on = put_off(old.due_on, later)?;
        if is_next && due_on.is_none() {
            let today = today(change).await?;
            due_on = put_off(Some(today), later)?.max(start_on);
        }
        let query = sqlx::query(insert).bind(change.workspace_id());
        let query = query.bind(old.id).bind(i64::from(*id)).bind(number);
        let query = query.bind(stage).bind(i64::from(change.me));
        let query = query.bind(start_on).bind(due_on).bind(rank);
        let query = query.bind(change.now);
        let query = query.bind((!is_next).then_some(i64::from(ids[0])));
        let query = query.bind(&people);
        query.execute(&mut *change.conn).await?;
    }
    Ok(())
}

/// A day that no calendar here holds any more becomes the last one.
fn put_off(on: Option<Date>, later: Duration) -> Result<Option<Date>> {
    let last = super::date(Day::LAST)?;
    let moved = |on: Date| on.checked_add(later).unwrap_or(last).min(last);
    Ok(on.map(moved))
}

/// What hangs on the tasks, as far as it still means something.
async fn copy_details(
    change: &mut Change<'_>,
    plan: &[TaskRow],
    ids: &[TaskId],
    later: Duration,
) -> Step {
    let workspace = change.workspace_id();
    let old: Vec<_> = plan.iter().map(|it| it.id).collect();
    let new: Vec<_> = ids.iter().copied().map(i64::from).collect();
    let helpers = "
        INSERT INTO task_helpers (workspace_id, task_id, member_id)
        SELECT h.workspace_id, copy.new, h.member_id
        FROM unnest($2::bigint[], $3::bigint[]) AS copy (old, new)
            JOIN task_helpers h ON h.workspace_id = $1 AND h.task_id = copy.old
            JOIN members m ON m.workspace_id = $1 AND m.id = h.member_id AND m.id = ANY($4)
        ORDER BY h.place
    ";
    let values = "
        INSERT INTO task_values
            (workspace_id, task_id, field_id, kind, words, amount, option_id, day, person_id)
        SELECT v.workspace_id, copy.new, v.field_id, v.kind, v.words, v.amount, v.option_id,
            v.day, v.person_id
        FROM unnest($2::bigint[], $3::bigint[]) AS copy (old, new)
            JOIN task_values v ON v.workspace_id = $1 AND v.task_id = copy.old
            JOIN tasks t ON t.workspace_id = $1 AND t.id = copy.new
            JOIN fields f ON f.workspace_id = $1 AND f.id = v.field_id
                AND f.project_id = t.project_id AND f.deleted_at IS NULL
        WHERE (v.option_id IS NULL OR EXISTS (
                SELECT 1 FROM field_options o
                WHERE o.workspace_id = $1 AND o.id = v.option_id AND o.deleted_at IS NULL
            ))
            AND (v.person_id IS NULL OR EXISTS (
                SELECT 1 FROM members m
                WHERE m.workspace_id = $1 AND m.id = v.person_id AND m.id = ANY($4)
            ))
    ";
    let people = who_sees(change, plan[0].scope()?).await?;
    for copy in [helpers, values] {
        let query = sqlx::query(copy).bind(workspace).bind(&old).bind(&new);
        let query = query.bind(&people);
        query.execute(&mut *change.conn).await?;
    }
    let files = "
        INSERT INTO task_files
            (workspace_id, task_id, file_id, place, added_by, added_at, is_copy)
        SELECT h.workspace_id, copy.new, h.file_id, h.place, $4, $5, true
        FROM unnest($2::bigint[], $3::bigint[]) AS copy (old, new)
            JOIN task_files h ON h.workspace_id = $1 AND h.task_id = copy.old
        WHERE h.comment_id IS NULL AND h.removed_at IS NULL
    ";
    let query = sqlx::query(files).bind(workspace).bind(&old).bind(&new);
    let query = query.bind(i64::from(change.me)).bind(change.now);
    query.execute(&mut *change.conn).await?;

    let on = "
        SELECT task_id, tag_id FROM task_tags WHERE workspace_id = $1 AND task_id = ANY($2)
        ORDER BY task_id, rank
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(on).bind(workspace);
    let on = query.bind(&old).fetch_all(&mut *change.conn).await?;
    let tag_ids: Vec<_> = on.iter().map(|it| it.1).collect();
    let known = meanings(change, &tag_ids).await?;
    let mut wanted = HashMap::<_, Vec<_>>::new();
    for (task, tag) in on {
        let wanted = wanted.entry(task).or_default();
        if let Some(means) = known.get(&tag)
            && !wanted.contains(&means.id)
        {
            wanted.push(means.id);
        }
    }
    for (old, new) in old.iter().zip(&new) {
        if let Some(wanted) = wanted.get(old) {
            tags::insert(change, *new, wanted).await?;
        }
    }
    copy_steps(change, (&old, &new), &people, later).await
}

async fn copy_steps(
    change: &mut Change<'_>,
    (old, new): (&[i64], &[i64]),
    people: &[i64],
    later: Duration,
) -> Step {
    let steps = "
        SELECT id, due_on FROM task_steps
        WHERE workspace_id = $1 AND task_id = ANY($2) AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, Option<Date>)>(steps).bind(change.workspace_id());
    let steps = query.bind(old).fetch_all(&mut *change.conn).await?;
    let (mut from, mut to, mut due_on) = (Vec::new(), Vec::new(), Vec::new());
    for (id, due) in steps {
        from.push(id);
        to.push(change.tools.mint.next(change.now)?.into());
        due_on.push(put_off(due, later)?);
    }
    let to: Vec<i64> = to;
    let copy = "
        INSERT INTO task_steps
            (workspace_id, id, task_id, text, owner_id, due_on, due_minute, rank)
        SELECT s.workspace_id, step.new, task.new, s.text, m.id, step.due_on, s.due_minute, s.rank
        FROM unnest($2::bigint[], $3::bigint[], $4::date[]) AS step (old, new, due_on)
            JOIN task_steps s ON s.workspace_id = $1 AND s.id = step.old
            JOIN unnest($5::bigint[], $6::bigint[]) AS task (old, new) ON task.old = s.task_id
            LEFT JOIN members m
                ON m.workspace_id = $1 AND m.id = s.owner_id AND m.id = ANY($7)
    ";
    let query = sqlx::query(copy).bind(change.workspace_id());
    let query = query.bind(from).bind(to).bind(due_on);
    let query = query.bind(old).bind(new).bind(people);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// A next task that someone worked on stays, and goes on repeating. So does one
/// in another project, where whoever opens this one may have no right.
async fn take_next_back(change: &mut Change<'_>, task: &TaskRow) -> Step {
    let find = "
        SELECT next_id, part_ids, repeat FROM follow_ups
        WHERE workspace_id = $1 AND finished_id = $2 AND NOT is_over
    ";
    let query = sqlx::query_as::<_, (i64, Vec<i64>, String)>(find).bind(change.workspace_id());
    let found = query
        .bind(task.id)
        .fetch_optional(&mut *change.conn)
        .await?;
    let Some((next, mut made, repeat)) = found else {
        return Ok(());
    };
    made.push(next);
    // What the history does not list counts as well, or it would go unseen.
    let living = "
        SELECT t.id, t.project_id = $3 AND (
            SELECT count(*) = 1 FROM task_changes WHERE workspace_id = $1 AND task_id = t.id
        ) AND NOT EXISTS (
            SELECT 1 FROM comments
            WHERE workspace_id = $1 AND task_id = t.id AND deleted_at IS NULL
        ) AND NOT EXISTS (
            SELECT 1 FROM task_relations WHERE workspace_id = $1 AND t.id IN (low_id, high_id)
        ) AND NOT EXISTS (
            SELECT 1 FROM messages
            WHERE workspace_id = $1 AND task_id = t.id AND deleted_at IS NULL
        ) AND NOT EXISTS (
            SELECT 1 FROM task_files
            WHERE workspace_id = $1 AND task_id = t.id AND comment_id IS NULL
                AND (NOT is_copy OR removed_at IS NOT NULL)
        )
        FROM tasks t WHERE t.workspace_id = $1 AND t.id = ANY($2) AND t.deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, bool)>(living).bind(change.workspace_id());
    let query = query.bind(&made).bind(task.project_id);
    let living = query.fetch_all(&mut *change.conn).await?;
    if living.iter().any(|(_, is_untouched)| !is_untouched) {
        return Ok(());
    }
    let now = change.now;
    for (id, _) in living {
        let id = id.try_into()?;
        set_deleted(change, id, Some(now)).await?;
        change.removed(RecordKey::Task { id }, task.scope()?);
    }
    let give_back = "
        WITH over AS (
            UPDATE follow_ups SET is_over = true WHERE workspace_id = $1 AND next_id = $3
        )
        UPDATE tasks SET repeat = $4 WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(give_back).bind(change.workspace_id());
    let query = query.bind(task.id).bind(next).bind(repeat);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// A series goes on in one place, also when a next task comes back after the
/// finished one took the series back. Must follow every return of a task.
pub async fn settle(change: &mut Change<'_>, task: i64) -> Result<()> {
    let pairs = "
        SELECT f.finished_id, f.next_id FROM follow_ups f
            JOIN tasks t ON t.workspace_id = f.workspace_id AND t.id = f.finished_id
            JOIN tasks n ON n.workspace_id = f.workspace_id AND n.id = f.next_id
        WHERE f.workspace_id = $1 AND $2 IN (f.finished_id, f.next_id) AND f.is_over
            AND t.deleted_at IS NULL AND n.deleted_at IS NULL AND n.repeat IS NOT NULL
            AND t.project_id = n.project_id
        ORDER BY f.next_id
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(pairs).bind(change.workspace_id());
    let pairs = query.bind(task).fetch_all(&mut *change.conn).await?;
    for (finished, next) in pairs {
        let goes_on = "
            SELECT EXISTS (
                SELECT 1 FROM follow_ups
                WHERE workspace_id = $1 AND finished_id = $2 AND NOT is_over
            )
        ";
        let query = sqlx::query_scalar::<_, bool>(goes_on).bind(change.workspace_id());
        let goes_on = query.bind(finished).fetch_one(&mut *change.conn).await?;
        let stop = "
            UPDATE tasks SET repeat = NULL
            WHERE workspace_id = $1 AND id = $2 AND repeat IS NOT NULL
        ";
        let query = sqlx::query(stop).bind(change.workspace_id());
        let query = query.bind(if goes_on { next } else { finished });
        let done = query.execute(&mut *change.conn).await?;
        if !goes_on && done.rows_affected() > 0 {
            let count = "
                UPDATE follow_ups SET is_over = false WHERE workspace_id = $1 AND next_id = $2
            ";
            let query = sqlx::query(count).bind(change.workspace_id());
            query.bind(next).execute(&mut *change.conn).await?;
        }
        note_living(change, &[finished, next]).await?;
    }
    Ok(())
}

/// Whoever has one of these as the next task says so only while it is there and
/// in the same project. Must follow everything that changes that.
pub async fn note_finished(change: &mut Change<'_>, nexts: &[i64]) -> Result<()> {
    let finished = "
        SELECT finished_id FROM follow_ups
        WHERE workspace_id = $1 AND next_id = ANY($2) AND NOT is_over
    ";
    let query = sqlx::query_scalar(finished).bind(change.workspace_id());
    let finished: Vec<i64> = query.bind(nexts).fetch_all(&mut *change.conn).await?;
    note_living(change, &finished).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(day: i32) -> Day {
        Day::new(Day::FIRST_IN_APP.get() + day).unwrap()
    }

    /// Day 0 is Thursday, 1 October 2026.
    #[test]
    fn days_count_as_in_the_application() {
        let next = |repeat, old, today| {
            next_day(repeat, day(old), day(today)).unwrap() - Day::FIRST_IN_APP.get()
        };
        assert_eq!(next(Repeat::Day, 10, 5), 11);
        assert_eq!(next(Repeat::WorkDay, 1, 1), 4);
        assert_eq!(next(Repeat::Weekdays { days: 0b100_0001 }, 0, 0), 3);
        assert_eq!(next(Repeat::Month { day: 31 }, 30, 0), 60);
        // What was missed is not made up for, and today still counts.
        assert_eq!(next(Repeat::Week, 0, 21), 21);
        assert_eq!(next(Repeat::TwoWeeks, 0, 15), 28);
        // A day before the calendar of the application counts as its first.
        assert_eq!(
            next_day(Repeat::Day, Day::new(0).unwrap(), day(0)).unwrap(),
            day(1).get()
        );
    }
}
