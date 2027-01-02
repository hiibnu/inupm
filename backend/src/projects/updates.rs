//! What people say from time to time about how a project goes. Section 116 of
//! `docs/ARCHITECTURE.md`. Guests are told none of it, and the log itself makes no
//! event: only how the project goes now does.

use inupm_protocol::{
    Access, ProjectField, ProjectId, ProjectUpdate, ProjectUpdateId, ProjectUpdates, RefusalReason,
    SayUpdate, Scope, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::{facts, is_room};
use crate::{
    Result,
    api::{App, Reader, Refused},
    goals::status_name,
    workspaces::{Alone, Change, Step, Stop, access_of, timestamp, visible, word},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    by_id: i64,
    said_at: OffsetDateTime,
    health: String,
    note: String,
}

impl Row {
    fn update(self) -> Result<ProjectUpdate> {
        Ok(ProjectUpdate {
            id: self.id.try_into()?,
            by: self.by_id.try_into()?,
            at: timestamp(self.said_at),
            health: word(&self.health)?,
            note: self.note,
        })
    }
}

pub enum Deed {
    /// Again under the same ID it replaces what was said, which an application
    /// does that got no answer.
    Say(SayUpdate),
    Delete,
    Restore,
}

/// What the reader is, and whether the project takes anything new. Guests and
/// private projects have no log.
async fn find(
    conn: &mut PgConnection,
    reader: Reader,
    project: ProjectId,
) -> Result<(Access, bool), Refused> {
    let access = access_of(conn, reader).await?;
    let access = access.filter(|it| *it != Access::Guest);
    let access = access.ok_or(Refused::Unavailable)?;
    let find = "
        SELECT NOT is_archived FROM projects
        WHERE workspace_id = $1 AND id = $2 AND keeper_id IS NULL
    ";
    let query = sqlx::query_scalar::<_, bool>(find).bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(project));
    let is_open = query.fetch_optional(&mut *conn).await?;
    let is_open = is_open.ok_or(Refused::Unavailable)?;
    let (scope, member) = (Scope::Project { id: project }, reader.member);
    let scopes = [scope].into();
    let visible = visible(conn, reader.workspace, &[member], Some(&scopes)).await?;
    let is_seen = visible.sees(member, scope);
    is_seen
        .then_some((access, is_open))
        .ok_or(Refused::Unavailable)
}

pub async fn page(
    app: &App,
    reader: Reader,
    project: ProjectId,
    before: Option<ProjectUpdateId>,
) -> Result<ProjectUpdates, Refused> {
    let mut tx = app
        .pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    find(&mut tx, reader, project).await?;
    // The one that the page ends at may have been deleted meanwhile.
    let find = "
        SELECT id, by_id, said_at, health, note FROM project_updates
        WHERE workspace_id = $1 AND project_id = $2 AND deleted_at IS NULL
            AND ($3::bigint IS NULL OR (said_at, id) < (
                SELECT b.said_at, b.id FROM project_updates b
                WHERE b.workspace_id = $1 AND b.project_id = $2 AND b.id = $3
            ))
        ORDER BY said_at DESC, id DESC LIMIT $4
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(project)).bind(before.map(i64::from));
    let query = query.bind(i64::try_from(limits::UPDATES_PAGE)? + 1);
    let mut rows = query.fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let has_older = rows.len() > limits::UPDATES_PAGE;
    rows.truncate(limits::UPDATES_PAGE);
    let updates = rows.into_iter().map(Row::update);
    Ok(ProjectUpdates {
        updates: updates.collect::<Result<_>>()?,
        has_older,
    })
}

/// Must run in a task of its own, like a batch.
pub async fn act(
    app: &App,
    reader: Reader,
    (project, id): (ProjectId, ProjectUpdateId),
    deed: Deed,
) -> Result<ProjectUpdates, Refused> {
    let done = under_lock(app, reader, (project, id), deed).await;
    // Also after an error, which may hide a commit that went through.
    app.hub.wake(reader.workspace);
    done?;
    page(app, reader, project, None).await
}

async fn under_lock(
    app: &App,
    reader: Reader,
    (project, id): (ProjectId, ProjectUpdateId),
    deed: Deed,
) -> Result<(), Refused> {
    let _turn = app.turn(reader.workspace).await?;
    let alone = Alone::begin(&app.pool, reader.workspace).await?;
    let mut alone = alone.ok_or(Refused::Unavailable)?;
    let (access, is_open) = find(alone.conn(), reader, project).await?;
    if !is_open {
        return Err(Refused::Unavailable);
    }
    let mut change = alone.change(reader.member, access, app.into());
    let done = match deed {
        Deed::Say(it) => say(&mut change, project, id, it).await,
        Deed::Delete => delete(&mut change, project, id).await,
        Deed::Restore => restore(&mut change, project, id).await,
    };
    done.map_err(|stop| match stop {
        Stop::Refused(RefusalReason::Invalid) => Refused::MALFORMED,
        Stop::Refused(RefusalReason::Full) => Refused::OverQuota,
        Stop::Refused(_) => Refused::Unavailable,
        Stop::TooMany(wait) => Refused::TooMany(Some(wait)),
        Stop::Failed(error) => Refused::Failed(error),
    })?;
    let events = change.finish().await?;
    alone.commit(events).await?;
    Ok(())
}

/// Whether there is room for this one, which may be there already.
async fn has_room(change: &mut Change<'_>, project: ProjectId, id: ProjectUpdateId) -> Step {
    let count = "
        SELECT count(*) FROM project_updates
        WHERE workspace_id = $1 AND project_id = $2 AND id <> $3 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let query = query.bind(i64::from(project)).bind(i64::from(id));
    let count = query.fetch_one(&mut *change.conn).await?;
    is_room(count, limits::PROJECT_UPDATES)
}

async fn say(
    change: &mut Change<'_>,
    project: ProjectId,
    id: ProjectUpdateId,
    said: SayUpdate,
) -> Step {
    let SayUpdate { health, note } = said;
    let note = limits::clean_text(&note);
    if note.is_empty() || note.contains('\0') || !limits::fits(note, limits::UPDATE_NOTE) {
        return Err(Stop::INVALID);
    }
    let name = status_name(health)?;
    has_room(change, project, id).await?;
    let store = "
        INSERT INTO project_updates AS u (workspace_id, id, project_id, by_id, said_at, health, note)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        ON CONFLICT (workspace_id, id) DO UPDATE SET health = excluded.health, note = excluded.note
            WHERE u.project_id = $3 AND u.by_id = $4 AND u.deleted_at IS NULL
    ";
    let query = sqlx::query(store).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(project));
    let query = query.bind(i64::from(change.me)).bind(change.now);
    let query = query.bind(name).bind(note);
    must_hit(query.execute(&mut *change.conn).await?.rows_affected())?;
    let health = ProjectField::Health {
        status: Some(health),
    };
    facts::set(change, project, &health, None).await
}

/// Only one's own. How the project goes stays as it was said.
async fn delete(change: &mut Change<'_>, project: ProjectId, id: ProjectUpdateId) -> Step {
    let update = "
        UPDATE project_updates SET deleted_at = COALESCE(deleted_at, $5)
        WHERE workspace_id = $1 AND id = $2 AND project_id = $3 AND by_id = $4
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(project));
    let query = query.bind(i64::from(change.me)).bind(change.now);
    must_hit(query.execute(&mut *change.conn).await?.rows_affected())
}

async fn restore(change: &mut Change<'_>, project: ProjectId, id: ProjectUpdateId) -> Step {
    has_room(change, project, id).await?;
    let update = "
        UPDATE project_updates SET deleted_at = NULL
        WHERE workspace_id = $1 AND id = $2 AND project_id = $3 AND by_id = $4
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(project));
    let query = query.bind(i64::from(change.me));
    must_hit(query.execute(&mut *change.conn).await?.rows_affected())
}

/// It is not there, or someone else's.
fn must_hit(rows: u64) -> Step {
    if rows == 0 {
        return Err(Stop::UNAVAILABLE);
    }
    Ok(())
}
