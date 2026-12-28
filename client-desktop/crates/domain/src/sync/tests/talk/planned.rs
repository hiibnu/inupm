//! What the commands about meetings do to the server of the tests, after section
//! 82 of the contract. A meeting is kept in its line alone.

use inupm_protocol as wire;
use wire::{
    ChatLine, Command, Meeting, MeetingPlan, MemberId, Message, MessageContent, MessageId,
    RefusalReason, limits,
};

use super::{commands::Change, server::Kept};
use crate::clock::real_time;

type Outcomes<T = ()> = Result<T, RefusalReason>;
use RefusalReason::{Full, Invalid, Unavailable};

fn is_over(plan: &MeetingPlan) -> bool {
    let end = plan.at.unix_millis() + i64::from(plan.minutes) * 60_000;
    end <= real_time().unix_millis()
}

fn check(plan: &MeetingPlan) -> Outcomes {
    let title: Vec<_> = plan.title.split_whitespace().collect();
    let title = title.join(" ");
    let ahead = plan.at.unix_millis() - real_time().unix_millis();
    let is_good = !title.is_empty()
        && title == plan.title
        && limits::fits(&title, limits::MEETING_TITLE)
        && plan.note.trim() == plan.note
        && limits::fits(&plan.note, limits::MEETING_NOTE)
        && (1..=limits::MEETING_MINUTES).contains(&plan.minutes)
        && ahead <= 730 * 24 * 60 * 60_000;
    (is_good && !is_over(plan)).then_some(()).ok_or(Invalid)
}

fn meeting_in(message: &Message) -> Option<&Meeting> {
    match &message.content {
        MessageContent::Line {
            line: ChatLine::Meeting { meeting },
        } => Some(meeting),
        _ => None,
    }
}

impl Change<'_> {
    pub fn run_for_meeting(&mut self, command: &Command) -> Outcomes {
        match command {
            Command::PlanMeeting(new) => {
                check(&new.plan)?;
                let conversation = self.name(new.conversation);
                self.posts(conversation)?;
                if !self.is_free(new.id) {
                    return Err(Unavailable);
                }
                let by = self.by;
                self.has_room(conversation)?;
                let position = self.next_position(conversation);
                let mut meeting = Meeting {
                    id: new.id,
                    conversation,
                    by,
                    plan: new.plan.clone(),
                    is_cancelled: false,
                };
                self.invite(&mut meeting);
                let at = self.data.tick();
                let line = ChatLine::Meeting { meeting };
                let content = MessageContent::Line { line };
                let it = Message::new(new.id, conversation, position, by, at, content);
                let is_deleted = false;
                self.data.messages.insert(new.id, Kept { it, is_deleted });
                self.is_changed = true;
                Ok(())
            }
            Command::ChangeMeeting { meeting, plan } => {
                check(plan)?;
                let known = self.own_meeting(*meeting)?;
                if known.is_cancelled || is_over(&known.plan) {
                    return Err(Unavailable);
                }
                let mut new = known.clone();
                new.plan = plan.clone();
                self.invite(&mut new);
                self.write(&known, new);
                Ok(())
            }
            Command::CancelMeeting { meeting } => self.set_cancelled(*meeting, true),
            Command::RestoreMeeting { meeting } => self.set_cancelled(*meeting, false),
            _ => self.run_for_approval(command),
        }
    }

    fn set_cancelled(&mut self, id: MessageId, is_cancelled: bool) -> Outcomes {
        let known = self.own_meeting(id)?;
        if known.is_cancelled == is_cancelled {
            return Ok(());
        }
        if is_over(&known.plan) {
            return Err(Unavailable);
        }
        if !is_cancelled {
            self.has_room(known.conversation)?;
        }
        let new = Meeting {
            is_cancelled,
            ..known.clone()
        };
        self.write(&known, new);
        Ok(())
    }

    /// Everybody works here in these tests, so nobody else decides.
    fn own_meeting(&self, id: MessageId) -> Outcomes<Meeting> {
        let meeting = self.data.message(id).and_then(meeting_in);
        let meeting = meeting.filter(|it| it.by == self.by).ok_or(Unavailable)?;
        self.writes(meeting.conversation)?;
        Ok(meeting.clone())
    }

    fn has_room(&self, id: wire::ConversationId) -> Outcomes {
        let lines = self.data.messages.values();
        let meetings = lines.filter_map(|it| meeting_in(&it.it));
        let ahead = meetings
            .filter(|it| it.conversation == id && !it.is_cancelled && !is_over(&it.plan))
            .count();
        (ahead < limits::MEETINGS).then_some(()).ok_or(Full)
    }

    fn invite(&self, meeting: &mut Meeting) {
        let members = &self.data.chats[&meeting.conversation].members;
        let mut people: Vec<MemberId> = vec![meeting.by];
        for id in &meeting.plan.people {
            if members.contains(id) && !people.contains(id) {
                people.push(*id);
            }
        }
        meeting.plan.people = people;
    }

    fn write(&mut self, known: &Meeting, new: Meeting) {
        self.is_changed = *known != new;
        if let Some(kept) = self.data.messages.get_mut(&new.id) {
            let line = ChatLine::Meeting { meeting: new };
            kept.it.content = MessageContent::Line { line };
        }
    }
}
