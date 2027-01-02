use std::collections::HashMap;

use inupm_protocol::{
    Field, FieldOption, MemberId, Project, Record, Stage, Tag, TagFate, WorkspaceId,
};
use sqlx::{FromRow, PgConnection};
use time::Date;

use super::facts;
use crate::{Result, workspaces::word};

#[derive(FromRow)]
struct ProjectRow {
    id: i64,
    name: String,
    prefix: String,
    is_private: bool,
    is_archived: bool,
    is_restricted: bool,
    members: Vec<i64>,
    client: String,
    category: String,
    deadline: Option<Date>,
    health: Option<String>,
}

/// These projects, with what is set up in them.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    projects: &[i64],
) -> Result<Vec<Record>> {
    if projects.is_empty() {
        return Ok(Vec::new());
    }
    let workspace = i64::from(workspace);
    let mut stages = stages(conn, workspace, projects).await?;
    let mut fields = fields(conn, workspace, projects).await?;
    let query = "
        SELECT id, name, prefix, keeper_id IS NOT NULL AS is_private, is_archived, client,
            category, deadline, health, is_restricted, ARRAY(
                SELECT m.member_id FROM project_members m
                WHERE m.workspace_id = projects.workspace_id AND m.project_id = projects.id
                ORDER BY m.place
            ) AS members
        FROM projects
        WHERE workspace_id = $1 AND id = ANY($2)
    ";
    let query = sqlx::query_as::<_, ProjectRow>(query);
    let query = query.bind(workspace).bind(projects);
    let mut records = Vec::new();
    for row in query.fetch_all(conn).await? {
        let id = row.id;
        records.push(Record::Project(Project {
            id: id.try_into()?,
            name: row.name,
            prefix: row.prefix,
            is_private: row.is_private,
            is_archived: row.is_archived,
            is_restricted: row.is_restricted,
            members: row
                .members
                .into_iter()
                .map(MemberId::try_from)
                .collect::<Result<_, _>>()?,
            stages: stages.remove(&id).unwrap_or_default(),
            fields: fields.remove(&id).unwrap_or_default(),
            facts: facts::read((row.client, row.category, row.deadline, row.health))?,
        }));
    }
    Ok(records)
}

async fn stages(
    conn: &mut PgConnection,
    workspace: i64,
    projects: &[i64],
) -> Result<HashMap<i64, Vec<Stage>>> {
    let query = "
        SELECT project_id, id, kind, name, color FROM stages
        WHERE workspace_id = $1 AND project_id = ANY($2) AND deleted_at IS NULL
        ORDER BY place
    ";
    let query = sqlx::query_as::<_, (i64, i64, String, Option<String>, Option<i64>)>(query);
    let query = query.bind(workspace).bind(projects);
    let mut stages = HashMap::<_, Vec<_>>::new();
    for (project, id, kind, name, color) in query.fetch_all(conn).await? {
        stages.entry(project).or_default().push(Stage {
            id: id.try_into()?,
            kind: word(&kind)?,
            name,
            color: color.map(u64::try_from).transpose()?,
        });
    }
    Ok(stages)
}

async fn fields(
    conn: &mut PgConnection,
    workspace: i64,
    projects: &[i64],
) -> Result<HashMap<i64, Vec<Field>>> {
    let query = "
        SELECT o.field_id, o.id, o.name, o.color
        FROM field_options o
            JOIN fields f ON f.workspace_id = o.workspace_id AND f.id = o.field_id
        WHERE o.workspace_id = $1 AND f.project_id = ANY($2) AND f.deleted_at IS NULL
            AND o.deleted_at IS NULL
        ORDER BY o.place
    ";
    let query = sqlx::query_as::<_, (i64, i64, String, i64)>(query);
    let query = query.bind(workspace).bind(projects);
    let mut options = HashMap::<_, Vec<_>>::new();
    for (field, id, name, color) in query.fetch_all(&mut *conn).await? {
        options.entry(field).or_default().push(FieldOption {
            id: id.try_into()?,
            name,
            color: color.try_into()?,
        });
    }
    let query = "
        SELECT project_id, id, name, kind, is_shown FROM fields
        WHERE workspace_id = $1 AND project_id = ANY($2) AND deleted_at IS NULL
        ORDER BY rank
    ";
    let query = sqlx::query_as::<_, (i64, i64, String, String, bool)>(query);
    let query = query.bind(workspace).bind(projects);
    let mut fields = HashMap::<_, Vec<_>>::new();
    for (project, id, name, kind, is_shown) in query.fetch_all(conn).await? {
        fields.entry(project).or_default().push(Field {
            id: id.try_into()?,
            name,
            kind: word(&kind)?,
            is_shown,
            options: options.remove(&id).unwrap_or_default(),
        });
    }
    Ok(fields)
}

#[derive(FromRow)]
struct Row {
    id: i64,
    name: String,
    color: i64,
    private_in: Option<i64>,
    is_deleted: bool,
    merged_into: Option<i64>,
}

/// These tags, those that everyone knows, and the private ones of whoever keeps
/// these projects. Also deleted and merged ones, because tasks still name them.
pub async fn load_tags(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    tags: &[i64],
    with_shared: bool,
    projects: &[i64],
) -> Result<Vec<Record>> {
    if tags.is_empty() && !with_shared && projects.is_empty() {
        return Ok(Vec::new());
    }
    let query = "
        SELECT t.id, t.name, t.color, p.id AS private_in, t.deleted_at IS NOT NULL AS is_deleted,
            t.merged_into
        FROM tags t
            LEFT JOIN projects p ON p.workspace_id = t.workspace_id AND p.keeper_id = t.keeper_id
        WHERE t.workspace_id = $1
            AND (t.id = ANY($2) OR $3 AND t.keeper_id IS NULL OR p.id = ANY($4))
    ";
    let query = sqlx::query_as::<_, Row>(query).bind(i64::from(workspace));
    let query = query.bind(tags).bind(with_shared).bind(projects);
    let rows = query.fetch_all(conn).await?.into_iter();
    let records = rows.map(|row| {
        let merged = row.merged_into.map(TryInto::try_into).transpose()?;
        let merged = merged.map(|tag| TagFate::MergedInto { tag });
        Ok(Record::Tag(Tag {
            id: row.id.try_into()?,
            name: row.name,
            color: row.color.try_into()?,
            private_in: row.private_in.map(TryInto::try_into).transpose()?,
            fate: merged.or(row.is_deleted.then_some(TagFate::Deleted)),
        }))
    });
    records.collect()
}
