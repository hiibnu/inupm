//! Making channels, and what is set about them.

use std::collections::BTreeSet;

use inupm_domain::{Permission, channel_name};
use inupm_protocol::{
    ChannelField, ChatLine, ConversationId, MemberId, NewChannel, Posting, ProjectId, RecordKey,
    Scope, limits,
};
use sqlx::FromRow;

use super::{
    Room, are_active, is_free_for_chat,
    members::{let_in, people},
    tell,
};
use crate::{
    Result,
    workspaces::{Change, Step, Stop, may, word},
};

/// The name exactly as the application makes it, or none at all.
fn good_name(name: &str) -> Step {
    let is_good =
        !name.is_empty() && limits::fits(name, limits::CHANNEL_NAME) && channel_name(name) == name;
    if is_good { Ok(()) } else { Err(Stop::INVALID) }
}

fn good_description(typed: &str) -> Step<&str> {
    let text = limits::clean_text(typed);
    if limits::fits(text, limits::CHANNEL_DESCRIPTION) {
        Ok(text)
    } else {
        Err(Stop::INVALID)
    }
}

/// A private channel that they are not in and that has the name is never
/// mentioned, so there can be two.
async fn is_taken(
    change: &mut Change<'_>,
    name: &str,
    except: ConversationId,
    only_open: bool,
) -> Result<bool> {
    let taken = "
        SELECT EXISTS (
            SELECT 1 FROM conversations c
            WHERE c.workspace_id = $1 AND c.kind = 'channel' AND c.name = $2 AND c.id <> $3
                AND (NOT c.is_private OR NOT $5 AND EXISTS (
                    SELECT 1 FROM conversation_members i
                    WHERE i.workspace_id = $1 AND i.conversation_id = c.id AND i.member_id = $4
                ))
        )
    ";
    let query = sqlx::query_scalar(taken).bind(i64::from(change.workspace));
    let query = query.bind(name).bind(i64::from(except));
    let query = query.bind(i64::from(change.me)).bind(only_open);
    Ok(query.fetch_one(&mut *change.conn).await?)
}

pub async fn create_channel(change: &mut Change<'_>, new: &NewChannel) -> Step {
    let id = new.id;
    good_name(&new.name)?;
    let description = good_description(&new.description)?;
    if new.members.len() > limits::ADDED_MEMBERS {
        return Err(Stop::INVALID);
    }
    let mut named = BTreeSet::from([change.me]);
    let others = new.members.iter().copied();
    let others: Vec<_> = others.filter(|it| named.insert(*it)).collect();
    let everyone: Vec<_> = named.into_iter().collect();
    if !may(change.access, Permission::CreateChannels)
        || !is_free_for_chat(change, id).await?
        || !are_active(change, &everyone).await?
    {
        return Err(Stop::UNAVAILABLE);
    }
    if is_taken(change, &new.name, id, false).await? {
        return Err(Stop::TAKEN);
    }
    change.may_make()?;

    let scope = Scope::Conversation { id };
    change.before_access(&everyone, &[scope]).await?;
    let insert = "
        INSERT INTO conversations (workspace_id, id, kind, name, description, is_private)
        VALUES ($1, $2, 'channel', $3, $4, $5)
    ";
    let query = sqlx::query(insert).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(&new.name).bind(description);
    let query = query.bind(new.is_private);
    query.execute(&mut *change.conn).await?;
    change.created(RecordKey::Conversation { id }, scope);
    let_in(change, id, &[change.me], &ChatLine::Joined, true).await?;
    if !others.is_empty() {
        let line = ChatLine::Added {
            members: others.clone(),
        };
        let last = let_in(change, id, &others, &line, false).await?;
        let saw = "
            UPDATE conversation_members SET seen_position = $3
            WHERE workspace_id = $1 AND conversation_id = $2
        ";
        let query = sqlx::query(saw).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id)).bind(last);
        query.execute(&mut *change.conn).await?;
    }
    Ok(())
}

/// What is set about a channel, in the words of the protocol.
#[derive(FromRow)]
struct Settings {
    name: String,
    description: String,
    posting: String,
    project_id: Option<i64>,
    is_private: bool,
    is_archived: bool,
}

impl Settings {
    async fn of(change: &mut Change<'_>, id: ConversationId) -> Step<Self> {
        let settings = "
            SELECT name, description, posting, project_id, is_private, is_archived
            FROM conversations WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as(settings).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id));
        Ok(query.fetch_one(&mut *change.conn).await?)
    }

    /// The field that `like` is about, as it is now.
    fn field(&self, like: &ChannelField) -> Step<ChannelField> {
        Ok(match like {
            ChannelField::Name { .. } => ChannelField::Name {
                value: self.name.clone(),
            },
            ChannelField::Description { .. } => ChannelField::Description {
                value: self.description.clone(),
            },
            ChannelField::Privacy { .. } => ChannelField::Privacy {
                is_private: self.is_private,
            },
            ChannelField::Posting { .. } => ChannelField::Posting {
                value: word(&self.posting)?,
            },
            ChannelField::Project { .. } => ChannelField::Project {
                value: self.project_id.map(ProjectId::try_from).transpose()?,
            },
            ChannelField::Archived { .. } => ChannelField::Archived {
                is_archived: self.is_archived,
            },
            ChannelField::Unknown => return Err(Stop::UNSUPPORTED),
        })
    }
}

/// The field with its texts clean, if it makes sense at all.
fn cleaned(field: &ChannelField) -> Step<ChannelField> {
    match field {
        ChannelField::Unknown
        | ChannelField::Posting {
            value: Posting::Unknown,
        } => Err(Stop::UNSUPPORTED),
        ChannelField::Name { value } => good_name(value).map(|()| field.clone()),
        ChannelField::Description { value } => Ok(ChannelField::Description {
            value: good_description(value)?.to_owned(),
        }),
        _ => Ok(field.clone()),
    }
}

/// Whoever leads a channel, which is all it takes. No role replaces that.
async fn led(change: &mut Change<'_>, id: ConversationId, may_be_archived: bool) -> Step<Room> {
    let room = Room::find(change, id).await?;
    if !room.is_channel() || !room.is_manager() || room.is_archived && !may_be_archived {
        return Err(Stop::UNAVAILABLE);
    }
    Ok(room)
}

pub async fn change_channel(
    change: &mut Change<'_>,
    id: ConversationId,
    to: &ChannelField,
    only_if: Option<&ChannelField>,
) -> Step {
    let to = cleaned(to)?;
    let only_if = only_if.map(cleaned).transpose()?;
    if only_if.as_ref().is_some_and(|it| !it.is_same_field(&to)) {
        return Err(Stop::INVALID);
    }
    let room = led(change, id, matches!(to, ChannelField::Archived { .. })).await?;
    let now = Settings::of(change, id).await?;
    let from = now.field(&to)?;
    if from == to || only_if.is_some_and(|it| it != from) {
        return Ok(());
    }

    let line = match &to {
        ChannelField::Name { value } => {
            if is_taken(change, value, id, false).await? {
                return Err(Stop::TAKEN);
            }
            let update = "UPDATE conversations SET name = $3 WHERE workspace_id = $1 AND id = $2";
            set(change, id, update, value).await?;
            ChatLine::Renamed {
                from: now.name,
                to: value.clone(),
            }
        }
        ChannelField::Description { value } => {
            let update =
                "UPDATE conversations SET description = $3 WHERE workspace_id = $1 AND id = $2";
            set(change, id, update, value).await?;
            ChatLine::Described
        }
        &ChannelField::Privacy { is_private } => {
            if !is_private && is_taken(change, &now.name, id, true).await? {
                return Err(Stop::TAKEN);
            }
            note_everyone(change, &room.scopes(id)?).await?;
            let update =
                "UPDATE conversations SET is_private = $3 WHERE workspace_id = $1 AND id = $2";
            set(change, id, update, is_private).await?;
            ChatLine::Privacy { is_private }
        }
        &ChannelField::Posting { value } => {
            let posting = match value {
                Posting::Everyone => "everyone",
                Posting::Managers => "managers",
                Posting::Unknown => return Err(Stop::UNSUPPORTED),
            };
            let update =
                "UPDATE conversations SET posting = $3 WHERE workspace_id = $1 AND id = $2";
            set(change, id, update, posting).await?;
            ChatLine::Posting { posting: value }
        }
        &ChannelField::Project { value } => {
            let mut scopes = room.scopes(id)?;
            if let Some(project) = value {
                if !may_link(change, project).await? {
                    return Err(Stop::UNAVAILABLE);
                }
                scopes.push(Scope::Project { id: project });
            }
            note_everyone(change, &scopes).await?;
            let update =
                "UPDATE conversations SET project_id = $3 WHERE workspace_id = $1 AND id = $2";
            set(change, id, update, value.map(i64::from)).await?;
            ChatLine::Project {
                is_linked: value.is_some(),
                project: value,
            }
        }
        &ChannelField::Archived { is_archived } => {
            let update =
                "UPDATE conversations SET is_archived = $3 WHERE workspace_id = $1 AND id = $2";
            set(change, id, update, is_archived).await?;
            ChatLine::Archived { is_archived }
        }
        ChannelField::Unknown => return Err(Stop::UNSUPPORTED),
    };
    change.changed(RecordKey::Conversation { id }, Scope::Conversation { id });
    tell(change, change.me, id, &line).await?;
    Ok(())
}

async fn set<'q, T>(
    change: &mut Change<'_>,
    id: ConversationId,
    update: &'static str,
    value: T,
) -> Step
where
    T: sqlx::Encode<'q, sqlx::Postgres> + sqlx::Type<sqlx::Postgres> + Send + 'q,
{
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(value);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

/// Whether a channel can belong to a project: they see it, and nobody keeps it
/// for themselves.
async fn may_link(change: &mut Change<'_>, id: ProjectId) -> Result<bool> {
    let is_open = "
        SELECT EXISTS (
            SELECT 1 FROM projects
            WHERE workspace_id = $1 AND id = $2 AND keeper_id IS NULL AND NOT is_archived
        )
    ";
    let query = sqlx::query_scalar::<_, bool>(is_open).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id));
    let is_open = query.fetch_one(&mut *change.conn).await?;
    // Whoever is in the channel sees the project then.
    Ok(is_open && !change.is_guest() && change.sees(Scope::Project { id }).await?)
}

/// Who sees these can change for anyone.
pub async fn note_everyone(change: &mut Change<'_>, scopes: &[Scope]) -> Result<()> {
    let members = "SELECT id FROM members WHERE workspace_id = $1 AND is_active";
    let query = sqlx::query_scalar::<_, i64>(members).bind(i64::from(change.workspace));
    let members = query.fetch_all(&mut *change.conn).await?;
    let members = members.into_iter().map(MemberId::try_from);
    let members = members.collect::<Result<Vec<_>, _>>()?;
    change.before_access(&members, scopes).await
}

pub async fn set_manager(
    change: &mut Change<'_>,
    id: ConversationId,
    member: MemberId,
    is_manager: bool,
) -> Step {
    led(change, id, false).await?;
    let people = people(change, id).await?;
    let person = people.iter().find(|it| it.id == member && it.is_active);
    let person = person.ok_or(Stop::UNAVAILABLE)?;
    if person.is_manager == is_manager {
        return Ok(());
    }
    let mut others = people.iter().filter(|it| it.id != member);
    if !is_manager && !others.any(|it| it.is_manager && it.is_active) {
        return Err(Stop::UNAVAILABLE);
    }
    let update = "
        UPDATE conversation_members SET is_manager = $4
        WHERE workspace_id = $1 AND conversation_id = $2 AND member_id = $3
    ";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(id)).bind(i64::from(member));
    let query = query.bind(is_manager);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Conversation { id }, Scope::Conversation { id });
    tell(
        change,
        change.me,
        id,
        &ChatLine::Manager { member, is_manager },
    )
    .await?;
    Ok(())
}
