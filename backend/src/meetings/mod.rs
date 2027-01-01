//! Meetings that people plan in a conversation, and when one can go there. The
//! only place that writes them. Sections 81 to 83 and 111 of `docs/ARCHITECTURE.md`.

mod records;
mod rooms;

use inupm_domain::Permission;
use inupm_protocol::{
    ChatLine, ConversationId, Meeting, MeetingPlan, MemberId, MessageId, NewMeeting, RecordKey,
    Scope, limits,
};
use sqlx::types::Json;
use time::{Duration, OffsetDateTime};

use crate::{
    Result,
    chat::{self, Room},
    own::time_ahead,
    projects::is_room,
    workspaces::{Change, Step, Stop, may, time_of, timestamp, title},
};

pub use records::load;
pub use rooms::{
    create as create_room, delete as delete_room, load as load_rooms, rename as rename_room,
    restore as restore_room,
};

/// How much the clock of an application may differ.
const CLOCKS: Duration = Duration::MINUTE;

pub async fn plan(change: &mut Change<'_>, new: &NewMeeting) -> Step {
    let plan = cleaned(change, &new.plan)?;
    let conversation = change.meant(new.conversation);
    let is_open = Room::find(change, conversation).await?.may_post();
    if !is_open || !chat::is_free(change, new.id).await? {
        return Err(Stop::UNAVAILABLE);
    }
    has_room(change, conversation).await?;
    let mut meeting = Meeting {
        id: new.id,
        conversation,
        by: change.me,
        plan,
        is_cancelled: false,
    };
    meeting.plan.people = asked(change, &meeting, &new.plan.people).await?;
    meeting.plan.room = rooms::book(change, meeting.id, &meeting.plan, new.plan.room).await?;
    let line = ChatLine::Meeting {
        meeting: meeting.clone(),
    };
    chat::tell_as(change, meeting.id, change.me, conversation, &line).await?;
    store(change, &meeting).await?;
    change.created(key(meeting.id), scope(&meeting));
    rooms::tell(change, None, Some(&meeting.plan)).await?;
    Ok(())
}

pub async fn change(change: &mut Change<'_>, id: MessageId, plan: &MeetingPlan) -> Step {
    let mut new = cleaned(change, plan)?;
    let mut meeting = find(change, id).await?;
    if meeting.is_cancelled || is_over(change, &meeting.plan)? {
        return Err(Stop::UNAVAILABLE);
    }
    new.people = asked(change, &meeting, &plan.people).await?;
    new.room = rooms::book(change, id, &new, plan.room).await?;
    if new == meeting.plan {
        return Ok(());
    }
    let before = std::mem::replace(&mut meeting.plan, new);
    store(change, &meeting).await?;
    change.changed(line_key(id), scope(&meeting));
    change.changed(key(id), scope(&meeting));
    rooms::tell(change, Some(&before), Some(&meeting.plan)).await?;
    Ok(())
}

pub async fn cancel(change: &mut Change<'_>, id: MessageId) -> Step {
    set_cancelled(change, id, true).await
}

pub async fn restore(change: &mut Change<'_>, id: MessageId) -> Step {
    set_cancelled(change, id, false).await
}

async fn set_cancelled(change: &mut Change<'_>, id: MessageId, is_cancelled: bool) -> Step {
    let mut meeting = find(change, id).await?;
    if meeting.is_cancelled == is_cancelled {
        return Ok(());
    }
    if is_over(change, &meeting.plan)? {
        return Err(Stop::UNAVAILABLE);
    }
    if !is_cancelled {
        has_room(change, meeting.conversation).await?;
        meeting.plan.room = rooms::keep(change, &meeting).await?;
    }
    meeting.is_cancelled = is_cancelled;
    store(change, &meeting).await?;
    change.changed(line_key(id), scope(&meeting));
    if is_cancelled {
        change.removed(key(id), scope(&meeting));
        rooms::tell(change, Some(&meeting.plan), None).await?;
    } else {
        change.created(key(id), scope(&meeting));
        rooms::tell(change, None, Some(&meeting.plan)).await?;
    }
    Ok(())
}

/// Whether people can go to the call of this meeting, which may live already.
/// They must have the rights in the conversation.
pub async fn check_way_in(
    change: &mut Change<'_>,
    id: MessageId,
    conversation: ConversationId,
    is_live: bool,
) -> Step {
    let meeting = records::find(change.conn, change.workspace, id).await?;
    let meeting = meeting.filter(|it| it.conversation == conversation && !it.is_cancelled);
    let plan = meeting.ok_or(Stop::UNAVAILABLE)?.plan;
    let opens = Duration::minutes(limits::MEETING_OPENS.into()) + CLOCKS;
    let is_on = time_of(plan.at)? - opens <= change.now && change.now <= end(&plan)? + CLOCKS;
    (is_live || is_on).then_some(()).ok_or(Stop::UNAVAILABLE)
}

/// One that whoever changes something may change, unless it is over.
async fn find(change: &mut Change<'_>, id: MessageId) -> Step<Meeting> {
    let meeting = records::find(change.conn, change.workspace, id).await?;
    let meeting = meeting.ok_or(Stop::UNAVAILABLE)?;
    let room = Room::find(change, meeting.conversation).await?;
    let may = if is_there(change, &meeting).await? {
        meeting.by == change.me && room.may_write()
    } else {
        // Whoever left cannot do it any more. Also between two people, of whom only
        // one works here.
        let looks_after = room.is_led() || may(change.access, Permission::ManageMembers);
        looks_after && !room.is_archived() && change.sees(scope(&meeting)).await?
    };
    may.then_some(meeting).ok_or(Stop::UNAVAILABLE)
}

/// Whether the one who planned it still works here and is in the conversation.
async fn is_there(change: &mut Change<'_>, meeting: &Meeting) -> Result<bool> {
    let there = "
        SELECT EXISTS (
            SELECT 1 FROM conversation_members i
            JOIN members m ON m.workspace_id = i.workspace_id AND m.id = i.member_id
            WHERE i.workspace_id = $1 AND i.conversation_id = $2 AND i.member_id = $3
                AND m.is_active
        )
    ";
    let query = sqlx::query_scalar(there).bind(change.workspace_id());
    let query = query.bind(i64::from(meeting.conversation));
    let query = query.bind(i64::from(meeting.by));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Everything but the people and the room, if it makes sense and is not over.
fn cleaned(change: &Change<'_>, plan: &MeetingPlan) -> Step<MeetingPlan> {
    let title = title(&plan.title, limits::MEETING_TITLE)?;
    let note = limits::clean_text(&plan.note);
    let is_length = (1..=limits::MEETING_MINUTES).contains(&plan.minutes);
    let plan = MeetingPlan {
        title,
        at: timestamp(time_ahead(change, plan.at)?),
        minutes: plan.minutes,
        people: Vec::new(),
        note: note.to_owned(),
        room: None,
    };
    if !is_length || !limits::fits(note, limits::MEETING_NOTE) || is_over(change, &plan)? {
        return Err(Stop::INVALID);
    }
    Ok(plan)
}

/// Whoever planned it, and those of the others who can come.
async fn asked(
    change: &mut Change<'_>,
    meeting: &Meeting,
    others: &[MemberId],
) -> Result<Vec<MemberId>> {
    let others: Vec<_> = others.iter().copied().map(i64::from).collect();
    let present = "
        SELECT asked.id FROM unnest($3::bigint[]) WITH ORDINALITY AS asked (id, nth)
        JOIN conversation_members i ON i.member_id = asked.id
        JOIN members m ON m.workspace_id = i.workspace_id AND m.id = i.member_id
        WHERE i.workspace_id = $1 AND i.conversation_id = $2 AND m.is_active AND asked.id <> $4
        GROUP BY asked.id ORDER BY min(asked.nth)
    ";
    let query = sqlx::query_scalar::<_, i64>(present).bind(change.workspace_id());
    let query = query.bind(i64::from(meeting.conversation)).bind(others);
    let query = query.bind(i64::from(meeting.by));
    let mut people = vec![meeting.by];
    for id in query.fetch_all(&mut *change.conn).await? {
        people.push(id.try_into()?);
    }
    Ok(people)
}

fn end(plan: &MeetingPlan) -> Result<OffsetDateTime> {
    Ok(time_of(plan.at)? + Duration::minutes(plan.minutes.into()))
}

fn is_over(change: &Change<'_>, plan: &MeetingPlan) -> Result<bool> {
    Ok(end(plan)? <= change.now)
}

async fn has_room(change: &mut Change<'_>, conversation: ConversationId) -> Step {
    let count = "
        SELECT count(*) FROM meetings
        WHERE workspace_id = $1 AND conversation_id = $2 AND NOT is_cancelled AND ends_at > $3
    ";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    let query = query.bind(i64::from(conversation)).bind(change.now);
    is_room(query.fetch_one(&mut *change.conn).await?, limits::MEETINGS)
}

/// Writes the meeting and its line, which must be there. They differ only once the
/// cleaning forgot a room, which the line may still name.
async fn store(change: &mut Change<'_>, meeting: &Meeting) -> Result<()> {
    let id = i64::from(meeting.id);
    let plan = &meeting.plan;
    let row = "
        INSERT INTO meetings (workspace_id, id, conversation_id, planned_by, title, note,
            starts_at, ends_at, is_cancelled, room_id)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        ON CONFLICT (workspace_id, id) DO UPDATE SET title = $5, note = $6, starts_at = $7,
            ends_at = $8, is_cancelled = $9, room_id = $10
    ";
    let query = sqlx::query(row).bind(change.workspace_id()).bind(id);
    let query = query.bind(i64::from(meeting.conversation));
    let query = query.bind(i64::from(meeting.by));
    let query = query.bind(&plan.title).bind(&plan.note);
    let query = query.bind(time_of(plan.at)?).bind(end(plan)?);
    let query = query.bind(meeting.is_cancelled);
    let query = query.bind(plan.room.map(i64::from));
    query.execute(&mut *change.conn).await?;

    let delete = "DELETE FROM meeting_people WHERE workspace_id = $1 AND meeting_id = $2";
    let query = sqlx::query(delete).bind(change.workspace_id()).bind(id);
    query.execute(&mut *change.conn).await?;
    let insert = "
        INSERT INTO meeting_people (workspace_id, meeting_id, member_id, place)
        SELECT $1, $2, asked.id, asked.nth
        FROM unnest($3::bigint[]) WITH ORDINALITY AS asked (id, nth)
    ";
    let people: Vec<_> = plan.people.iter().copied().map(i64::from).collect();
    let query = sqlx::query(insert).bind(change.workspace_id()).bind(id);
    query.bind(people).execute(&mut *change.conn).await?;

    let update = "UPDATE messages SET line = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(id);
    let line = ChatLine::Meeting {
        meeting: meeting.clone(),
    };
    query.bind(Json(line)).execute(&mut *change.conn).await?;
    Ok(())
}

fn key(id: MessageId) -> RecordKey {
    RecordKey::Meeting { id }
}

fn line_key(id: MessageId) -> RecordKey {
    RecordKey::Message { id }
}

fn scope(meeting: &Meeting) -> Scope {
    Scope::Conversation {
        id: meeting.conversation,
    }
}
