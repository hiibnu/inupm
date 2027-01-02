//! The numbers of the inbox, counted when they are told.

use std::collections::{BTreeSet, HashMap};

use inupm_protocol::{
    ConversationId, InboxCount, InboxCounts, MemberId, Scope, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection};

use crate::{Result, workspaces::visible};

/// Rows of one member in one place, and those with something unread. A row is
/// never in two places, so they can be added up.
#[derive(FromRow)]
struct Counted {
    member_id: i64,
    conversation_id: Option<i64>,
    project_id: Option<i64>,
    is_task: bool,
    is_goal: bool,
    rows: i64,
    unread: i64,
    mentions: i64,
    unread_mentions: i64,
    later: i64,
}

impl Counted {
    fn scope(&self) -> Result<Scope> {
        Ok(match (self.conversation_id, self.project_id) {
            (Some(id), _) => Scope::Conversation { id: id.try_into()? },
            (None, Some(id)) => Scope::Project { id: id.try_into()? },
            (None, None) if self.is_goal => Scope::Goals,
            // Requests for approval are in no place.
            (None, None) => Scope::Own,
        })
    }
}

fn add(count: &mut InboxCount, rows: i64, unread: i64) -> Result<()> {
    let sum = |now: u32, more: i64| -> Result<u32> {
        Ok(now.saturating_add(more.try_into()?).min(limits::COUNTED))
    };
    count.rows = sum(count.rows, rows)?;
    count.unread = sum(count.unread, unread)?;
    Ok(())
}

/// For each of these members, of what they see now.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    members: &[MemberId],
) -> Result<HashMap<MemberId, InboxCounts>> {
    let mut counts: HashMap<_, _> = members
        .iter()
        .map(|it| (*it, InboxCounts::default()))
        .collect();
    if members.is_empty() {
        return Ok(counts);
    }
    let count = "
        SELECT member_id, conversation_id, project_id, is_task, is_goal,
            count(*) FILTER (WHERE is_there) AS rows,
            count(*) FILTER (WHERE is_new) AS unread,
            count(*) FILTER (WHERE calls) AS mentions,
            count(*) FILTER (WHERE calls_anew) AS unread_mentions,
            count(*) FILTER (WHERE waits) AS later
        FROM (
            SELECT member_id, conversation_id, project_id, task_id IS NOT NULL AS is_task,
                goal_id IS NOT NULL AS is_goal,
                bool_or(later_until IS NULL) AS is_there,
                bool_or(later_until IS NULL AND NOT is_read) AS is_new,
                bool_or(later_until IS NULL AND reason = 'mention') AS calls,
                bool_or(later_until IS NULL AND reason = 'mention' AND NOT is_read) AS calls_anew,
                bool_or(later_until IS NOT NULL) AS waits
            FROM known_items
            WHERE workspace_id = $1 AND member_id = ANY($2) AND NOT is_cleared AND is_living
            GROUP BY member_id, conversation_id, project_id,
                coalesce(thread_id, message_id), task_id, approval_id, doc_id, goal_id,
                CASE WHEN run_id IS NOT NULL THEN rule_id END
        ) AS row
        GROUP BY member_id, conversation_id, project_id, is_task, is_goal
    ";
    let query = sqlx::query_as::<_, Counted>(count).bind(i64::from(workspace));
    let ids: Vec<_> = members.iter().copied().map(i64::from).collect();
    let places = query.bind(ids).fetch_all(&mut *conn).await?;
    let scopes = places.iter().map(Counted::scope);
    let scopes = scopes.collect::<Result<BTreeSet<_>>>()?;
    let visible = visible(conn, workspace, members, Some(&scopes)).await?;
    for it in places {
        let member = MemberId::try_from(it.member_id)?;
        if !visible.sees(member, it.scope()?) {
            continue;
        }
        let counts = counts.entry(member).or_default();
        add(&mut counts.all, it.rows, it.unread)?;
        add(&mut counts.mentions, it.mentions, it.unread_mentions)?;
        if it.is_task {
            add(&mut counts.tasks, it.rows, it.unread)?;
        }
        // Everything is unread that was put off.
        add(&mut counts.later, it.later, it.later)?;
    }
    Ok(counts)
}

/// How many unread mentions and missed calls are in the timelines of these conversations. Those
/// of replies are not seen there.
pub async fn load_mentions(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    members: &[i64],
    conversations: &[i64],
) -> Result<HashMap<(MemberId, ConversationId), u32>> {
    let count = "
        SELECT member_id, conversation_id, count(*) FROM known_items
        WHERE workspace_id = $1 AND member_id = ANY($2) AND NOT is_read AND NOT is_cleared
            AND later_until IS NULL AND reason IN ('mention', 'missed_call') AND thread_id IS NULL
            AND message_id IS NOT NULL
            AND conversation_id = ANY($3) AND is_living
        GROUP BY member_id, conversation_id
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64)>(count).bind(i64::from(workspace));
    let counts = query.bind(members).bind(conversations).fetch_all(conn);
    let counts = counts.await?.into_iter().map(|(member, id, count)| {
        let count = u32::try_from(count)?.min(limits::COUNTED);
        Ok(((member.try_into()?, id.try_into()?), count))
    });
    counts.collect()
}
