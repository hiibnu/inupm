//! Requests for approval. The only place that writes them. Sections 85 to 87 of
//! `docs/ARCHITECTURE.md`. Only whoever asked and the approvers hear of one.

mod files;
mod forget;
mod leave;
mod records;

use std::collections::BTreeSet;

use inupm_protocol::{
    ApprovalId, ApprovalKind, Command, Leave, MemberId, NewApproval, RecordKey, Scope, limits,
};

use crate::{
    Result, chat,
    files::is_list,
    inbox,
    projects::is_room,
    rules,
    tasks::name_to_share,
    workspaces::{Change, Step, Stop, title},
};

pub use forget::{Gone, forget_of};
pub use leave::{away, holidays, tell_away_again, tell_quotas_again};
pub use records::load;

/// The columns that say what one is about.
struct Kind {
    name: &'static str,
    leave: Option<Leave>,
    amount: Option<i64>,
}

impl Kind {
    fn checked(what: ApprovalKind) -> Step<Self> {
        let kind = |name| Self {
            name,
            leave: None,
            amount: None,
        };
        Ok(match what {
            ApprovalKind::Leave { from, to, leave } => {
                let leave = Leave { from, to, leave };
                leave::is_possible(leave)?;
                Self {
                    leave: Some(leave),
                    ..kind("leave")
                }
            }
            ApprovalKind::Purchase { amount } if amount > 0 => Self {
                amount: Some(amount),
                ..kind("purchase")
            },
            ApprovalKind::Purchase { .. } => return Err(Stop::INVALID),
            ApprovalKind::Document => kind("document"),
            ApprovalKind::Other => kind("other"),
            ApprovalKind::Unknown => return Err(Stop::UNSUPPORTED),
        })
    }
}

/// Every command about an approval, and the rules of leave.
pub async fn run(change: &mut Change<'_>, command: &Command) -> Step {
    match command {
        Command::AskApproval(new) => ask(change, new).await,
        Command::AnswerApproval {
            approval,
            is_yes,
            reason,
        } => answer(change, *approval, *is_yes, reason).await,
        Command::TakeBackAnswer { approval } => take_back(change, *approval).await,
        Command::WithdrawApproval {
            approval,
            is_withdrawn,
        } => withdraw(change, *approval, *is_withdrawn).await,
        Command::DeleteApproval { approval } => delete(change, *approval).await,
        Command::SetHoliday { day, name } => {
            leave::set_holiday(change, *day, name.as_deref()).await
        }
        Command::SetLeaveQuota { member, days } => leave::set_quota(change, *member, *days).await,
        other => rules::run(change, other).await,
    }
}

async fn ask(change: &mut Change<'_>, new: &NewApproval) -> Step {
    let kind = Kind::checked(new.what)?;
    let title = title(&new.title, limits::APPROVAL_TITLE)?;
    let note = limits::clean_text(&new.note);
    let approvers = &new.approvers;
    let different: BTreeSet<_> = approvers.iter().collect();
    if !limits::fits(note, limits::APPROVAL_NOTE)
        || !(1..=limits::APPROVERS).contains(&approvers.len())
        || different.len() < approvers.len()
        || !is_list(&new.files)
        || different.contains(&change.me) && change.acting.is_none()
    {
        return Err(Stop::INVALID);
    }

    if !is_free(change, new.id).await? || !chat::are_active(change, approvers).await? {
        return Err(Stop::UNAVAILABLE);
    }
    if let Some(task) = new.task
        && name_to_share(change, task).await?.is_none()
    {
        return Err(Stop::UNAVAILABLE);
    }
    if let Some(card) = new.card {
        chat::send_card(change, card).await?;
    }
    has_room(change).await?;
    if let Some(new_leave) = kind.leave {
        leave::check(change, change.me, new.id, new_leave).await?;
    }
    let word = kind.leave.and_then(|it| it.leave);
    let word = word.map(leave::type_word).transpose()?;

    let insert = "
        INSERT INTO approvals (workspace_id, id, asked_by, asked_at, kind, from_day, to_day, amount,
            title, note, is_in_order, task_id, card_id, rule_id, leave_type)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
    ";
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(new.id)).bind(i64::from(change.me));
    let query = query.bind(change.now).bind(kind.name);
    let query = query.bind(kind.leave.map(|it| it.from.get()));
    let query = query.bind(kind.leave.map(|it| it.to.get()));
    let query = query.bind(kind.amount).bind(title).bind(note);
    let query = query.bind(new.is_in_order).bind(new.task.map(i64::from));
    let query = query.bind(new.card.map(|it| i64::from(it.id)));
    let query = query.bind(change.rule_id()).bind(word);
    query.execute(&mut *change.conn).await?;
    files::attach(change, new.id, &new.files).await?;
    let insert = "
        INSERT INTO approval_people (workspace_id, approval_id, member_id, place)
        SELECT $1, $2, asked.id, asked.nth
        FROM unnest($3::bigint[]) WITH ORDINALITY AS asked (id, nth)
    ";
    let people: Vec<_> = approvers.iter().copied().map(i64::from).collect();
    let query = sqlx::query(insert).bind(change.workspace_id());
    let query = query.bind(i64::from(new.id)).bind(people);
    query.execute(&mut *change.conn).await?;

    let turns = if new.is_in_order { 1 } else { approvers.len() };
    note_all(change, new.id, change.me, approvers, [false, true]);
    inbox::asked(change, new.id, change.me, &approvers[..turns]).await
}

pub async fn answer(change: &mut Change<'_>, id: ApprovalId, is_yes: bool, reason: &str) -> Step {
    let reason = limits::clean_text(reason);
    if !limits::fits(reason, limits::APPROVAL_REASON) || !is_yes && reason.is_empty() {
        return Err(Stop::INVALID);
    }
    let asked = Asked::find(change, id).await?;
    let place = asked.place_of(change.me)?;
    if !asked.is_waiting || !asked.is_turn(place) {
        return Err(Stop::UNAVAILABLE);
    }
    let update = "
        UPDATE approval_people SET is_yes = $4, reason = $5, answered_at = $6
        WHERE workspace_id = $1 AND approval_id = $2 AND member_id = $3
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(change.me));
    let query = query.bind(is_yes).bind(reason).bind(change.now);
    query.execute(&mut *change.conn).await?;
    settle(change, id, false).await?;
    asked.note(change, id, [true, true]);
    let mut people = asked.people.iter();
    if is_yes && people.all(|it| it.id == change.me || it.has_answered()) {
        asked.note_away(change);
    }
    // Also for who does not work here now: nothing makes the item up later.
    inbox::answered(change, id, asked.by).await?;
    let next = asked.people.get(place + 1);
    if let Some(next) = next.filter(|_| is_yes && asked.is_in_order) {
        inbox::asked(change, id, asked.by, &[next.id]).await?;
    }
    Ok(())
}

pub async fn take_back(change: &mut Change<'_>, id: ApprovalId) -> Step {
    let asked = Asked::find(change, id).await?;
    let place = asked.place_of(change.me)?;
    if !asked.people[place].has_answered() {
        return Ok(());
    }
    let mut after = asked.people[place + 1..].iter();
    if asked.is_withdrawn || asked.is_in_order && after.any(Approver::has_answered) {
        return Err(Stop::UNAVAILABLE);
    }
    let was_approved = asked.is_approved();
    if asked.people[place].is_yes == Some(false) {
        // Whoever asked may have asked again for these days since the no. That
        // is not for this person to know.
        match asked.check_leave(change, id).await {
            Err(Stop::Refused(_)) => return Err(Stop::UNAVAILABLE),
            checked => checked?,
        }
    }
    let update = "
        UPDATE approval_people SET is_yes = NULL, reason = NULL, answered_at = NULL
        WHERE workspace_id = $1 AND approval_id = $2 AND member_id = $3
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(i64::from(change.me));
    query.execute(&mut *change.conn).await?;
    settle(change, id, false).await?;
    asked.note(change, id, [true, true]);
    if was_approved {
        asked.note_away(change);
    }
    Ok(inbox::answer_taken_back(change, id).await?)
}

pub async fn withdraw(change: &mut Change<'_>, id: ApprovalId, is_withdrawn: bool) -> Step {
    let asked = Asked::find_mine(change, id).await?;
    if asked.is_withdrawn == is_withdrawn {
        return Ok(());
    }
    if is_withdrawn && !asked.is_waiting {
        return Err(Stop::UNAVAILABLE);
    }
    if !is_withdrawn {
        asked.check_leave(change, id).await?;
    }
    settle(change, id, is_withdrawn).await?;
    asked.note(change, id, [true, true]);
    Ok(())
}

pub async fn delete(change: &mut Change<'_>, id: ApprovalId) -> Step {
    let asked = Asked::find_mine(change, id).await?;
    if asked.people.iter().any(Approver::has_answered) {
        return Err(Stop::UNAVAILABLE);
    }
    inbox::forget_approval(change, id).await?;
    let delete = "DELETE FROM approvals WHERE workspace_id = $1 AND id = $2";
    let query = sqlx::query(delete).bind(change.workspace_id());
    query.bind(i64::from(id)).execute(&mut *change.conn).await?;
    asked.note(change, id, [true, false]);
    Ok(())
}

struct Approver {
    id: MemberId,
    is_yes: Option<bool>,
}

impl Approver {
    fn has_answered(&self) -> bool {
        self.is_yes.is_some()
    }
}

/// Who asked, whether in order, withdrawn, or waiting, and the days and the type
/// of a leave.
type AskedRow = (
    i64,
    bool,
    bool,
    bool,
    Option<i32>,
    Option<i32>,
    Option<String>,
);

/// One as commands look at it.
struct Asked {
    by: MemberId,
    is_in_order: bool,
    is_withdrawn: bool,
    is_waiting: bool,
    leave: Option<Leave>,
    people: Vec<Approver>,
}

impl Asked {
    /// One that whoever changes something may read.
    async fn find(change: &mut Change<'_>, id: ApprovalId) -> Step<Self> {
        let find = "
            SELECT asked_by, is_in_order, is_withdrawn, is_waiting, from_day, to_day, leave_type
            FROM approvals
            WHERE workspace_id = $1 AND id = $2
        ";
        let query = sqlx::query_as::<_, AskedRow>(find).bind(change.workspace_id());
        let query = query.bind(i64::from(id));
        let found = query.fetch_optional(&mut *change.conn).await?;
        let (by, is_in_order, is_withdrawn, is_waiting, from, to, word) =
            found.ok_or(Stop::UNAVAILABLE)?;
        let people = "
            SELECT member_id, is_yes FROM approval_people
            WHERE workspace_id = $1 AND approval_id = $2 ORDER BY place
        ";
        let query = sqlx::query_as::<_, (i64, Option<bool>)>(people).bind(change.workspace_id());
        let people = query.bind(i64::from(id)).fetch_all(&mut *change.conn);
        let people = people.await?.into_iter();
        let people = people.map(|(member, is_yes)| {
            Ok(Approver {
                id: member.try_into()?,
                is_yes,
            })
        });
        let asked = Self {
            by: by.try_into()?,
            is_in_order,
            is_withdrawn,
            is_waiting,
            leave: leave::read(from, to, word.as_deref())?,
            people: people.collect::<Result<_>>()?,
        };
        let is_known = asked.by == change.me || asked.place_of(change.me).is_ok();
        is_known.then_some(asked).ok_or(Stop::UNAVAILABLE)
    }

    async fn find_mine(change: &mut Change<'_>, id: ApprovalId) -> Step<Self> {
        let asked = Self::find(change, id).await?;
        let is_mine = asked.by == change.me;
        is_mine.then_some(asked).ok_or(Stop::UNAVAILABLE)
    }

    fn place_of(&self, member: MemberId) -> Step<usize> {
        let place = self.people.iter().position(|it| it.id == member);
        place.ok_or(Stop::UNAVAILABLE)
    }

    /// If it waits. Then nobody said no.
    fn is_turn(&self, place: usize) -> bool {
        !self.people[place].has_answered()
            && (!self.is_in_order || self.people[..place].iter().all(Approver::has_answered))
    }

    fn is_approved(&self) -> bool {
        !self.is_withdrawn && self.people.iter().all(|it| it.is_yes == Some(true))
    }

    /// Whether it can wait again: only if its days are still free.
    async fn check_leave(&self, change: &mut Change<'_>, id: ApprovalId) -> Step {
        match self.leave {
            Some(leave) => leave::check(change, self.by, id, leave).await,
            None => Ok(()),
        }
    }

    /// Everyone hears on which days somebody is away, or is not any more.
    fn note_away(&self, change: &mut Change<'_>) {
        if self.leave.is_some_and(|it| it.leave.is_some()) {
            change.changed(RecordKey::Member { id: self.by }, Scope::Workspace);
        }
    }

    fn note(&self, change: &mut Change<'_>, id: ApprovalId, was_and_is: [bool; 2]) {
        let approvers: Vec<_> = self.people.iter().map(|it| it.id).collect();
        note_all(change, id, self.by, &approvers, was_and_is);
    }
}

/// One personal event for whoever asked and for each approver.
fn note_all(
    change: &mut Change<'_>,
    id: ApprovalId,
    by: MemberId,
    approvers: &[MemberId],
    was_and_is: [bool; 2],
) {
    for member in approvers.iter().copied().chain([by]) {
        change.own_of(member, RecordKey::Approval { id }, was_and_is);
    }
}

/// Writes where it stands, which follows from the answers. Must follow every
/// change of one.
async fn settle(change: &mut Change<'_>, id: ApprovalId, is_withdrawn: bool) -> Result<()> {
    let update = "
        UPDATE approvals SET is_withdrawn = $3, is_waiting = NOT $3 AND (
            SELECT bool_or(is_yes IS NULL) AND bool_and(is_yes IS NOT false) FROM approval_people
            WHERE workspace_id = $1 AND approval_id = $2
        )
        WHERE workspace_id = $1 AND id = $2
    ";
    let query = sqlx::query(update).bind(change.workspace_id());
    let query = query.bind(i64::from(id)).bind(is_withdrawn);
    query.execute(&mut *change.conn).await?;
    Ok(())
}

async fn is_free(change: &mut Change<'_>, id: ApprovalId) -> Result<bool> {
    let free = "SELECT NOT EXISTS (SELECT 1 FROM approvals WHERE workspace_id = $1 AND id = $2)";
    let query = sqlx::query_scalar(free).bind(change.workspace_id());
    let query = query.bind(i64::from(id));
    Ok(query.fetch_one(&mut *change.conn).await?)
}

/// Those that are loaded for whoever asks. What a rule asked takes no room from
/// its person: of each rule those count that wait.
async fn has_room(change: &mut Change<'_>) -> Step {
    let query = if let Some(rule) = change.rule_id() {
        let count = "
            SELECT count(*) FROM approvals WHERE workspace_id = $1 AND rule_id = $2 AND is_waiting
        ";
        let query = sqlx::query_scalar(count).bind(change.workspace_id());
        query.bind(rule)
    } else {
        let count = "
            SELECT count(*) FROM approvals
            WHERE workspace_id = $1 AND asked_by = $2 AND rule_id IS NULL
                AND (is_waiting OR asked_at >= now() - $3 * interval '1 day'
                    OR to_day >= (now() AT TIME ZONE 'UTC')::date - date '1970-01-01' - 366)
        ";
        let query = sqlx::query_scalar(count).bind(change.workspace_id());
        let query = query.bind(i64::from(change.me));
        query.bind(limits::APPROVAL_DAYS)
    };
    is_room(query.fetch_one(&mut *change.conn).await?, limits::APPROVALS)
}
