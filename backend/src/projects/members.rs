//! Who works on a project, and whether only they see it. Section 117 of
//! `docs/ARCHITECTURE.md`.

use inupm_protocol::{MemberId, ProjectField, ProjectId, RecordKey, Scope};

use crate::{
    Result, chat,
    tasks::{Workplace, note_living},
    workspaces::{Change, Step, Stop, is_manager},
};

async fn shared(change: &mut Change<'_>, id: ProjectId) -> Step<Workplace> {
    let project = Workplace::find(change, id).await?;
    let is_shared = project.keeper.is_none();
    is_shared.then_some(project).ok_or(Stop::UNAVAILABLE)
}

/// Whoever closes a project to others stays in it.
pub async fn restrict(
    change: &mut Change<'_>,
    id: ProjectId,
    to: bool,
    only_if: Option<&ProjectField>,
) -> Step {
    let project = shared(change, id).await?;
    let now = "SELECT is_restricted FROM projects WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query_scalar::<_, bool>(now).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let is_restricted = query.fetch_one(&mut *change.conn).await?;
    let now = ProjectField::Restricted { is_restricted };
    if is_restricted == to || only_if.is_some_and(|it| *it != now) {
        return Ok(());
    }
    chat::note_everyone(change, &[project.scope()]).await?;
    if to && !is_manager(change.access) {
        write(change, id, change.me, true).await?;
    }
    let update = "UPDATE projects SET is_restricted = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(to);
    query.execute(&mut *change.conn).await?;
    Ok(note(change, id).await?)
}

pub async fn set(change: &mut Change<'_>, id: ProjectId, member: MemberId, is_in: bool) -> Step {
    let project = shared(change, id).await?;
    if is_in && !chat::are_active(change, &[member]).await? {
        return Err(Stop::UNAVAILABLE);
    }
    change.before_access(&[member], &[project.scope()]).await?;
    if write(change, id, member, is_in).await? {
        note(change, id).await?;
    }
    Ok(())
}

/// Whether anything changed.
async fn write(
    change: &mut Change<'_>,
    id: ProjectId,
    member: MemberId,
    is_in: bool,
) -> Result<bool> {
    let write = if is_in {
        "
            INSERT INTO project_members (workspace_id, project_id, member_id) VALUES ($1, $2, $3)
            ON CONFLICT DO NOTHING
        "
    } else {
        "DELETE FROM project_members WHERE workspace_id = $1 AND project_id = $2 AND member_id = $3"
    };
    let query = sqlx::query(write).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(member));
    Ok(query.execute(&mut *change.conn).await?.rows_affected() > 0)
}

/// For someone who becomes a manager or is none any more, and so gains or loses
/// every restricted project.
pub async fn tell_again(change: &mut Change<'_>) -> Result<()> {
    let restricted = "SELECT id FROM projects WHERE workspace_id = $1 AND is_restricted";
    let query = sqlx::query_scalar::<_, i64>(restricted).bind(change.workspace_id());
    for id in query.fetch_all(&mut *change.conn).await? {
        note(change, id.try_into()?).await?;
    }
    Ok(())
}

/// Also what names the project from elsewhere, because that is left out for
/// whoever does not see it.
async fn note(change: &mut Change<'_>, id: ProjectId) -> Result<()> {
    change.changed(RecordKey::Project { id }, Scope::Project { id });
    let channels = "SELECT id FROM conversations WHERE workspace_id = $1 AND project_id = $2";
    let query = sqlx::query_scalar::<_, i64>(channels).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    for id in query.fetch_all(&mut *change.conn).await? {
        let id = id.try_into()?;
        change.changed(RecordKey::Conversation { id }, Scope::Conversation { id });
    }
    let related = "
        SELECT other.id
        FROM task_relations r
            JOIN tasks own ON own.workspace_id = $1 AND own.id IN (r.low_id, r.high_id)
            JOIN tasks other ON other.workspace_id = $1 AND other.id IN (r.low_id, r.high_id)
        WHERE r.workspace_id = $1 AND own.project_id = $2 AND other.project_id <> $2
    ";
    let query = sqlx::query_scalar::<_, i64>(related).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let related = query.fetch_all(&mut *change.conn).await?;
    note_living(change, &related).await
}
