//! Asking people to agree to something, and what they answered.

use crate::codec::stored;
use std::{collections::BTreeMap, sync::Arc};

use inupm_protocol::{self as wire, InboxSubject as Subject, LeaveProblem, LeaveType, limits};

use crate::{
    Amount, ApprovalId, Attachment, ConversationId, Cue, InboxReason, InboxSource, MOST_FILES,
    MemberId, MessageId, MessagePath, Moment, NameProblem, NewFile, Permission, SetupChange,
    TaskId, Workspace,
    setup::{Entry, check_name},
    sync::convert::{self, Sources, actor, approval_kind},
};

/// In characters. It has to fit on two lines of a card.
pub(crate) const LONGEST_TITLE: usize = 120;

/// What the request is about, with what the approvers need to know about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalKind {
    /// The first and the last day, as in [`Moment::day`]. Without a type if it
    /// was asked for before there were any.
    Leave {
        from: u32,
        to: u32,
        leave: Option<LeaveType>,
    },
    /// In rupiah.
    Purchase {
        amount: Amount,
    },
    Document,
    Other,
}

/// What an approver said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub is_yes: bool,
    /// May be empty for a yes.
    pub reason: Arc<str>,
    pub at: Moment,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approver {
    pub member: MemberId,
    pub answer: Option<Answer>,
}

/// Where a request stands. One no is enough to decline it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalState {
    Waiting,
    Approved,
    Declined,
    /// Whoever asked no longer needs an answer.
    Withdrawn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub id: ApprovalId,
    pub kind: ApprovalKind,
    pub title: Arc<str>,
    pub note: Arc<str>,
    /// What goes with it. Only whoever asked and the approvers can read them.
    pub files: Vec<Attachment>,
    pub by: MemberId,
    /// The person, if a rule on a server asked as them.
    pub(crate) ran_as: Option<MemberId>,
    pub at: Moment,
    pub approvers: Vec<Approver>,
    /// Whether they answer one after the other.
    pub is_in_order: bool,
    /// What it was asked for, also while that is deleted.
    pub task: Option<TaskId>,
    /// The message that shows it.
    pub(crate) card: Option<MessagePath>,
    is_withdrawn: bool,
    is_gone: bool,
}

/// The part of a request that its message keeps, so the message says something
/// without it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedFor {
    pub id: ApprovalId,
    pub title: Arc<str>,
}

impl AskedFor {
    /// For a request that the current member cannot read. Only whoever asked and
    /// the approvers can.
    pub(crate) fn unseen() -> Self {
        Self {
            id: ApprovalId(0),
            title: "".into(),
        }
    }

    pub fn is_unseen(&self) -> bool {
        self.id == ApprovalId(0)
    }
}

/// A request that nobody has seen yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalDraft {
    pub kind: ApprovalKind,
    pub title: String,
    pub note: String,
    /// At most [`MOST_FILES`], the others are left out.
    pub files: Vec<NewFile>,
    pub approvers: Vec<MemberId>,
    pub is_in_order: bool,
    pub task: Option<TaskId>,
    /// The conversation, and the thread in it, that should show the request.
    pub chat: Option<(ConversationId, Option<MessageId>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalProblem {
    NoTitle,
    LongTitle,
    NoApprover,
    Leave(LeaveProblem),
    /// Nothing is bought for nothing.
    NoAmount,
    /// More than a server takes.
    LongNote,
    ManyApprovers,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ApprovalTrait {
    Answer(MemberId, Option<Answer>),
    IsWithdrawn(bool),
    IsGone(bool),
}

const IS_GONE: u64 = 0;
const IS_WITHDRAWN: u64 = 1;

/// The aspect of what one approver said.
const fn answer_of(member: MemberId) -> u64 {
    2 + member.0
}

impl Entry for Approval {
    type Id = ApprovalId;
    type Trait = ApprovalTrait;

    fn id(&self) -> ApprovalId {
        self.id
    }

    fn aspect(of: &ApprovalTrait) -> u64 {
        match of {
            ApprovalTrait::IsGone(_) => IS_GONE,
            ApprovalTrait::IsWithdrawn(_) => IS_WITHDRAWN,
            ApprovalTrait::Answer(member, _) => answer_of(*member),
        }
    }

    fn swap(&mut self, to: ApprovalTrait) -> Option<ApprovalTrait> {
        Some(match to {
            ApprovalTrait::IsGone(to) => {
                ApprovalTrait::IsGone(std::mem::replace(&mut self.is_gone, to))
            }
            ApprovalTrait::IsWithdrawn(to) => {
                ApprovalTrait::IsWithdrawn(std::mem::replace(&mut self.is_withdrawn, to))
            }
            ApprovalTrait::Answer(member, to) => {
                let mut approvers = self.approvers.iter_mut();
                let approver = approvers.find(|it| it.member == member)?;
                ApprovalTrait::Answer(member, std::mem::replace(&mut approver.answer, to))
            }
        })
    }
}

impl Approval {
    /// As a server tells it, without the place of its card.
    fn told(it: &wire::Approval, offset: i64, sources: &Sources) -> Self {
        let approvers = it.approvers.iter().map(|it| Approver {
            member: it.member.into(),
            answer: it.answer.as_ref().map(|answer| Answer {
                is_yes: answer.is_yes,
                reason: answer.reason.as_str().into(),
                at: Moment::of(answer.at, offset),
            }),
        });
        Self {
            id: it.id.into(),
            kind: approval_kind(it.what),
            title: it.title.as_str().into(),
            note: it.note.as_str().into(),
            files: convert::files(&it.files, sources),
            by: actor(it.by, it.rule.as_ref()),
            ran_as: it.rule.is_some().then(|| it.by.into()),
            at: Moment::of(it.at, offset),
            approvers: approvers.collect(),
            is_in_order: it.is_in_order,
            task: it.task.map(Into::into),
            card: None,
            is_withdrawn: it.is_withdrawn,
            is_gone: false,
        }
    }

    /// Whether someone asked, themselves or by a rule that runs as them. Only
    /// they can take it back.
    pub fn is_from(&self, member: MemberId) -> bool {
        self.by == member || self.ran_as == Some(member)
    }

    pub fn state(&self) -> ApprovalState {
        let mut answers = self.approvers.iter().map(|it| it.answer.as_ref());
        if self.is_withdrawn {
            ApprovalState::Withdrawn
        } else if answers.clone().flatten().any(|answer| !answer.is_yes) {
            ApprovalState::Declined
        } else if answers.all(|answer| answer.is_some()) {
            ApprovalState::Approved
        } else {
            ApprovalState::Waiting
        }
    }

    /// The people who can answer now.
    pub fn waits_for(&self) -> impl Iterator<Item = MemberId> {
        let is_open = self.state() == ApprovalState::Waiting;
        let open = self.approvers.iter().filter(|it| it.answer.is_none());
        let at_once = if self.is_in_order { 1 } else { usize::MAX };
        open.take(at_once)
            .filter(move |_| is_open)
            .map(|it| it.member)
    }

    pub fn is_turn_of(&self, member: MemberId) -> bool {
        self.waits_for().any(|other| other == member)
    }

    pub(crate) fn is_withdrawn(&self) -> bool {
        self.is_withdrawn
    }

    pub(crate) fn is_gone(&self) -> bool {
        self.is_gone
    }

    pub(crate) fn answer_by(&self, member: MemberId) -> Option<&Answer> {
        let mut approvers = self.approvers.iter();
        approvers.find(|it| it.member == member)?.answer.as_ref()
    }

    /// Whether a server lets this person take their answer back.
    fn can_take_back(&self, member: MemberId) -> bool {
        let is_after = |it: &&Approver| it.member != member;
        let mut after = self.approvers.iter().skip_while(is_after).skip(1);
        !(self.is_withdrawn || self.is_in_order && after.any(|it| it.answer.is_some()))
    }

    /// When something last happened to it.
    pub fn last_change(&self) -> Moment {
        let answers = self.approvers.iter().filter_map(|it| it.answer.as_ref());
        answers.map(|answer| answer.at).fold(self.at, Moment::max)
    }
}

impl Workspace {
    pub(crate) fn living_approvals(&self) -> impl Iterator<Item = &Approval> {
        let approvals = self.setup.approvals.items.iter();
        approvals.filter(|approval| !approval.is_gone)
    }

    pub fn approval(&self, id: ApprovalId) -> Option<&Approval> {
        let approval = self.setup.approvals.get(id)?;
        (!approval.is_gone).then_some(approval)
    }

    /// What waits for the current member, the oldest first.
    pub fn approvals_for_me(&self) -> Vec<&Approval> {
        let mut waiting: Vec<_> = self
            .living_approvals()
            .filter(|approval| approval.is_turn_of(self.me))
            .collect();
        waiting.sort_by_key(|approval| approval.at);
        waiting
    }

    /// What the current member answered already, the newest first.
    pub fn approvals_answered(&self) -> Vec<&Approval> {
        let mine = |approval: &Approval| approval.answer_by(self.me).map(|answer| answer.at);
        let answered = self.living_approvals();
        let mut answered: Vec<_> = answered.filter(|it| mine(it).is_some()).collect();
        answered.sort_by_key(|approval| std::cmp::Reverse(mine(approval)));
        answered
    }

    /// What the current member asked for, the open ones first and then the
    /// newest.
    pub fn my_approvals(&self) -> Vec<&Approval> {
        let mut mine: Vec<_> = self
            .living_approvals()
            .filter(|approval| approval.is_from(self.me))
            .collect();
        mine.sort_by_key(|approval| {
            let is_settled = approval.state() != ApprovalState::Waiting;
            (is_settled, std::cmp::Reverse(approval.last_change()))
        });
        mine
    }

    /// What was asked for a task, the newest first.
    pub fn approvals_on(&self, task: TaskId) -> Vec<&Approval> {
        let on_task = self.living_approvals().filter(|it| it.task == Some(task));
        let mut on_task: Vec<_> = on_task.collect();
        on_task.reverse();
        on_task
    }

    /// Asks people to agree. The current member cannot ask themselves.
    pub fn ask_approval(
        &mut self,
        draft: ApprovalDraft,
    ) -> Result<(ApprovalId, Option<SetupChange>), ApprovalProblem> {
        let (me, now) = (self.me, self.now());
        let id = self.ask_approval_by((me, now), draft)?;
        let made = ApprovalTrait::IsGone(false);
        let change = self.setup.approvals.change(id, made);
        self.hope_for(Cue::Asked(id));
        Ok((id, change.map(SetupChange::Approval)))
    }

    /// Asks someone in the name of a rule.
    pub(crate) fn ask_approval_as(
        &mut self,
        by: MemberId,
        draft: ApprovalDraft,
    ) -> Option<ApprovalId> {
        let now = self.now();
        let id = self.ask_approval_by((by, now), draft).ok()?;
        let made = ApprovalTrait::IsGone(false);
        self.setup.approvals.change(id, made)?;
        if self.approval(id)?.is_turn_of(self.me) {
            self.note_news(InboxReason::Approval, InboxSource::Approval(id), by, now);
        }
        Some(id)
    }

    /// Writes a request down that is not there yet.
    fn ask_approval_by(
        &mut self,
        (by, at): (MemberId, Moment),
        draft: ApprovalDraft,
    ) -> Result<ApprovalId, ApprovalProblem> {
        // No database can hold the character zero.
        let title = check_name(&draft.title.replace('\0', ""), LONGEST_TITLE);
        let title: Arc<str> = title
            .map_err(|problem| match problem {
                NameProblem::TooLong => ApprovalProblem::LongTitle,
                _ => ApprovalProblem::NoTitle,
            })?
            .into();
        match draft.kind {
            kind @ ApprovalKind::Leave { .. } => {
                self.check_leave(by, kind).map_err(ApprovalProblem::Leave)?;
            }
            ApprovalKind::Purchase { amount } if amount <= Amount::whole(0) => {
                return Err(ApprovalProblem::NoAmount);
            }
            _ => {}
        }
        // A server refuses all of it when someone left. Without them, fewer
        // people would decide than the ones who were named.
        let is_there = |id| self.is_on_server() || self.is_active(id);
        let mut approvers: Vec<Approver> = Vec::new();
        for member in draft.approvers {
            let is_new = approvers.iter().all(|it| it.member != member);
            if member != by && is_new && is_there(member) {
                approvers.push(Approver {
                    member,
                    answer: None,
                });
            }
        }
        if approvers.is_empty() {
            return Err(ApprovalProblem::NoApprover);
        }
        if approvers.len() > limits::APPROVERS {
            return Err(ApprovalProblem::ManyApprovers);
        }
        let note = draft.note.replace('\0', "");
        let note = limits::clean_text(&note);
        if !limits::fits(note, limits::APPROVAL_NOTE) {
            return Err(ApprovalProblem::LongNote);
        }
        let mut files = draft.files;
        files.truncate(MOST_FILES);
        let files = self.name_files(files);
        let id = self.mint_id();
        let id = ApprovalId(id.unwrap_or_else(|| self.setup.approvals.next_id()));
        let card = draft.chat.and_then(|(chat, parent)| {
            let asked = AskedFor {
                id,
                title: title.clone(),
            };
            self.post_card(chat, parent, (by, at), asked)
        });
        self.setup.approvals.items.push(Approval {
            id,
            kind: draft.kind,
            title,
            note: note.into(),
            files,
            by,
            ran_as: None,
            at,
            is_in_order: draft.is_in_order && approvers.len() > 1,
            approvers,
            task: draft.task,
            card,
            is_withdrawn: false,
            is_gone: true,
        });
        Ok(id)
    }

    fn post_card(
        &mut self,
        chat: ConversationId,
        parent: Option<MessageId>,
        (by, at): (MemberId, Moment),
        asked: AskedFor,
    ) -> Option<MessagePath> {
        if parent.is_none() && !self.can_post(chat) {
            return None;
        }
        let mut message = self.compose(chat, "", false)?;
        (message.author, message.at) = (by, at);
        message.asked = Some(Arc::new(asked));
        let id = message.id;
        let conversation = self.conversation_mut(chat)?;
        let messages = match parent {
            None => &mut conversation.messages,
            Some(parent) => {
                let mut messages = conversation.messages.iter_mut();
                &mut messages.find(|it| it.id == parent)?.replies
            }
        };
        messages.push(message);
        let path = MessagePath { chat, parent, id };
        self.queue(path);
        Some(path)
    }

    /// Answers for the current member. Whoever says no owes a reason of at most
    /// [`limits::APPROVAL_REASON`] characters, and nobody answers before their
    /// turn.
    pub fn answer_approval(
        &mut self,
        id: ApprovalId,
        is_yes: bool,
        reason: &str,
    ) -> Option<SetupChange> {
        let change = self.answer_approval_by(id, self.me, is_yes, reason)?;
        self.read_approval(id);
        Some(change)
    }

    /// The same for anyone. Whoever asked hears of the answer, and the current
    /// member hears when it is their turn.
    pub fn answer_approval_by(
        &mut self,
        id: ApprovalId,
        by: MemberId,
        is_yes: bool,
        reason: &str,
    ) -> Option<SetupChange> {
        let reason = reason.replace('\0', "");
        let (reason, at) = (limits::clean_text(&reason), self.now());
        let approval = self.approval(id)?;
        let (asker, was_my_turn) = (approval.by, approval.is_turn_of(self.me));
        let is_missing = reason.is_empty() && !is_yes;
        if !approval.is_turn_of(by) || is_missing || !limits::fits(reason, limits::APPROVAL_REASON)
        {
            return None;
        }
        let answer = Answer {
            is_yes,
            reason: reason.into(),
            at,
        };
        let said = ApprovalTrait::Answer(by, Some(answer));
        let change = self.setup.approvals.change(id, said)?;
        let source = InboxSource::Approval(id);
        let is_my_turn = self.approval(id)?.is_turn_of(self.me);
        if asker == self.me {
            self.note_news(InboxReason::Answered, source, by, at);
        } else if is_my_turn && !was_my_turn {
            self.note_news(InboxReason::Approval, source, asker, at);
        }
        Some(SetupChange::Approval(change))
    }

    /// Whether the current member may take back a request that still waits.
    /// Whoever manages members may, when it waits for someone who left, or
    /// when whoever asked did. On a server they cannot read it.
    pub fn can_withdraw(&self, approval: &Approval) -> bool {
        let is_stuck = || {
            let mut people = approval.waits_for().chain([approval.by]);
            people.any(|id| !self.is_active(id))
        };
        let is_waiting = approval.state() == ApprovalState::Waiting;
        let may_help = || !self.is_on_server() && self.may(Permission::ManageMembers) && is_stuck();
        is_waiting && (approval.is_from(self.me) || may_help())
    }

    pub fn withdraw_approval(&mut self, id: ApprovalId) -> Option<SetupChange> {
        let approval = self.approval(id)?;
        if !self.can_withdraw(approval) {
            return None;
        }
        let gone = ApprovalTrait::IsWithdrawn(true);
        let change = self.setup.approvals.change(id, gone);
        change.map(SetupChange::Approval)
    }

    /// Marks everything about a request as read.
    pub fn read_approval(&mut self, id: ApprovalId) -> bool {
        let more = self.opens_approval(id);
        let is_changed = self.read_inbox(true, |item| item.source == InboxSource::Approval(id));
        let about = id.on_wire().map(|approval| Subject::Approval { approval });
        self.read_whole(is_changed, more, about)
    }

    /// Whether a change can still be taken back. A server deletes no request
    /// that somebody answered, and keeps an answer that the next one relied on.
    fn can_undo_approval(&self, ticket: usize) -> bool {
        if !self.is_on_server() {
            return true;
        }
        let change = self.setup.approvals.origin_aspect(ticket);
        change.is_none_or(|(approval, aspect)| match aspect {
            IS_GONE => approval.approvers.iter().all(|it| it.answer.is_none()),
            IS_WITHDRAWN => true,
            _ => approval.answer_by(self.me).is_none() || approval.can_take_back(self.me),
        })
    }

    /// A request that is undone takes its message along.
    pub(crate) fn undo_approval(&mut self, ticket: usize) -> bool {
        if !self.can_undo_approval(ticket) {
            return false;
        }
        let Some(id) = self.setup.approvals.undo(ticket) else {
            return false;
        };
        let approval = self.setup.approvals.get(id);
        let gone = approval.filter(|approval| approval.is_gone);
        if let Some(card) = gone.and_then(|approval| approval.card) {
            // `None` means that someone deleted the message already.
            _ = self.delete_message(card);
        }
        true
    }

    /// Puts all requests on the screen that the server told of, and no others.
    /// `path_of` tells where a card is, if it is here.
    pub(crate) fn show_approvals(
        &mut self,
        told: &BTreeMap<wire::ApprovalId, wire::Approval>,
        sources: &Sources,
        path_of: impl Fn(wire::MessageId) -> Option<MessagePath>,
    ) -> bool {
        let offset = self.utc_offset;
        let approvals = &mut self.setup.approvals;
        let mut told: Vec<_> = told.values().collect();
        told.sort_by_key(|it| (it.at, it.id));
        let ids = told.iter().map(|it| ApprovalId::from(it.id));
        let mut is_changed = !approvals.items.iter().map(|it| it.id).eq(ids.clone());
        if is_changed {
            let known = approvals.items.drain(..).map(|it| (it.id, it));
            let mut known: BTreeMap<_, _> = known.collect();
            let new = told.iter().zip(ids).map(|(told, id)| {
                let shown = known.remove(&id);
                shown.unwrap_or_else(|| Approval::told(told, offset, sources))
            });
            approvals.items = new.collect();
        }
        for (ix, told) in told.into_iter().enumerate() {
            let card = told.card.and_then(&path_of);
            let wanted = Approval {
                card,
                ..Approval::told(told, offset, sources)
            };
            let shown = &mut approvals.items[ix];
            if *shown == wanted {
                continue;
            }
            is_changed = true;
            let answers: Vec<_> = wanted
                .approvers
                .iter()
                .map(|it| it.answer.clone())
                .collect();
            let is_same = |(one, other): (&Approver, &Approver)| one.member == other.member;
            let are_known = shown.approvers.len() == wanted.approvers.len()
                && shown.approvers.iter().zip(&wanted.approvers).all(is_same);
            let approvers = if are_known {
                std::mem::take(&mut shown.approvers)
            } else {
                wanted.approvers
            };
            let (was_withdrawn, was_gone) = (shown.is_withdrawn, shown.is_gone);
            let id = wanted.id;
            *shown = Approval {
                approvers,
                is_withdrawn: was_withdrawn,
                is_gone: was_gone,
                ..wanted
            };
            for (approver, wanted) in shown.approvers.iter_mut().zip(&answers) {
                // Another time is no other answer that could be taken back.
                if let (Some(shown), Some(wanted)) = (&mut approver.answer, wanted)
                    && (shown.is_yes, &shown.reason) == (wanted.is_yes, &wanted.reason)
                {
                    shown.at = wanted.at;
                }
            }
            let members: Vec<_> = shown.approvers.iter().map(|it| it.member).collect();
            let answers = members.into_iter().zip(answers);
            for (member, answer) in answers {
                approvals.follow(id, ApprovalTrait::Answer(member, answer));
            }
            approvals.follow(id, ApprovalTrait::IsWithdrawn(told.is_withdrawn));
            approvals.follow(id, ApprovalTrait::IsGone(false));
        }
        is_changed
    }

    /// Something that happened before the day began. Colleagues have answered
    /// some of it, and the inbox knows about what concerns the current member.
    pub(crate) fn note_approval(
        &mut self,
        by: (MemberId, Moment),
        draft: ApprovalDraft,
        answers: impl IntoIterator<Item = Answer>,
    ) -> Result<(), ApprovalProblem> {
        let id = self.ask_approval_by(by, draft)?;
        let approvals = &mut self.setup.approvals.items;
        let Some(approval) = approvals.iter_mut().find(|it| it.id == id) else {
            return Ok(());
        };
        approval.is_gone = false;
        let mut news = None;
        for (approver, answer) in approval.approvers.iter_mut().zip(answers) {
            news = Some((InboxReason::Answered, approver.member, answer.at));
            approver.answer = Some(answer);
        }
        let news = if by.0 == self.me {
            news
        } else {
            let is_asked = approval.is_turn_of(self.me);
            is_asked.then_some((InboxReason::Approval, by.0, approval.last_change()))
        };
        if let Some((reason, from, at)) = news {
            self.note_news(reason, InboxSource::Approval(id), from, at);
        }
        Ok(())
    }
}

stored! {
    struct AskedFor { id, title }
    struct Approval {
        id, kind, title, note, by, at, approvers, is_in_order, task, card, is_withdrawn, is_gone,
        ran_as, files,
    }
    struct Approver { member, answer }
    struct Answer { is_yes, reason, at }
}

stored! {
    enum ApprovalKind { Leave { from, to, leave }, Purchase { amount }, Document, Other }
    enum ApprovalTrait { Answer(one, two), IsWithdrawn(it), IsGone(it) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    const RANI: MemberId = MemberId(2);
    const DEWI: MemberId = MemberId(3);

    fn draft(approvers: &[MemberId]) -> ApprovalDraft {
        ApprovalDraft {
            kind: ApprovalKind::Other,
            title: " Akses  gudang ".into(),
            note: String::new(),
            files: Vec::new(),
            approvers: approvers.to_vec(),
            is_in_order: false,
            task: None,
            chat: None,
        }
    }

    fn answer(is_yes: bool) -> Answer {
        Answer {
            is_yes,
            reason: "".into(),
            at: Moment::new(mock::TODAY, 9, 0),
        }
    }

    #[test]
    fn one_no_declines_and_every_yes_approves() {
        let mut data = mock::workspace();
        let (id, _) = data.ask_approval(draft(&[RANI, DEWI])).expect("complete");
        let mut approval = data.approval(id).expect("it exists").clone();
        assert_eq!(&*approval.title, "Akses gudang");
        assert_eq!(approval.state(), ApprovalState::Waiting);
        assert_eq!(approval.waits_for().collect::<Vec<_>>(), [RANI, DEWI]);
        approval.approvers[1].answer = Some(answer(true));
        assert_eq!(approval.waits_for().collect::<Vec<_>>(), [RANI]);
        approval.approvers[0].answer = Some(answer(true));
        assert_eq!(approval.state(), ApprovalState::Approved);
        approval.approvers[1].answer = Some(answer(false));
        assert_eq!(approval.state(), ApprovalState::Declined);
        assert_eq!(approval.waits_for().count(), 0);
    }

    #[test]
    fn people_in_an_order_wait_for_each_other() {
        let mut data = mock::workspace();
        let draft = ApprovalDraft {
            is_in_order: true,
            ..draft(&[RANI, data.me(), DEWI, RANI])
        };
        let by = (MemberId(4), data.now());
        data.note_approval(by, draft.clone(), []).expect("complete");
        let waiting = |data: &Workspace| data.approvals_for_me().len();
        let before = waiting(&data);
        data.note_approval(by, draft, [answer(true)])
            .expect("complete");
        assert_eq!(waiting(&data), before + 1);
        let id = data.approvals_for_me()[before].id;
        assert_eq!(data.approval(id).map(|it| it.approvers.len()), Some(3));
        assert!(data.answer_approval(id, true, "").is_some());
        let approval = data.approval(id).expect("it exists");
        assert_eq!(approval.waits_for().collect::<Vec<_>>(), [DEWI]);
        assert!(data.answer_approval(id, true, "").is_none());
    }

    #[test]
    fn a_no_needs_a_reason_and_can_be_taken_back() {
        let mut data = mock::workspace();
        let id = data.approvals_for_me()[0].id;
        assert!(data.answer_approval(id, false, "  ").is_none());
        let unread = |data: &Workspace| data.inbox().filter(|item| item.is_unread()).count();
        let before = unread(&data);
        data.inbox
            .iter_mut()
            .filter(|item| item.source == InboxSource::Approval(id))
            .for_each(|item| item.is_read = false);
        let change = data.answer_approval(id, false, "Terlalu mahal");
        assert!(unread(&data) <= before);
        let state = |data: &Workspace| data.approval(id).map(Approval::state);
        assert_eq!(state(&data), Some(ApprovalState::Declined));
        assert_eq!(data.approvals_answered()[0].id, id);
        assert!(data.undo_setup(change.expect("a change")));
        assert_eq!(state(&data), Some(ApprovalState::Waiting));
        assert_eq!(data.approvals_for_me()[0].id, id);
    }

    #[test]
    fn a_request_shows_in_its_conversation_until_it_is_undone() {
        let mut data = mock::workspace();
        let chat = ConversationId(1);
        let count = |data: &Workspace| data.conversation(chat).map(|it| it.messages.len());
        let before = count(&data);
        let draft = ApprovalDraft {
            chat: Some((chat, None)),
            ..draft(&[RANI])
        };
        let (id, made) = data.ask_approval(draft).expect("complete");
        let card = data.approval(id).and_then(|it| it.card).expect("a message");
        let message = data.message_at(card).expect("it exists");
        assert_eq!(&*message.text(), "Akses gudang");
        assert!(!message.is_free_for_task());
        assert!(data.undo_setup(made.expect("a change")));
        assert!(data.approval(id).is_none() && data.message_at(card).is_none());
        assert_eq!(count(&data), before);
    }

    #[test]
    fn only_the_own_open_request_can_be_withdrawn() {
        let mut data = mock::workspace();
        let other = data.approvals_for_me()[0].id;
        assert!(data.withdraw_approval(other).is_none());
        let (id, made) = data.ask_approval(draft(&[RANI])).expect("complete");
        let change = data.withdraw_approval(id).expect("it waits");
        assert!(data.withdraw_approval(id).is_none());
        // The older change first: the request is gone, whatever it was.
        assert!(data.undo_setup(made.expect("a change")));
        assert!(data.undo_setup(change));
        assert!(data.approval(id).is_none());
    }

    #[test]
    fn a_request_of_someone_who_left_can_be_ended() {
        let mut data = mock::workspace();
        let request = data.approvals_for_me()[0].clone();
        assert!(!data.can_withdraw(&request));
        data.deactivate(request.by).expect("they leave");
        assert!(data.withdraw_approval(request.id).is_some());
    }

    #[test]
    fn a_request_has_to_be_complete() {
        let mut data = mock::workspace();
        let me = data.me();
        let mut check = |change: &dyn Fn(&mut ApprovalDraft)| {
            let mut draft = draft(&[RANI]);
            change(&mut draft);
            data.ask_approval(draft).err()
        };
        let blank = check(&|it| it.title = "  ".into());
        assert_eq!(blank, Some(ApprovalProblem::NoTitle));
        let alone = check(&|it| it.approvers = vec![me]);
        assert_eq!(alone, Some(ApprovalProblem::NoApprover));
        let backwards = check(&|it| {
            it.kind = ApprovalKind::Leave {
                from: 9,
                to: 8,
                leave: None,
            };
        });
        let problem = ApprovalProblem::Leave(LeaveProblem::WrongDays);
        assert_eq!(backwards, Some(problem));
        let amount = Amount::whole(0);
        let free = check(&|it| it.kind = ApprovalKind::Purchase { amount });
        assert_eq!(free, Some(ApprovalProblem::NoAmount));
        assert_eq!(check(&|_| {}), None);
    }

    #[test]
    fn a_deleted_task_keeps_its_requests() {
        let mut data = mock::workspace();
        let task = TaskId(205);
        assert_eq!(data.approvals_on(task).len(), 1);
        let deleted = data.delete_task(task).expect("it exists");
        assert_ne!(data.approvals_for_me().len(), 0);
        data.restore_task(&deleted);
        assert_eq!(data.approvals_on(task).len(), 1);
    }
}
