//! People who are called together under one name.

use std::collections::BTreeSet;

use inupm_domain::{EVERYONE, Permission, WHO_IS_HERE, channel_name};
use inupm_protocol::{
    MemberId, NewTeam, Record, RecordKey, Scope, Team, TeamId, WorkspaceId, limits,
};
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;

use crate::{
    Result, chat,
    projects::is_room,
    tasks::RESTORE_DAYS,
    workspaces::{Change, Step, Stop, may},
};

#[derive(FromRow)]
struct Row {
    id: i64,
    name: String,
    deleted_at: Option<OffsetDateTime>,
}

impl Row {
    /// Also a deleted one, if whoever changes something may manage teams.
    async fn find(change: &mut Change<'_>, id: TeamId) -> Step<Self> {
        may_manage(change)?;
        let find = "SELECT id, name, deleted_at FROM teams WHERE workspace_id = $1 AND id = $2";
        let query = sqlx::query_as(find).bind(change.workspace_id());
        let row = query.bind(i64::from(id));
        let row = row.fetch_optional(&mut *change.conn).await?;
        row.ok_or(Stop::UNAVAILABLE)
    }

    async fn living(change: &mut Change<'_>, id: TeamId) -> Step<Self> {
        let row = Self::find(change, id).await?;
        let is_there = row.deleted_at.is_none();
        is_there.then_some(row).ok_or(Stop::UNAVAILABLE)
    }
}

fn may_manage(change: &Change<'_>) -> Step {
    let may = may(change.access, Permission::ManageTeams);
    may.then_some(()).ok_or(Stop::UNAVAILABLE)
}

fn check_name(name: &str) -> Step {
    let is_name = !name.is_empty()
        && channel_name(name) == name
        && limits::fits(name, limits::CHANNEL_NAME)
        && !EVERYONE.iter().chain(&WHO_IS_HERE).any(|it| *it == name);
    is_name.then_some(()).ok_or(Stop::INVALID)
}

/// Another team has it, or someone who works here is called by it.
async fn is_taken(change: &mut Change<'_>, name: &str, own: i64) -> Step {
    let is_taken = "
        SELECT EXISTS (
            SELECT 1 FROM teams
            WHERE workspace_id = $1 AND id <> $3 AND folded(name) = folded($2)
                AND deleted_at IS NULL
        ) OR EXISTS (
            SELECT 1 FROM members
            WHERE workspace_id = $1 AND is_active
                AND folded(split_part(name, ' ', 1)) = folded($2)
        )
    ";
    let query = sqlx::query_scalar(is_taken).bind(change.workspace_id());
    let query = query.bind(name).bind(own);
    let is_taken: bool = query.fetch_one(&mut *change.conn).await?;
    (!is_taken).then_some(()).ok_or(Stop::TAKEN)
}

async fn has_room(change: &mut Change<'_>) -> Step {
    let count = "SELECT count(*) FROM teams WHERE workspace_id = $1 AND deleted_at IS NULL";
    let query = sqlx::query_scalar(count).bind(change.workspace_id());
    is_room(query.fetch_one(&mut *change.conn).await?, limits::TEAMS)
}

pub async fn create(change: &mut Change<'_>, new: &NewTeam) -> Step {
    may_manage(change)?;
    check_name(&new.name)?;
    let different: BTreeSet<_> = new.members.iter().collect();
    if different.len() < new.members.len() {
        return Err(Stop::INVALID);
    }
    if new.members.len() > limits::TEAM {
        return Err(Stop::FULL);
    }
    let is_free = "SELECT NOT EXISTS (SELECT 1 FROM teams WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(is_free).bind(change.workspace_id());
    let query = query.bind(i64::from(new.id));
    let is_free: bool = query.fetch_one(&mut *change.conn).await?;
    if !is_free || !chat::are_active(change, &new.members).await? {
        return Err(Stop::UNAVAILABLE);
    }
    is_taken(change, &new.name, new.id.into()).await?;
    has_room(change).await?;
    let insert = "INSERT INTO teams (workspace_id, id, name) VALUES ($1, $2, $3)";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(new.id)).bind(&new.name);
    query.execute(&mut *change.conn).await?;
    let insert = "
        INSERT INTO team_members (workspace_id, team_id, member_id)
        SELECT $1, $2, id FROM unnest($3::bigint[]) WITH ORDINALITY AS it (id, nth) ORDER BY nth
    ";
    let members: Vec<_> = new.members.iter().copied().map(i64::from).collect();
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(new.id)).bind(members);
    query.execute(&mut *change.conn).await?;
    change.created(RecordKey::Team { id: new.id }, Scope::Workspace);
    Ok(())
}

pub async fn rename(
    change: &mut Change<'_>,
    id: TeamId,
    name: &str,
    only_if: Option<&str>,
) -> Step {
    let row = Row::living(change, id).await?;
    check_name(name)?;
    if row.name == name || only_if.is_some_and(|it| it != row.name) {
        return Ok(());
    }
    is_taken(change, name, row.id).await?;
    let update = "UPDATE teams SET name = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(row.id).bind(name);
    query.execute(&mut *change.conn).await?;
    change.changed(RecordKey::Team { id }, Scope::Workspace);
    Ok(())
}

pub async fn set_member(
    change: &mut Change<'_>,
    id: TeamId,
    member: MemberId,
    is_in: bool,
) -> Step {
    let row = Row::living(change, id).await?;
    let write = if is_in {
        if !chat::are_active(change, &[member]).await? {
            return Err(Stop::UNAVAILABLE);
        }
        let has_room = "
            SELECT count(*) < $4 OR bool_or(member_id = $3) FROM team_members
            WHERE workspace_id = $1 AND team_id = $2
        ";
        let query = sqlx::query_scalar::<_, bool>(has_room).bind(change.workspace_id());
        let query = query.bind(row.id).bind(i64::from(member));
        let query = query.bind(i64::try_from(limits::TEAM).map_err(crate::Error::from)?);
        if !query.fetch_one(&mut *change.conn).await? {
            return Err(Stop::FULL);
        }
        "
            INSERT INTO team_members (workspace_id, team_id, member_id) VALUES ($1, $2, $3)
            ON CONFLICT DO NOTHING
        "
    } else {
        "DELETE FROM team_members WHERE workspace_id = $1 AND team_id = $2 AND member_id = $3"
    };
    let query = sqlx::query(write).bind(change.workspace_id());
    let query = query.bind(row.id).bind(i64::from(member));
    if query.execute(&mut *change.conn).await?.rows_affected() > 0 {
        change.changed(RecordKey::Team { id }, Scope::Workspace);
    }
    Ok(())
}

async fn set_deleted(change: &mut Change<'_>, id: i64, at: Option<OffsetDateTime>) -> Result<()> {
    let update = "UPDATE teams SET deleted_at = $3 WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(update).bind(change.workspace_id()).bind(id);
    query.bind(at).execute(&mut *change.conn).await?;
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: TeamId) -> Step {
    let row = Row::find(change, id).await?;
    if row.deleted_at.is_none() {
        set_deleted(change, row.id, Some(change.now)).await?;
        change.removed(RecordKey::Team { id }, Scope::Workspace);
    }
    Ok(())
}

pub async fn restore(change: &mut Change<'_>, id: TeamId) -> Step {
    let row = Row::find(change, id).await?;
    let Some(deleted_at) = row.deleted_at else {
        return Ok(());
    };
    if change.now - deleted_at > RESTORE_DAYS {
        return Err(Stop::UNAVAILABLE);
    }
    is_taken(change, &row.name, row.id).await?;
    has_room(change).await?;
    set_deleted(change, row.id, None).await?;
    change.created(RecordKey::Team { id }, Scope::Workspace);
    Ok(())
}

/// These teams, or all without a list. Deleted ones are left out.
pub async fn load(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    teams: Option<&[i64]>,
) -> Result<Vec<Record>> {
    if teams.is_some_and(<[_]>::is_empty) {
        return Ok(Vec::new());
    }
    let rows = rows(conn, workspace, teams).await?.into_iter();
    let records = rows.map(|(id, name, members)| {
        let members = members.into_iter().map(MemberId::try_from);
        Ok(Record::Team(Team {
            id: id.try_into()?,
            name,
            members: members.collect::<Result<_, _>>()?,
        }))
    });
    records.collect()
}

/// The ID, the name, and the members in the order they came.
type TeamRow = (i64, String, Vec<i64>);

async fn rows(
    conn: &mut PgConnection,
    workspace: WorkspaceId,
    teams: Option<&[i64]>,
) -> Result<Vec<TeamRow>> {
    let find = "
        SELECT id, name, ARRAY(
            SELECT m.member_id FROM team_members m
            WHERE m.workspace_id = t.workspace_id AND m.team_id = t.id ORDER BY m.place
        )
        FROM teams t
        WHERE workspace_id = $1 AND deleted_at IS NULL AND ($2::bigint[] IS NULL OR id = ANY($2))
        ORDER BY id
    ";
    let query = sqlx::query_as(find).bind(i64::from(workspace)).bind(teams);
    Ok(query.fetch_all(conn).await?)
}

/// Whom a text calls.
#[derive(Default)]
pub struct Called {
    /// By their own names or with a team. Not all of them have to be in the
    /// conversation, or work here.
    pub people: BTreeSet<MemberId>,
    pub is_everyone: bool,
    /// Whoever is there at the moment, which the server never writes down.
    pub is_here: bool,
}

/// How many calls are looked at in one text. Each one is compared with every
/// name in the company while everyone else waits for the lock.
const CALLS: usize = 100;

/// A text up to where it has too many calls.
fn first_calls(text: &str) -> &str {
    let end = text.match_indices('@').nth(CALLS);
    end.map_or(text, |(at, _)| &text[..at])
}

/// Whom any of these texts calls. The names are read once for all of them.
pub async fn called(change: &mut Change<'_>, texts: &[Option<&str>]) -> Result<Called> {
    let texts = texts.iter().flatten().map(|it| first_calls(it));
    let texts: Vec<_> = texts.filter(|it| it.contains('@')).collect();
    let mut called = Called::default();
    if texts.is_empty() {
        return Ok(called);
    }
    let names = Names::load(change.conn, change.workspace).await?;
    for text in texts {
        let more = names.called(text)?;
        called.people.extend(more.people);
        called.is_everyone |= more.is_everyone;
        called.is_here |= more.is_here;
    }
    Ok(called)
}

/// Everything that can stand after an `@`, read once for all the texts of a
/// change.
struct Names {
    /// Of everyone who works here.
    people: Vec<(i64, String)>,
    teams: Vec<TeamRow>,
}

#[derive(Clone, Copy, PartialEq)]
enum Who {
    Member(i64),
    Team(usize),
    Here,
}

impl Names {
    async fn load(conn: &mut PgConnection, workspace: WorkspaceId) -> Result<Self> {
        let people =
            "SELECT id, name FROM members WHERE workspace_id = $1 AND is_active ORDER BY id";
        let query = sqlx::query_as(people).bind(i64::from(workspace));
        let people = query.fetch_all(&mut *conn).await?;
        let teams = rows(conn, workspace, None).await?;
        Ok(Self { people, teams })
    }

    fn called(&self, text: &str) -> Result<Called> {
        let first = |name: &str| name.split_whitespace().next().map(str::to_lowercase);
        let people = self.people.iter();
        let mut names: Vec<_> = people
            .map(|(id, name)| (Who::Member(*id), name.as_str()))
            .collect();
        // The one person with this first name wins over the team, as in the
        // domain. Two people share theirs, so it is free for the team.
        let is_free = |name: &str| {
            let same = self.people.iter();
            same.filter(|it| first(&it.1).as_deref() == Some(name))
                .count()
                != 1
        };
        for (nth, (_, name, _)) in self.teams.iter().enumerate() {
            if is_free(name) {
                names.push((Who::Team(nth), name));
            }
        }
        for word in WHO_IS_HERE {
            if is_free(word) {
                names.push((Who::Here, word));
            }
        }
        let (who, is_everyone) = inupm_domain::called(text, &names);
        let mut called = Called {
            is_everyone,
            ..Called::default()
        };
        for who in who {
            let members = match &who {
                Who::Here => {
                    called.is_here = true;
                    continue;
                }
                Who::Member(id) => std::slice::from_ref(id),
                Who::Team(nth) => self.teams.get(*nth).map_or(&[][..], |it| &it.2),
            };
            for id in members {
                called.people.insert((*id).try_into()?);
            }
        }
        Ok(called)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn called(text: &str) -> Vec<i64> {
        let people = [
            (1, "Rani Wijaya"),
            (2, "Gudang Utama"),
            (3, "Tim Satu"),
            (4, "Tim Dua"),
        ];
        let teams = [
            ("gudang", vec![1]),
            ("tim", vec![1, 2]),
            ("gudang-dua", vec![3]),
        ];
        let names = Names {
            people: people.map(|(id, name)| (id, name.to_owned())).to_vec(),
            teams: teams.map(|(name, all)| (9, name.to_owned(), all)).to_vec(),
        };
        let called = names.called(text).unwrap();
        called.people.into_iter().map(i64::from).collect()
    }

    #[test]
    fn a_team_calls_its_members_unless_a_person_has_the_name() {
        assert_eq!(called("@gudang-dua, tolong"), [3]);
        assert_eq!(called("@gudang"), [2]);
        assert_eq!(called("@Gudang Utama"), [2]);
        assert_eq!(called("@tim"), [1, 2]);
        assert_eq!(called("@tim satu"), [3]);
        assert_eq!(called("@tim-lain dan a@tim"), [0; 0]);
    }
}
