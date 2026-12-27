use inupm_protocol::{LinkIs, MessageId, RecordKey, TaskId};

use super::Head;
use crate::{
    tasks::{living_projects, may_be_linked, note_only},
    workspaces::{Change, Step, Stop},
};

/// Says which task a message is about, or that it is about none.
pub async fn link(
    change: &mut Change<'_>,
    id: MessageId,
    to: Option<TaskId>,
    only_if: Option<LinkIs>,
) -> Step {
    let head = Head::find_open(change, id).await?;
    if head.shares_task {
        return Err(Stop::UNAVAILABLE);
    }
    if let Some(to) = to {
        may_be_linked(change, to).await?;
    }
    let stored = head.task_id.map(TaskId::try_from).transpose()?;
    // A deleted one counts as none. One that is out of sight does not, so that
    // nobody takes away what they did not know of.
    let named: Vec<_> = stored.into_iter().collect();
    let living = living_projects(change.conn, change.workspace, &named).await?;
    let now = stored.filter(|_| !living.is_empty());
    let is_expected = only_if.is_none_or(|it| it.task == now || it.task == stored);
    if to == now || !is_expected {
        return Ok(());
    }
    let update = "UPDATE messages SET task_id = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(to.map(i64::from));
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Message { id }, head.scope()?);
    let about = head.task_id.into_iter().chain(to.map(i64::from));
    Ok(note_only(change, about).await?)
}
