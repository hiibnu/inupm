//! Meetings that people plan. A meeting has the ID of its line, and the
//! application makes it. Section 84 of `backend/docs/ARCHITECTURE.md`.

use std::sync::Arc;

use inupm_protocol as wire;
use wire::{Command, RecordKey, Timestamp};

use super::{
    Replica, UnsentPlace,
    bin::Bin,
    convert, convert_own,
    diff::Diff,
    queue::{Entry, Unsent},
    talk::{Line, WAITING},
    view::View,
};
use crate::Workspace;

impl Diff<'_> {
    pub(super) fn meetings(&mut self, screen: &Workspace) {
        let offset = screen.utc_offset;
        for shown in &screen.meetings {
            let Some(meeting) = shown.id.on_wire() else {
                continue;
            };
            if !self.view.meetings.contains_key(&meeting) {
                let Some(conversation) = shown.chat.on_wire() else {
                    continue;
                };
                let plan = convert::wire_meeting_plan(&shown.plan, shown.plan.at.real(offset));
                self.push(Command::PlanMeeting(wire::NewMeeting {
                    id: meeting,
                    conversation,
                    plan,
                }));
            }
            let Some(known) = self.view.meetings.get(&meeting) else {
                continue;
            };
            let was_cancelled = known.is_cancelled;
            let change = (!convert::is_same_plan(&shown.plan, &known.plan, offset)).then(|| {
                let at = known.plan.at;
                // The server may know the time more exactly than the screen.
                let at = convert_own::other_time(at, shown.plan.at, offset).unwrap_or(at);
                convert::wire_meeting_plan(&shown.plan, at)
            });
            if was_cancelled && !shown.is_cancelled {
                self.push(Command::RestoreMeeting { meeting });
            }
            if let Some(plan) = change {
                self.push(Command::ChangeMeeting { meeting, plan });
            }
            if shown.is_cancelled && !was_cancelled {
                self.push(Command::CancelMeeting { meeting });
            }
        }
    }
}

impl Replica {
    /// What a refused batch planned was never there, so nobody can take back that
    /// it was cancelled.
    pub(super) fn forget_meetings(&mut self, removed: &[Entry]) {
        for command in removed.iter().flat_map(|it| &it.batch.commands) {
            let id = match command {
                Command::PlanMeeting(new) => new.id,
                Command::CancelMeeting { meeting } | Command::RestoreMeeting { meeting } => {
                    *meeting
                }
                _ => continue,
            };
            if !self.base.meetings.contains_key(&id) {
                self.bin.forget(RecordKey::Meeting { id });
            }
        }
    }

    /// The titles and notes that someone typed for changes which the server did
    /// not take. A change holds the whole plan, so what the server has already is
    /// left out, and what another change says that still waits.
    pub(super) fn words_about_meetings(&self, removed: &[Entry]) -> Vec<Unsent> {
        let waiting = self.queue.iter().flat_map(|it| &it.batch.commands);
        let mut said: Vec<_> = waiting.filter_map(plan_in).collect();
        let mut words = Vec::new();
        for entry in removed {
            for command in &entry.batch.commands {
                if let Command::ChangeMeeting { meeting, plan } = command {
                    let others = said.iter().filter(|(id, _)| id == meeting);
                    let others: Vec<_> = others
                        .map(|(_, plan)| *plan)
                        .chain(self.plan_on_server(*meeting))
                        .collect();
                    let is_title_new = others.iter().all(|it| it.title != plan.title);
                    let is_note_new = others.iter().all(|it| it.note != plan.note);
                    let title = is_title_new.then_some(plan.title.as_str());
                    let note = is_note_new.then_some(plan.note.as_str());
                    let typed = title.into_iter().chain(note).filter(|it| !it.is_empty());
                    let text = typed.collect::<Vec<_>>().join("\n");
                    if !text.is_empty() {
                        words.push(Unsent {
                            at: entry.made,
                            place: self.place_of_meeting(*meeting),
                            text,
                            files: Vec::new(),
                        });
                    }
                }
                said.extend(plan_in(command));
            }
        }
        words
    }

    /// A cancelled one is known from its line, or because it was cancelled here.
    fn plan_on_server(&self, id: wire::MessageId) -> Option<&wire::MeetingPlan> {
        let in_line = || match &self.base.message(id)?.content {
            wire::MessageContent::Line {
                line: wire::ChatLine::Meeting { meeting },
            } => Some(meeting),
            _ => None,
        };
        let in_bin = || self.bin.meetings().find(|it| it.id == id);
        let known = self.base.meetings.get(&id).or_else(in_line);
        known.or_else(in_bin).map(|it| &it.plan)
    }

    /// Where words about a meeting belong that the server did not take.
    fn place_of_meeting(&self, id: wire::MessageId) -> UnsentPlace {
        match self.view.meetings.get(&id) {
            Some(meeting) => UnsentPlace::Message {
                conversation: meeting.conversation,
            },
            None => UnsentPlace::Edit { message: id },
        }
    }
}

fn plan_in(command: &Command) -> Option<(wire::MessageId, &wire::MeetingPlan)> {
    match command {
        Command::PlanMeeting(new) => Some((new.id, &new.plan)),
        Command::ChangeMeeting { meeting, plan } => Some((*meeting, plan)),
        _ => None,
    }
}

impl View {
    /// What this person cancelled can be taken back, also where its line is not
    /// held.
    pub(super) fn remember_cancelled(&mut self, bin: &Bin) {
        for meeting in bin.meetings() {
            if self.chats.contains_key(&meeting.conversation.into()) {
                let known = self.meetings.entry(meeting.id);
                known.or_insert_with(|| wire::Meeting {
                    is_cancelled: true,
                    ..meeting.clone()
                });
            }
        }
    }

    pub(super) fn apply_meeting(&mut self, command: &Command, made: Timestamp) -> bool {
        match command {
            Command::PlanMeeting(new) => self.plan_meeting(new, made),
            Command::ChangeMeeting { meeting, plan } => {
                let known = self.meetings.get_mut(meeting);
                if let Some(known) = known.filter(|it| !it.is_cancelled) {
                    known.plan.clone_from(plan);
                }
            }
            Command::CancelMeeting { meeting } => self.set_cancelled(*meeting, true),
            Command::RestoreMeeting { meeting } => self.set_cancelled(*meeting, false),
            _ => return false,
        }
        true
    }

    fn set_cancelled(&mut self, id: wire::MessageId, is_cancelled: bool) {
        if let Some(meeting) = self.meetings.get_mut(&id) {
            meeting.is_cancelled = is_cancelled;
        }
    }

    fn plan_meeting(&mut self, new: &wire::NewMeeting, made: Timestamp) {
        let conversation = self.chat_id(new.conversation);
        let Some(by) = self.me.on_wire() else {
            return;
        };
        let Some(chat) = self.chats.get_mut(&conversation.into()) else {
            return;
        };
        // The delivery can come before the answer. A cancelled one can be from the
        // bin alone.
        let known = self.meetings.get(&new.id);
        if known.is_some_and(|it| !it.is_cancelled) || chat.line(new.id.into()).is_some() {
            return;
        }
        let meeting = wire::Meeting {
            id: new.id,
            conversation,
            by,
            plan: new.plan.clone(),
            is_cancelled: false,
        };
        let line = wire::ChatLine::Meeting {
            meeting: meeting.clone(),
        };
        let content = wire::MessageContent::Line { line };
        let nowhere = wire::Position(0);
        let record = wire::Message::new(new.id, conversation, nowhere, by, made, content);
        self.sent += 1;
        chat.lines.push(Line {
            id: new.id.into(),
            place: WAITING + self.sent,
            record: Arc::new(record),
        });
        self.meetings.insert(new.id, meeting);
    }
}
