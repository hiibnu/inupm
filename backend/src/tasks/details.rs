//! What hangs on tasks, before anyone's rights are applied.

use std::collections::HashMap;

use inupm_protocol::{
    FieldValue, KeyIn, RecordKey, Relation, RelationKind, Scope, Step, TaskDetails, ValueIn,
    WorkspaceId,
};
use sqlx::{FromRow, PgConnection};

use super::{due, files, values::ValueRow};
use crate::{Error, Result, workspaces::Change};

/// One query for each table, however many tasks.
pub async fn of_tasks(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    tasks: &[i64],
) -> Result<HashMap<i64, TaskDetails>> {
    let mut found = HashMap::<_, TaskDetails>::new();
    if tasks.is_empty() {
        return Ok(found);
    }
    let workspace = i64::from(workspace);
    let query = "
        SELECT k.task_id, k.project_id, k.number
        FROM task_keys k JOIN tasks t ON t.workspace_id = k.workspace_id AND t.id = k.task_id
        WHERE k.workspace_id = $1 AND k.task_id = ANY($2) AND k.project_id <> t.project_id
        ORDER BY k.left_at, k.project_id
    ";
    let query = sqlx::query_as::<_, (i64, i64, i32)>(query).bind(workspace);
    for (task, project, number) in query.bind(tasks).fetch_all(&mut *conn).await? {
        found.entry(task).or_default().former.push(KeyIn {
            project: project.try_into()?,
            number: number.try_into()?,
        });
    }
    let query = "
        SELECT task_id, member_id FROM task_helpers
        WHERE workspace_id = $1 AND task_id = ANY($2) ORDER BY place
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(query).bind(workspace);
    for (task, member) in query.bind(tasks).fetch_all(&mut *conn).await? {
        let details = found.entry(task).or_default();
        details.helpers.push(member.try_into()?);
    }
    let query = "
        SELECT task_id, tag_id FROM task_tags
        WHERE workspace_id = $1 AND task_id = ANY($2) ORDER BY rank
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(query).bind(workspace);
    for (task, tag) in query.bind(tasks).fetch_all(&mut *conn).await? {
        found.entry(task).or_default().tags.push(tag.try_into()?);
    }
    load_steps(conn, workspace, tasks, &mut found).await?;
    let query = "
        SELECT v.* FROM task_values v
            JOIN tasks t ON t.workspace_id = v.workspace_id AND t.id = v.task_id
            JOIN fields f ON f.workspace_id = v.workspace_id AND f.id = v.field_id
        WHERE v.workspace_id = $1 AND v.task_id = ANY($2) AND f.project_id = t.project_id
            AND f.deleted_at IS NULL
        ORDER BY v.field_id
    ";
    let query = sqlx::query_as::<_, ValueRow>(query).bind(workspace);
    for row in query.bind(tasks).fetch_all(&mut *conn).await? {
        found.entry(row.task_id).or_default().values.push(ValueIn {
            field: row.field_id.try_into()?,
            value: FieldValue::try_from(row)?,
        });
    }
    for (task, file) in files::of_tasks(conn, workspace, tasks).await? {
        found.entry(task).or_default().files.push(file);
    }
    load_relations(conn, workspace, tasks, &mut found).await?;
    let query = "
        SELECT f.finished_id, f.next_id FROM follow_ups f
            JOIN tasks t ON t.workspace_id = f.workspace_id AND t.id = f.finished_id
            JOIN tasks n ON n.workspace_id = f.workspace_id AND n.id = f.next_id
        WHERE f.workspace_id = $1 AND f.finished_id = ANY($2) AND NOT f.is_over
            AND n.deleted_at IS NULL AND n.project_id = t.project_id
    ";
    let query = sqlx::query_as::<_, (i64, i64)>(query).bind(workspace);
    for (task, next) in query.bind(tasks).fetch_all(&mut *conn).await? {
        found.entry(task).or_default().next = Some(next.try_into()?);
    }
    let query = sqlx::query_as::<_, (i64, i64, i64)>(PEOPLE).bind(workspace);
    for (task, _, person) in query.bind(tasks).bind(false).fetch_all(conn).await? {
        found.entry(task).or_default().only = Some(person.try_into()?);
    }
    Ok(found)
}

/// Those of the living tasks that only one person had to do with, each with its
/// project and that person. The third parameter says whether messages about them
/// are overlooked. A rule counts as somebody else. `moving::can_be_private` has the same conditions.
const PEOPLE: &str = "
    SELECT t.id, t.project_id, min(had.person) FROM tasks t, LATERAL (
        SELECT changed_by AS person, rule_id IS NOT NULL AS is_rule FROM task_changes
        WHERE workspace_id = $1 AND task_id = t.id
        UNION ALL
        SELECT owner_id, false FROM task_steps
        WHERE workspace_id = $1 AND task_id = t.id AND deleted_at IS NULL
        UNION ALL
        SELECT added_by, false FROM task_files
        WHERE workspace_id = $1 AND task_id = t.id AND removed_at IS NULL
        UNION ALL
        SELECT author_id, false FROM comments
        WHERE workspace_id = $1 AND task_id = t.id AND deleted_at IS NULL
        UNION ALL
        SELECT r.member_id, false FROM comments c JOIN comment_reactions r
            ON r.workspace_id = c.workspace_id AND r.comment_id = c.id
        WHERE c.workspace_id = $1 AND c.task_id = t.id AND c.deleted_at IS NULL
    ) AS had
    WHERE t.workspace_id = $1 AND t.id = ANY($2) AND t.deleted_at IS NULL
        AND ($3 OR NOT EXISTS (
            SELECT 1 FROM messages m
            WHERE m.workspace_id = $1 AND m.task_id = t.id AND m.deleted_at IS NULL
        ))
    GROUP BY t.id, t.project_id HAVING min(had.person) = max(had.person)
        AND NOT bool_or(had.is_rule)
";

/// A message about these tasks came, went, or is about another one now. That can
/// change `TaskDetails::only`, which one person has at most. Nobody else is told,
/// because it would say that there is a message somewhere.
pub async fn note_only(
    change: &mut Change<'_>,
    tasks: impl IntoIterator<Item = i64>,
) -> Result<()> {
    let tasks: Vec<_> = tasks.into_iter().collect();
    if tasks.is_empty() {
        return Ok(());
    }
    let query = sqlx::query_as::<_, (i64, i64, i64)>(PEOPLE).bind(change.workspace_id());
    let query = query.bind(tasks).bind(true);
    for (task, project, person) in query.fetch_all(&mut *change.conn).await? {
        let key = RecordKey::Task {
            id: task.try_into()?,
        };
        let scope = Scope::Project {
            id: project.try_into()?,
        };
        change.changed_for(person.try_into()?, key, scope);
    }
    Ok(())
}

#[derive(FromRow)]
struct StepRow {
    task_id: i64,
    id: i64,
    text: String,
    is_done: bool,
    owner_id: Option<i64>,
    due_on: Option<time::Date>,
    due_minute: Option<i16>,
}

async fn load_steps(
    conn: &mut PgConnection,
    workspace: i64,
    tasks: &[i64],
    found: &mut HashMap<i64, TaskDetails>,
) -> Result<()> {
    let query = "
        SELECT task_id, id, text, is_done, owner_id, due_on, due_minute FROM task_steps
        WHERE workspace_id = $1 AND task_id = ANY($2) AND deleted_at IS NULL ORDER BY rank
    ";
    let query = sqlx::query_as::<_, StepRow>(query).bind(workspace);
    for row in query.bind(tasks).fetch_all(conn).await? {
        found.entry(row.task_id).or_default().steps.push(Step {
            id: row.id.try_into()?,
            text: row.text,
            is_done: row.is_done,
            owner: row.owner_id.map(TryInto::try_into).transpose()?,
            due: due(row.due_on, row.due_minute)?,
        });
    }
    Ok(())
}

/// What the higher one is to the lower one.
pub fn relation_kind(stored: &str) -> Result<RelationKind> {
    match stored {
        "high_blocks" => Ok(RelationKind::BlockedBy),
        "low_blocks" => Ok(RelationKind::Blocks),
        "related" => Ok(RelationKind::Related),
        _ => Err(Error::Bug("a relation that nobody knows")),
    }
}

async fn load_relations(
    conn: &mut PgConnection,
    workspace: i64,
    tasks: &[i64],
    found: &mut HashMap<i64, TaskDetails>,
) -> Result<()> {
    let query = "
        SELECT r.low_id AS task, r.high_id AS other, o.project_id, r.kind, true AS is_low
        FROM task_relations r
            JOIN tasks o ON o.workspace_id = r.workspace_id AND o.id = r.high_id
        WHERE r.workspace_id = $1 AND r.low_id = ANY($2)
        UNION ALL
        SELECT r.high_id, r.low_id, o.project_id, r.kind, false
        FROM task_relations r
            JOIN tasks o ON o.workspace_id = r.workspace_id AND o.id = r.low_id
        WHERE r.workspace_id = $1 AND r.high_id = ANY($2)
        ORDER BY other
    ";
    let query = sqlx::query_as::<_, (i64, i64, i64, String, bool)>(query).bind(workspace);
    for (task, other, project, kind, is_low) in query.bind(tasks).fetch_all(conn).await? {
        let kind = relation_kind(&kind)?;
        found.entry(task).or_default().relations.push(Relation {
            other: other.try_into()?,
            project: project.try_into()?,
            kind: if is_low { kind } else { kind.opposite() },
        });
    }
    Ok(())
}
