//! Tags on tasks.

use std::collections::{BTreeMap, HashMap};

use inupm_protocol::{Happened, Rank, TagId, TaskId, limits};

use super::{List, Spot, TaskRow, Workplace, history, rank_in};
use crate::{
    Result,
    projects::{TagRow, find_tag, meanings, share_tag},
    rules,
    workspaces::{Change, Step, Stop},
};

/// What stands on a task, in its order.
async fn tags_of(change: &mut Change<'_>, task: i64) -> Result<Vec<i64>> {
    let tags =
        "SELECT tag_id FROM task_tags WHERE workspace_id = $1 AND task_id = $2 ORDER BY rank";
    let query = sqlx::query_scalar(tags).bind(change.workspace_id());
    Ok(query.bind(task).fetch_all(&mut *change.conn).await?)
}

/// The ID that goes on a task of this project for a tag, which must mean a
/// living one, and that one. On a shared task everyone knows it from now on.
async fn put(change: &mut Change<'_>, project: &Workplace, tag: TagId) -> Step<(i64, TagRow)> {
    let tag = find_tag(change, tag).await?;
    let means = meanings(change, &[tag.id]).await?.remove(&tag.id);
    let mut means = means.ok_or(Stop::UNAVAILABLE)?;
    if project.keeper.is_some() || tag.keeper_id.is_none() {
        return Ok((tag.id, means));
    }
    if means.keeper_id.is_some() {
        share_tag(change, &means).await?;
        means.keeper_id = None;
    }
    Ok((means.id, means))
}

/// For a task that has none yet, without looking at anything.
pub async fn insert(change: &mut Change<'_>, task: i64, tags: &[i64]) -> Result<()> {
    let insert = "
        INSERT INTO task_tags (workspace_id, task_id, tag_id, rank)
        SELECT $1, $2, tag, nth * $4 FROM unnest($3::bigint[]) WITH ORDINALITY AS new (tag, nth)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id()).bind(task);
    let query = query.bind(tags).bind(Rank::GAP);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// For a task that has none yet.
pub async fn put_all(
    change: &mut Change<'_>,
    project: &Workplace,
    task: i64,
    tags: &[TagId],
) -> Step {
    let mut wanted = Vec::new();
    for tag in tags {
        let (id, _) = put(change, project, *tag).await?;
        if !wanted.contains(&id) {
            wanted.push(id);
        }
    }
    if wanted.len() > limits::TASK_TAGS {
        return Err(Stop::FULL);
    }
    Ok(insert(change, task, &wanted).await?)
}

pub async fn tag(
    change: &mut Change<'_>,
    id: TaskId,
    tag: TagId,
    is_on: bool,
    before: Option<TagId>,
) -> Step {
    let before = before.map(|it| change.meant_tag(it));
    if before == Some(change.meant_tag(tag)) {
        return Err(Stop::INVALID);
    }
    let (task, project) = TaskRow::living(change, id).await?;
    if is_on {
        put_on(change, &task, &project, tag, before).await
    } else {
        take_off(change, &task, tag).await
    }
}

async fn put_on(
    change: &mut Change<'_>,
    task: &TaskRow,
    project: &Workplace,
    tag: TagId,
    before: Option<TagId>,
) -> Step {
    let (tag, means) = put(change, project, tag).await?;
    let tags = tags_of(change, task.id).await?;
    let is_there = tags.contains(&tag);
    if is_there && before.is_none() {
        return Ok(());
    }
    if !is_there && tags.len() >= limits::TASK_TAGS {
        return Err(Stop::FULL);
    }
    let before = before.map(i64::from).filter(|it| tags.contains(it));
    let spot = before.map_or(Spot::Last, Spot::Before);
    let rank = rank_in(change, &List::TAGS, task.id, spot, tag).await?;
    let Some(rank) = rank else {
        return Ok(());
    };
    let upsert = "
        INSERT INTO task_tags (workspace_id, task_id, tag_id, rank) VALUES ($1, $2, $3, $4)
        ON CONFLICT (workspace_id, task_id, tag_id) DO UPDATE SET rank = excluded.rank
    ";
    let query = sqlx::query(upsert).bind(change.workspace_id());
    let query = query.bind(task.id).bind(tag).bind(rank);
    query.execute(&mut *change.conn).await?;
    let known = meanings(change, &tags).await?;
    if known.values().all(|it| it.id != means.id) {
        rules::hear_tag(change, task.project_id, task.id, means.id).await?;
        let what = Happened::Tagged {
            tag: means.tag()?,
            name: means.name,
        };
        history::note(change, task.id, what).await?;
    }
    Ok(task.note(change)?)
}

async fn take_off(change: &mut Change<'_>, task: &TaskRow, tag: TagId) -> Step {
    let tag = find_tag(change, tag).await?;
    let tags = tags_of(change, task.id).await?;
    let known = meanings(change, &[&tags[..], &[tag.id]].concat()).await?;
    let means = known.get(&tag.id);
    // A private one that was put on a shared task stands there as what it means.
    let stands = [Some(tag.id), means.map(|it| it.id)];
    let is_it = |it: &i64| *it == tag.id || tag.keeper_id.is_some() && stands.contains(&Some(*it));
    let (gone, left): (Vec<_>, Vec<_>) = tags.into_iter().partition(is_it);
    if gone.is_empty() {
        return Ok(());
    }
    let delete = "
        DELETE FROM task_tags WHERE workspace_id = $1 AND task_id = $2 AND tag_id = ANY($3)
    ";
    let query = sqlx::query(delete).bind(change.workspace_id());
    let query = query.bind(task.id).bind(gone);
    query.execute(&mut *change.conn).await?;
    if let Some(means) = means {
        let mut left = left.iter().filter_map(|it| known.get(it));
        if !left.any(|it| it.id == means.id) {
            let what = Happened::Untagged {
                tag: means.tag()?,
                name: means.name.clone(),
            };
            history::note(change, task.id, what).await?;
        }
    }
    Ok(task.note(change)?)
}

/// Before private tasks become shared: each of their tags gives way to the one
/// that it means, so that nobody reads the old name of something merged.
pub async fn leave_private(change: &mut Change<'_>, tasks: &[i64]) -> Step {
    let tags = "
        SELECT task_id, tag_id FROM task_tags WHERE workspace_id = $1 AND task_id = ANY($2)
        ORDER BY task_id, rank
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(tags).bind(change.workspace_id());
    let rows = query.bind(tasks).fetch_all(&mut *change.conn).await?;
    let ids: Vec<_> = rows.iter().map(|it| it.1).collect();
    let known = meanings(change, &ids).await?;
    let private: HashMap<_, _> = known.values().map(|it| (it.id, it)).collect();
    for tag in private.values().filter(|it| it.keeper_id.is_some()) {
        share_tag(change, tag).await?;
    }
    let mut wanted = BTreeMap::<_, Vec<_>>::new();
    for (task, tag) in rows {
        let wanted = wanted.entry(task).or_default();
        if let Some(means) = known.get(&tag)
            && !wanted.contains(&means.id)
        {
            wanted.push(means.id);
        }
    }
    let delete = "DELETE FROM task_tags WHERE workspace_id = $1 AND task_id = ANY($2)";
    let query = sqlx::query(delete).bind(change.workspace_id());
    query.bind(tasks).execute(&mut *change.conn).await?;
    for (task, tags) in wanted {
        insert(change, task, &tags).await?;
    }
    Ok(())
}
