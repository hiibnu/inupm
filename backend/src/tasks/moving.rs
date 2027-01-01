//! Tasks that go to another project, with everything that hangs on them.

use std::collections::HashMap;

use inupm_protocol::{Happened, KeyIn, MessageId, ProjectId, RecordKey, Scope, TaskId};

use super::{
    TaskRow, Workplace, history, parts, repeating::note_finished, stage::forget_leaving, tags,
};
use crate::{
    Error, Result,
    inbox::{self, Whose},
    projects::{StageRow, stages_of},
    workspaces::{Change, Step, Stop},
};

pub async fn move_task(
    change: &mut Change<'_>,
    id: TaskId,
    to: ProjectId,
    from: ProjectId,
) -> Step {
    if to == from {
        return Err(Stop::INVALID);
    }
    let (task, here) = TaskRow::living(change, id).await?;
    let there = Workplace::find(change, to).await?;
    if here.id != from {
        return Ok(());
    }
    let mut moving = vec![task];
    moving.extend(parts::living_parts(change, moving[0].id).await?);
    let ids: Vec<_> = moving.iter().map(|it| it.id).collect();
    if there.keeper.is_some() && !can_be_private(change, &ids).await? {
        return Err(Stop::UNAVAILABLE);
    }
    if moving[0].whole_id.is_some() {
        parts::join(change, &moving[0], &here, None).await?;
    }
    parts::let_deleted_go(change, moving[0].id).await?;
    if here.keeper.is_some() {
        tags::leave_private(change, &ids).await?;
    }
    forget_leaving(change, &ids).await?;
    let landed = land(change, &moving, &there).await?;

    let entries = moving.iter().zip(&landed).map(|(task, landed)| {
        let to = KeyIn {
            project: there.id,
            number: landed.number.try_into()?,
        };
        let what = Happened::Project {
            from: Some(task.key()?),
            to: Some(to),
        };
        Ok((task.id, what))
    });
    let entries = entries.collect::<Result<Vec<_>>>()?;
    history::note_all(change, entries).await?;
    for task in &moving {
        let key = RecordKey::Task { id: task.task()? };
        change.moved(key, here.scope(), there.scope());
    }
    if here.keeper != there.keeper {
        part_private_from_shared(change, &ids).await?;
    }
    change.has_dated(&ids);
    inbox::settle(change, Whose::Tasks(&ids)).await?;
    note_related(change, &ids).await?;
    note_finished(change, &ids).await?;
    Ok(note_messages(change, &ids, there.keeper.is_some()).await?)
}

/// Whether nobody else had to do with these tasks, so that hiding them takes
/// nothing away from anyone. `details::PEOPLE` has the same conditions.
async fn can_be_private(change: &mut Change<'_>, tasks: &[i64]) -> Result<bool> {
    let others = "
        SELECT NOT EXISTS (
            SELECT 1 FROM tasks WHERE workspace_id = $1 AND id = ANY($2) AND owner_id <> $3
        ) AND NOT EXISTS (
            SELECT 1 FROM task_helpers
            WHERE workspace_id = $1 AND task_id = ANY($2) AND member_id <> $3
        ) AND NOT EXISTS (
            SELECT 1 FROM task_steps
            WHERE workspace_id = $1 AND task_id = ANY($2) AND owner_id <> $3 AND deleted_at IS NULL
        ) AND NOT EXISTS (
            SELECT 1 FROM task_files
            WHERE workspace_id = $1 AND task_id = ANY($2) AND added_by <> $3
                AND removed_at IS NULL
        ) AND NOT EXISTS (
            SELECT 1 FROM comments
            WHERE workspace_id = $1 AND task_id = ANY($2) AND author_id <> $3
                AND deleted_at IS NULL
        ) AND NOT EXISTS (
            SELECT 1 FROM comments c JOIN comment_reactions r
                ON r.workspace_id = c.workspace_id AND r.comment_id = c.id
            WHERE c.workspace_id = $1 AND c.task_id = ANY($2) AND r.member_id <> $3
                AND c.deleted_at IS NULL
        ) AND NOT EXISTS (
            SELECT 1 FROM task_changes
            WHERE workspace_id = $1 AND task_id = ANY($2)
                AND (changed_by <> $3 OR rule_id IS NOT NULL)
        ) AND NOT EXISTS (
            SELECT 1 FROM task_relations r JOIN tasks t ON t.workspace_id = r.workspace_id
                AND (r.low_id = ANY($2) AND t.id = r.high_id
                    OR r.high_id = ANY($2) AND t.id = r.low_id)
            WHERE r.workspace_id = $1 AND t.deleted_at IS NULL
        ) AND NOT EXISTS (
            SELECT 1 FROM messages
            WHERE workspace_id = $1 AND task_id = ANY($2) AND deleted_at IS NULL
        )
    ";
    let query = sqlx::query_scalar(others).bind(change.workspace_id());
    let query = query.bind(tasks).bind(i64::from(change.me));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

struct Landed {
    number: i32,
    stage: i64,
}

/// Puts these tasks into the project, whole first, each with the number that it
/// had there before or a new one.
async fn land(
    change: &mut Change<'_>,
    tasks: &[TaskRow],
    there: &Workplace,
) -> Result<Vec<Landed>> {
    let ids: Vec<_> = tasks.iter().map(|it| it.id).collect();
    let to = i64::from(there.id);
    let from = tasks.first().map_or(to, |it| it.project_id);
    let stages = stages_of(change, &[from, to]).await?;
    let known = "
        SELECT task_id, number, left_stage_id, landed_stage_id FROM task_keys
        WHERE workspace_id = $1 AND project_id = $2 AND task_id = ANY($3)
    ";
    let query = sqlx::query_as::<_, (i64, i32, Option<i64>, Option<i64>)>(known);
    let query = query.bind(change.workspace_id()).bind(to).bind(&ids);
    let known = query.fetch_all(&mut *change.conn).await?.into_iter();
    let known: HashMap<_, _> = known
        .map(|(id, number, left, landed)| (id, (number, left.zip(landed))))
        .collect();
    let new = i32::try_from(tasks.len() - known.len())?;
    let count = "
        UPDATE projects SET last_number = last_number + $3 WHERE workspace_id = $1 AND id = $2
        RETURNING last_number - $3
    ";
    let query = sqlx::query_scalar::<_, i32>(count).bind(change.workspace_id());
    let query = query.bind(to).bind(new);
    let mut last = query.fetch_one(&mut *change.conn).await?;
    let mut landed = Vec::new();
    for task in tasks {
        let before = known.get(&task.id);
        let number = before.map_or_else(
            || {
                last += 1;
                last
            },
            |it| it.0,
        );
        let stage = landing_stage(&stages, task, to, before.and_then(|it| it.1));
        let stage = stage.ok_or(Error::Bug("a project without a status for new work"))?;
        landed.push(Landed { number, stage });
    }

    let numbers: Vec<_> = landed.iter().map(|it| it.number).collect();
    let stages: Vec<_> = landed.iter().map(|it| it.stage).collect();
    // One statement, because a part is always in the project of its whole.
    let update = "
        UPDATE tasks SET project_id = $2, number = new.number, stage_id = new.stage
        FROM unnest($3::bigint[], $4::integer[], $5::bigint[]) AS new (id, number, stage)
        WHERE tasks.workspace_id = $1 AND tasks.id = new.id
    ";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(to);
    let query = query.bind(&ids).bind(numbers).bind(&stages);
    query.execute(&mut *change.conn).await?;
    let left: Vec<_> = tasks.iter().map(|it| it.stage_id).collect();
    let remember = "
        UPDATE task_keys SET left_at = $3, left_stage_id = new.left_stage,
            landed_stage_id = new.landed
        FROM unnest($4::bigint[], $5::bigint[], $6::bigint[]) AS new (id, left_stage, landed)
        WHERE task_keys.workspace_id = $1 AND task_keys.project_id = $2
            AND task_keys.task_id = new.id
    ";
    let query = sqlx::query(remember).bind(change.workspace_id()).bind(from);
    let query = query.bind(change.now).bind(ids).bind(left).bind(stages);
    query.execute(&mut *change.conn).await?;
    Ok(landed)
}

/// The status that a task gets in project `to`. `before` has the one that it
/// had there last, and the one that it got when it left.
fn landing_stage(
    stages: &[StageRow],
    task: &TaskRow,
    to: i64,
    before: Option<(i64, i64)>,
) -> Option<i64> {
    let find = |id| stages.iter().find(|it| it.id == id);
    // Itself, or what stands for it as long as it is deleted.
    let now = |id| {
        let mut stage = find(id)?;
        while stage.deleted_at.is_some() {
            stage = find(stage.replaced_by?)?;
        }
        Some(stage)
    };
    let present = find(task.stage_id)?;
    if let Some((left, landed)) = before
        && let Some(old) = find(left)
        && let Some(back) = now(left)
    {
        let is_untouched = now(landed).is_some_and(|it| it.id == present.id);
        // A move never finishes a task or opens it again.
        let is_as_far = (back.kind == "done") == (present.kind == "done");
        if (is_untouched || old.kind == present.kind) && is_as_far {
            return Some(back.id);
        }
    }
    let first = |fits: &dyn Fn(&str) -> bool| {
        let mut there = stages.iter();
        let is_it =
            |it: &&StageRow| it.project_id == to && it.deleted_at.is_none() && fits(&it.kind);
        there.find(is_it).map(|it| it.id)
    };
    let is_under_way = |kind: &str| !matches!(kind, "not_started" | "done");
    first(&|kind| kind == present.kind)
        .or_else(|| first(&|kind| is_under_way(&present.kind) && is_under_way(kind)))
        .or_else(|| first(&|kind| kind == "not_started"))
}

/// A private task and a shared one do not name each other.
async fn part_private_from_shared(change: &mut Change<'_>, tasks: &[i64]) -> Result<()> {
    let delete = "
        DELETE FROM task_relations r
        USING tasks low, tasks high, projects a, projects b
        WHERE r.workspace_id = $1 AND (r.low_id = ANY($2) OR r.high_id = ANY($2))
            AND low.workspace_id = $1 AND low.id = r.low_id
            AND high.workspace_id = $1 AND high.id = r.high_id
            AND a.workspace_id = $1 AND a.id = low.project_id
            AND b.workspace_id = $1 AND b.id = high.project_id
            AND a.keeper_id IS DISTINCT FROM b.keeper_id
        RETURNING r.low_id, r.high_id
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(delete).bind(change.workspace_id());
    let gone = query.bind(tasks).fetch_all(&mut *change.conn).await?;
    let others = gone.into_iter().flat_map(|(low, high)| [low, high]);
    let others: Vec<_> = others.filter(|it| !tasks.contains(it)).collect();
    note_living(change, &others).await
}

/// `Relation.project` changed in all that have to do with these.
async fn note_related(change: &mut Change<'_>, tasks: &[i64]) -> Result<()> {
    let others = "
        SELECT high_id FROM task_relations WHERE workspace_id = $1 AND low_id = ANY($2)
        UNION
        SELECT low_id FROM task_relations WHERE workspace_id = $1 AND high_id = ANY($2)
    ";
    let query = sqlx::query_scalar::<_, i64>(others).bind(change.workspace_id());
    let mut others = query.bind(tasks).fetch_all(&mut *change.conn).await?;
    others.retain(|it| !tasks.contains(it));
    note_living(change, &others).await
}

pub async fn note_living(change: &mut Change<'_>, tasks: &[i64]) -> Result<()> {
    let living = "
        SELECT * FROM tasks WHERE workspace_id = $1 AND id = ANY($2) AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, TaskRow>(living).bind(change.workspace_id());
    for task in query.bind(tasks).fetch_all(&mut *change.conn).await? {
        task.note(change)?;
    }
    Ok(())
}

/// `TaskLink.project` changed in every message about these. No message is about
/// a private one, also not one that can come back.
async fn note_messages(change: &mut Change<'_>, tasks: &[i64], is_private: bool) -> Result<()> {
    if is_private {
        let update = "
            UPDATE messages SET task_id = NULL, shared_key = NULL, shared_title = NULL
            WHERE workspace_id = $1 AND task_id = ANY($2) AND deleted_at IS NOT NULL
        ";
        let query = sqlx::query(update).bind(change.workspace_id());
        query.bind(tasks).execute(&mut *change.conn).await?;
        return Ok(());
    }
    let messages = "
        SELECT id, conversation_id FROM messages
        WHERE workspace_id = $1 AND task_id = ANY($2) AND deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(messages).bind(change.workspace_id());
    for (id, conversation) in query.bind(tasks).fetch_all(&mut *change.conn).await? {
        let id = MessageId::try_from(id)?;
        let conversation = Scope::Conversation {
            id: conversation.try_into()?,
        };
        change.changed(RecordKey::Message { id }, conversation);
    }
    Ok(())
}
