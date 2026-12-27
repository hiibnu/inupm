use inupm_protocol::{Happened, MemberId, TaskId, limits};

use super::{TaskRow, history, may_work};
use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

/// Everyone who helps, in the order they came. The owner can be among them.
async fn helpers(change: &mut Change<'_>, task: i64) -> Result<Vec<MemberId>> {
    let helpers = "
        SELECT member_id FROM task_helpers WHERE workspace_id = $1 AND task_id = $2 ORDER BY place
    ";
    let query = sqlx::query_scalar::<_, i64>(helpers).bind(change.workspace_id());
    let ids = query.bind(task).fetch_all(&mut *change.conn).await?;
    ids.into_iter().map(|id| Ok(id.try_into()?)).collect()
}

pub async fn add(change: &mut Change<'_>, task: i64, members: &[MemberId]) -> Result<()> {
    let insert = "
        INSERT INTO task_helpers (workspace_id, task_id, member_id)
        SELECT $1, $2, member FROM unnest($3::bigint[]) WITH ORDINALITY AS new (member, nth)
        ORDER BY nth
    ";
    let members: Vec<_> = members.iter().copied().map(i64::from).collect();
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(task).bind(members);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn set(change: &mut Change<'_>, id: TaskId, member: MemberId, is_helping: bool) -> Step {
    let (task, project) = TaskRow::living(change, id).await?;
    if is_helping && !may_work(change, &project, member).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let mut before = helpers(change, task.id).await?;
    if before.contains(&member) == is_helping {
        return Ok(());
    }
    let mut after = before.clone();
    if is_helping {
        if before.len() >= limits::HELPERS {
            return Err(Stop::FULL);
        }
        add(change, task.id, &[member]).await?;
        after.push(member);
    } else {
        let delete = "
            DELETE FROM task_helpers WHERE workspace_id = $1 AND task_id = $2 AND member_id = $3
        ";
        let query = sqlx::query(delete).bind(change.workspace_id());
        let query = query.bind(task.id).bind(i64::from(member));
        query.execute(&mut *change.conn).await?;
        after.retain(|it| *it != member);
    }
    // Whoever owns it does not count as a helper as long as they do.
    for list in [&mut before, &mut after] {
        list.retain(|it| i64::from(*it) != task.owner_id);
    }
    if before != after {
        let what = Happened::Helpers {
            from: before,
            to: after,
        };
        history::note(change, task.id, what).await?;
    }
    Ok(task.note(change)?)
}
