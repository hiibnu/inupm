//! Taking a seat in a call and getting up, and what follows from it for the
//! call, its line, and its events. The only place that writes any of them.
//! Section 72 of `docs/ARCHITECTURE.md`.

use inupm_protocol::{
    Call, CallSeat, CallState, ChatLine, ConversationId, MessageId, RecordKey, Scope, WorkspaceId,
    limits,
};
use sqlx::{FromRow, types::Json};

use super::{
    livekit::PREFIX,
    records::{Of, load},
};
use crate::{
    Error, Result,
    chat::{self, Room},
    inbox, meetings,
    workspaces::{Change, Step, Stop, timestamp},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    conversation_id: i64,
    begun_by: i64,
    meeting_id: Option<i64>,
    state: String,
    room: Vec<u8>,
}

impl Row {
    async fn find(change: &mut Change<'_>, id: i64) -> Result<Option<Self>> {
        let find = "SELECT * FROM calls WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as(find).bind(change.workspace_id()).bind(id);
        Ok(query.fetch_optional(&mut *change.conn).await?)
    }

    /// The one of this meeting, or without one that of the conversation itself.
    async fn living_in(
        change: &mut Change<'_>,
        id: ConversationId,
        meeting: Option<MessageId>,
    ) -> Result<Option<Self>> {
        let find = "
            SELECT * FROM calls
            WHERE workspace_id = $1 AND conversation_id = $2 AND ended_at IS NULL
                AND meeting_id IS NOT DISTINCT FROM $3
        ";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id)).bind(meeting.map(i64::from));
        Ok(query.fetch_optional(&mut *change.conn).await?)
    }

    fn lives(&self) -> bool {
        self.rings() || self.state == "running"
    }

    fn rings(&self) -> bool {
        self.state == "ringing"
    }
}

/// What a room is called at LiveKit.
pub fn room_name(room: &[u8]) -> String {
    use std::fmt::Write;
    let mut name = PREFIX.to_owned();
    for byte in room {
        // Writing into a text never fails.
        write!(name, "{byte:02x}").ok();
    }
    name
}

/// Where someone wants to sit down.
#[derive(Clone, Copy)]
pub enum Wanted {
    /// In the call of this conversation or of a meeting there, whether it is
    /// there already or not.
    In(ConversationId, Option<MessageId>),
    Call(MessageId),
}

pub struct Seated {
    pub call: Call,
    pub seat: CallSeat,
    /// Its name at LiveKit.
    pub room: String,
}

/// Takes a seat for whoever changes something and gets them up from any other
/// one. `None` if the call is full.
pub async fn take(change: &mut Change<'_>, session: i64, wanted: Wanted) -> Step<Option<Seated>> {
    let me = i64::from(change.me);
    let (conversation, live) = match wanted {
        Wanted::In(id, meeting) => (id, Row::living_in(change, id, meeting).await?),
        Wanted::Call(id) => {
            let row = Row::find(change, id.into()).await?;
            let row = row.filter(Row::lives).ok_or(Stop::UNAVAILABLE)?;
            let id = ConversationId::try_from(row.conversation_id)?;
            (id, Some(row))
        }
    };
    let place = Room::find(change, conversation).await?;
    let may = match wanted {
        Wanted::In(..) => place.may_post(),
        Wanted::Call(_) => place.may_write(),
    };
    if !may {
        return Err(Stop::UNAVAILABLE);
    }
    let meeting = match wanted {
        Wanted::In(_, meeting) => meeting,
        Wanted::Call(_) => None,
    };
    if let Some(meeting) = meeting {
        meetings::check_way_in(change, meeting, conversation, live.is_some()).await?;
    }
    if let Some(live) = &live {
        let others = "
            SELECT count(*) FROM call_people
            WHERE workspace_id = $1 AND call_id = $2 AND member_id <> $3 AND left_at IS NULL
        ";
        let query = sqlx::query_scalar::<_, i64>(others).bind(change.workspace_id());
        let query = query.bind(live.id).bind(me);
        let others = query.fetch_one(&mut *change.conn).await?;
        if usize::try_from(others)? >= limits::CALL_PEOPLE {
            return Ok(None);
        }
    }

    let here = live.as_ref().map(|it| it.id);
    let elsewhere = "
        SELECT stay FROM call_people
        WHERE workspace_id = $1 AND member_id = $2 AND left_at IS NULL
            AND call_id IS DISTINCT FROM $3
    ";
    let query = sqlx::query_scalar(elsewhere).bind(change.workspace_id());
    let query = query.bind(me).bind(here);
    let elsewhere: Vec<i64> = query.fetch_all(&mut *change.conn).await?;
    end(change, &elsewhere).await?;

    let (id, room) = match live {
        Some(live) => {
            if live.rings() && live.begun_by != me {
                let answer = "
                    UPDATE calls SET state = 'running', running_at = greatest($3, begun_at)
                    WHERE workspace_id = $1 AND id = $2
                ";
                let query = sqlx::query(answer).bind(change.workspace_id());
                let query = query.bind(live.id).bind(change.now);
                query.execute(&mut *change.conn).await?;
            }
            let id = MessageId::try_from(live.id)?;
            (id, live.room)
        }
        None => begin(change, conversation, place.is_direct(), meeting).await?,
    };
    let stay = change.tools.mint.next(change.now)?;
    // Another device of the same member loses its seat here, without leaving.
    let sit = "
        INSERT INTO call_people (workspace_id, call_id, member_id, stay, session_id, first_at,
            came_at)
        VALUES ($1, $2, $3, $4, $5, $6, $6)
        ON CONFLICT (workspace_id, call_id, member_id) DO UPDATE SET stay = $4, session_id = $5,
            came_at = greatest($6, call_people.first_at), left_at = NULL, heard_at = NULL,
            missing_at = NULL
    ";
    let query = sqlx::query(sit).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(me).bind(i64::from(stay));
    let query = query.bind(session).bind(change.now);
    query.execute(&mut *change.conn).await?;
    let call = write_down(change, id.into()).await?;
    let seat = CallSeat {
        member: change.me,
        stay,
    };
    let room = room_name(&room);
    if here.is_some() {
        // For the seat that this one took the place of. Never for a new call,
        // whose room would look like a leftover until the commit.
        change.tools.calls.look(room.clone());
    }
    Ok(Some(Seated { call, seat, room }))
}

/// Makes a call without anyone in it, together with its line.
async fn begin(
    change: &mut Change<'_>,
    conversation: ConversationId,
    is_direct: bool,
    meeting: Option<MessageId>,
) -> Step<(MessageId, Vec<u8>)> {
    let is_ringing = is_direct && meeting.is_none();
    let state = if is_ringing {
        let rings = &change.tools.limits.rings;
        let is_within = rings.take((change.reader(), conversation), 1);
        is_within.map_err(Stop::TooMany)?;
        CallState::Ringing
    } else {
        CallState::Running
    };
    let id = chat::free_id(change).await?;
    // Only for a moment, until it is written down from what is stored.
    let call = Call {
        id,
        conversation,
        by: change.me,
        meeting,
        state,
        started: timestamp(change.now),
        ended: None,
        people: Vec::new(),
        guests: Vec::new(),
    };
    chat::tell_as(
        change,
        id,
        change.me,
        conversation,
        &ChatLine::Call { call },
    )
    .await?;
    let mut room = vec![0; 16];
    getrandom::fill(&mut room)?;
    let insert = "
        INSERT INTO calls (workspace_id, id, conversation_id, begun_by, room, state, begun_at,
            running_at, meeting_id)
        VALUES ($1, $2, $3, $4, $5, $6, $7, CASE WHEN $6 = 'running' THEN $7 END, $8)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(conversation));
    let query = query.bind(i64::from(change.me)).bind(&room);
    let query = query.bind(if is_ringing { "ringing" } else { "running" });
    let query = query.bind(change.now).bind(meeting.map(i64::from));
    query.execute(&mut *change.conn).await?;
    change.created(key(id), Scope::Conversation { id: conversation });
    // It rings only for so long.
    change.has_time();
    Ok((id, room))
}

fn key(id: MessageId) -> RecordKey {
    RecordKey::Call { id }
}

/// Copies what is stored about a call into its line, and tells of both.
async fn write_down(change: &mut Change<'_>, id: i64) -> Result<Call> {
    let mut calls = load(change.conn, change.workspace, Of::Lines(&[id])).await?;
    let call = calls.pop().ok_or(Error::Bug("a call without a row"))?;
    let update = "UPDATE messages SET line = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(id);
    let line = ChatLine::Call { call: call.clone() };
    query.bind(Json(line)).execute(&mut *change.conn).await?;
    let scope = Scope::Conversation {
        id: call.conversation,
    };
    change.changed(RecordKey::Message { id: call.id }, scope);
    if call.state.is_over() {
        change.removed(key(call.id), scope);
    } else {
        change.changed(key(call.id), scope);
    }
    Ok(call)
}

/// Ends those of these stays that are not over, and every call that cannot go on
/// without them.
pub async fn end(change: &mut Change<'_>, stays: &[i64]) -> Step {
    get_up(change, stays, false).await
}

/// The same for a seat of whoever changes something, and nothing for that of
/// anyone else: LiveKit tells everyone in a call the seats of the others.
pub async fn leave(change: &mut Change<'_>, stay: i64) -> Step {
    let own = "
        SELECT stay FROM call_people WHERE workspace_id = $1 AND member_id = $2 AND stay = $3
    ";
    let query = sqlx::query_scalar(own).bind(change.workspace_id());
    let query = query.bind(i64::from(change.me)).bind(stay);
    let own: Vec<i64> = query.fetch_all(&mut *change.conn).await?;
    end(change, &own).await
}

/// The same for a seat that never led anywhere, so that nothing is left of a
/// call that nobody else came to.
pub async fn undo(change: &mut Change<'_>, stay: i64) -> Step {
    get_up(change, &[stay], true).await
}

async fn get_up(change: &mut Change<'_>, stays: &[i64], is_undone: bool) -> Step {
    if stays.is_empty() {
        return Ok(());
    }
    defer(change).await?;
    let leave = "
        UPDATE call_people SET left_at = greatest($3, came_at)
        WHERE workspace_id = $1 AND stay = ANY($2) AND left_at IS NULL
        RETURNING call_id
    ";
    let query = sqlx::query_scalar(leave).bind(change.workspace_id());
    let query = query.bind(stays).bind(change.now);
    let mut calls: Vec<i64> = query.fetch_all(&mut *change.conn).await?;
    calls.sort_unstable();
    calls.dedup();
    for id in calls {
        let call = Row::find(change, id).await?;
        let call = call.ok_or(Error::Bug("a seat in no call"))?;
        change.tools.calls.look(room_name(&call.room));
        let left = "
            SELECT count(*) FROM call_people
            WHERE workspace_id = $1 AND call_id = $2 AND left_at IS NULL
        ";
        let query = sqlx::query_scalar::<_, i64>(left).bind(change.workspace_id());
        let left = query.bind(id).fetch_one(&mut *change.conn).await?;
        let is_pair = is_between_two(change, &call).await?;
        // Two people talk, or nobody does.
        if left == 0 || is_pair && left == 1 {
            finish(change, &call, over(&call), is_pair && !is_undone).await?;
        } else {
            write_down(change, id).await?;
        }
    }
    Ok(())
}

/// Whether one calls the other. In a meeting the first one waits instead.
async fn is_between_two(change: &mut Change<'_>, call: &Row) -> Step<bool> {
    let conversation = call.conversation_id.try_into()?;
    let is_direct = Room::find(change, conversation).await?.is_direct();
    Ok(is_direct && call.meeting_id.is_none())
}

/// How a call ends that nobody declined.
fn over(call: &Row) -> &'static str {
    if call.rings() { "unanswered" } else { "talked" }
}

/// What the database checks about calls is only true again at the end. A command
/// before this one may have asked for it at once.
async fn defer(change: &mut Change<'_>) -> Result<()> {
    let defer = "SET CONSTRAINTS keep_calls DEFERRED";
    sqlx::query(defer).execute(&mut *change.conn).await?;
    Ok(())
}

/// Ends a call for everyone. Its line stays if anybody else ever came, if
/// something hangs on it, or if it `must_tell`. Then whoever missed it hears of it
/// in their inbox as well.
async fn finish(change: &mut Change<'_>, call: &Row, state: &str, must_tell: bool) -> Step {
    defer(change).await?;
    let leave = "
        UPDATE call_people SET left_at = greatest($3, came_at)
        WHERE workspace_id = $1 AND call_id = $2 AND left_at IS NULL
    ";
    let query = sqlx::query(leave).bind(change.workspace_id());
    let query = query.bind(call.id).bind(change.now);
    query.execute(&mut *change.conn).await?;
    let end = "
        UPDATE calls SET state = $3, ended_at = greatest($4, begun_at, running_at)
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(end).bind(change.workspace_id());
    let query = query.bind(call.id).bind(state).bind(change.now);
    query.execute(&mut *change.conn).await?;
    change.tools.calls.look(room_name(&call.room));
    let ended = write_down(change, call.id).await?;
    if must_tell && ended.state == CallState::Unanswered {
        inbox::missed(change, ended.id, ended.conversation, ended.by).await?;
    }
    if must_tell || ended.guests.len() > 1 {
        return Ok(());
    }
    // Besides replies: whoever wrote something there does not lose it.
    let delete = "
        DELETE FROM messages m WHERE m.workspace_id = $1 AND m.id = $2
            AND NOT EXISTS (SELECT 1 FROM messages WHERE workspace_id = $1 AND thread_id = $2)
            AND NOT EXISTS (SELECT 1 FROM thread_marks WHERE workspace_id = $1 AND thread_id = $2)
            AND NOT EXISTS (SELECT 1 FROM drafts WHERE workspace_id = $1 AND thread_id = $2)
            AND NOT EXISTS (
                SELECT 1 FROM scheduled_messages WHERE workspace_id = $1 AND thread_id = $2
            )
    ";
    let query = sqlx::query(delete).bind(change.workspace_id());
    let gone = query.bind(call.id).execute(&mut *change.conn).await?;
    if gone.rows_affected() > 0 {
        let scope = Scope::Conversation {
            id: ended.conversation,
        };
        change.removed(RecordKey::Message { id: ended.id }, scope);
    }
    Ok(())
}

/// Only for the one who is called, and only while it rings.
pub async fn decline(change: &mut Change<'_>, id: MessageId) -> Step {
    let call = Row::find(change, id.into()).await?;
    let call = call.ok_or(Stop::UNAVAILABLE)?;
    let conversation = call.conversation_id.try_into()?;
    if !change
        .sees(Scope::Conversation { id: conversation })
        .await?
    {
        return Err(Stop::UNAVAILABLE);
    }
    if call.rings() && call.begun_by != i64::from(change.me) {
        finish(change, &call, "declined", true).await?;
    }
    Ok(())
}

/// Nobody answered in time.
pub async fn stop_ringing(change: &mut Change<'_>, id: MessageId) -> Step {
    match Row::find(change, id.into()).await? {
        Some(call) if call.rings() => finish(change, &call, "unanswered", true).await,
        _ => Ok(()),
    }
}

/// Ends one that lives, however many are in it.
pub async fn stop(change: &mut Change<'_>, id: i64) -> Step {
    let Some(call) = Row::find(change, id).await?.filter(Row::lives) else {
        return Ok(());
    };
    let must_tell = is_between_two(change, &call).await?;
    finish(change, &call, over(&call), must_tell).await
}

/// Gets everyone up who may not write any more where they talk. Must run after
/// everything that takes such a right away, in the same transaction.
pub async fn end_lost(change: &mut Change<'_>) -> Step {
    let lost = "
        SELECT p.stay
        FROM call_people p
        JOIN calls k ON k.workspace_id = p.workspace_id AND k.id = p.call_id
        JOIN conversations c ON c.workspace_id = k.workspace_id AND c.id = k.conversation_id
        WHERE p.workspace_id = $1 AND p.left_at IS NULL AND (
            c.is_archived
            OR NOT EXISTS (
                SELECT 1 FROM conversation_members i
                JOIN members m ON m.workspace_id = i.workspace_id AND m.id = i.member_id
                WHERE i.workspace_id = $1 AND i.conversation_id = c.id
                    AND i.member_id = p.member_id AND m.is_active
            )
            OR c.kind = 'direct' AND EXISTS (
                SELECT 1 FROM members m
                WHERE m.workspace_id = $1 AND m.id IN (c.low_member_id, c.high_member_id)
                    AND NOT m.is_active
            )
        )
    ";
    let query = sqlx::query_scalar(lost).bind(change.workspace_id());
    let lost: Vec<i64> = query.fetch_all(&mut *change.conn).await?;
    end(change, &lost).await
}

/// The bytes in the name of a room that this server made.
pub fn room_of(name: &str) -> Option<Vec<u8>> {
    let digits = name.strip_prefix(PREFIX)?;
    let is_hex = digits.len() == 32 && digits.bytes().all(|it| it.is_ascii_hexdigit());
    let byte = |nth: usize| u8::from_str_radix(&digits[nth * 2..nth * 2 + 2], 16).ok();
    is_hex.then(|| (0..16).filter_map(byte).collect())
}

/// Whether this seat is still taken, by someone who is signed in.
pub async fn is_open(pool: &sqlx::PgPool, room: &[u8], seat: CallSeat) -> Result<bool> {
    let find = "
        SELECT EXISTS (
            SELECT 1 FROM calls c
            JOIN call_people p ON p.workspace_id = c.workspace_id AND p.call_id = c.id
            JOIN sessions s ON s.id = p.session_id
            WHERE c.room = $1 AND p.member_id = $2 AND p.stay = $3 AND p.left_at IS NULL
                AND s.revoked_at IS NULL AND s.expires_at > now()
        )
    ";
    let query = sqlx::query_scalar(find).bind(room);
    let query = query.bind(i64::from(seat.member));
    Ok(query.bind(i64::from(seat.stay)).fetch_one(pool).await?)
}

/// Where a call is, for whoever has only its room.
pub async fn place_of(
    pool: &sqlx::PgPool,
    room: &[u8],
) -> Result<Option<(WorkspaceId, i64, bool)>> {
    let find = "SELECT workspace_id, id, ended_at IS NULL FROM calls WHERE room = $1";
    let query = sqlx::query_as::<_, (i64, i64, bool)>(find).bind(room);
    let found = query.fetch_optional(pool).await?;
    found
        .map(|(workspace, id, lives)| Ok((workspace.try_into()?, id, lives)))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_is_known_by_its_name() {
        let room: Vec<u8> = (0..16).map(|it| it * 17).collect();
        let name = room_name(&room);
        assert_eq!(name, "inupm-00112233445566778899aabbccddeeff");
        assert_eq!(room_of(&name), Some(room));
        for wrong in [
            "",
            "inupm-",
            "inupm-00",
            &name[1..],
            "inupm-é112233445566778899aabbccddeeff",
        ] {
            assert_eq!(room_of(wrong), None, "{wrong}");
        }
    }
}
