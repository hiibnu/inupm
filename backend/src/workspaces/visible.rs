use std::collections::{BTreeSet, HashSet};

use inupm_protocol::{ConversationId, MemberId, ProjectId, Scope, WorkspaceId};
use sqlx::PgConnection;

use crate::Result;

/// Who sees which scope at one moment. The only place that knows the rule, for
/// commands, deliveries, and snapshots alike.
#[derive(Debug, Default)]
pub struct Visible {
    active: HashSet<MemberId>,
    /// Active and no guests.
    insiders: HashSet<MemberId>,
    managers: HashSet<MemberId>,
    scopes: HashSet<(MemberId, Scope)>,
}

impl Visible {
    /// Adds what was looked up later, in the same view of the database.
    pub fn extend(&mut self, more: Self) {
        self.active.extend(more.active);
        self.insiders.extend(more.insiders);
        self.managers.extend(more.managers);
        self.scopes.extend(more.scopes);
    }

    pub fn sees(&self, member: MemberId, scope: Scope) -> bool {
        match scope {
            Scope::Workspace | Scope::Own => self.active.contains(&member),
            _ => self.scopes.contains(&(member, scope)),
        }
    }

    pub fn is_active(&self, member: MemberId) -> bool {
        self.active.contains(&member)
    }

    pub fn is_insider(&self, member: MemberId) -> bool {
        self.insiders.contains(&member)
    }

    pub fn is_manager(&self, member: MemberId) -> bool {
        self.managers.contains(&member)
    }

    /// Every scope that anyone here sees, with those that everyone has.
    pub fn all(&self) -> BTreeSet<Scope> {
        let scopes = self.scopes.iter().map(|(_, scope)| *scope);
        scopes.chain([Scope::Workspace, Scope::Own]).collect()
    }
}

/// Looks at these members and scopes, or at every scope. What was not asked for
/// counts as hidden.
pub async fn visible(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    members: &[MemberId],
    scopes: Option<&BTreeSet<Scope>>,
) -> Result<Visible> {
    let workspace = i64::from(workspace);
    let members: Vec<_> = members.iter().copied().map(i64::from).collect();
    let mut visible = Visible::default();

    let with_goals = scopes.is_none_or(|it| it.contains(&Scope::Goals));
    let active = "
        SELECT id, access <> 'guest', access IN ('owner', 'admin') FROM members
        WHERE workspace_id = $1 AND id = ANY($2) AND is_active
    ";
    let query = sqlx::query_as::<_, (i64, bool, bool)>(active).bind(workspace);
    for (id, is_insider, is_manager) in query.bind(&members).fetch_all(&mut *conn).await? {
        let id = id.try_into()?;
        visible.active.insert(id);
        if is_insider {
            visible.insiders.insert(id);
        }
        if is_manager {
            visible.managers.insert(id);
        }
        if with_goals && is_insider {
            visible.scopes.insert((id, Scope::Goals));
        }
    }

    let wanted = scopes.map(|scopes| {
        let ids = scopes.iter().filter_map(|scope| match scope {
            Scope::Conversation { id } => Some(i64::from(*id)),
            _ => None,
        });
        ids.collect::<Vec<_>>()
    });
    if wanted.as_ref().is_none_or(|ids| !ids.is_empty()) {
        let conversations = "
            SELECT m.id, c.id
            FROM members m JOIN conversations c ON c.workspace_id = m.workspace_id
            WHERE m.workspace_id = $1 AND m.id = ANY($2) AND m.is_active
                AND ($3::bigint[] IS NULL OR c.id = ANY($3))
                AND (
                    (NOT c.is_private AND m.access <> 'guest')
                    OR EXISTS (
                        SELECT 1 FROM conversation_members i
                        WHERE i.workspace_id = $1 AND i.conversation_id = c.id
                            AND i.member_id = m.id
                    )
                )
        ";
        let query = sqlx::query_as::<_, (i64, i64)>(conversations).bind(workspace);
        let query = query.bind(&members).bind(wanted);
        for (member, id) in query.fetch_all(&mut *conn).await? {
            let id = ConversationId::try_from(id)?;
            let scope = Scope::Conversation { id };
            visible.scopes.insert((member.try_into()?, scope));
        }
    }

    let wanted = scopes.map(|scopes| {
        let ids = scopes.iter().filter_map(|scope| match scope {
            Scope::Project { id } => Some(i64::from(*id)),
            _ => None,
        });
        ids.collect::<Vec<_>>()
    });
    if wanted.as_ref().is_none_or(|ids| !ids.is_empty()) {
        let projects = "
            SELECT m.id, p.id
            FROM members m JOIN projects p ON p.workspace_id = m.workspace_id
            WHERE m.workspace_id = $1 AND m.id = ANY($2) AND m.is_active
                AND ($3::bigint[] IS NULL OR p.id = ANY($3))
                AND CASE
                    WHEN p.keeper_id IS NOT NULL THEN p.keeper_id = m.id
                    ELSE m.access IN ('owner', 'admin') OR EXISTS (
                        SELECT 1 FROM project_members i
                        WHERE i.workspace_id = $1 AND i.project_id = p.id AND i.member_id = m.id
                    ) OR (NOT p.is_restricted AND (m.access <> 'guest' OR EXISTS (
                        SELECT 1
                        FROM conversations c JOIN conversation_members i
                            ON i.workspace_id = c.workspace_id AND i.conversation_id = c.id
                        WHERE c.workspace_id = $1 AND c.project_id = p.id
                            AND i.member_id = m.id
                    )))
                END
        ";
        let query = sqlx::query_as::<_, (i64, i64)>(projects).bind(workspace);
        let query = query.bind(&members).bind(wanted);
        for (member, id) in query.fetch_all(conn).await? {
            let id = ProjectId::try_from(id)?;
            let scope = Scope::Project { id };
            visible.scopes.insert((member.try_into()?, scope));
        }
    }
    Ok(visible)
}
