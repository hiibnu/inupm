//! The commands about the workspace itself and its people.

use inupm_domain::Permission;
use inupm_protocol::{Access, MemberId, ProfileField, RecordKey, Scope, limits};

use super::{Change, Step, Stop, invitations::end_link, word};
use crate::{Error, Result, auth, chat};

/// The rights are those of the application.
fn may(access: Access, what: Permission) -> bool {
    let access = match access {
        Access::Owner => inupm_domain::Access::Owner,
        Access::Admin => inupm_domain::Access::Admin,
        Access::Member => inupm_domain::Access::Member,
        Access::Guest | Access::Unknown => inupm_domain::Access::Guest,
    };
    access.may(what)
}

/// Whether someone runs the workspace, and so invites people and sees whom
/// others invited.
pub fn is_manager(access: Access) -> bool {
    may(access, Permission::ManageMembers) && may(access, Permission::InvitePeople)
}

/// The word of the database.
pub fn access_word(access: Access) -> Result<&'static str> {
    Ok(match access {
        Access::Owner => "owner",
        Access::Admin => "admin",
        Access::Member => "member",
        Access::Guest => "guest",
        Access::Unknown => return Err(Error::Bug("an access without a name")),
    })
}

pub async fn rename(change: &mut Change<'_>, name: &str) -> Step {
    let name = title(name, limits::WORKSPACE_NAME)?;
    if !is_manager(change.access) {
        return Err(Stop::UNAVAILABLE);
    }
    let update = "UPDATE workspaces SET name = $2 WHERE id = $1 AND name <> $2";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let done = query.bind(name).execute(&mut *change.conn).await?;
    if done.rows_affected() > 0 {
        change.changed(RecordKey::Workspace, Scope::Workspace);
    }
    Ok(())
}

pub async fn change_profile(change: &mut Change<'_>, to: &ProfileField) -> Step {
    let (update, value) = match to {
        ProfileField::Name { value } => (
            "UPDATE members SET name = $3 WHERE workspace_id = $1 AND id = $2 AND name <> $3",
            title(value, limits::PERSON_NAME)?,
        ),
        ProfileField::Job { value } => {
            let job = limits::clean_title(value);
            if !limits::fits(&job, limits::JOB) {
                return Err(Stop::INVALID);
            }
            let update =
                "UPDATE members SET job = $3 WHERE workspace_id = $1 AND id = $2 AND job <> $3";
            (update, job)
        }
        ProfileField::Unknown => return Err(Stop::UNSUPPORTED),
    };
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(change.me)).bind(&value);
    if query.execute(&mut *change.conn).await?.rows_affected() == 0 {
        return Ok(());
    }
    if matches!(to, ProfileField::Name { .. }) {
        let account = "SELECT account_id FROM members WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_scalar(account).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(change.me));
        let account = query.fetch_one(&mut *change.conn).await?;
        auth::remember_name(change.conn, account, &value).await?;
    }
    change.changed(RecordKey::Member { id: change.me }, Scope::Workspace);
    Ok(())
}

fn title(typed: &str, most: usize) -> Step<String> {
    let title = limits::clean_title(typed);
    if title.is_empty() || !limits::fits(&title, most) {
        return Err(Stop::INVALID);
    }
    Ok(title)
}

pub async fn set_access(
    change: &mut Change<'_>,
    member: MemberId,
    to: Access,
    only_if: Option<Access>,
) -> Step {
    if to == Access::Unknown || only_if == Some(Access::Unknown) {
        return Err(Stop::UNSUPPORTED);
    }
    let person = Person::find(change, member).await?;
    let may_give = to != Access::Owner || may(change.access, Permission::ManageOwners);
    if !person.is_active || !may_give || !person.may_be_changed_by(change.access) {
        return Err(Stop::UNAVAILABLE);
    }
    if person.access == to || only_if.is_some_and(|it| it != person.access) {
        return Ok(());
    }
    if person.access == Access::Owner && is_last_owner(change).await? {
        return Err(Stop::UNAVAILABLE);
    }
    note_everything(change, member).await?;
    let update = "UPDATE members SET access = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(member)).bind(access_word(to)?);
    query.execute(&mut *change.conn).await?;
    if member == change.me {
        change.access = to;
    }
    if is_manager(person.access) && !is_manager(to) {
        end_link(change.conn, change.workspace).await?;
    }
    change.changed(RecordKey::Member { id: member }, Scope::Workspace);
    Ok(())
}

pub async fn deactivate(change: &mut Change<'_>, member: MemberId) -> Step {
    let person = Person::find(change, member).await?;
    let is_leaving = member == change.me;
    if !is_leaving && !person.may_be_changed_by(change.access) {
        return Err(Stop::UNAVAILABLE);
    }
    if !person.is_active {
        return Ok(());
    }
    if person.access == Access::Owner && is_last_owner(change).await? {
        return Err(Stop::UNAVAILABLE);
    }
    note_everything(change, member).await?;
    chat::leave_all(change, member).await?;
    set_active(change, member, false).await?;
    end_link(change.conn, change.workspace).await?;
    change.has_left = is_leaving;
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, member: MemberId) -> Step {
    let person = Person::find(change, member).await?;
    if !person.may_be_changed_by(change.access) {
        return Err(Stop::UNAVAILABLE);
    }
    if person.is_active {
        return Ok(());
    }
    note_everything(change, member).await?;
    set_active(change, member, true).await
}

async fn set_active(change: &mut Change<'_>, member: MemberId, is_active: bool) -> Step {
    let update = "UPDATE members SET is_active = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(i64::from(change.workspace));
    let query = query.bind(i64::from(member)).bind(is_active);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Member { id: member }, Scope::Workspace);
    Ok(())
}

struct Person {
    access: Access,
    is_active: bool,
}

impl Person {
    async fn find(change: &mut Change<'_>, id: MemberId) -> Step<Self> {
        let find = "SELECT access, is_active FROM members WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as::<_, (String, bool)>(find).bind(i64::from(change.workspace));
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let (access, is_active) = found.ok_or(Stop::UNAVAILABLE)?;
        let access = word(&access)?;
        Ok(Self { access, is_active })
    }

    /// Only an owner touches an owner.
    fn may_be_changed_by(&self, access: Access) -> bool {
        may(access, Permission::ManageMembers)
            && (self.access != Access::Owner || may(access, Permission::ManageOwners))
    }
}

/// Of the active ones, which the member in question is known to be one of.
async fn is_last_owner(change: &mut Change<'_>) -> Result<bool> {
    let count = "
        SELECT count(*) = 1 FROM members
        WHERE workspace_id = $1 AND access = 'owner' AND is_active
    ";
    let query = sqlx::query_scalar(count).bind(i64::from(change.workspace));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Whatever someone is, decides about every place in the workspace.
async fn note_everything(change: &mut Change<'_>, member: MemberId) -> Result<()> {
    let mut scopes = vec![Scope::Workspace];
    let conversations = "SELECT id FROM conversations WHERE workspace_id = $1";
    let query = sqlx::query_scalar::<_, i64>(conversations).bind(i64::from(change.workspace));
    for id in query.fetch_all(&mut *change.conn).await? {
        scopes.push(Scope::Conversation { id: id.try_into()? });
    }
    let projects = "SELECT id FROM projects WHERE workspace_id = $1";
    let query = sqlx::query_scalar::<_, i64>(projects).bind(i64::from(change.workspace));
    for id in query.fetch_all(&mut *change.conn).await? {
        scopes.push(Scope::Project { id: id.try_into()? });
    }
    change.before_access(&[member], &scopes).await
}
