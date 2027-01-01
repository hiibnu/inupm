//! The only way to change a workspace.

use std::{
    collections::BTreeMap,
    mem,
    time::{Duration, Instant},
};

use inupm_protocol::{
    Access, Answer, Batch, Command, CommandId, ConversationId, Epoch, MemberId, Outcome, RecordKey,
    Refusal, RefusalReason, Replaced, ReplacedSection, ReplacedTag, Scope, SectionId, Seq, TagId,
    WorkspaceId,
};
use sqlx::{Connection, PgConnection, PgPool, Postgres, Transaction, types::Json};
use time::OffsetDateTime;

use super::{Mint, emoji, held::Held as Bytes, managing, visible, word};
use crate::{
    Error, Result,
    api::{App, Reader, Refused},
    approvals,
    calls::{self, Watch},
    chat,
    limits::Limits,
    meetings, rules,
    sync::Events,
};

/// How long one batch may keep everyone else in its workspace waiting. An
/// application waits 30 seconds for an answer.
const LONGEST: Duration = Duration::from_secs(10);
/// What a command takes at most of that before it counts as several.
const EACH: Duration = Duration::from_millis(10);

/// Why a command did not happen.
#[derive(Debug)]
pub enum Stop {
    Refused(RefusalReason),
    /// Nothing is kept of the whole batch, and it can come again after so many
    /// seconds.
    TooMany(u32),
    Failed(Error),
}

impl Stop {
    pub const UNAVAILABLE: Self = Self::Refused(RefusalReason::Unavailable);
    pub const INVALID: Self = Self::Refused(RefusalReason::Invalid);
    pub const UNSUPPORTED: Self = Self::Refused(RefusalReason::Unsupported);
    pub const TAKEN: Self = Self::Refused(RefusalReason::Taken);
    pub const FULL: Self = Self::Refused(RefusalReason::Full);
}

impl<E: Into<Error>> From<E> for Stop {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

pub type Step<T = ()> = Result<T, Stop>;

/// What a change needs besides the database.
#[derive(Clone, Copy)]
pub struct Tools<'a> {
    pub mint: &'a Mint,
    pub limits: &'a Limits,
    /// Hears of rooms where somebody may have to go.
    pub calls: &'a Watch,
}

impl<'a> From<&'a App> for Tools<'a> {
    fn from(app: &'a App) -> Self {
        Self {
            mint: &app.mint,
            limits: &app.limits,
            calls: &app.calls,
        }
    }
}

/// The rule that changes something, in the name of a member.
pub struct Acting {
    pub id: i64,
    /// The rules that led to this, itself as the last one.
    pub chain: Vec<i64>,
}

/// What a change had before something that may be taken back.
pub struct Before {
    events: Events,
    seen_before: BTreeMap<(MemberId, Scope), bool>,
}

/// One batch while it runs, with the lock on its workspace held.
pub struct Change<'a> {
    pub conn: &'a mut PgConnection,
    pub workspace: WorkspaceId,
    pub me: MemberId,
    /// Of whoever changes something, which the batch itself can change.
    pub access: Access,
    /// They ended their own work here. Nothing can follow that.
    pub has_left: bool,
    began: Instant,
    /// When the batch was accepted, the same for all of it.
    pub now: OffsetDateTime,
    /// The number that this change gets if it has any event. What it writes can
    /// be named by it.
    pub next_seq: i64,
    pub tools: Tools<'a>,
    /// `None` if `me` does it themselves.
    pub acting: Option<Acting>,
    /// It wrote something that has to happen at a time.
    is_timed: bool,
    /// Tasks whose date, status, project, or life it changed.
    dated: Vec<i64>,
    /// Conversations that were there already under another ID.
    replaced: Vec<Replaced>,
    /// The same for tags.
    replaced_tags: Vec<ReplacedTag>,
    replaced_sections: Vec<ReplacedSection>,
    /// How many conversations the batch made up to now.
    made: u32,
    /// It may make items for others, however many.
    is_telling: bool,
    events: Events,
    /// Who saw what before the first command that could change it.
    seen_before: BTreeMap<(MemberId, Scope), bool>,
}

impl<'a> Change<'a> {
    /// The lock must be held. `seq` is the last number.
    pub fn begin(
        conn: &'a mut PgConnection,
        reader: Reader,
        access: Access,
        now: OffsetDateTime,
        seq: i64,
        tools: Tools<'a>,
    ) -> Self {
        Self {
            conn,
            workspace: reader.workspace,
            me: reader.member,
            access,
            has_left: false,
            began: Instant::now(),
            now,
            next_seq: seq + 1,
            tools,
            acting: None,
            is_timed: false,
            dated: Vec::new(),
            replaced: Vec::new(),
            replaced_tags: Vec::new(),
            replaced_sections: Vec::new(),
            made: 0,
            is_telling: false,
            events: Events::default(),
            seen_before: BTreeMap::new(),
        }
    }
}

impl Change<'_> {
    pub fn is_guest(&self) -> bool {
        self.access == Access::Guest
    }

    /// The rule that acts, for the column next to whoever it acts for.
    pub fn rule_id(&self) -> Option<i64> {
        self.acting.as_ref().map(|it| it.id)
    }

    /// Before something that is done as a whole or not at all, but that the
    /// change goes on after. `after` must follow.
    pub async fn before(&mut self) -> Result<Before> {
        sqlx::query("SAVEPOINT deed")
            .execute(&mut *self.conn)
            .await?;
        Ok(Before {
            events: self.events.clone(),
            seen_before: self.seen_before.clone(),
        })
    }

    pub async fn after(&mut self, before: Before, is_done: bool) -> Result<()> {
        if !is_done {
            self.events = before.events;
            self.seen_before = before.seen_before;
            sqlx::query("ROLLBACK TO SAVEPOINT deed")
                .execute(&mut *self.conn)
                .await?;
        }
        sqlx::query("RELEASE SAVEPOINT deed")
            .execute(&mut *self.conn)
            .await?;
        Ok(())
    }

    /// The first parameter of every statement.
    pub fn workspace_id(&self) -> i64 {
        self.workspace.into()
    }

    pub fn reader(&self) -> Reader {
        Reader {
            workspace: self.workspace,
            member: self.me,
        }
    }

    pub fn created(&mut self, record: RecordKey, scope: Scope) {
        self.events.note(record, None, None, Some(scope));
    }

    pub fn changed(&mut self, record: RecordKey, scope: Scope) {
        self.events.note(record, None, Some(scope), Some(scope));
    }

    pub fn moved(&mut self, record: RecordKey, from: Scope, to: Scope) {
        self.events.note(record, None, Some(from), Some(to));
    }

    pub fn removed(&mut self, record: RecordKey, scope: Scope) {
        self.events.note(record, None, Some(scope), None);
    }

    /// Something personal of someone, who alone hears of it.
    pub fn personal(
        &mut self,
        record: RecordKey,
        owner: MemberId,
        conversation: ConversationId,
        [was, is]: [bool; 2],
    ) {
        let scope = Scope::Conversation { id: conversation };
        let [before, after] = [was, is].map(|it| it.then_some(scope));
        self.events.note(record, Some(owner), before, after);
    }

    /// Something that belongs to whoever changes it and to no place.
    pub fn own(&mut self, record: RecordKey, was_and_is: [bool; 2]) {
        self.own_of(self.me, record, was_and_is);
    }

    /// The same of someone else.
    pub fn own_of(&mut self, member: MemberId, record: RecordKey, was_and_is: [bool; 2]) {
        let [before, after] = was_and_is.map(|it| it.then_some(Scope::Own));
        self.events.note(record, Some(member), before, after);
    }

    /// Something that everyone sees, but that changed only for one of them.
    pub fn changed_for(&mut self, member: MemberId, record: RecordKey, scope: Scope) {
        self.events
            .note(record, Some(member), Some(scope), Some(scope));
    }

    /// Must be called by whoever writes something with a time, so that the
    /// worker does not sleep past it.
    pub fn has_time(&mut self) {
        self.is_timed = true;
    }

    /// Must be called by whoever changes when a task is late, or whether it can
    /// be.
    pub fn has_dated(&mut self, tasks: &[i64]) {
        self.dated.extend(tasks);
    }

    pub fn take_dated(&mut self) -> Vec<i64> {
        mem::take(&mut self.dated)
    }

    /// The read mark of someone. Whether it existed is told for before and
    /// after.
    pub fn marked(&mut self, id: ConversationId, owner: MemberId, was_and_is: [bool; 2]) {
        let record = RecordKey::ReadMark { conversation: id };
        self.personal(record, owner, id, was_and_is);
    }

    /// Must be asked again and again by everything that can take long.
    pub fn in_time(&self) -> Step {
        let is_in_time = self.began.elapsed() < LONGEST;
        is_in_time.then_some(()).ok_or(Stop::FULL)
    }

    /// Must be asked after every other check, before a conversation is made.
    pub fn may_make(&mut self) -> Step {
        self.made += 1;
        let reader = self.reader();
        let limit = &self.tools.limits.conversations;
        limit.look(&reader, self.made).map_err(Stop::TooMany)
    }

    /// Must be asked before anything is written for the people that a command
    /// tells something. Only the first time counts, so that a batch is never
    /// refused because of its own items: it leaves a debt instead.
    pub fn may_tell(&mut self) -> Step {
        if !self.is_telling {
            let limits = self.tools.limits;
            let free = match self.rule_id() {
                Some(rule) => limits.rule_items.look(&(self.workspace, rule), 1),
                None => limits.items.look(&self.reader(), 1),
            };
            free.map_err(Stop::TooMany)?;
            self.is_telling = true;
        }
        Ok(())
    }

    /// Counts what was written for them.
    pub fn owe_items(&self, count: u32) {
        let limits = self.tools.limits;
        match self.rule_id() {
            Some(rule) => limits.rule_items.owe((self.workspace, rule), count),
            None => limits.items.owe(self.reader(), count),
        }
    }

    /// From here on `from` means `to`, for the rest of the batch and for
    /// whoever sent it.
    pub fn replace(&mut self, from: ConversationId, to: ConversationId) {
        self.replaced.retain(|it| it.from != from);
        self.replaced.push(Replaced { from, to });
    }

    pub fn replace_tag(&mut self, from: TagId, to: TagId) {
        self.replaced_tags.retain(|it| it.from != from);
        self.replaced_tags.push(ReplacedTag { from, to });
    }

    pub fn meant_tag(&self, id: TagId) -> TagId {
        let known = self.replaced_tags.iter().find(|it| it.from == id);
        known.map_or(id, |it| it.to)
    }

    pub fn replace_section(&mut self, from: SectionId, to: SectionId) {
        self.replaced_sections.retain(|it| it.from != from);
        self.replaced_sections.push(ReplacedSection { from, to });
    }

    pub fn meant_section(&self, id: SectionId) -> SectionId {
        let known = self.replaced_sections.iter().find(|it| it.from == id);
        known.map_or(id, |it| it.to)
    }

    pub fn meant(&self, id: ConversationId) -> ConversationId {
        let known = self.replaced.iter().find(|it| it.from == id);
        known.map_or(id, |it| it.to)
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
            Command::SendMessage(message) => {
                let conversation = self.meant(message.conversation);
                chat::send(self, message, conversation).await
            }
            Command::EditMessage { message, body } => chat::edit(self, *message, body).await,
            Command::DeleteMessage { message } => chat::delete(self, *message).await,
            Command::RestoreMessage { message } => chat::restore(self, *message).await,
            Command::MarkRead { conversation, seen } => {
                chat::mark_read(self, self.meant(*conversation), *seen).await
            }
            Command::MarkUnread { conversation, from } => {
                chat::mark_unread(self, self.meant(*conversation), *from).await
            }
            Command::MarkThreadRead { thread, seen } => {
                chat::mark_thread_read(self, *thread, *seen).await
            }
            Command::FollowThread {
                thread,
                is_followed,
            } => chat::follow(self, *thread, *is_followed).await,
            Command::React {
                message,
                emoji,
                is_on,
            } => chat::react(self, *message, emoji, *is_on).await,
            Command::LinkMessage {
                message,
                task,
                only_if,
            } => chat::link(self, *message, *task, *only_if).await,
            Command::PinMessage { message } => chat::pin(self, *message).await,
            Command::UnpinMessage { message } => chat::unpin(self, *message).await,
            Command::SaveMessage { message } => chat::save(self, *message).await,
            Command::UnsaveMessage { message } => chat::unsave(self, *message).await,
            Command::CreateChannel(channel) => chat::create_channel(self, channel).await,
            Command::ChangeChannel {
                conversation,
                to,
                only_if,
            } => {
                let id = self.meant(*conversation);
                chat::change_channel(self, id, to, only_if.as_ref()).await
            }
            Command::SetManager {
                conversation,
                member,
                is_manager,
            } => {
                let id = self.meant(*conversation);
                chat::set_manager(self, id, *member, *is_manager).await
            }
            Command::StartChat { id, members } => chat::start(self, *id, members).await,
            Command::AddToChannel {
                conversation,
                members,
            } => chat::add(self, self.meant(*conversation), members).await,
            Command::RemoveFromChannel {
                conversation,
                member,
            } => chat::remove(self, self.meant(*conversation), *member).await,
            Command::RenameWorkspace { name } => managing::rename(self, name).await,
            Command::ChangeProfile { to } => managing::change_profile(self, to).await,
            Command::SetAccess {
                member,
                to,
                only_if,
            } => managing::set_access(self, *member, *to, *only_if).await,
            Command::DeactivateMember { member } => managing::deactivate(self, *member).await,
            Command::RestoreMember { member } => managing::restore(self, *member).await,
            Command::RemoveFile { message, file } => chat::remove_file(self, *message, *file).await,
            Command::RestoreFile { message, file } => {
                chat::restore_file(self, *message, *file).await
            }
            Command::AddEmoji { id, name, file } => emoji::add(self, *id, name, *file).await,
            Command::DeleteEmoji { emoji } => emoji::delete(self, *emoji).await,
            Command::RestoreEmoji { emoji } => emoji::restore(self, *emoji).await,
            Command::PlanMeeting(new) => meetings::plan(self, new).await,
            Command::ChangeMeeting { meeting, plan } => {
                meetings::change(self, *meeting, plan).await
            }
            Command::CancelMeeting { meeting } => meetings::cancel(self, *meeting).await,
            Command::RestoreMeeting { meeting } => meetings::restore(self, *meeting).await,
            Command::AskApproval(new) => approvals::ask(self, new).await,
            Command::AnswerApproval {
                approval,
                is_yes,
                reason,
            } => approvals::answer(self, *approval, *is_yes, reason).await,
            Command::TakeBackAnswer { approval } => approvals::take_back(self, *approval).await,
            Command::WithdrawApproval {
                approval,
                is_withdrawn,
            } => approvals::withdraw(self, *approval, *is_withdrawn).await,
            Command::DeleteApproval { approval } => approvals::delete(self, *approval).await,
            other => rules::run(self, other).await,
        }
    }

    /// Runs one command, unless it makes what the workspace holds too large.
    pub async fn run_within(&mut self, command: &Command) -> Step {
        if !Bytes::can_grow_with(command) {
            return self.run(command).await;
        }
        let before = Bytes::read(self).await?;
        self.run(command).await?;
        Bytes::read(self).await?.fits(before, command)
    }

    async fn run_all(&mut self, commands: &[Command]) -> Result<Option<Refusal>, Refused> {
        for (place, command) in commands.iter().enumerate() {
            let done = if self.has_left {
                Err(Stop::UNAVAILABLE)
            } else {
                match self.in_time() {
                    Ok(()) => self.run_within(command).await,
                    late => late,
                }
            };
            match done {
                Ok(()) => {}
                Err(Stop::Failed(error)) => return Err(error.into()),
                Err(Stop::TooMany(wait)) => return Err(Refused::TooMany(Some(wait))),
                Err(Stop::Refused(reason)) => {
                    let command = u32::try_from(place)?;
                    return Ok(Some(Refusal { command, reason }));
                }
            }
        }
        for done in [calls::end_lost(self).await, self.settle().await] {
            if let Err(Stop::Failed(error)) = done {
                return Err(error.into());
            }
        }
        Ok(None)
    }

    /// What the database checks at the commit would be too late for an answer.
    /// The commands ask for all of it themselves, so an error here is a bug.
    pub async fn settle(&mut self) -> Step {
        rules::settle(self).await?;
        let check = "SET CONSTRAINTS ALL IMMEDIATE";
        sqlx::query(check).execute(&mut *self.conn).await?;
        Ok(())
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

/// One change that is no batch, with the lock on its workspace held. Nothing of
/// it stays unless it is committed.
pub struct Alone {
    tx: Transaction<'static, Postgres>,
    workspace: WorkspaceId,
    seq: i64,
    pub now: OffsetDateTime,
}

impl Alone {
    /// `None` without such a workspace. Must be called with a turn.
    pub async fn begin(pool: &PgPool, workspace: WorkspaceId) -> Result<Option<Self>> {
        let mut tx = pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await?;
        let Some(seq) = lock(&mut tx, workspace).await? else {
            return Ok(None);
        };
        let now = moment(&mut tx).await?;
        Ok(Some(Self {
            tx,
            workspace,
            seq,
            now,
        }))
    }

    pub fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    /// In the name of a member.
    pub fn change<'a>(
        &'a mut self,
        member: MemberId,
        access: Access,
        tools: Tools<'a>,
    ) -> Change<'a> {
        let workspace = self.workspace;
        let reader = Reader { workspace, member };
        Change::begin(&mut self.tx, reader, access, self.now, self.seq, tools)
    }

    /// With what `Change::finish` returned.
    pub async fn commit(mut self, events: Events) -> Result<()> {
        let stored = events.store(&mut self.tx, self.workspace, self.seq, self.now);
        stored.await?;
        self.tx.commit().await?;
        Ok(())
    }
}

/// Counts how long someone had the lock, however that ends. Otherwise one
/// person could have it all the time with a few commands that take long.
struct Held<'a> {
    app: &'a App,
    reader: Reader,
    commands: usize,
    since: Instant,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let worth = self.since.elapsed().as_millis() / EACH.as_millis();
        let worth = u32::try_from(worth).unwrap_or(u32::MAX);
        let counted = u32::try_from(self.commands).unwrap_or(u32::MAX);
        let more = worth.saturating_sub(counted);
        if more > 0 {
            self.app.limits.commands.owe(self.reader, more);
        }
    }
}

/// Runs a batch as a whole or not at all, once. `None` if the member is not in
/// the workspace any more.
pub async fn accept(app: &App, reader: Reader, batch: &Batch) -> Result<Option<Answer>, Refused> {
    let Reader { workspace, member } = reader;
    let mut tx = app
        .pool
        .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await?;
    let Some(seq) = lock(&mut tx, workspace).await? else {
        return Ok(None);
    };
    let _held = Held {
        app,
        reader,
        commands: batch.commands.len(),
        since: Instant::now(),
    };
    let now = moment(&mut tx).await?;
    let Some(access) = access_of(&mut tx, reader).await? else {
        return Ok(None);
    };

    let epoch: Vec<u8> = sqlx::query_scalar("SELECT epoch FROM server_state")
        .fetch_one(&mut *tx)
        .await?;
    let answer = |Stored {
                      seq,
                      outcome,
                      replaced,
                      replaced_tags,
                      replaced_sections,
                  }| {
        Ok(Some(Answer {
            id: batch.id,
            epoch: Epoch::try_from(epoch.as_slice())?,
            seq: Seq(u64::try_from(seq)?),
            outcome,
            replaced,
            replaced_tags,
            replaced_sections,
        }))
    };
    if let Some(stored) = answered(&mut tx, reader, batch.id).await? {
        return answer(stored);
    }

    let mut trial = tx.begin().await?;
    let mut change = Change::begin(&mut trial, reader, access, now, seq, app.into());
    let mut is_timed = false;
    let done = if let Some(refusal) = change.run_all(&batch.commands).await? {
        trial.rollback().await?;
        Stored {
            seq,
            outcome: Outcome::Refused(refusal),
            replaced: Vec::new(),
            replaced_tags: Vec::new(),
            replaced_sections: Vec::new(),
        }
    } else {
        let replaced = mem::take(&mut change.replaced);
        let replaced_tags = mem::take(&mut change.replaced_tags);
        let replaced_sections = mem::take(&mut change.replaced_sections);
        is_timed = change.is_timed;
        let made = change.made;
        let events = change.finish().await?;
        trial.commit().await?;
        let seq = events.store(&mut tx, workspace, seq, now).await?;
        // Nobody else can have taken any since they were counted, because of the
        // lock. If the commit fails they are lost, which is only a wait.
        if made > 0 {
            let taken = app.limits.conversations.take(reader, made);
            taken.map_err(|wait| Refused::TooMany(Some(wait)))?;
        }
        Stored {
            seq,
            outcome: Outcome::Accepted,
            replaced,
            replaced_tags,
            replaced_sections,
        }
    };

    let (command, reason) = match done.outcome {
        Outcome::Accepted => (None, None),
        Outcome::Refused(it) => (Some(i32::try_from(it.command)?), Some(name(it.reason)?)),
    };
    let store = "
        INSERT INTO commands
            (workspace_id, member_id, id, seq, refused_command, refused_reason, answered_at,
                replaced, replaced_tags, replaced_sections)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
    ";
    let query = sqlx::query(store).bind(i64::from(workspace));
    let query = query.bind(i64::from(member)).bind(&batch.id.as_bytes()[..]);
    let query = query.bind(done.seq).bind(command).bind(reason).bind(now);
    let query = query.bind(some(&done.replaced));
    let query = query.bind(some(&done.replaced_tags));
    let query = query.bind(some(&done.replaced_sections));
    query.execute(&mut *tx).await?;
    tx.commit().await?;
    if is_timed {
        app.alarm.notify_one();
    }
    answer(done)
}

/// What is answered to a batch, now and whenever it comes again.
struct Stored {
    seq: i64,
    outcome: Outcome,
    replaced: Vec<Replaced>,
    replaced_tags: Vec<ReplacedTag>,
    replaced_sections: Vec<ReplacedSection>,
}

fn some<T>(list: &Vec<T>) -> Option<Json<&Vec<T>>> {
    (!list.is_empty()).then_some(Json(list))
}

type StoredAnswer = (
    i64,
    Option<i32>,
    Option<String>,
    Option<Json<Vec<Replaced>>>,
    Option<Json<Vec<ReplacedTag>>>,
    Option<Json<Vec<ReplacedSection>>>,
);

async fn answered(
    conn: &mut PgConnection,
    reader: Reader,
    id: CommandId,
) -> Result<Option<Stored>> {
    let stored = "
        SELECT seq, refused_command, refused_reason, replaced, replaced_tags, replaced_sections
        FROM commands
        WHERE workspace_id = $1 AND member_id = $2 AND id = $3
    ";
    let query = sqlx::query_as::<_, StoredAnswer>(stored);
    let query = query.bind(i64::from(reader.workspace));
    let query = query
        .bind(i64::from(reader.member))
        .bind(&id.as_bytes()[..]);
    let found = query.fetch_optional(conn).await?;
    let Some((seq, command, reason, replaced, tags, sections)) = found else {
        return Ok(None);
    };
    let outcome = match (command, reason) {
        (Some(command), Some(reason)) => Outcome::Refused(Refusal {
            command: command.try_into()?,
            reason: word(&reason)?,
        }),
        _ => Outcome::Accepted,
    };
    Ok(Some(Stored {
        seq,
        outcome,
        replaced: replaced.map_or_else(Vec::new, |Json(it)| it),
        replaced_tags: tags.map_or_else(Vec::new, |Json(it)| it),
        replaced_sections: sections.map_or_else(Vec::new, |Json(it)| it),
    }))
}

fn name(reason: RefusalReason) -> Result<&'static str> {
    match reason {
        RefusalReason::Unavailable => Ok("unavailable"),
        RefusalReason::Invalid => Ok("invalid"),
        RefusalReason::Unsupported => Ok("unsupported"),
        RefusalReason::Taken => Ok("taken"),
        RefusalReason::Full => Ok("full"),
        RefusalReason::Unknown => Err(Error::Bug("a refusal without a reason")),
    }
}
