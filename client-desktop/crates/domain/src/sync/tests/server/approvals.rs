//! Sections 85 to 87: requests with their cards, and what the inbox says about
//! them.

use inupm_protocol::{ApprovalId, InboxReason};

use super::{
    inbox::{About, Class},
    *,
};

impl Data {
    /// `None` if the command is about something else.
    pub(super) fn approve(&mut self, by: MemberId, command: &Command) -> Option<Outcomes> {
        let (id, wants_turn) = match command {
            Command::AskApproval(new) => return Some(self.ask(by, new)),
            Command::AnswerApproval { approval, .. } => (*approval, true),
            Command::TakeBackAnswer { approval }
            | Command::WithdrawApproval { approval, .. }
            | Command::DeleteApproval { approval } => (*approval, false),
            _ => return None,
        };
        let before = self.asked.all.get(&id).cloned();
        let had_turn: Vec<_> = before.iter().flat_map(turns).collect();
        Some(match self.asked.run(by, real_time(), command) {
            Ok(true) => {
                let before = before.expect("it was there");
                self.note_approval(&before);
                if wants_turn {
                    self.raise_about(id, InboxReason::Answered, before.by, by);
                    let now = turns(&self.asked.all[&id]);
                    for next in now.into_iter().filter(|it| !had_turn.contains(it)) {
                        self.raise_about(id, InboxReason::Approval, next, before.by);
                    }
                }
                self.name_last_answer(id);
                self.tell_away(before.by);
                Ok(())
            }
            other => other.map(|_| ()),
        })
    }

    fn ask(&mut self, by: MemberId, new: &wire::NewApproval) -> Outcomes {
        let is_open = |id: TaskId| {
            let task = self.tasks.get(&id).filter(|it| !it.is_deleted);
            task.is_some_and(|it| self.projects[&it.it.project].1.is_none())
        };
        let is_active = |id| self.members.get(id).is_some_and(|it| it.is_active);
        if !new.approvers.iter().all(is_active) || !new.task.is_none_or(is_open) {
            return Err(Unavailable);
        }
        self.asked.ask(by, real_time(), new)?;
        if let Some(card) = new.card {
            self.can_write(by, card.conversation)?;
            if self.messages.contains_key(&card.id) || self.is_waiting(card.id) {
                return Err(Unavailable);
            }
            let content = MessageContent::Text {
                body: String::new(),
                is_edited: false,
            };
            self.say(by, card.id, card.conversation, content);
            let message = self.messages.get_mut(&card.id).expect("it was said");
            message.it.asks_approval = true;
            if let Some(thread) = card.thread {
                self.put_in_thread(by, card.id, thread, None)?;
            }
            self.tell_message(by, card.id, false);
        }
        let approval = self.asked.all[&new.id].clone();
        self.note_approval(&approval);
        for member in turns(&approval) {
            self.raise_about(new.id, InboxReason::Approval, member, by);
        }
        Ok(())
    }

    /// One personal event for each who may read it.
    pub(super) fn note_approval(&mut self, it: &wire::Approval) {
        let people = it.approvers.iter().map(|it| it.member).chain([it.by]);
        for member in people {
            self.note_own(member, RecordKey::Approval { id: it.id });
        }
    }

    /// Everybody sees on which days someone is away, and nothing else of it.
    fn tell_away(&mut self, of: MemberId) {
        let is_yes = |it: &wire::Approver| it.answer.as_ref().is_some_and(|it| it.is_yes);
        let all = self.asked.all.values().filter(|it| it.by == of);
        let approved = all.filter(|it| !it.is_withdrawn && it.approvers.iter().all(is_yes));
        let away = approved.filter_map(|it| match it.what {
            wire::ApprovalKind::Leave { from, to, .. } => Some(wire::Away { from, to }),
            _ => None,
        });
        let away: Vec<_> = away.collect();
        let profile = &mut self.members.get_mut(&of).expect("one").profile;
        if profile.away != away {
            profile.away = away;
            let scope = Some(Scope::Workspace);
            self.note(RecordKey::Member { id: of }, scope, scope);
        }
    }

    fn raise_about(&mut self, id: ApprovalId, reason: InboxReason, of: MemberId, by: MemberId) {
        let class = match reason {
            InboxReason::Answered => Class::Answered,
            _ => Class::Asked,
        };
        self.raise(of, (About::Approval(id), class), reason, by, real_time());
    }

    pub(super) fn approval_record(&self, me: MemberId, id: ApprovalId) -> Option<Record> {
        let approval = self.asked.read_by(me).find(|it| it.id == id)?;
        Some(Record::Approval(approval.clone()))
    }
}

/// Everybody who can answer now.
fn turns(it: &wire::Approval) -> Vec<MemberId> {
    let open = it.approvers.iter().filter(|it| it.answer.is_none());
    let open = open.map(|it| it.member);
    open.filter(|id| is_waiting(it) && was_turn(it, *id))
        .collect()
}
