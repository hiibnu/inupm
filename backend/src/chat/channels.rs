use std::collections::BTreeSet;

use inupm_protocol::{ChatLine, ConversationId, MemberId, Position, RecordKey, Scope, limits};

use super::{Room, tell};
use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

pub async fn mark_read(change: &mut Change<'_>, id: ConversationId, seen: Position) -> Step {
    if !Room::find(change, id).await?.is_in() {
        return Err(Stop::UNAVAILABLE);
    }
    let update = "
        UPDATE conversation_members i SET seen_position = least($4, c.last_position)
        FROM conversations c
        WHERE i.workspace_id = $1 AND i.conversation_id = $2 AND i.member_id = $3
            AND c.workspace_id = $1 AND c.id = $2
            AND i.seen_position < least($4, c.last_position)
    ";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(change.me));
    // A mark beyond every message means the last one anyway.
    let query = query.bind(i64::try_from(seen.0).unwrap_or(i64::MAX));
    if query.execute(&mut *change.conn).await?.rows_affected() > 0 {
        change.marked(id, change.me, [true, true]);
    }
    Ok(())
}

pub async fn add(change: &mut Change<'_>, id: ConversationId, members: &[MemberId]) -> Step {
    if members.is_empty() || members.len() > limits::ADDED_MEMBERS {
        return Err(Stop::INVALID);
    }
    let mut named = BTreeSet::new();
    let members: Vec<_> = members
        .iter()
        .copied()
        .filter(|it| named.insert(*it))
        .collect();
    let room = Room::find(change, id).await?;
    let is_joining = !room.is_in();
    let may = if is_joining {
        members == [change.me] && !room.is_private
    } else {
        !room.is_private || room.is_manager()
    };
    if !may || change.is_guest() || room.is_archived || !are_active(change, &members).await? {
        return Err(Stop::UNAVAILABLE);
    }
    let present: BTreeSet<_> = people(change, id)
        .await?
        .into_iter()
        .map(|it| it.id)
        .collect();
    let new: Vec<_> = members
        .into_iter()
        .filter(|it| !present.contains(it))
        .collect();
    if new.is_empty() {
        return Ok(());
    }
    change.before_access(&new, &room.scopes(id)?).await?;

    let line = if is_joining {
        ChatLine::Joined
    } else {
        ChatLine::Added {
            members: new.clone(),
        }
    };
    let_in(change, id, &new, &line, is_joining).await?;
    Ok(())
}

/// Lets in whoever changes something, who came to the workspace just now and
/// has seen nothing of it yet.
pub async fn enter(change: &mut Change<'_>, id: ConversationId) -> Result<()> {
    let may_lead = !change.is_guest();
    let_in(change, id, &[change.me], &ChatLine::Joined, may_lead).await
}

async fn let_in(
    change: &mut Change<'_>,
    id: ConversationId,
    new: &[MemberId],
    line: &ChatLine,
    may_lead: bool,
) -> Result<()> {
    let position = tell(change, change.me, id, line).await?;
    // Someone who is added never leads the channel, and someone who joins one
    // that nobody leads does.
    let insert = "
        WITH places AS (
            UPDATE conversations SET last_place = last_place + cardinality($3::bigint[])
            WHERE workspace_id = $1 AND id = $2
            RETURNING last_place - cardinality($3::bigint[]) AS last
        )
        INSERT INTO conversation_members
            (workspace_id, conversation_id, member_id, place, is_manager, seen_position)
        SELECT $1, $2, new.id, places.last + new.nth, $5 AND NOT EXISTS (
            SELECT 1 FROM conversation_members i JOIN members m
                ON m.workspace_id = i.workspace_id AND m.id = i.member_id
            WHERE i.workspace_id = $1 AND i.conversation_id = $2 AND i.is_manager AND m.is_active
        ), $4
        FROM places, unnest($3::bigint[]) WITH ORDINALITY AS new (id, nth)
    ";
    let ids: Vec<_> = new.iter().copied().map(i64::from).collect();
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(ids);
    let query = query.bind(position).bind(may_lead);
    query.execute(&mut *change.conn).await?;

    change.changed(RecordKey::Conversation { id }, Scope::Conversation { id });
    for &member in new {
        change.marked(id, member, [false, true]);
    }
    Ok(())
}

pub async fn remove(change: &mut Change<'_>, id: ConversationId, member: MemberId) -> Step {
    let room = Room::find(change, id).await?;
    let is_leaving = member == change.me;
    let others = people(change, id).await?;
    let is_there = others.iter().any(|it| it.id == member);
    // Whoever left the company can neither lead a channel nor open it.
    let others = others.into_iter();
    let others: Vec<_> = others
        .filter(|it| it.id != member && it.is_active)
        .collect();
    let may = if is_leaving {
        !(room.is_private && others.is_empty())
    } else {
        room.is_manager()
    };
    if !may || !is_there || room.is_archived {
        return Err(Stop::UNAVAILABLE);
    }
    change.before_access(&[member], &room.scopes(id)?).await?;

    if is_leaving {
        leave(change, id, member, &others).await?;
    } else {
        tell(change, change.me, id, &ChatLine::Removed { member }).await?;
        take_out(change, id, member).await?;
    }
    Ok(())
}

/// Takes someone who leaves the workspace out of every channel, also archived
/// ones. They keep the private ones where nobody else could ever come in again.
pub async fn leave_all(change: &mut Change<'_>, member: MemberId) -> Result<()> {
    let channels = "
        SELECT c.id, c.is_private
        FROM conversation_members i JOIN conversations c
            ON c.workspace_id = i.workspace_id AND c.id = i.conversation_id
        WHERE i.workspace_id = $1 AND i.member_id = $2 ORDER BY c.id
    ";
    let query = sqlx::query_as::<_, (i64, bool)>(channels).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(member));
    for (id, is_private) in query.fetch_all(&mut *change.conn).await? {
        let id = id.try_into()?;
        let others = people(change, id).await?.into_iter();
        let others: Vec<_> = others
            .filter(|it| it.id != member && it.is_active)
            .collect();
        if !is_private || !others.is_empty() {
            leave(change, id, member, &others).await?;
        }
    }
    Ok(())
}

/// `others` are active, whoever came first at the front.
async fn leave(
    change: &mut Change<'_>,
    id: ConversationId,
    member: MemberId,
    others: &[Present],
) -> Result<()> {
    if let Some(heir) = others.first()
        && !others.iter().any(|it| it.is_manager)
    {
        promote(change, id, member, heir.id).await?;
    }
    tell(change, member, id, &ChatLine::Left).await?;
    take_out(change, id, member).await
}

async fn take_out(change: &mut Change<'_>, id: ConversationId, member: MemberId) -> Result<()> {
    let delete = "
        DELETE FROM conversation_members
        WHERE workspace_id = $1 AND conversation_id = $2 AND member_id = $3
    ";
    let query = sqlx::query(delete).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(member));
    query.execute(&mut *change.conn).await?;

    change.changed(RecordKey::Conversation { id }, Scope::Conversation { id });
    change.marked(id, member, [true, false]);
    Ok(())
}

async fn promote(
    change: &mut Change<'_>,
    id: ConversationId,
    by: MemberId,
    member: MemberId,
) -> Result<()> {
    let update = "
        UPDATE conversation_members SET is_manager = true
        WHERE workspace_id = $1 AND conversation_id = $2 AND member_id = $3
    ";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(member));
    query.execute(&mut *change.conn).await?;
    let line = ChatLine::Manager {
        member,
        is_manager: true,
    };
    tell(change, by, id, &line).await?;
    Ok(())
}

async fn are_active(change: &mut Change<'_>, members: &[MemberId]) -> Result<bool> {
    let ids: Vec<_> = members.iter().copied().map(i64::from).collect();
    let count = "
        SELECT count(*) = cardinality($2::bigint[]) FROM members
        WHERE workspace_id = $1 AND id = ANY($2) AND is_active
    ";
    let query = sqlx::query_scalar(count).bind(i64::from(change.workspace));
    Ok(query.bind(ids).fetch_one(&mut *change.conn).await?)
}

struct Present {
    id: MemberId,
    is_manager: bool,
    /// In the company. Someone who left it stays in its channels.
    is_active: bool,
}

/// Everyone in a conversation, whoever came first at the front.
async fn people(change: &mut Change<'_>, id: ConversationId) -> Result<Vec<Present>> {
    let people = "
        SELECT i.member_id, i.is_manager, m.is_active
        FROM conversation_members i JOIN members m
            ON m.workspace_id = i.workspace_id AND m.id = i.member_id
        WHERE i.workspace_id = $1 AND i.conversation_id = $2 ORDER BY i.place
    ";
    let query = sqlx::query_as::<_, (i64, bool, bool)>(people).bind(i64::from(change.workspace));
    let rows = query
        .bind(i64::from(id))
        .fetch_all(&mut *change.conn)
        .await?;
    rows.into_iter()
        .map(|(id, is_manager, is_active)| {
            let id = id.try_into()?;
            Ok(Present {
                id,
                is_manager,
                is_active,
            })
        })
        .collect()
}
