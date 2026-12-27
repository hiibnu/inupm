//! What a member set up about a place that they do not see any more goes after a
//! while, and so does what they deleted.

use std::collections::{BTreeMap, BTreeSet};

use inupm_protocol::{MemberId, RecordKey, Scope, WorkspaceId};
use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};

use super::drafts::note_gone;
use crate::{Result, sync::Events, workspaces::visible};

/// How long something waits for its place to come back.
const PATIENCE: Duration = Duration::days(30);

/// One kind of thing that belongs to one member and is about one place.
struct Kind {
    /// The conversations and projects that the things of a member are about.
    places: &'static str,
    /// Forgets since when a place was out of sight. Takes conversations and
    /// projects.
    found: &'static str,
    /// Remembers it.
    missed: &'static str,
}

const CHOICES: Kind = Kind {
    places: "
        SELECT conversation_id, NULL::bigint FROM chat_choices
        WHERE workspace_id = $1 AND member_id = $2
    ",
    found: "
        UPDATE chat_choices SET unseen_at = NULL
        WHERE workspace_id = $1 AND member_id = $2 AND unseen_at IS NOT NULL
            AND conversation_id = ANY($3) AND $4::bigint[] IS NOT NULL
    ",
    missed: "
        UPDATE chat_choices SET unseen_at = $5
        WHERE workspace_id = $1 AND member_id = $2 AND unseen_at IS NULL
            AND NOT conversation_id = ANY($3) AND $4::bigint[] IS NOT NULL
    ",
};
/// An empty list has nothing in it, also not NULL, so that must be asked for.
const VIEWS: Kind = Kind {
    places: "
        SELECT DISTINCT conversation_id, project_id FROM saved_views
        WHERE workspace_id = $1 AND member_id = $2
            AND num_nonnulls(conversation_id, project_id) > 0
    ",
    found: "
        UPDATE saved_views SET unseen_at = NULL
        WHERE workspace_id = $1 AND member_id = $2 AND unseen_at IS NOT NULL
            AND (conversation_id = ANY($3) OR project_id = ANY($4))
    ",
    missed: "
        UPDATE saved_views SET unseen_at = $5
        WHERE workspace_id = $1 AND member_id = $2 AND unseen_at IS NULL
            AND (conversation_id <> ALL($3) AND conversation_id IS NOT NULL
                OR project_id <> ALL($4) AND project_id IS NOT NULL)
    ",
};
const DRAFTS: Kind = Kind {
    places: "
        SELECT DISTINCT coalesce(d.conversation_id, m.conversation_id), t.project_id
        FROM drafts d
            LEFT JOIN messages m ON m.workspace_id = d.workspace_id AND m.id = d.thread_id
            LEFT JOIN tasks t ON t.workspace_id = d.workspace_id AND t.id = d.task_id
        WHERE d.workspace_id = $1 AND d.member_id = $2
    ",
    found: "
        UPDATE drafts d SET unseen_at = NULL
        WHERE d.workspace_id = $1 AND d.member_id = $2 AND d.unseen_at IS NOT NULL
            AND (d.conversation_id = ANY($3)
                OR EXISTS (
                    SELECT 1 FROM messages m
                    WHERE m.workspace_id = $1 AND m.id = d.thread_id
                        AND m.conversation_id = ANY($3)
                )
                OR EXISTS (
                    SELECT 1 FROM tasks t
                    WHERE t.workspace_id = $1 AND t.id = d.task_id AND t.project_id = ANY($4)
                ))
    ",
    missed: "
        UPDATE drafts d SET unseen_at = $5
        WHERE d.workspace_id = $1 AND d.member_id = $2 AND d.unseen_at IS NULL
            AND (d.conversation_id <> ALL($3) AND d.conversation_id IS NOT NULL
                OR EXISTS (
                    SELECT 1 FROM messages m
                    WHERE m.workspace_id = $1 AND m.id = d.thread_id
                        AND NOT m.conversation_id = ANY($3)
                )
                OR EXISTS (
                    SELECT 1 FROM tasks t
                    WHERE t.workspace_id = $1 AND t.id = d.task_id AND NOT t.project_id = ANY($4)
                ))
    ",
};

/// Looks at everything of one member. The lock of the workspace must be held.
pub async fn forget(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    member: MemberId,
    now: OffsetDateTime,
    events: &mut Events,
) -> Result<()> {
    let ids = (i64::from(workspace), i64::from(member));
    let mut of_kind = Vec::new();
    let mut scopes = BTreeSet::new();
    for kind in [CHOICES, VIEWS, DRAFTS] {
        let query = sqlx::query_as::<_, (Option<i64>, Option<i64>)>(kind.places);
        let query = query.bind(ids.0).bind(ids.1);
        let mut is_any = false;
        for (conversation, project) in query.fetch_all(&mut *conn).await? {
            is_any = true;
            if let Some(id) = conversation {
                scopes.insert(Scope::Conversation { id: id.try_into()? });
            }
            if let Some(id) = project {
                scopes.insert(Scope::Project { id: id.try_into()? });
            }
        }
        if is_any {
            of_kind.push(kind);
        }
    }
    let visible = visible(conn, workspace, &[member], Some(&scopes)).await?;
    let [mut conversations, mut projects] = [const { Vec::new() }; 2];
    for scope in scopes.into_iter().filter(|it| visible.sees(member, *it)) {
        match scope {
            Scope::Conversation { id } => conversations.push(i64::from(id)),
            Scope::Project { id } => projects.push(i64::from(id)),
            _ => {}
        }
    }
    for kind in of_kind {
        let query = sqlx::query(kind.found).bind(ids.0).bind(ids.1);
        let query = query.bind(&conversations).bind(&projects);
        query.execute(&mut *conn).await?;
        let query = sqlx::query(kind.missed).bind(ids.0).bind(ids.1);
        let query = query.bind(&conversations).bind(&projects).bind(now);
        query.execute(&mut *conn).await?;
    }
    remove(conn, ids, now - PATIENCE, events).await
}

/// Removes what was out of sight since before `until`.
async fn remove(
    conn: &mut PgConnection,
    (workspace, member): (i64, i64),
    until: OffsetDateTime,
    events: &mut Events,
) -> Result<()> {
    let owner = Some(MemberId::try_from(member)?);
    // Also those that say nothing any more.
    let choices = "
        DELETE FROM chat_choices
        WHERE workspace_id = $1 AND member_id = $2 AND (unseen_at < $3
            OR NOT is_starred AND section_id IS NULL AND attention = 'all'
                AND muted_until IS NULL)
        RETURNING conversation_id, unseen_at < $3
    ";
    let query = sqlx::query_as::<_, (i64, Option<bool>)>(choices).bind(workspace);
    let query = query.bind(member).bind(until);
    for (id, was_unseen) in query.fetch_all(&mut *conn).await? {
        if was_unseen != Some(true) {
            continue;
        }
        let conversation = id.try_into()?;
        let key = RecordKey::ChatChoice { conversation };
        let scope = Scope::Conversation { id: conversation };
        events.note(key, owner, Some(scope), None);
    }
    let views = "
        DELETE FROM saved_views WHERE workspace_id = $1 AND member_id = $2 AND unseen_at < $3
        RETURNING id, deleted_at IS NULL
    ";
    let query = sqlx::query_as::<_, (i64, bool)>(views).bind(workspace);
    let query = query.bind(member).bind(until);
    let gone: BTreeMap<_, _> = query.fetch_all(&mut *conn).await?.into_iter().collect();
    for (id, was_there) in gone {
        let key = RecordKey::SavedView { id: id.try_into()? };
        events.note(key, owner, was_there.then_some(Scope::Own), None);
    }
    let drafts = "
        DELETE FROM drafts WHERE workspace_id = $1 AND member_id = $2 AND unseen_at < $3
        RETURNING member_id, conversation_id, thread_id, task_id
    ";
    let query = sqlx::query_as(drafts).bind(workspace).bind(member);
    note_gone(query.bind(until).fetch_all(conn).await?, events)
}
