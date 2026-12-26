//! The only way to change a workspace.

use std::collections::BTreeMap;

use inupm_protocol::{
    Access, Answer, Batch, Command, CommandId, ConversationId, Epoch, MemberId, Outcome, RecordKey,
    Refusal, RefusalReason, Scope, Seq, WorkspaceId,
};
use sqlx::{Connection, PgConnection, PgPool};
use time::OffsetDateTime;

use super::{Mint, managing, visible, word};
use crate::{Error, Result, api::Reader, chat, sync::Events, tasks};

/// Why a command did not happen.
#[derive(Debug)]
pub enum Stop {
    Refused(RefusalReason),
    Failed(Error),
}

impl Stop {
    pub const UNAVAILABLE: Self = Self::Refused(RefusalReason::Unavailable);
    pub const INVALID: Self = Self::Refused(RefusalReason::Invalid);
    pub const UNSUPPORTED: Self = Self::Refused(RefusalReason::Unsupported);
}

impl<E: Into<Error>> From<E> for Stop {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

pub type Step<T = ()> = Result<T, Stop>;

/// One batch while it runs, with the lock on its workspace held.
pub struct Change<'a> {
    pub conn: &'a mut PgConnection,
    pub workspace: WorkspaceId,
    pub me: MemberId,
    /// Of whoever changes something, which the batch itself can change.
    pub access: Access,
    /// They ended their own work here. Nothing can follow that.
    pub has_left: bool,
    /// When the batch was accepted, the same for all of it.
    pub now: OffsetDateTime,
    pub mint: &'a Mint,
    events: Events,
    /// Who saw what before the first command that could change it.
    seen_before: BTreeMap<(MemberId, Scope), bool>,
}

impl<'a> Change<'a> {
    /// The lock must be held.
    pub fn begin(
        conn: &'a mut PgConnection,
        reader: Reader,
        access: Access,
        now: OffsetDateTime,
        mint: &'a Mint,
    ) -> Self {
        Self {
            conn,
            workspace: reader.workspace,
            me: reader.member,
            access,
            has_left: false,
            now,
            mint,
            events: Events::default(),
            seen_before: BTreeMap::new(),
        }
    }
}

impl Change<'_> {
    pub fn is_guest(&self) -> bool {
        self.access == Access::Guest
    }

    pub fn created(&mut self, record: RecordKey, scope: Scope) {
        self.events.note(record, None, None, Some(scope));
    }

    pub fn changed(&mut self, record: RecordKey, scope: Scope) {
        self.events.note(record, None, Some(scope), Some(scope));
    }

    pub fn removed(&mut self, record: RecordKey, scope: Scope) {
        self.events.note(record, None, Some(scope), None);
    }

    /// The read mark of someone, who alone hears of it. Whether it existed is
    /// told for before and after.
    pub fn marked(&mut self, id: ConversationId, owner: MemberId, [was, is]: [bool; 2]) {
        let scope = Scope::Conversation { id };
        let record = RecordKey::ReadMark { conversation: id };
        let [before, after] = [was, is].map(|it| it.then_some(scope));
        self.events.note(record, Some(owner), before, after);
    }

    pub async fn sees(&mut self, scope: Scope) -> Result<bool> {
        let scopes = [scope].into();
        let visible = visible(self.conn, self.workspace, &[self.me], Some(&scopes)).await?;
        Ok(visible.sees(self.me, scope))
    }

    /// Must come before anything that lets these people see the scopes, or
    /// hides them.
    pub async fn before_access(&mut self, members: &[MemberId], scopes: &[Scope]) -> Result<()> {
        let wanted = scopes.iter().copied().collect();
        let visible = visible(self.conn, self.workspace, members, Some(&wanted)).await?;
        for &member in members {
            for &scope in scopes {
                let saw = visible.sees(member, scope);
                self.seen_before.entry((member, scope)).or_insert(saw);
            }
        }
        Ok(())
    }

    async fn run(&mut self, command: &Command) -> Step {
        match command {
            Command::SendMessage {
                id,
                conversation,
                body,
            } => chat::send(self, *id, *conversation, body).await,
            Command::EditMessage { message, body } => chat::edit(self, *message, body).await,
            Command::DeleteMessage { message } => chat::delete(self, *message).await,
            Command::RestoreMessage { message } => chat::restore(self, *message).await,
            Command::MarkRead { conversation, seen } => {
                chat::mark_read(self, *conversation, *seen).await
            }
            Command::AddToChannel {
                conversation,
                members,
            } => chat::add(self, *conversation, members).await,
            Command::RemoveFromChannel {
                conversation,
                member,
            } => chat::remove(self, *conversation, *member).await,
            Command::CreateTask(task) => tasks::create(self, task).await,
            Command::ChangeTask { task, to, only_if } => {
                tasks::change(self, *task, to, only_if.as_ref()).await
            }
            Command::PlaceTask { task, after } => tasks::place(self, *task, *after).await,
            Command::DeleteTask { task } => tasks::delete(self, *task).await,
            Command::RestoreTask { task } => tasks::restore(self, *task).await,
            Command::RenameWorkspace { name } => managing::rename(self, name).await,
            Command::ChangeProfile { to } => managing::change_profile(self, to).await,
            Command::SetAccess {
                member,
                to,
                only_if,
            } => managing::set_access(self, *member, *to, *only_if).await,
            Command::DeactivateMember { member } => managing::deactivate(self, *member).await,
            Command::RestoreMember { member } => managing::restore(self, *member).await,
            Command::Unknown => Err(Stop::UNSUPPORTED),
        }
    }

    async fn run_all(&mut self, commands: &[Command]) -> Result<Option<Refusal>> {
        for (place, command) in commands.iter().enumerate() {
            let done = if self.has_left {
                Err(Stop::UNAVAILABLE)
            } else {
                self.run(command).await
            };
            match done {
                Ok(()) => {}
                Err(Stop::Failed(error)) => return Err(error),
                Err(Stop::Refused(reason)) => {
                    let command = u32::try_from(place)?;
                    return Ok(Some(Refusal { command, reason }));
                }
            }
        }
        Ok(None)
    }

    /// Everything that happened, with who gained or lost sight of what.
    pub async fn finish(self) -> Result<Events> {
        let mut events = self.events;
        if self.seen_before.is_empty() {
            return Ok(events);
        }
        let (members, scopes): (Vec<_>, _) = self.seen_before.keys().copied().unzip();
        let visible = visible(self.conn, self.workspace, &members, Some(&scopes)).await?;
        for ((member, scope), saw) in self.seen_before {
            if saw != visible.sees(member, scope) {
                events.note_access(member, scope);
            }
        }
        Ok(events)
    }
}

/// Must be the first statement of everything that changes a workspace, so that
/// whatever is read from here on stays true. Returns the last number, or `None`
/// without such a workspace.
pub async fn lock(conn: &mut PgConnection, workspace: WorkspaceId) -> Result<Option<i64>> {
    let lock = "SELECT seq FROM workspace_counters WHERE workspace_id = $1 FOR UPDATE";
    let query = sqlx::query_scalar(lock).bind(i64::from(workspace));
    Ok(query.fetch_optional(conn).await?)
}

/// The moment that everything in one change happens at.
pub async fn moment(conn: &mut PgConnection) -> Result<OffsetDateTime> {
    let now = "SELECT date_trunc('milliseconds', clock_timestamp())";
    Ok(sqlx::query_scalar(now).fetch_one(conn).await?)
}

/// What someone is in a workspace, if they are still in it.
pub async fn access_of(conn: &mut PgConnection, reader: Reader) -> Result<Option<Access>> {
    let access = "SELECT access FROM members WHERE workspace_id = $1 AND id = $2 AND is_active";
    let query = sqlx::query_scalar::<_, String>(access).bind(i64::from(reader.workspace));
    let query = query.bind(i64::from(reader.member));
    let access = query.fetch_optional(conn).await?;
    access.map(|it| word(&it)).transpose()
}

/// Runs a batch as a whole or not at all, once. `None` if the member is not in
/// the workspace any more.
pub async fn accept(
    pool: &PgPool,
    mint: &Mint,
    reader: Reader,
    batch: &Batch,
) -> Result<Option<Answer>> {
    let Reader { workspace, member } = reader;
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await?;
    let Some(seq) = lock(&mut tx, workspace).await? else {
        return Ok(None);
    };
    let now = moment(&mut tx).await?;
    let Some(access) = access_of(&mut tx, reader).await? else {
        return Ok(None);
    };

    let epoch: Vec<u8> = sqlx::query_scalar("SELECT epoch FROM server_state")
        .fetch_one(&mut *tx)
        .await?;
    let answer = |seq, outcome| {
        Ok(Some(Answer {
            id: batch.id,
            epoch: Epoch::try_from(epoch.as_slice())?,
            seq: Seq(u64::try_from(seq)?),
            outcome,
        }))
    };
    if let Some((seq, outcome)) = answered(&mut tx, reader, batch.id).await? {
        return answer(seq, outcome);
    }

    let mut trial = tx.begin().await?;
    let mut change = Change::begin(&mut trial, reader, access, now, mint);
    let (seq, outcome) = if let Some(refusal) = change.run_all(&batch.commands).await? {
        trial.rollback().await?;
        (seq, Outcome::Refused(refusal))
    } else {
        let events = change.finish().await?;
        trial.commit().await?;
        let seq = events.store(&mut tx, workspace, seq, now).await?;
        (seq, Outcome::Accepted)
    };

    let (command, reason) = match outcome {
        Outcome::Accepted => (None, None),
        Outcome::Refused(it) => (Some(i32::try_from(it.command)?), Some(name(it.reason)?)),
    };
    let store = "
        INSERT INTO commands
            (workspace_id, member_id, id, seq, refused_command, refused_reason, answered_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
    ";
    let query = sqlx::query(store).bind(i64::from(workspace));
    let query = query.bind(i64::from(member)).bind(&batch.id.as_bytes()[..]);
    let query = query.bind(seq).bind(command).bind(reason).bind(now);
    query.execute(&mut *tx).await?;
    tx.commit().await?;
    answer(seq, outcome)
}

async fn answered(
    conn: &mut PgConnection,
    reader: Reader,
    id: CommandId,
) -> Result<Option<(i64, Outcome)>> {
    let stored = "
        SELECT seq, refused_command, refused_reason FROM commands
        WHERE workspace_id = $1 AND member_id = $2 AND id = $3
    ";
    let query = sqlx::query_as::<_, (i64, Option<i32>, Option<String>)>(stored);
    let query = query.bind(i64::from(reader.workspace));
    let query = query
        .bind(i64::from(reader.member))
        .bind(&id.as_bytes()[..]);
    let Some((seq, command, reason)) = query.fetch_optional(conn).await? else {
        return Ok(None);
    };
    let outcome = match (command, reason) {
        (Some(command), Some(reason)) => Outcome::Refused(Refusal {
            command: command.try_into()?,
            reason: word(&reason)?,
        }),
        _ => Outcome::Accepted,
    };
    Ok(Some((seq, outcome)))
}

fn name(reason: RefusalReason) -> Result<&'static str> {
    match reason {
        RefusalReason::Unavailable => Ok("unavailable"),
        RefusalReason::Invalid => Ok("invalid"),
        RefusalReason::Unsupported => Ok("unsupported"),
        RefusalReason::Unknown => Err(Error::Bug("a refusal without a reason")),
    }
}
