//! Tags of the workspace, and those that only one person knows of.

use std::collections::HashMap;

use inupm_protocol::{LabelField, ProjectId, RecordKey, Scope, TagId, limits};
use sqlx::FromRow;
use time::OffsetDateTime;

use super::{color, fields::clean_label, is_room, label};
use crate::{
    Error, Result,
    tasks::RESTORE_DAYS,
    workspaces::{Change, Step, Stop},
};

#[derive(Clone, Debug, FromRow)]
pub struct TagRow {
    pub id: i64,
    /// The only person who knows of it.
    pub keeper_id: Option<i64>,
    pub name: String,
    color: i64,
    deleted_at: Option<OffsetDateTime>,
    merged_into: Option<i64>,
    /// Neither deleted nor merged.
    is_live: bool,
}

impl TagRow {
    pub fn tag(&self) -> Result<TagId> {
        Ok(self.id.try_into()?)
    }
}

/// Whatever its fate, if whoever changes something knows of it.
pub async fn find_tag(change: &mut Change<'_>, id: TagId) -> Step<TagRow> {
    let find = "
        SELECT * FROM tags
        WHERE workspace_id = $1 AND id = $2 AND (keeper_id IS NULL OR keeper_id = $3)
    ";
    let id = change.meant_tag(id);
    let query = sqlx::query_as(find).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(change.me));
    let found = query.fetch_optional(&mut *change.conn).await?;
    found.ok_or(Stop::UNAVAILABLE)
}

/// The living tag that each of these means now, by the ID of each. One that
/// means nothing is left out.
pub async fn meanings(change: &mut Change<'_>, ids: &[i64]) -> Result<HashMap<i64, TagRow>> {
    let meanings = "
        WITH RECURSIVE way (of, id) AS (
            SELECT id, id FROM unnest($2::bigint[]) AS id
            UNION
            SELECT way.of, t.merged_into FROM way
                JOIN tags t ON t.workspace_id = $1 AND t.id = way.id
            WHERE t.merged_into IS NOT NULL
        )
        SELECT way.of, t.* FROM way JOIN tags t ON t.workspace_id = $1 AND t.id = way.id
        WHERE t.is_live
    ";
    let query = sqlx::query_as::<_, Meaning>(meanings).bind(change.workspace_id());
    let found = query.bind(ids).fetch_all(&mut *change.conn).await?;
    Ok(found.into_iter().map(|it| (it.of, it.tag)).collect())
}

#[derive(FromRow)]
struct Meaning {
    of: i64,
    #[sqlx(flatten)]
    tag: TagRow,
}

/// Where the record of someone's private tags is.
async fn private_scope(change: &mut Change<'_>, keeper: i64) -> Result<Scope> {
    let project = "SELECT id FROM projects WHERE workspace_id = $1 AND keeper_id = $2";
    let query = sqlx::query_scalar::<_, i64>(project).bind(change.workspace_id());
    let id = query.bind(keeper).fetch_optional(&mut *change.conn).await?;
    let id = id.ok_or(Error::Bug("someone has no private project"))?;
    Ok(Scope::Project { id: id.try_into()? })
}

async fn scope(change: &mut Change<'_>, tag: &TagRow) -> Result<Scope> {
    match tag.keeper_id {
        Some(keeper) => private_scope(change, keeper).await,
        None => Ok(Scope::Workspace),
    }
}

async fn note(change: &mut Change<'_>, tag: &TagRow) -> Result<()> {
    let scope = scope(change, tag).await?;
    change.changed(RecordKey::Tag { id: tag.tag()? }, scope);
    Ok(())
}

/// The living tag with a name, whatever its capitals: the shared one, or that of
/// `keeper`.
async fn with_name(
    change: &mut Change<'_>,
    name: &str,
    keeper: Option<i64>,
) -> Result<Option<TagRow>> {
    let find = "
        SELECT * FROM tags
        WHERE workspace_id = $1 AND is_live AND folded(name) = folded($2)
            AND keeper_id IS NOT DISTINCT FROM $3
    ";
    let query = sqlx::query_as(find).bind(change.workspace_id()).bind(name);
    Ok(query.bind(keeper).fetch_optional(&mut *change.conn).await?)
}

/// Lets a name mean one thing for everybody: nobody ever sees two living tags
/// with it. Must follow every command that gives a name to a shared tag, or
/// takes it from one, which is `lost` then.
async fn settle(change: &mut Change<'_>, name: &str, lost: Option<i64>) -> Result<()> {
    let shared = with_name(change, name, None).await?;
    let changed: Vec<(i64, i64)> = if let Some(shared) = shared {
        let merge = "
            UPDATE tags SET merged_into = $3
            WHERE workspace_id = $1 AND keeper_id IS NOT NULL AND is_live
                AND folded(name) = folded($2)
            RETURNING id, keeper_id
        ";
        let query = sqlx::query_as(merge).bind(change.workspace_id()).bind(name);
        query.bind(shared.id).fetch_all(&mut *change.conn).await?
    } else {
        // Someone can have two of them by now. One lives, and the others mean it.
        let revive = "
            UPDATE tags SET merged_into = nullif(back.first, tags.id)
            FROM (
                SELECT id, min(id) OVER (PARTITION BY keeper_id) AS first FROM tags
                WHERE workspace_id = $1 AND keeper_id IS NOT NULL AND merged_into = $3
                    AND folded(name) = folded($2)
            ) AS back
            WHERE tags.workspace_id = $1 AND tags.id = back.id
            RETURNING tags.id, tags.keeper_id
        ";
        let query = sqlx::query_as(revive)
            .bind(change.workspace_id())
            .bind(name);
        query.bind(lost).fetch_all(&mut *change.conn).await?
    };
    for (id, keeper) in changed {
        let scope = private_scope(change, keeper).await?;
        let id = TagId::try_from(id)?;
        change.changed(RecordKey::Tag { id }, scope);
    }
    Ok(())
}

/// Whether there can be one more among the shared ones, or those of one person.
async fn has_room(change: &mut Change<'_>, keeper: Option<i64>) -> Step {
    let count = "
        SELECT count(*) FILTER (WHERE is_live), count(*) FROM tags
        WHERE workspace_id = $1 AND keeper_id IS NOT DISTINCT FROM $2
    ";
    let query = sqlx::query_as(count).bind(change.workspace_id());
    let (living, ever) = query.bind(keeper).fetch_one(&mut *change.conn).await?;
    is_room(living, limits::TAGS)?;
    is_room(ever, limits::TAGS_EVER)
}

/// Lets everyone know of a private tag that lives.
pub async fn share_tag(change: &mut Change<'_>, tag: &TagRow) -> Step {
    let before = scope(change, tag).await?;
    has_room(change, None).await?;
    let share = "UPDATE tags SET keeper_id = NULL WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(share).bind(change.workspace_id()).bind(tag.id);
    query.execute(&mut *change.conn).await?;
    change.moved(RecordKey::Tag { id: tag.tag()? }, before, Scope::Workspace);
    Ok(settle(change, &tag.name, None).await?)
}

pub async fn create(
    change: &mut Change<'_>,
    id: TagId,
    name: &str,
    wanted: u64,
    private_in: Option<ProjectId>,
) -> Step {
    let name = label(name)?;
    let color = color(wanted)?;
    let me = i64::from(change.me);
    let is_possible = "
        SELECT NOT EXISTS (SELECT 1 FROM tags WHERE workspace_id = $1 AND id = $2)
            AND ($3::bigint IS NULL OR EXISTS (
                SELECT 1 FROM projects WHERE workspace_id = $1 AND id = $3 AND keeper_id = $4
            ))
    ";
    let query = sqlx::query_scalar(is_possible).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(private_in.map(i64::from));
    let is_possible: bool = query.bind(me).fetch_one(&mut *change.conn).await?;
    if change.is_guest() || !is_possible {
        return Err(Stop::UNAVAILABLE);
    }
    if let Some(known) = with_name(change, &name, None).await? {
        change.replace_tag(id, known.tag()?);
        return Ok(());
    }
    if let Some(known) = with_name(change, &name, Some(me)).await? {
        change.replace_tag(id, known.tag()?);
        if private_in.is_none() {
            share_tag(change, &known).await?;
        }
        return Ok(());
    }
    let keeper = private_in.map(|_| me);
    has_room(change, keeper).await?;
    let insert = "
        INSERT INTO tags (workspace_id, id, keeper_id, name, color) VALUES ($1, $2, $3, $4, $5)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(keeper);
    let query = query.bind(&name).bind(color);
    query.execute(&mut *change.conn).await?;
    let scope = private_in.map_or(Scope::Workspace, |id| Scope::Project { id });
    change.created(RecordKey::Tag { id }, scope);
    if keeper.is_none() {
        settle(change, &name, None).await?;
    }
    Ok(())
}

async fn changeable(change: &mut Change<'_>, id: TagId) -> Step<TagRow> {
    let tag = find_tag(change, id).await?;
    if change.is_guest() {
        return Err(Stop::UNAVAILABLE);
    }
    Ok(tag)
}

pub async fn set(
    change: &mut Change<'_>,
    id: TagId,
    to: &LabelField,
    only_if: Option<&LabelField>,
) -> Step {
    let to = clean_label(to)?;
    let only_if = only_if.map(clean_label).transpose()?;
    if only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    let tag = changeable(change, id).await?;
    if !tag.is_live {
        return Err(Stop::UNAVAILABLE);
    }
    let now = match to {
        LabelField::Name { .. } => LabelField::Name {
            value: tag.name.clone(),
        },
        _ => LabelField::Color {
            value: tag.color.try_into()?,
        },
    };
    if to == now || only_if.is_some_and(|it| it != now) {
        return Ok(());
    }
    match to {
        LabelField::Name { value } => {
            for keeper in [None, Some(i64::from(change.me))] {
                let known = with_name(change, &value, keeper).await?;
                if known.is_some_and(|it| it.id != tag.id) {
                    return Err(Stop::TAKEN);
                }
            }
            let update = "UPDATE tags SET name = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id()).bind(tag.id);
            query.bind(&value).execute(&mut *change.conn).await?;
            if tag.keeper_id.is_none() {
                settle(change, &tag.name, Some(tag.id)).await?;
                settle(change, &value, None).await?;
            }
        }
        LabelField::Color { value } => {
            let update = "UPDATE tags SET color = $3 WHERE workspace_id = $1 AND id = $2";
            let query = sqlx::query(update).bind(change.workspace_id()).bind(tag.id);
            let query = query.bind(color(value)?);
            query.execute(&mut *change.conn).await?;
        }
        LabelField::Unknown => return Err(Stop::UNSUPPORTED),
    }
    Ok(note(change, &tag).await?)
}

/// Says what a tag means from now on.
async fn end(
    change: &mut Change<'_>,
    tag: &TagRow,
    deleted_at: Option<OffsetDateTime>,
    merged_into: Option<i64>,
) -> Step {
    let update = "
        UPDATE tags SET deleted_at = $3, merged_into = $4 WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(tag.id);
    let query = query.bind(deleted_at).bind(merged_into);
    query.execute(&mut *change.conn).await?;
    note(change, tag).await?;
    if tag.keeper_id.is_none() {
        settle(change, &tag.name, Some(tag.id)).await?;
    }
    Ok(())
}

pub async fn merge(change: &mut Change<'_>, id: TagId, into: TagId) -> Step {
    if id == into {
        return Err(Stop::INVALID);
    }
    let tag = changeable(change, id).await?;
    let into = find_tag(change, into).await?;
    // Both can turn out to be the same one that was there already.
    if tag.merged_into == Some(into.id) || tag.id == into.id {
        return Ok(());
    }
    let tells = tag.keeper_id.is_none() && into.keeper_id.is_some();
    if !tag.is_live || !into.is_live || tells {
        return Err(Stop::UNAVAILABLE);
    }
    end(change, &tag, None, Some(into.id)).await
}

pub async fn delete(change: &mut Change<'_>, id: TagId) -> Step {
    let tag = changeable(change, id).await?;
    if tag.merged_into.is_some() {
        return Err(Stop::UNAVAILABLE);
    }
    if tag.deleted_at.is_some() {
        return Ok(());
    }
    end(change, &tag, Some(change.now), None).await
}

pub async fn restore(change: &mut Change<'_>, id: TagId, from: Option<TagId>) -> Step {
    let tag = changeable(change, id).await?;
    let from = from.map(|it| i64::from(change.meant_tag(it)));
    if tag.is_live || tag.merged_into != from {
        return Ok(());
    }
    let is_late = |at| change.now - at > RESTORE_DAYS;
    if tag.deleted_at.is_some_and(is_late) {
        return Err(Stop::UNAVAILABLE);
    }
    let mut known = with_name(change, &tag.name, None).await?;
    if known.is_none() && tag.keeper_id.is_some() {
        known = with_name(change, &tag.name, tag.keeper_id).await?;
    }
    let meant = known.map(|it| it.id);
    if meant.is_some() && meant == from {
        return Ok(());
    }
    end(change, &tag, None, meant).await
}
