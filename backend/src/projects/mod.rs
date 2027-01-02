//! Projects, what is set up in them, and tags.

mod facts;
mod fields;
mod members;
mod records;
mod stages;
mod tags;
mod templates;
pub mod updates;

use inupm_domain::numbered_name;
use inupm_protocol::{
    Command, GoalStatus, NewProject, ProjectField, ProjectId, RecordKey, Scope, limits,
};

use crate::{
    Result,
    inbox::{self, Whose},
    tasks::Workplace,
    workspaces::{Change, Step, Stop},
};

pub use facts::tell_again as tell_facts_again;
pub use fields::{is_option, value_field};
pub use members::tell_again as tell_restricted_again;
pub use records::{load, load_tags};
pub use stages::{StageRow, stages_of};
pub use tags::{TagRow, find_tag, meanings, share_tag};
pub use templates::{load as load_templates, name as template_name};

/// Every command about a project, and those about tags but on a task.
pub async fn run(change: &mut Change<'_>, command: &Command) -> Step {
    match command {
        Command::CreateProject(new) => create(change, new).await,
        Command::ChangeProject {
            project,
            to,
            only_if,
        } => set(change, *project, to, only_if.as_ref()).await,
        Command::SetProjectMember {
            project,
            member,
            is_in,
        } => members::set(change, *project, *member, *is_in).await,
        Command::AddStage(new) => stages::add(change, new).await,
        Command::ChangeStage { stage, to, only_if } => {
            stages::set(change, *stage, to, only_if.as_ref()).await
        }
        Command::PlaceStage { stage, after } => stages::place(change, *stage, *after).await,
        Command::DeleteStage { stage, into } => stages::delete(change, *stage, *into).await,
        Command::RestoreStage { stage } => stages::restore(change, *stage).await,
        Command::AddField(new) => fields::add(change, new).await,
        Command::ChangeField { field, to, only_if } => {
            fields::set(change, *field, to, only_if.as_ref()).await
        }
        Command::PlaceField { field, after } => fields::place(change, *field, *after).await,
        Command::DeleteField { field } => fields::delete(change, *field).await,
        Command::RestoreField { field } => fields::restore(change, *field).await,
        Command::AddOption { field, option } => fields::add_option(change, *field, option).await,
        Command::ChangeOption {
            option,
            to,
            only_if,
        } => fields::set_option(change, *option, to, only_if.as_ref()).await,
        Command::DeleteOption { option } => fields::delete_option(change, *option).await,
        Command::RestoreOption { option } => fields::restore_option(change, *option).await,
        Command::CreateTag {
            id,
            name,
            color,
            private_in,
        } => tags::create(change, *id, name, *color, *private_in).await,
        Command::ChangeTag { tag, to, only_if } => {
            tags::set(change, *tag, to, only_if.as_ref()).await
        }
        Command::MergeTag { tag, into } => tags::merge(change, *tag, *into).await,
        Command::DeleteTag { tag } => tags::delete(change, *tag).await,
        Command::RestoreTag { tag, from } => tags::restore(change, *tag, *from).await,
        Command::SaveTemplate(new) => templates::save(change, new).await,
        Command::RenameTemplate {
            template,
            name,
            only_if,
        } => templates::rename(change, *template, name, only_if.as_deref()).await,
        Command::DeleteTemplate { template } => templates::delete(change, *template).await,
        Command::RestoreTemplate { template } => templates::restore(change, *template).await,
        _ => Err(Stop::UNSUPPORTED),
    }
}

fn note_project(change: &mut Change<'_>, project: &Workplace) {
    change.changed(RecordKey::Project { id: project.id }, project.scope());
}

/// The name of a status, a field, an option, or a tag.
fn label(typed: &str) -> Step<String> {
    title(typed, limits::LABEL_NAME)
}

pub fn title(typed: &str, most: usize) -> Step<String> {
    let title = title_or_none(typed, most)?;
    if title.is_empty() {
        return Err(Stop::INVALID);
    }
    Ok(title)
}

/// Nothing typed is fine too.
fn title_or_none(typed: &str, most: usize) -> Step<String> {
    let title = limits::clean_title(typed);
    if !limits::fits(&title, most) {
        return Err(Stop::INVALID);
    }
    Ok(title)
}

fn color(color: u64) -> Step<i64> {
    i64::try_from(color).map_err(|_| Stop::INVALID)
}

/// The name that something gets when it comes back among these others. As
/// `numbered_name` in the domain, but equal is what the database calls equal.
pub async fn free_name(
    change: &mut Change<'_>,
    name: &str,
    most: usize,
    mut others: Vec<String>,
) -> Result<String> {
    let equal = "
        SELECT EXISTS (SELECT 1 FROM unnest($1::text[]) AS other WHERE folded(other) = folded($2))
    ";
    loop {
        let free = numbered_name(name, most, &others);
        let free = free.map_or_else(|| name.to_owned(), |it| it.to_string());
        let query = sqlx::query_scalar(equal).bind(&others).bind(&free);
        if !query.fetch_one(&mut *change.conn).await? {
            return Ok(free);
        }
        others.push(free);
    }
}

async fn create(change: &mut Change<'_>, new: &NewProject) -> Step {
    let name = title(&new.name, limits::PROJECT_NAME)?;
    let is_prefix =
        (2..=5).contains(&new.prefix.len()) && new.prefix.bytes().all(|it| it.is_ascii_uppercase());
    if !is_prefix {
        return Err(Stop::INVALID);
    }
    let id = i64::from(new.id);
    let is_free = "
        SELECT NOT EXISTS (SELECT 1 FROM projects WHERE workspace_id = $1 AND id = $2)
            AND NOT EXISTS (
                SELECT 1 FROM stages
                WHERE workspace_id = $1 AND id BETWEEN $2 * 10 AND $2 * 10 + 4
            )
    ";
    let query = sqlx::query_scalar(is_free).bind(change.workspace_id());
    let is_free: bool = query.bind(id).fetch_one(&mut *change.conn).await?;
    if change.is_guest() || !is_free {
        return Err(Stop::UNAVAILABLE);
    }
    let is_taken = "
        SELECT EXISTS (
            SELECT 1 FROM projects
            WHERE workspace_id = $1 AND keeper_id IS NULL
                AND (folded(name) = folded($2) OR prefix = $3)
        ) OR EXISTS (SELECT 1 FROM workspaces WHERE id = $1 AND private_prefix = $3)
    ";
    let query = sqlx::query_scalar(is_taken).bind(change.workspace_id());
    let query = query.bind(&name).bind(&new.prefix);
    if query.fetch_one(&mut *change.conn).await? {
        return Err(Stop::TAKEN);
    }
    let count = "SELECT count(*) FROM projects WHERE workspace_id = $1 AND keeper_id IS NULL";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    is_room(query.fetch_one(&mut *change.conn).await?, limits::PROJECTS)?;
    insert_project(
        change.conn,
        change.workspace_id(),
        id,
        &name,
        &new.prefix,
        None,
    )
    .await?;
    let scope = Scope::Project { id: new.id };
    change.created(RecordKey::Project { id: new.id }, scope);
    Ok(())
}

/// Whether there can be one more.
pub fn is_room(count: i64, most: usize) -> Step {
    let has_room = usize::try_from(count).is_ok_and(|it| it < most);
    has_room.then_some(()).ok_or(Stop::FULL)
}

/// With the five standard stages, whose numbers the application derives from
/// their kinds. Names no column that came after step 2, because `dev-seed` also
/// runs on such a database.
pub async fn insert_project(
    conn: &mut sqlx::PgConnection,
    workspace: i64,
    id: i64,
    name: &str,
    prefix: &str,
    keeper: Option<i64>,
) -> Result<()> {
    let insert = "
        INSERT INTO projects (workspace_id, id, name, prefix, keeper_id)
        VALUES ($1, $2, $3, $4, $5)
    ";
    let query = sqlx::query(insert).bind(workspace).bind(id);
    let query = query.bind(name).bind(prefix).bind(keeper);
    query.execute(&mut *conn).await?;
    let insert = "
        INSERT INTO stages (workspace_id, id, project_id, kind, place)
        SELECT $1, $2 * 10 + number, $2, kind, number
        FROM (VALUES (0, 'not_started'), (1, 'in_progress'), (2, 'in_review'),
            (3, 'blocked'), (4, 'done')) AS standard (number, kind)
    ";
    let query = sqlx::query(insert).bind(workspace).bind(id);
    query.execute(conn).await?;
    Ok(())
}

fn clean(field: &ProjectField) -> Step<ProjectField> {
    Ok(match field {
        ProjectField::Name { value } => ProjectField::Name {
            value: title(value, limits::PROJECT_NAME)?,
        },
        ProjectField::Client { value } => ProjectField::Client {
            value: title_or_none(value, limits::PROJECT_CLIENT)?,
        },
        ProjectField::Category { value } => ProjectField::Category {
            value: title_or_none(value, limits::PROJECT_CATEGORY)?,
        },
        ProjectField::Health {
            status: Some(GoalStatus::Unknown),
        } => return Err(Stop::INVALID),
        ProjectField::Archived { .. }
        | ProjectField::Deadline { .. }
        | ProjectField::Health { .. }
        | ProjectField::Restricted { .. } => field.clone(),
        ProjectField::Unknown => return Err(Stop::UNSUPPORTED),
    })
}

async fn set(
    change: &mut Change<'_>,
    id: ProjectId,
    to: &ProjectField,
    only_if: Option<&ProjectField>,
) -> Step {
    let to = clean(to)?;
    let only_if = only_if.map(clean).transpose()?;
    if only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    if !change.sees(Scope::Project { id }).await? {
        return Err(Stop::UNAVAILABLE);
    }
    if let ProjectField::Restricted { is_restricted } = to {
        return members::restrict(change, id, is_restricted, only_if.as_ref()).await;
    }
    if !matches!(
        to,
        ProjectField::Name { .. } | ProjectField::Archived { .. }
    ) {
        return facts::set(change, id, &to, only_if.as_ref()).await;
    }
    let find = "
        SELECT name, is_archived FROM projects
        WHERE workspace_id = $1 AND id = $2 AND keeper_id IS NULL
    ";
    let query = sqlx::query_as::<_, (String, bool)>(find).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    let found = query.fetch_optional(&mut *change.conn).await?;
    let (name, is_archived) = found.ok_or(Stop::UNAVAILABLE)?;
    let is_renaming = matches!(to, ProjectField::Name { .. });
    if change.is_guest() || is_renaming && is_archived {
        return Err(Stop::UNAVAILABLE);
    }
    let now = match to {
        ProjectField::Name { .. } => ProjectField::Name { value: name },
        _ => ProjectField::Archived { is_archived },
    };
    if to == now || only_if.is_some_and(|it| it != now) {
        return Ok(());
    }
    let query = match to {
        ProjectField::Name { value } => {
            let is_taken = "
                SELECT EXISTS (
                    SELECT 1 FROM projects
                    WHERE workspace_id = $1 AND id <> $2 AND keeper_id IS NULL
                        AND folded(name) = folded($3)
                )
            ";
            let query = sqlx::query_scalar(is_taken).bind(change.workspace_id());
            let query = query.bind(i64::from(id)).bind(&value);
            if query.fetch_one(&mut *change.conn).await? {
                return Err(Stop::TAKEN);
            }
            let update = "UPDATE projects SET name = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            query.bind(i64::from(id)).bind(value)
        }
        ProjectField::Archived { is_archived } => {
            let others = "
                SELECT EXISTS (
                    SELECT 1 FROM projects
                    WHERE workspace_id = $1 AND id <> $2 AND keeper_id IS NULL AND NOT is_archived
                )
            ";
            let query = sqlx::query_scalar(others).bind(change.workspace_id());
            let has_others: bool = query
                .bind(i64::from(id))
                .fetch_one(&mut *change.conn)
                .await?;
            if is_archived && !has_others {
                return Err(Stop::UNAVAILABLE);
            }
            let update = "UPDATE projects SET is_archived = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id());
            query.bind(i64::from(id)).bind(is_archived)
        }
        _ => return Err(Stop::UNSUPPORTED),
    };
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Project { id }, Scope::Project { id });
    // The mornings passed over an archived project.
    if is_archived {
        inbox::settle(change, Whose::Project(id)).await?;
    }
    Ok(())
}
