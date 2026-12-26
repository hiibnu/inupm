//! Direct conversations and groups, which are found by who is in them.

use std::collections::BTreeSet;

use inupm_protocol::{ConversationId, MemberId, RecordKey, Scope, limits};

use super::{are_active, is_free_for_chat};
use crate::{
    Result,
    workspaces::{Change, Step, Stop},
};

/// Opens the conversation of these people, whoever began it.
pub async fn start(change: &mut Change<'_>, id: ConversationId, others: &[MemberId]) -> Step {
    let mut everyone = BTreeSet::from([change.me]);
    let is_good = !others.is_empty()
        && others.len() < limits::GROUP
        && others.iter().all(|it| everyone.insert(*it));
    if !is_good {
        return Err(Stop::INVALID);
    }
    // In order, as they are compared.
    let everyone: Vec<_> = everyone.into_iter().collect();
    if !are_active(change, &everyone).await? {
        return Err(Stop::UNAVAILABLE);
    }
    if let Some(found) = find(change, &everyone).await? {
        if found != id {
            change.replace(id, found);
        }
        return Ok(());
    }
    if !is_free_for_chat(change, id).await? {
        return Err(Stop::UNAVAILABLE);
    }
    change.may_make()?;

    let scope = Scope::Conversation { id };
    change.before_access(&everyone, &[scope]).await?;
    let (kind, pair) = match everyone[..] {
        [low, high] => ("direct", [low, high].map(|it| Some(i64::from(it)))),
        _ => ("group", [None; 2]),
    };
    let insert = "
        INSERT INTO conversations (workspace_id, id, kind, name, is_private, last_place,
            low_member_id, high_member_id)
        VALUES ($1, $2, $3, '', true, $4, $5, $6)
    ";
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(kind);
    let query = query.bind(i64::try_from(everyone.len())?);
    let query = query.bind(pair[0]).bind(pair[1]);
    query.execute(&mut *change.conn).await?;
    let insert = "
        INSERT INTO conversation_members (workspace_id, conversation_id, member_id, place)
        SELECT $1, $2, member, nth
        FROM unnest($3::bigint[]) WITH ORDINALITY AS people (member, nth)
    ";
    let people = [change.me].into_iter().chain(others.iter().copied());
    let people: Vec<_> = people.map(i64::from).collect();
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(people);
    query.execute(&mut *change.conn).await?;

    change.created(RecordKey::Conversation { id }, scope);
    for member in everyone {
        change.marked(id, member, [false, true]);
    }
    Ok(())
}

/// `everyone` is in order. No index can hold a set, so that there is only one
/// group rests on the lock.
async fn find(change: &mut Change<'_>, everyone: &[MemberId]) -> Result<Option<ConversationId>> {
    let ids: Vec<_> = everyone.iter().copied().map(i64::from).collect();
    let found: Option<i64> = if let [low, high] = ids[..] {
        let pair = "
            SELECT id FROM conversations
            WHERE workspace_id = $1 AND low_member_id = $2 AND high_member_id = $3
                AND kind = 'direct'
        ";
        let query = sqlx::query_scalar(pair).bind(i64::from(change.workspace));
        let query = query.bind(low).bind(high);
        query.fetch_optional(&mut *change.conn).await?
    } else {
        let group = "
            SELECT c.id
            FROM conversation_members mine JOIN conversations c
                ON c.workspace_id = mine.workspace_id AND c.id = mine.conversation_id
            WHERE mine.workspace_id = $1 AND mine.member_id = $2 AND c.kind = 'group'
                AND $3 = ARRAY(
                    SELECT i.member_id FROM conversation_members i
                    WHERE i.workspace_id = $1 AND i.conversation_id = c.id ORDER BY i.member_id
                )
            ORDER BY c.id LIMIT 1
        ";
        let query = sqlx::query_scalar(group).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(change.me)).bind(&ids);
        query.fetch_optional(&mut *change.conn).await?
    };
    Ok(found.map(ConversationId::try_from).transpose()?)
}
