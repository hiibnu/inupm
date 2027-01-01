//! Rooms that meetings take, one at a time. Section 111 of `docs/ARCHITECTURE.md`.

use std::collections::BTreeMap;

use inupm_domain::Permission;
use inupm_protocol::{
    Booking, Meeting, MeetingPlan, MeetingRoom, MessageId, Record, RecordKey, RoomId, Scope,
    WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use super::end;
use crate::{
    Result,
    projects::is_room,
    tasks::RESTORE_DAYS,
    workspaces::{Change, Step, Stop, may, time_of, timestamp, title},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    name: String,
    deleted_at: Option<OffsetDateTime>,
}

impl Row {
    /// Also a deleted one, if whoever changes something may manage rooms.
    async fn find(change: &mut Change<'_>, id: RoomId) -> Step<Self> {
        may_manage(change)?;
        let find =
            "SELECT id, name, deleted_at FROM meeting_rooms WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let row = query.bind(i64::from(id));
        let row = row.fetch_optional(&mut *change.conn).await?;
        row.ok_or(Stop::UNAVAILABLE)
    }
}

fn may_manage(change: &Change<'_>) -> Step {
    let may = may(change.access, Permission::ManageRooms);
    may.then_some(()).ok_or(Stop::UNAVAILABLE)
}

fn key(id: RoomId) -> RecordKey {
    RecordKey::MeetingRoom { id }
}

async fn is_taken(change: &mut Change<'_>, name: &str, own: i64) -> Step {
    let is_taken = "
        SELECT EXISTS (
            SELECT 1 FROM meeting_rooms
            WHERE workspace_id = $1 AND id <> $3 AND folded(name) = folded($2)
                AND deleted_at IS NULL
        )
    ";
    let query = sqlx::query_scalar(is_taken).bind(change.workspace_id());
    let is_taken: bool = query
        .bind(name)
        .bind(own)
        .fetch_one(&mut *change.conn)
        .await?;
    (!is_taken).then_some(()).ok_or(Stop::TAKEN)
}

async fn has_space(change: &mut Change<'_>) -> Step {
    let count = "SELECT count(*) FROM meeting_rooms WHERE workspace_id = $1 AND deleted_at IS NULL";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    is_room(
        query.fetch_one(&mut *change.conn).await?,
        limits::MEETING_ROOMS,
    )
}

pub async fn create(change: &mut Change<'_>, id: RoomId, name: &str) -> Step {
    may_manage(change)?;
    let name = title(name, limits::MEETING_ROOM_NAME)?;
    let is_free =
        "SELECT NOT EXISTS (SELECT 1 FROM meeting_rooms WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(is_free).bind(change.workspace_id());
    let is_free: bool = query
        .bind(i64::from(id))
        .fetch_one(&mut *change.conn)
        .await?;
    if !is_free {
        return Err(Stop::UNAVAILABLE);
    }
    is_taken(change, &name, id.into()).await?;
    has_space(change).await?;
    let insert = "INSERT INTO meeting_rooms (workspace_id, id, name) VALUES ($1, $2, $3)";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(&name);
    query.execute(&mut *change.conn).await?;
    change.created(key(id), Scope::Workspace);
    Ok(())
}

pub async fn rename(change: &mut Change<'_>, id: RoomId, name: &str) -> Step {
    let row = Row::find(change, id).await?;
    if row.deleted_at.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    let name = title(name, limits::MEETING_ROOM_NAME)?;
    if row.name == name {
        return Ok(());
    }
    is_taken(change, &name, row.id).await?;
    let update = "UPDATE meeting_rooms SET name = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(&name);
    query.execute(&mut *change.conn).await?;
    change.changed(key(id), Scope::Workspace);
    Ok(())
}

async fn set_deleted(change: &mut Change<'_>, id: i64, at: Option<OffsetDateTime>) -> Result<()> {
    let update = "UPDATE meeting_rooms SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(id);
    query.bind(at).execute(&mut *change.conn).await?;
    Ok(())
}

/// Its meetings keep it in their rows. Nobody can take it meanwhile, so all of
/// them fit when it returns.
pub async fn delete(change: &mut Change<'_>, id: RoomId) -> Step {
    let row = Row::find(change, id).await?;
    if row.deleted_at.is_none() {
        set_deleted(change, row.id, Some(change.now)).await?;
        change.removed(key(id), Scope::Workspace);
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: RoomId) -> Step {
    let row = Row::find(change, id).await?;
    let Some(deleted_at) = row.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    is_taken(change, &row.name, row.id).await?;
    has_space(change).await?;
    set_deleted(change, row.id, None).await?;
    change.created(key(id), Scope::Workspace);
    Ok(())
}

/// The room that a meeting gets when it is planned or changed: none if it is no
/// more, and an error if another meeting has it at that time.
pub(super) async fn book(
    change: &mut Change<'_>,
    meeting: MessageId,
    plan: &MeetingPlan,
    asked: Option<RoomId>,
) -> Step<Option<RoomId>> {
    let Some(room) = asked else {
        return Ok(None);
    };
    match look(change, meeting, plan, room).await? {
        (false, _) => Ok(None),
        (true, true) => Ok(Some(room)),
        (true, false) => Err(Stop::TAKEN),
    }
}

/// The room that a meeting still has when it returns. Another one may have taken
/// it meanwhile, and then this one is without.
pub(super) async fn keep(change: &mut Change<'_>, meeting: &Meeting) -> Result<Option<RoomId>> {
    let Some(room) = meeting.plan.room else {
        return Ok(None);
    };
    let found = look(change, meeting.id, &meeting.plan, room).await?;
    Ok((found == (true, true)).then_some(room))
}

/// Whether the room is there, and whether no other meeting has it at that time.
/// Nothing else can take it until this change is done, because all changes of a
/// workspace wait for each other.
async fn look(
    change: &mut Change<'_>,
    meeting: MessageId,
    plan: &MeetingPlan,
    room: RoomId,
) -> Result<(bool, bool)> {
    let look = "
        SELECT EXISTS (
            SELECT 1 FROM meeting_rooms
            WHERE workspace_id = $1 AND id = $2 AND deleted_at IS NULL
        ), NOT EXISTS (
            SELECT 1 FROM meetings
            WHERE workspace_id = $1 AND room_id = $2 AND id <> $3 AND NOT is_cancelled
                AND starts_at < $5 AND ends_at > $4
        )
    ";
    let query = sqlx::query_as(look).bind(change.workspace_id());
    let query = query.bind(i64::from(room)).bind(i64::from(meeting));
    let query = query.bind(time_of(plan.at)?).bind(end(plan)?);
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Tells everyone when rooms are taken, if that is different after a change of a
/// meeting. Nothing stands for one that has none or does not take place.
pub(super) async fn tell(
    change: &mut Change<'_>,
    before: Option<&MeetingPlan>,
    after: Option<&MeetingPlan>,
) -> Result<()> {
    let taken = |plan: &MeetingPlan| Some((plan.room?, plan.at, plan.minutes));
    let [before, after] = [before, after].map(|it| it.and_then(taken));
    if before == after {
        return Ok(());
    }
    let rooms: Vec<_> = [before, after]
        .into_iter()
        .flatten()
        .map(|it| it.0)
        .collect();
    let living = "
        SELECT id FROM meeting_rooms
        WHERE workspace_id = $1 AND id = ANY($2) AND deleted_at IS NULL
    ";
    let query = sqlx::query_scalar::<_, i64>(living).bind(change.workspace_id());
    let rooms: Vec<_> = rooms.into_iter().map(i64::from).collect();
    for id in query.bind(rooms).fetch_all(&mut *change.conn).await? {
        change.changed(key(id.try_into()?), Scope::Workspace);
    }
    Ok(())
}

/// These rooms, or all without a list. Deleted ones are left out.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    rooms: Option<&[i64]>,
) -> Result<Vec<Record>> {
    if rooms.is_some_and(<[_]>::is_empty) {
        return Ok(Vec::new());
    }
    let find = "
        SELECT id, name FROM meeting_rooms
        WHERE workspace_id = $1 AND deleted_at IS NULL AND ($2::bigint[] IS NULL OR id = ANY($2))
        ORDER BY id
    ";
    let query = sqlx::query_as::<_, (i64, String)>(find).bind(i64::from(workspace));
    let rooms = query.bind(rooms).fetch_all(&mut *conn).await?;
    let ids: Vec<_> = rooms.iter().map(|it| it.0).collect();
    let mut taken = bookings(conn, workspace, &ids).await?;
    let records = rooms.into_iter().map(|(id, name)| {
        Ok(Record::MeetingRoom(MeetingRoom {
            id: id.try_into()?,
            name,
            taken: taken.remove(&id).unwrap_or_default(),
        }))
    });
    records.collect()
}

#[derive(FromRow)]
struct Taken {
    room_id: i64,
    id: i64,
    starts_at: OffsetDateTime,
    minutes: i32,
}

/// The next meetings in each room.
async fn bookings(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    rooms: &[i64],
) -> Result<BTreeMap<i64, Vec<Booking>>> {
    let find = "
        SELECT asked.id AS room_id, next.id, next.starts_at, next.minutes
        FROM unnest($2::bigint[]) AS asked (id) CROSS JOIN LATERAL (
            SELECT m.id, m.starts_at,
                (extract(epoch FROM m.ends_at - m.starts_at) / 60)::integer AS minutes
            FROM meetings m
            WHERE m.workspace_id = $1 AND m.room_id = asked.id AND NOT m.is_cancelled
                AND m.ends_at > now()
            ORDER BY m.ends_at, m.id LIMIT $3
        ) AS next
        ORDER BY next.starts_at, next.id
    ";
    let query = sqlx::query_as::<_, Taken>(find).bind(i64::from(workspace));
    let query = query
        .bind(rooms)
        .bind(i64::try_from(limits::ROOM_BOOKINGS)?);
    let mut taken: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for row in query.fetch_all(conn).await? {
        taken.entry(row.room_id).or_default().push(Booking {
            meeting: row.id.try_into()?,
            at: timestamp(row.starts_at),
            minutes: row.minutes.try_into()?,
        });
    }
    Ok(taken)
}
