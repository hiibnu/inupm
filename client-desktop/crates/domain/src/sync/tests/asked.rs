//! What the commands about approvals do on a server, after sections 85 and 86 of
//! the contract. Both servers of the tests keep requests this way.

use std::collections::BTreeMap;

use inupm_protocol as wire;
use wire::{
    Approval, ApprovalAnswer, ApprovalId, ApprovalKind, Approver, Command, MemberId, NewApproval,
    RefusalReason, Timestamp, limits,
};

use crate::Workspace;

type Outcomes<T = ()> = Result<T, RefusalReason>;
use RefusalReason::{Invalid, Unavailable, Unsupported};

#[derive(Clone, Debug, Default)]
pub struct Asked {
    pub all: BTreeMap<ApprovalId, Approval>,
}

/// How much is here of a thread depends on what someone opened, so a card in
/// one does not count.
pub fn picture(data: &Workspace) -> Vec<String> {
    let items = data.setup.approvals.items.iter().cloned();
    let items = items.map(|mut it| {
        it.card.take_if(|card| card.parent.is_some());
        format!("{it:?}")
    });
    items.collect()
}

pub fn is_waiting(it: &Approval) -> bool {
    let answers = it.approvers.iter().map(|it| it.answer.as_ref());
    let is_no = |it: Option<&ApprovalAnswer>| it.is_some_and(|it| !it.is_yes);
    !it.is_withdrawn && answers.clone().any(|it| it.is_none()) && !answers.clone().any(is_no)
}

/// Whether it is or was the turn of someone, whatever became of it.
pub fn was_turn(it: &Approval, of: MemberId) -> bool {
    let place = it.approvers.iter().position(|it| it.member == of);
    let is_yes = |it: &Approver| it.answer.as_ref().is_some_and(|it| it.is_yes);
    place.is_some_and(|place| !it.is_in_order || it.approvers[..place].iter().all(is_yes))
}

fn is_clean(text: &str, most: usize) -> bool {
    text.trim() == text && limits::fits(text, most)
}

impl Asked {
    /// Nobody else may ever hear of one.
    pub fn read_by(&self, me: MemberId) -> impl Iterator<Item = &Approval> {
        let is_mine = move |it: &&Approval| {
            it.by == me || it.approvers.iter().any(|other| other.member == me)
        };
        self.all.values().filter(is_mine)
    }

    fn own(&mut self, id: ApprovalId, me: MemberId) -> Outcomes<&mut Approval> {
        self.read_by(me)
            .any(|it| it.id == id)
            .then_some(())
            .ok_or(Unavailable)?;
        self.all.get_mut(&id).ok_or(Unavailable)
    }

    pub fn ask(&mut self, by: MemberId, at: Timestamp, new: &NewApproval) -> Outcomes {
        let is_sound = match new.what {
            ApprovalKind::Leave { from, to, .. } => from <= to,
            ApprovalKind::Purchase { amount } => amount > 0,
            ApprovalKind::Unknown => return Err(Unsupported),
            _ => true,
        };
        let mut people = new.approvers.clone();
        people.sort_unstable();
        people.dedup();
        if !is_sound
            || new.title.is_empty()
            || limits::clean_title(&new.title) != new.title
            || !limits::fits(&new.title, limits::APPROVAL_TITLE)
            || !is_clean(&new.note, limits::APPROVAL_NOTE)
            || !(1..=limits::APPROVERS).contains(&people.len())
            || people.len() != new.approvers.len()
            || people.contains(&by)
        {
            return Err(Invalid);
        }
        if self.all.contains_key(&new.id) {
            return Err(Unavailable);
        }
        let approvers = new.approvers.iter().map(|member| Approver {
            member: *member,
            answer: None,
        });
        let approval = Approval {
            id: new.id,
            by,
            at,
            what: new.what,
            title: new.title.clone(),
            note: new.note.clone(),
            files: Vec::new(),
            approvers: approvers.collect(),
            is_in_order: new.is_in_order,
            task: new.task,
            card: new.card.map(|it| it.id),
            is_withdrawn: false,
            rule: None,
        };
        self.all.insert(new.id, approval);
        Ok(())
    }

    /// Everything but asking. Tells whether something changed.
    pub fn run(&mut self, by: MemberId, at: Timestamp, command: &Command) -> Outcomes<bool> {
        match command {
            Command::AnswerApproval {
                approval,
                is_yes,
                reason,
            } => {
                if !is_clean(reason, limits::APPROVAL_REASON) || !is_yes && reason.is_empty() {
                    return Err(Invalid);
                }
                let known = self.own(*approval, by)?;
                let is_turn = is_waiting(known) && was_turn(known, by);
                let mut approvers = known.approvers.iter_mut();
                let approver = approvers.find(|it| it.member == by && it.answer.is_none());
                let approver = approver.filter(|_| is_turn).ok_or(Unavailable)?;
                approver.answer = Some(ApprovalAnswer {
                    is_yes: *is_yes,
                    reason: reason.clone(),
                    at,
                });
                Ok(true)
            }
            Command::TakeBackAnswer { approval } => {
                let known = self.own(*approval, by)?;
                let place = known.approvers.iter().position(|it| it.member == by);
                let place = place.ok_or(Unavailable)?;
                if known.approvers[place].answer.is_none() {
                    return Ok(false);
                }
                let mut after = known.approvers[place + 1..].iter();
                if known.is_withdrawn || known.is_in_order && after.any(|it| it.answer.is_some()) {
                    return Err(Unavailable);
                }
                known.approvers[place].answer = None;
                Ok(true)
            }
            Command::WithdrawApproval {
                approval,
                is_withdrawn,
            } => {
                let known = self.own(*approval, by)?;
                if known.by != by {
                    return Err(Unavailable);
                }
                if known.is_withdrawn == *is_withdrawn {
                    return Ok(false);
                }
                if *is_withdrawn && !is_waiting(known) {
                    return Err(Unavailable);
                }
                known.is_withdrawn = *is_withdrawn;
                Ok(true)
            }
            Command::DeleteApproval { approval } => {
                let known = self.own(*approval, by)?;
                if known.by != by || known.approvers.iter().any(|it| it.answer.is_some()) {
                    return Err(Unavailable);
                }
                self.all.remove(approval);
                Ok(true)
            }
            _ => Err(Unsupported),
        }
    }
}
