//! Requests for approval. The application makes their IDs, and only whoever
//! asked and the approvers have the record. Sections 85 to 88 of
//! `backend/docs/ARCHITECTURE.md`.

use inupm_protocol as wire;
use wire::{ApprovalId, Command, InboxReason, Timestamp};

use super::{
    Replica, UnsentPlace,
    bin::Bin,
    convert::{self, Sources},
    diff::Diff,
    queue::{self, Entry, Unsent},
    view::View,
    write_talk::path_of,
};
use crate::{Approval, Workspace};

impl Diff<'_> {
    /// Must come after the messages: a card that goes with its request is
    /// deleted in the same batch.
    pub(super) fn approvals(&mut self, screen: &Workspace) {
        for shown in &screen.setup.approvals.items {
            let Some(approval) = shown.id.on_wire() else {
                continue;
            };
            let is_known = self.view.personal.approvals.contains_key(&approval);
            match (is_known, shown.is_gone()) {
                (false, true) => continue,
                (true, true) => self.push(Command::DeleteApproval { approval }),
                (false, false) if shown.by == self.view.me => {
                    let files = shown.files.iter();
                    let files = files.filter_map(|it| self.bring_file(it)).collect();
                    if let Some(new) = new_approval(shown, approval, files) {
                        self.push(Command::AskApproval(new));
                    }
                }
                _ => {}
            }
            self.changed_approval(shown, approval);
        }
    }

    fn changed_approval(&mut self, shown: &Approval, approval: ApprovalId) {
        let Some(known) = self.view.personal.approvals.get(&approval) else {
            return;
        };
        let me = self.view.me;
        let is_withdrawn = shown.is_withdrawn();
        let is_other = known.by.get() == me.0 && known.is_withdrawn != is_withdrawn;
        let mut found = Vec::new();
        let answer = shown.answer_by(me);
        let before = answer_in(known, me.0);
        let is_same = match (answer, before) {
            (Some(shown), Some(known)) => {
                (shown.is_yes, &*shown.reason) == (known.is_yes, &*known.reason)
            }
            (None, None) => true,
            _ => false,
        };
        if !is_same {
            found.extend(before.map(|_| Command::TakeBackAnswer { approval }));
            found.extend(answer.map(|it| Command::AnswerApproval {
                approval,
                is_yes: it.is_yes,
                reason: it.reason.to_string(),
            }));
        }
        found.extend(is_other.then_some(Command::WithdrawApproval {
            approval,
            is_withdrawn,
        }));
        for command in found {
            self.push(command);
        }
    }
}

fn new_approval(
    shown: &Approval,
    id: ApprovalId,
    files: Vec<wire::FileId>,
) -> Option<wire::NewApproval> {
    let approvers = shown.approvers.iter().map(|it| it.member.on_wire());
    let card = match shown.card {
        Some(path) => Some(wire::ApprovalCard {
            id: path.id.on_wire()?,
            conversation: path.chat.on_wire()?,
            thread: match path.parent {
                Some(thread) => Some(thread.on_wire()?),
                None => None,
            },
        }),
        None => None,
    };
    Some(wire::NewApproval {
        id,
        what: convert::wire_approval_kind(shown.kind)?,
        title: shown.title.to_string(),
        note: shown.note.to_string(),
        files,
        approvers: approvers.collect::<Option<_>>()?,
        is_in_order: shown.is_in_order,
        task: match shown.task {
            Some(task) => Some(task.on_wire()?),
            None => None,
        },
        card,
    })
}

fn answer_in(approval: &wire::Approval, member: u64) -> Option<&wire::ApprovalAnswer> {
    let mut approvers = approval.approvers.iter();
    let approver = approvers.find(|it| it.member.get() == member)?;
    approver.answer.as_ref()
}

fn is_waiting(approval: &wire::Approval) -> bool {
    let answers = approval.approvers.iter().map(|it| it.answer.as_ref());
    !approval.is_withdrawn
        && answers.clone().any(|it| it.is_none())
        && answers.flatten().all(|it| it.is_yes)
}

/// Whether everybody before this person said yes, if they answer in order.
fn is_turn_reached(approval: &wire::Approval, member: u64) -> bool {
    let approvers = approval.approvers.iter();
    let mut before = approvers.take_while(|it| it.member.get() != member);
    let is_yes = |it: &wire::ApprovalAnswer| it.is_yes;
    !approval.is_in_order || before.all(|it| it.answer.as_ref().is_some_and(is_yes))
}

impl View {
    pub(super) fn apply_approval(&mut self, command: &Command, made: Timestamp, bin: &Bin) -> bool {
        match command {
            Command::AskApproval(new) => self.ask(new, made, bin),
            Command::AnswerApproval {
                approval,
                is_yes,
                reason,
            } => {
                let me = self.me.0;
                let known = self.personal.approvals.get_mut(approval);
                let known = known.filter(|it| is_waiting(it) && is_turn_reached(it, me));
                let mut approvers = known.into_iter().flat_map(|it| &mut it.approvers);
                let approver = approvers.find(|it| it.member.get() == me);
                if let Some(approver) = approver.filter(|it| it.answer.is_none()) {
                    approver.answer = Some(wire::ApprovalAnswer {
                        is_yes: *is_yes,
                        reason: reason.clone(),
                        at: made,
                    });
                }
            }
            Command::TakeBackAnswer { approval } => {
                let me = self.me.0;
                if let Some(known) = self.personal.approvals.get_mut(approval)
                    && !known.is_withdrawn
                    && let Some(ix) = known.approvers.iter().position(|it| it.member.get() == me)
                    && !(known.is_in_order
                        && known.approvers[ix + 1..]
                            .iter()
                            .any(|it| it.answer.is_some()))
                {
                    known.approvers[ix].answer = None;
                }
            }
            Command::WithdrawApproval {
                approval,
                is_withdrawn,
            } => {
                let known = self.personal.approvals.get_mut(approval);
                if let Some(known) = known.filter(|it| !is_withdrawn || is_waiting(it)) {
                    known.is_withdrawn = *is_withdrawn;
                }
            }
            Command::DeleteApproval { approval } => {
                let known = self.personal.approvals.get(approval);
                if known.is_some_and(|it| it.approvers.iter().all(|it| it.answer.is_none())) {
                    self.personal.approvals.remove(approval);
                    self.gone_approvals.insert(*approval);
                }
            }
            _ => return false,
        }
        true
    }

    fn ask(&mut self, new: &wire::NewApproval, made: Timestamp, bin: &Bin) {
        // The delivery can come before the answer.
        if self.personal.approvals.contains_key(&new.id) {
            return;
        }
        let Some(by) = self.me.on_wire() else {
            return;
        };
        let files = new.files.iter().filter_map(|id| self.file(*id, bin));
        let files = files.collect();
        let approvers = new.approvers.iter().map(|member| wire::Approver {
            member: *member,
            answer: None,
        });
        let approval = wire::Approval {
            id: new.id,
            by,
            rule: None,
            at: made,
            what: new.what,
            title: new.title.clone(),
            note: new.note.clone(),
            files,
            approvers: approvers.collect(),
            is_in_order: new.is_in_order,
            task: new.task,
            card: new.card.map(|it| it.id),
            is_withdrawn: false,
        };
        self.personal.approvals.insert(new.id, approval);
        if let Some(card) = new.card {
            let conversation = self.chat_id(card.conversation);
            let message = wire::NewMessage {
                thread: card.thread,
                ..wire::NewMessage::text(card.id, conversation, "")
            };
            self.apply_talk(&Command::SendMessage(message), made, bin);
            if let Some(line) = self.line_mut(card.id) {
                std::sync::Arc::make_mut(&mut line.record).asks_approval = true;
            }
        }
    }

    /// Whether an item about a request is still there after what the queue did.
    pub(super) fn has_approval(&self, id: ApprovalId, reason: InboxReason) -> bool {
        let is_there = |it: &wire::Approval| match reason {
            InboxReason::Answered => it.approvers.iter().any(|it| it.answer.is_some()),
            _ => is_turn_reached(it, self.me.0),
        };
        let known = self.personal.approvals.get(&id);
        !self.gone_approvals.contains(&id) && known.is_none_or(is_there)
    }
}

impl Replica {
    /// A request that waits for its files is taken back together with its card, as
    /// if it was never asked. Returns whether any was.
    pub(super) fn withdraw_approvals(&mut self, commands: &mut Vec<Command>) -> bool {
        let gone = commands.iter().filter_map(|command| match command {
            Command::DeleteApproval { approval } => Some(*approval),
            _ => None,
        });
        let mut is_any = false;
        for id in gone.collect::<Vec<_>>() {
            let asks = |command: &Command| match command {
                Command::AskApproval(new) if new.id == id => Some(new.card.map(|it| it.id)),
                _ => None,
            };
            let mut entries = self.queue.iter().enumerate();
            let found = entries.find_map(|(ix, entry)| {
                let card = entry.batch.commands.iter().find_map(asks)?;
                Some((ix, card))
            });
            let Some((ix, card)) = found.filter(|(ix, _)| self.is_on_its_way(&self.queue[*ix]))
            else {
                continue;
            };
            let is_about_card =
                |command: &Command| card.is_some() && queue::messages_of(command).contains(&card);
            let mut others = self.queue.iter().flat_map(|it| &it.batch.commands);
            if others.any(is_about_card) {
                continue;
            }
            commands.retain(|it| {
                let is_it = matches!(it, Command::DeleteApproval { approval } if *approval == id);
                !is_it && !is_about_card(it)
            });
            for entry in queue::take_out(&mut self.queue, ix, self.revision) {
                for file in entry.files {
                    self.bin.forget_file(file.id);
                    self.dropped.push(file.id);
                }
            }
            if let Some(id) = card {
                self.bin.forget(wire::RecordKey::Message { id });
            }
            is_any = true;
        }
        is_any
    }
}

/// Also takes away what the server did not tell of, so that nothing from before
/// ever goes out.
pub(super) fn write_approvals(screen: &mut Workspace, view: &View, files: &Sources) -> bool {
    screen.show_approvals(&view.personal.approvals, files, |card| {
        let line = view.line(card.into())?;
        Some(path_of(line.record.conversation.into(), card, Some(line)))
    })
}

impl Replica {
    /// The reasons that someone typed for answers which the server did not take.
    /// One that it has already is left out, and one that another answer says.
    pub(super) fn words_about_approvals(&self, removed: &[Entry]) -> Vec<Unsent> {
        let waiting = self.queue.iter().flat_map(|it| &it.batch.commands);
        let mut said: Vec<_> = waiting.filter_map(reason_in).collect();
        let mut words = Vec::new();
        for entry in removed {
            for (approval, text) in entry.batch.commands.iter().filter_map(reason_in) {
                let known = self.base.personal.approvals.get(&approval);
                let known = known.and_then(|it| answer_in(it, self.me.get()));
                let is_known = known.is_some_and(|it| it.reason == text);
                if is_known || said.contains(&(approval, text)) {
                    continue;
                }
                said.push((approval, text));
                words.push(Unsent {
                    at: entry.made,
                    place: UnsentPlace::Reason { approval },
                    text: text.to_owned(),
                    files: Vec::new(),
                });
            }
        }
        words
    }
}

fn reason_in(command: &Command) -> Option<(ApprovalId, &str)> {
    match command {
        Command::AnswerApproval {
            approval, reason, ..
        } if !reason.is_empty() => Some((*approval, reason)),
        _ => None,
    }
}
