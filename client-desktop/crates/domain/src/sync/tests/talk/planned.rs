//! What the commands about meetings do to the server of the tests, after section
//! 82 and 111 of the contract. A meeting is kept in its line alone.

use inupm_protocol as wire;
use wire::{
    Access, Booking, ChatLine, Command, Meeting, MeetingPlan, MeetingRoom, MemberId, Message,
    MessageContent, MessageId, RefusalReason, RoomId, limits,
};

use super::{
    commands::Change,
    server::{Data, Kept, standing_meeting},
};
use crate::clock::real_time;

type Outcomes<T = ()> = Result<T, RefusalReason>;
use RefusalReason::{Full, Invalid, Taken, Unavailable};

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

impl Data {
    /// Every room as everyone hears of it.
    pub fn told_rooms(&self) -> impl Iterator<Item = MeetingRoom> {
        let living = self.rooms.iter().filter(|(_, (_, is_deleted))| !is_deleted);
        living.map(|(id, (name, _))| {
            let meetings = self.messages.values();
            let meetings = meetings.filter_map(|it| standing_meeting(&it.it));
            let here = meetings.filter(|it| it.plan.room == Some(*id) && !is_over(&it.plan));
            let taken = here.map(|it| Booking {
                meeting: it.id,
                at: it.plan.at,
                minutes: it.plan.minutes,
            });
            let mut taken: Vec<_> = taken.collect();
            taken.sort_by_key(|it| (it.at, it.meeting));
            MeetingRoom {
                id: *id,
                name: name.clone(),
                taken,
            }
        })
    }

    /// Whether another meeting has the room of this one at that time.
    fn is_booked(&self, meeting: MessageId, plan: &MeetingPlan) -> bool {
        let end = |at: wire::Timestamp, minutes| at.unix_millis() + i64::from(minutes) * 60_000;
        let mut rooms = self.told_rooms().filter(|it| Some(it.id) == plan.room);
        rooms.any(|room| {
            room.taken.iter().any(|it| {
                it.meeting != meeting
                    && it.at.unix_millis() < end(plan.at, plan.minutes)
                    && plan.at.unix_millis() < end(it.at, it.minutes)
            })
        })
    }

    fn has_no_room(&self, id: RoomId) -> bool {
        self.rooms
            .get(&id)
            .is_none_or(|(_, is_deleted)| *is_deleted)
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
                self.book(&mut meeting)?;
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
                self.book(&mut new)?;
                self.write(&known, new);
                Ok(())
            }
            Command::CancelMeeting { meeting } => self.set_cancelled(*meeting, true),
            Command::RestoreMeeting { meeting } => self.set_cancelled(*meeting, false),
            Command::CreateRoom { id, name } => {
                let is_free = !self.data.rooms.contains_key(id);
                is_free.then_some(()).ok_or(Unavailable)?;
                self.name_room(*id, name, false)
            }
            Command::RenameRoom { room, name } => {
                if self.data.has_no_room(*room) {
                    return Err(Unavailable);
                }
                self.name_room(*room, name, false)
            }
            Command::DeleteRoom { room } | Command::RestoreRoom { room } => {
                let known = self.data.rooms.get(room).ok_or(Unavailable)?;
                let name = known.0.clone();
                let is_deleted = matches!(command, Command::DeleteRoom { .. });
                self.name_room(*room, &name, is_deleted)
            }
            _ => self.run_for_approval(command),
        }
    }

    fn name_room(&mut self, id: RoomId, name: &str, is_deleted: bool) -> Outcomes {
        if self.data.members[&self.by].access != Access::Owner {
            return Err(Unavailable);
        }
        if name.trim() != name || name.is_empty() || !limits::fits(name, limits::MEETING_ROOM_NAME)
        {
            return Err(Invalid);
        }
        let mut others = self.data.rooms.iter().filter(|(other, _)| **other != id);
        let is_taken = others.any(|(_, it)| !it.1 && it.0.to_lowercase() == name.to_lowercase());
        if is_taken && !is_deleted {
            return Err(Taken);
        }
        let now = (name.to_owned(), is_deleted);
        self.is_changed = self.data.rooms.insert(id, now.clone()) != Some(now);
        Ok(())
    }

    fn book(&self, meeting: &mut Meeting) -> Outcomes {
        meeting.plan.room.take_if(|it| self.data.has_no_room(*it));
        let is_booked = self.data.is_booked(meeting.id, &meeting.plan);
        (!is_booked).then_some(()).ok_or(Taken)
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
        let mut new = Meeting {
            is_cancelled,
            ..known.clone()
        };
        if !is_cancelled && self.book(&mut new).is_err() {
            new.plan.room = None;
        }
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
