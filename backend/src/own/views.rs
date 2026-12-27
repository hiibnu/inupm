//! Ways to look at tasks that someone keeps under a name.

use inupm_protocol::{MemberId, Record, RecordKey, SavedView, Scope, ViewId, ViewPlace, limits};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::Which;
use crate::{
    Result,
    projects::{free_name, is_room, title},
    tasks::RESTORE_DAYS,
    workspaces::{Change, Step, Stop},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    member_id: i64,
    project_id: Option<i64>,
    conversation_id: Option<i64>,
    name: String,
    setup: String,
    deleted_at: Option<OffsetDateTime>,
}

impl Row {
    async fn find(change: &mut Change<'_>, id: ViewId) -> Step<Self> {
        let find = "
            SELECT id, member_id, project_id, conversation_id, name, setup, deleted_at
            FROM saved_views WHERE workspace_id = $1 AND member_id = $2 AND id = $3
        ";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me)).bind(i64::from(id));
        let row = query.fetch_optional(&mut *change.conn).await?;
        row.ok_or(Stop::UNAVAILABLE)
    }

    async fn living(change: &mut Change<'_>, id: ViewId) -> Step<Self> {
        let row = Self::find(change, id).await?;
        let is_there = row.deleted_at.is_none();
        is_there.then_some(row).ok_or(Stop::UNAVAILABLE)
    }

    fn place(&self) -> (Option<i64>, Option<i64>) {
        (self.project_id, self.conversation_id)
    }

    fn record(self) -> Result<SavedView> {
        let place = match (self.project_id, self.conversation_id) {
            (Some(id), _) => ViewPlace::Project { id: id.try_into()? },
            (None, Some(id)) => ViewPlace::Channel { id: id.try_into()? },
            (None, None) => ViewPlace::Mine,
        };
        Ok(SavedView {
            id: self.id.try_into()?,
            place,
            name: self.name,
            setup: self.setup,
        })
    }
}

/// The two columns of a place that whoever changes something sees.
async fn columns(change: &mut Change<'_>, place: ViewPlace) -> Step<(Option<i64>, Option<i64>)> {
    let (scope, columns) = match place {
        ViewPlace::Mine => return Ok((None, None)),
        ViewPlace::Project { id } => (Scope::Project { id }, (Some(id.into()), None)),
        ViewPlace::Channel { id } => {
            let id = change.meant(id);
            (Scope::Conversation { id }, (None, Some(id.into())))
        }
        ViewPlace::Unknown => return Err(Stop::UNSUPPORTED),
    };
    let is_seen = change.sees(scope).await?;
    is_seen.then_some(columns).ok_or(Stop::UNAVAILABLE)
}

fn check_setup(setup: &str) -> Step {
    let fits = !setup.is_empty() && limits::fits(setup, limits::VIEW_SETUP);
    fits.then_some(()).ok_or(Stop::INVALID)
}

/// The name itself, or with a number if another view in the same place has it.
async fn name_in(
    change: &mut Change<'_>,
    place: (Option<i64>, Option<i64>),
    name: &str,
    own: i64,
) -> Result<String> {
    let others = "
        SELECT name FROM saved_views
        WHERE workspace_id = $1 AND member_id = $2 AND id <> $3 AND deleted_at IS NULL
            AND project_id IS NOT DISTINCT FROM $4 AND conversation_id IS NOT DISTINCT FROM $5
    ";
    let query = sqlx::query_scalar(others).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(own);
    let query = query.bind(place.0).bind(place.1);
    let others = query.fetch_all(&mut *change.conn).await?;
    free_name(change, name, limits::VIEW_NAME, others).await
}

async fn has_room(change: &mut Change<'_>) -> Step {
    let count = "
        SELECT count(*) FROM saved_views
        WHERE workspace_id = $1 AND member_id = $2 AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me));
    is_room(query.fetch_one(&mut *change.conn).await?, limits::VIEWS)
}

pub async fn save(change: &mut Change<'_>, view: &SavedView) -> Step {
    let name = title(&view.name, limits::VIEW_NAME)?;
    check_setup(&view.setup)?;
    let place = columns(change, view.place).await?;
    let is_free = "
        SELECT NOT EXISTS (SELECT 1 FROM saved_views WHERE workspace_id = $1 AND id = $2)
    ";
    let query = sqlx::query_scalar(is_free).bind(change.workspace_id());
    let query = query.bind(i64::from(view.id));
    if !query.fetch_one(&mut *change.conn).await? {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change).await?;
    let name = name_in(change, place, &name, view.id.into()).await?;
    let insert = "
        INSERT INTO saved_views
            (workspace_id, id, member_id, project_id, conversation_id, name, setup)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(view.id)).bind(i64::from(change.me));
    let query = query.bind(place.0).bind(place.1);
    let query = query.bind(name).bind(&view.setup);
    query.execute(&mut *change.conn).await?;
    change.own(RecordKey::SavedView { id: view.id }, [false, true]);
    Ok(())
}

/// Whether a view with this place, name, and setup is there already.
pub async fn is_known(change: &mut Change<'_>, view: &SavedView) -> Step<bool> {
    let place = columns(change, view.place).await?;
    let is_there = "
        SELECT EXISTS (
            SELECT 1 FROM saved_views
            WHERE workspace_id = $1 AND member_id = $2 AND deleted_at IS NULL
                AND project_id IS NOT DISTINCT FROM $3
                AND conversation_id IS NOT DISTINCT FROM $4
                AND folded(name) = folded($5) AND setup = $6
        )
    ";
    let query = sqlx::query_scalar(is_there).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me));
    let query = query.bind(place.0).bind(place.1);
    let query = query
        .bind(limits::clean_title(&view.name))
        .bind(&view.setup);
    Ok(query.fetch_one(&mut *change.conn).await?)
}

pub async fn rename(change: &mut Change<'_>, id: ViewId, name: &str) -> Step {
    let name = title(name, limits::VIEW_NAME)?;
    let row = Row::living(change, id).await?;
    if row.name == name {
        return Ok(());
    }
    let name = name_in(change, row.place(), &name, row.id).await?;
    let update = "UPDATE saved_views SET name = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(name);
    query.execute(&mut *change.conn).await?;
    change.own(RecordKey::SavedView { id }, [true, true]);
    Ok(())
}

pub async fn set_up(change: &mut Change<'_>, id: ViewId, setup: &str) -> Step {
    check_setup(setup)?;
    let row = Row::living(change, id).await?;
    if row.setup == setup {
        return Ok(());
    }
    let update = "UPDATE saved_views SET setup = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(setup);
    query.execute(&mut *change.conn).await?;
    change.own(RecordKey::SavedView { id }, [true, true]);
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: ViewId) -> Step {
    let row = Row::find(change, id).await?;
    if row.deleted_at.is_some() {
        return Ok(());
    }
    let update = "UPDATE saved_views SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(change.now);
    query.execute(&mut *change.conn).await?;
    change.own(RecordKey::SavedView { id }, [true, false]);
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: ViewId) -> Step {
    let row = Row::find(change, id).await?;
    let Some(deleted_at) = row.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change).await?;
    let name = name_in(change, row.place(), &row.name, row.id).await?;
    let update = "
        UPDATE saved_views SET deleted_at = NULL, name = $3 WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(name);
    query.execute(&mut *change.conn).await?;
    change.own(RecordKey::SavedView { id }, [false, true]);
    Ok(())
}

pub async fn load(
    conn: &mut PgConnection,
    workspace: i64,
    which: Which<'_>,
) -> Result<Vec<(MemberId, Record)>> {
    if which.is_none() {
        return Ok(Vec::new());
    }
    let find = "
        SELECT id, member_id, project_id, conversation_id, name, setup, deleted_at
        FROM saved_views
        WHERE workspace_id = $1 AND member_id = ANY($2) AND deleted_at IS NULL
            AND (id = ANY($3) OR member_id = ANY($4))
    ";
    let query = sqlx::query_as::<_, Row>(find).bind(workspace);
    let query = query.bind(which.readers).bind(which.ids).bind(which.whole);
    let rows = query.fetch_all(conn).await?.into_iter();
    let records = rows.map(|row| {
        let member = row.member_id.try_into()?;
        Ok((member, Record::SavedView(row.record()?)))
    });
    records.collect()
}
