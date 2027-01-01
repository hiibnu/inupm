//! Meetings that people plan in a conversation. Joining one is the same call as
//! any other, see [`crate::Call`].

use crate::codec::stored;
use std::{collections::BTreeMap, sync::Arc};

use inupm_protocol::{self as wire, Capability, limits};

use crate::{
    CallId, CallState, ChatLine, Connection, Conversation, ConversationId, MeetingId, MemberId,
    MessageId, Moment, Permission, RoomId, Workspace,
    sync::convert::{is_same_plan, meeting_plan},
};

/// The minutes a meeting can take.
pub const LENGTHS: [u32; 6] = [15, 30, 45, 60, 90, 120];
/// How many minutes before a meeting people hear of it.
pub const REMINDER: u32 = 10;
/// The days ahead that one can begin.
const MOST_AHEAD: u32 = 730;

/// What someone decides about a meeting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingPlan {
    pub title: Arc<str>,
    pub at: Moment,
    pub minutes: u32,
    /// Always holds whoever planned it.
    pub people: Vec<MemberId>,
    pub room: Option<RoomId>,
    /// May be empty.
    pub note: Arc<str>,
}

impl MeetingPlan {
    pub fn end(&self) -> Moment {
        self.at.plus_minutes(self.minutes)
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.at < other.end() && other.at < self.end()
    }
}

/// In minutes, far longer than the form allows. Anything above is damage.
const LONGEST: u32 = 7 * 24 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetingProblem {
    NoTitle,
    LongTitle,
    LongNote,
    /// It would begin in the past, or be over already.
    Past,
    /// It would begin in more than two years.
    TooFar,
    /// Another meeting has the room at that time.
    RoomTaken,
    /// Nobody can plan anything there any more.
    Closed,
}

#[derive(Clone, Debug)]
pub struct Meeting {
    pub id: MeetingId,
    pub chat: ConversationId,
    pub by: MemberId,
    pub plan: MeetingPlan,
    /// Its line in the conversation.
    pub line: Option<MessageId>,
    pub is_cancelled: bool,
    is_reminded: bool,
}

impl std::ops::Deref for Meeting {
    type Target = MeetingPlan;

    fn deref(&self) -> &MeetingPlan {
        &self.plan
    }
}

impl Workspace {
    /// A meeting that still stands, in a conversation of the current member.
    pub fn meeting(&self, id: MeetingId) -> Option<&Meeting> {
        self.any_meeting(id).filter(|it| self.stands(it))
    }

    /// Also a cancelled one, for the line that tells about it.
    pub fn any_meeting(&self, id: MeetingId) -> Option<&Meeting> {
        self.meetings.iter().find(|it| it.id == id)
    }

    fn meeting_mut(&mut self, id: MeetingId) -> Option<&mut Meeting> {
        self.meetings.iter_mut().find(|it| it.id == id)
    }

    fn stands(&self, meeting: &Meeting) -> bool {
        !meeting.is_cancelled && self.can_write(meeting.chat)
    }

    fn standing(&self) -> impl Iterator<Item = &Meeting> {
        self.meetings.iter().filter(|it| self.stands(it))
    }

    /// The meetings of the current member, the first one first.
    pub fn my_meetings(&self) -> Vec<&Meeting> {
        let mine = self.standing().filter(|it| it.people.contains(&self.me));
        let mut mine: Vec<_> = mine.collect();
        mine.sort_by_key(|it| (it.at, it.id));
        mine
    }

    /// What is planned in a conversation and not over, the next one first.
    pub fn meetings_ahead(&self, chat: ConversationId) -> Vec<&Meeting> {
        let now = self.now();
        let here = self.standing().filter(|it| it.chat == chat);
        let mut here: Vec<_> = here.filter(|it| it.end() > now).collect();
        here.sort_by_key(|it| (it.at, it.id));
        here
    }

    pub fn can_plan(&self, chat: ConversationId) -> bool {
        self.offers(Capability::Meetings) && self.can_post(chat)
    }

    /// Only whoever planned a meeting changes it, and only until it is over.
    /// Once they no longer work here or left the conversation, whoever looks after
    /// the channel or the members does it instead.
    pub fn can_change_meeting(&self, id: MeetingId) -> bool {
        self.meeting(id).is_some_and(|it| self.may_decide(it))
    }

    fn may_decide(&self, meeting: &Meeting) -> bool {
        let chat = self.conversation(meeting.chat);
        let is_there =
            self.is_active(meeting.by) && chat.is_some_and(|it| it.members.contains(&meeting.by));
        let is_heir = || !is_there && self.stands_in(meeting.chat);
        (meeting.by == self.me || is_heir()) && meeting.end() > self.now()
    }

    fn stands_in(&self, chat: ConversationId) -> bool {
        let chat = self.conversation(chat);
        self.may(Permission::ManageMembers) || chat.is_some_and(|chat| self.can_manage(chat))
    }

    /// Whether the current member can go there now. The first one begins its call,
    /// which only those can who may call there. Everyone else waits for them.
    pub fn can_join_meeting(&self, id: MeetingId) -> bool {
        let can_go = match self.meeting_call(id) {
            Some(call) => self.can_join_call(call),
            None => self.meeting(id).is_some_and(|it| self.can_call(it.chat)),
        };
        can_go && self.is_meeting_open(id)
    }

    /// Whether people go there: from the reminder on until its end, or as long
    /// as they still talk. Without a connection the way in waits, and there is
    /// none where nobody can call.
    pub fn is_meeting_open(&self, id: MeetingId) -> bool {
        self.offers(Capability::Calls)
            && self
                .meeting(id)
                .is_some_and(|it| self.is_on(it) || self.meeting_call(it.id).is_some())
            && self.my_call().is_none_or(|call| call.meeting != Some(id))
    }

    fn is_on(&self, meeting: &Meeting) -> bool {
        let now = self.now();
        meeting.at <= now.plus_minutes(REMINDER) && now < meeting.end()
    }

    /// The call of a meeting while it runs.
    pub fn meeting_call(&self, id: MeetingId) -> Option<CallId> {
        let mut calls = self.calls.iter();
        let call = calls.find(|call| call.meeting == Some(id) && call.is_running());
        call.map(|call| call.id)
    }

    /// The rooms that a meeting can take, and whether each is free at that time.
    pub fn meeting_rooms(&self, plan: &MeetingPlan, id: Option<MeetingId>) -> Vec<(RoomId, bool)> {
        let rooms = self.bookable_rooms().into_iter();
        rooms
            .map(|(room, _)| (room, self.is_room_free(room, plan, id)))
            .collect()
    }

    /// Also counts meetings in conversations that the current member cannot
    /// see. The room is taken all the same.
    fn is_room_free(&self, room: RoomId, plan: &MeetingPlan, except: Option<MeetingId>) -> bool {
        !self.meetings.iter().any(|it| {
            !it.is_cancelled && Some(it.id) != except && it.room == Some(room) && it.overlaps(plan)
        }) && !self.is_taken_unseen(room, plan, except)
    }

    fn check_meeting(
        &self,
        chat: ConversationId,
        id: Option<MeetingId>,
        mut plan: MeetingPlan,
    ) -> Result<MeetingPlan, MeetingProblem> {
        // No database can hold the character zero.
        let title = limits::clean_title(&plan.title.replace('\0', ""));
        let note = plan.note.replace('\0', "");
        let note = limits::clean_text(&note);
        if title.is_empty() {
            return Err(MeetingProblem::NoTitle);
        }
        if !limits::fits(&title, limits::MEETING_TITLE) {
            return Err(MeetingProblem::LongTitle);
        }
        if !limits::fits(note, limits::MEETING_NOTE) {
            return Err(MeetingProblem::LongNote);
        }
        plan.minutes = plan.minutes.clamp(1, limits::MEETING_MINUTES);
        let before = id.and_then(|id| self.meeting(id)).map(|it| it.at);
        let now = self.now();
        if plan.at < now && before != Some(plan.at) || plan.end() <= now {
            return Err(MeetingProblem::Past);
        }
        if plan.at > now.plus_minutes(MOST_AHEAD * 24 * 60) {
            return Err(MeetingProblem::TooFar);
        }
        // One that was deleted meanwhile, or none at all where there is no office.
        plan.room.take_if(|room| {
            let has_office = !self.is_on_server() && self.offers(Capability::Office);
            !has_office && self.own_room(*room).is_none()
        });
        if let Some(room) = plan.room
            && !self.is_room_free(room, &plan, id)
        {
            return Err(MeetingProblem::RoomTaken);
        }
        plan.title = title.into();
        plan.note = note.into();
        let members = self
            .conversation(chat)
            .map_or_default(|it: &Conversation| it.members.clone());
        let by = id
            .and_then(|id| self.meeting(id))
            .map_or(self.me, |it| it.by);
        let mut people = vec![by];
        for id in plan.people {
            if members.contains(&id) && self.is_active(id) && !people.contains(&id) {
                people.push(id);
            }
        }
        plan.people = people;
        Ok(plan)
    }

    pub fn plan_meeting(
        &mut self,
        chat: ConversationId,
        plan: MeetingPlan,
    ) -> Result<MeetingId, MeetingProblem> {
        if !self.can_plan(chat) {
            return Err(MeetingProblem::Closed);
        }
        let plan = self.check_meeting(chat, None, plan)?;
        let line = self.next_message_id();
        let id = if self.is_on_server() {
            line.0
        } else {
            self.next_keep()
        };
        let id = MeetingId(id);
        self.insert_meeting(id, (chat, self.me), plan);
        let line = self.tell_as(line, chat, self.me, ChatLine::Meeting(id));
        if let Some(meeting) = self.meeting_mut(id) {
            meeting.line = line;
        }
        Ok(id)
    }

    pub(crate) fn add_meeting(
        &mut self,
        chat: ConversationId,
        by: MemberId,
        plan: MeetingPlan,
    ) -> MeetingId {
        let id = MeetingId(self.next_keep());
        self.insert_meeting(id, (chat, by), plan);
        id
    }

    fn insert_meeting(
        &mut self,
        id: MeetingId,
        (chat, by): (ConversationId, MemberId),
        plan: MeetingPlan,
    ) {
        let is_reminded = self.is_close(&plan);
        self.meetings.push(Meeting {
            id,
            chat,
            by,
            plan,
            line: None,
            is_cancelled: false,
            is_reminded,
        });
    }

    /// Puts all meetings on the screen that the server told of. Whether this
    /// device reminded already stays, unless one begins at another time.
    pub(crate) fn show_meetings(
        &mut self,
        told: &BTreeMap<wire::MessageId, wire::Meeting>,
    ) -> bool {
        let offset = self.utc_offset;
        let is_told = |it: &Meeting| it.id.on_wire().is_some_and(|id| told.contains_key(&id));
        let count = self.meetings.len();
        self.meetings.retain(is_told);
        let mut is_changed = self.meetings.len() != count;
        for told in told.values() {
            let (id, chat, by) = (told.id.into(), told.conversation.into(), told.by.into());
            let Some(shown) = self.meeting_mut(id) else {
                is_changed = true;
                self.meetings.push(Meeting {
                    id,
                    chat,
                    by,
                    plan: meeting_plan(&told.plan, offset),
                    line: Some(told.id.into()),
                    is_cancelled: told.is_cancelled,
                    is_reminded: false,
                });
                continue;
            };
            if !is_same_plan(&shown.plan, &told.plan, offset) {
                let plan = meeting_plan(&told.plan, offset);
                shown.is_reminded &= shown.plan.at == plan.at;
                shown.plan = plan;
                is_changed = true;
            }
            let now = (chat, by, told.is_cancelled);
            is_changed |= (shown.chat, shown.by, shown.is_cancelled) != now;
            (shown.chat, shown.by, shown.is_cancelled) = now;
        }
        is_changed
    }

    /// Whoever plans something that begins right away needs no reminder.
    fn is_close(&self, plan: &MeetingPlan) -> bool {
        plan.at <= self.now().plus_minutes(REMINDER)
    }

    /// Changes a meeting. Returns what it was before, to take it back.
    pub fn edit_meeting(
        &mut self,
        id: MeetingId,
        plan: MeetingPlan,
    ) -> Result<MeetingPlan, MeetingProblem> {
        if !self.can_change_meeting(id) {
            return Err(MeetingProblem::Closed);
        }
        let chat = self.meeting(id).ok_or(MeetingProblem::Closed)?.chat;
        let plan = self.check_meeting(chat, Some(id), plan)?;
        let is_reminded = self.is_close(&plan);
        let meeting = self.meeting_mut(id).ok_or(MeetingProblem::Closed)?;
        if meeting.plan.at != plan.at {
            meeting.is_reminded = is_reminded;
        }
        Ok(std::mem::replace(&mut meeting.plan, plan))
    }

    /// Takes back [`Self::edit_meeting`]. Another meeting may have the room by
    /// now, and then this one is without.
    pub fn restore_plan(&mut self, id: MeetingId, plan: MeetingPlan) -> bool {
        // A server changes nothing about a cancelled one, or into one that is over.
        let can_go_back = self.meeting(id).is_some() && plan.end() > self.now();
        if self.is_on_server() && !can_go_back {
            return false;
        }
        self.give_back(id, |meeting| {
            meeting.is_reminded &= meeting.plan.at == plan.at;
            let is_changed = meeting.plan != plan;
            meeting.plan = plan;
            is_changed
        })
    }

    fn give_back(&mut self, id: MeetingId, change: impl FnOnce(&mut Meeting) -> bool) -> bool {
        // A server refuses what is too late, or no longer one's own to say.
        let may = |it: &Meeting| self.can_write(it.chat) && self.may_decide(it);
        if self.is_on_server() && !self.any_meeting(id).is_some_and(may) {
            return false;
        }
        let Some(is_changed) = self.meeting_mut(id).map(change) else {
            return false;
        };
        let taken = self.any_meeting(id).and_then(|it| {
            let room = it.room?;
            (!self.is_room_free(room, &it.plan, Some(id))).then_some(room)
        });
        if let Some(meeting) = self.meeting_mut(id).filter(|_| taken.is_some()) {
            meeting.plan.room = None;
        }
        is_changed
    }

    pub fn cancel_meeting(&mut self, id: MeetingId) -> bool {
        if !self.can_change_meeting(id) {
            return false;
        }
        self.meeting_mut(id)
            .map(|meeting| meeting.is_cancelled = true)
            .is_some()
    }

    pub fn restore_meeting(&mut self, id: MeetingId) -> bool {
        self.give_back(id, |meeting| {
            std::mem::replace(&mut meeting.is_cancelled, false)
        })
    }

    /// Goes to a meeting: into its call, which begins with the first person. On a
    /// server that is a request, and this only tells of a call that this device is
    /// in already.
    pub fn join_meeting(&mut self, id: MeetingId) -> Option<CallId> {
        if self.is_on_server() {
            let call = self.my_call().filter(|call| call.meeting == Some(id));
            return call.map(|call| call.id);
        }
        if let Some(call) = self.meeting_call(id) {
            return self.join_call(call).then_some(call);
        }
        let meeting = self.meeting(id)?;
        let (chat, room) = (meeting.chat, meeting.room);
        let is_online = self.connection == Connection::Online;
        if !self.is_on(meeting) || !is_online {
            return None;
        }
        self.leave_call();
        let room = room.filter(|room| self.call_in_room(*room).is_none());
        let place = (Some(chat), room);
        let call = self.open_call(place, Some(id), (self.me, CallState::Running));
        self.meeting_mut(id)?.is_reminded = true;
        self.announce(call);
        self.wait_for_others(call);
        Some(call)
    }

    /// The meeting of the current member that has a room right now.
    pub(crate) fn meeting_now(&self, room: RoomId) -> Option<MeetingId> {
        let mut meetings = self.my_meetings().into_iter();
        let meeting = meetings.find(|it| it.room == Some(room) && self.is_on(it));
        meeting.map(|it| it.id)
    }

    // Reminders

    fn waits_to_remind(&self) -> impl Iterator<Item = &Meeting> {
        self.standing()
            .filter(|it| it.people.contains(&self.me) && !it.is_reminded)
    }

    /// When the reminders are due, and when nobody can join any more.
    pub(crate) fn meeting_times(&self) -> impl Iterator<Item = Moment> {
        let ends = self.standing().map(|it| it.end());
        let reminders = self
            .waits_to_remind()
            .map(|it| it.at.minus_minutes(REMINDER));
        reminders.chain(ends)
    }

    /// Nobody is reminded by a server while the application is closed, so it says
    /// after a start what is on.
    pub(crate) fn remind_again(&mut self) {
        if self.is_on_server() {
            for meeting in &mut self.meetings {
                meeting.is_reminded = false;
            }
        }
    }

    pub fn has_reminders(&self) -> bool {
        self.quiet_until(self.me).is_none() && self.waits_to_remind().any(|it| self.is_on(it))
    }

    /// Hands over the meetings that begin soon, each once. While the current
    /// member wants to be left alone they wait, at most until the meeting is
    /// over.
    pub fn take_reminders(&mut self) -> Vec<MeetingId> {
        if self.quiet_until(self.me).is_some() {
            return Vec::new();
        }
        let due = self.waits_to_remind().filter(|it| self.is_on(it));
        let due: Vec<MeetingId> = due.map(|it| it.id).collect();
        for id in &due {
            if let Some(meeting) = self.meeting_mut(*id) {
                meeting.is_reminded = true;
            }
        }
        // Whoever is in the call already knows.
        let mine = self.my_call().and_then(|call| call.meeting);
        due.into_iter().filter(|id| Some(*id) != mine).collect()
    }
}

stored! {
    struct Meeting { id, chat, by, plan, line, is_cancelled, is_reminded }
    struct MeetingPlan {
        title, at, minutes, people, room, note,
    } if (|it| it.minutes < LONGEST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorkClock, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const OPERATIONS: ConversationId = ConversationId(2);
    const RANI: MemberId = MemberId(2);
    const BROMO: RoomId = RoomId(3);

    fn plan(data: &Workspace, ahead: u32) -> MeetingPlan {
        MeetingPlan {
            title: "  Cek   rak ".into(),
            at: data.now().plus_minutes(ahead),
            minutes: 30,
            people: vec![RANI, MemberId(99)],
            room: Some(BROMO),
            note: " Bawa daftar rak. ".into(),
        }
    }

    fn wait(data: &mut Workspace, minutes: u32) {
        data.clock = WorkClock::starting_at(data.now().plus_minutes(minutes));
        data.follow_clock();
    }

    /// Without the ones in the sample data.
    fn workspace() -> Workspace {
        let mut data = mock::workspace();
        data.meetings.clear();
        data
    }

    #[test]
    fn a_plan_is_tidied_and_told_in_its_conversation() {
        let mut data = workspace();
        let id = data.plan_meeting(LAUNCH, plan(&data, 60)).expect("planned");
        let meeting = data.meeting(id).expect("it");
        assert_eq!(&*meeting.title, "Cek rak");
        assert_eq!(&*meeting.note, "Bawa daftar rak.");
        assert_eq!(meeting.people, [data.me(), RANI], "only who is in there");
        let last = data.conversation(LAUNCH).and_then(|it| it.messages.last());
        assert_eq!(
            last.and_then(|it| it.event.as_deref()),
            Some(&ChatLine::Meeting(id))
        );
        assert_eq!(data.my_meetings().len(), 1);
        assert_eq!(data.meetings_ahead(LAUNCH).len(), 1);
        assert_eq!(data.meetings_ahead(OPERATIONS).len(), 0);
    }

    #[test]
    fn a_plan_has_to_make_sense() {
        let mut data = workspace();
        let good = plan(&data, 60);
        let blank = MeetingPlan {
            title: "  ".into(),
            ..good.clone()
        };
        let long = MeetingPlan {
            title: "a".repeat(limits::MEETING_TITLE + 1).into(),
            ..good.clone()
        };
        let wordy = MeetingPlan {
            note: "a".repeat(limits::MEETING_NOTE + 1).into(),
            ..good.clone()
        };
        assert_eq!(i64::from(MOST_AHEAD), limits::LATER_DAYS);
        let far = plan(&data, MOST_AHEAD * 24 * 60 + 1);
        let past = MeetingPlan {
            at: Moment::new(data.now().day(), 8, 0),
            ..good.clone()
        };
        for (plan, problem) in [
            (blank, MeetingProblem::NoTitle),
            (long, MeetingProblem::LongTitle),
            (wordy, MeetingProblem::LongNote),
            (far, MeetingProblem::TooFar),
            (past, MeetingProblem::Past),
        ] {
            assert_eq!(data.plan_meeting(LAUNCH, plan), Err(problem));
        }
        let news = ConversationId(5);
        let closed = data.plan_meeting(news, good.clone());
        assert_eq!(closed, Err(MeetingProblem::Closed));

        data.plan_meeting(LAUNCH, good.clone()).expect("planned");
        let same = data.plan_meeting(OPERATIONS, good.clone());
        assert_eq!(same, Err(MeetingProblem::RoomTaken));
        assert_eq!(data.meeting_rooms(&good, None)[2], (BROMO, false));
        let after = MeetingPlan {
            at: good.end(),
            ..good
        };
        assert!(data.plan_meeting(OPERATIONS, after).is_ok());
    }

    #[test]
    fn a_change_and_a_cancellation_can_be_taken_back_in_any_order() {
        let mut data = workspace();
        let id = data.plan_meeting(LAUNCH, plan(&data, 60)).expect("planned");
        let later = MeetingPlan {
            at: data.now().plus_minutes(180),
            title: "Cek rak lagi".into(),
            ..plan(&data, 60)
        };
        let before = data.edit_meeting(id, later).expect("changed");
        assert!(data.cancel_meeting(id));
        assert!(data.meeting(id).is_none() && data.my_meetings().is_empty());
        assert!(!data.can_join_meeting(id));

        assert!(data.restore_plan(id, before));
        assert!(data.meeting(id).is_none(), "still cancelled");
        assert!(data.restore_meeting(id) && !data.restore_meeting(id));
        assert_eq!(&*data.meeting(id).expect("it").title, "Cek rak");
    }

    #[test]
    fn a_meeting_that_returns_does_not_push_another_out_of_its_room() {
        let mut data = workspace();
        let first = data.plan_meeting(LAUNCH, plan(&data, 60)).expect("planned");
        data.cancel_meeting(first);
        let second = data.plan_meeting(LAUNCH, plan(&data, 60)).expect("planned");
        data.restore_meeting(first);
        assert_eq!(data.meeting(first).expect("it").room, None);
        assert_eq!(data.meeting(second).expect("it").room, Some(BROMO));
    }

    #[test]
    fn only_whoever_planned_it_changes_a_meeting() {
        let mut data = workspace();
        let id = data.add_meeting(LAUNCH, RANI, plan(&data, 60));
        assert!(!data.can_change_meeting(id) && !data.cancel_meeting(id));
        let change = data.edit_meeting(id, plan(&data, 90));
        assert_eq!(change, Err(MeetingProblem::Closed));
    }

    #[test]
    fn a_meeting_of_someone_who_left_can_still_be_cancelled() {
        let mut data = workspace();
        let id = data.add_meeting(LAUNCH, RANI, plan(&data, 60));
        assert!(!data.can_change_meeting(id));
        data.deactivate(RANI).expect("they leave");
        assert!(data.cancel_meeting(id));
    }

    #[test]
    fn a_meeting_of_someone_who_left_the_channel_is_not_stuck() {
        let mut data = workspace();
        let id = data.add_meeting(LAUNCH, RANI, plan(&data, 60));
        data.remove_person(LAUNCH, RANI).expect("removed");
        assert!(data.cancel_meeting(id));
    }

    #[test]
    fn a_reminder_comes_once_and_ten_minutes_before() {
        let mut data = workspace();
        let id = data.plan_meeting(LAUNCH, plan(&data, 60)).expect("planned");
        data.members[2].quiet_until = None;
        assert!(data.next_wake() <= 50);
        wait(&mut data, 49);
        assert!(!data.has_reminders());
        assert_eq!(data.next_wake(), 1);
        wait(&mut data, 1);
        assert!(data.has_reminders());
        assert_eq!(data.take_reminders(), [id]);
        assert_eq!(data.take_reminders(), []);

        let later = plan(&data, 60);
        data.edit_meeting(id, later).expect("moved");
        wait(&mut data, 50);
        assert_eq!(data.take_reminders(), [id], "the new time counts");
    }

    #[test]
    fn the_reminder_of_a_meeting_after_midnight_comes_the_day_before() {
        let mut data = workspace();
        let midnight = Moment::new(data.now().day() + 1, 0, 0);
        for minute in [0, 5] {
            let night = MeetingPlan {
                at: midnight.plus_minutes(minute),
                ..plan(&data, 60)
            };
            let id = data.plan_meeting(LAUNCH, night).expect("planned");
            let due = midnight.minus_minutes(REMINDER - minute);
            assert!(data.meeting_times().any(|it| it == due));
            data.cancel_meeting(id);
        }
    }

    #[test]
    fn a_reminder_waits_until_someone_may_be_disturbed() {
        let mut data = workspace();
        let id = data.plan_meeting(LAUNCH, plan(&data, 30)).expect("planned");
        data.set_quiet(data.now().plus_minutes(35));
        wait(&mut data, 25);
        assert!(!data.has_reminders() && data.take_reminders().is_empty());
        wait(&mut data, 10);
        assert_eq!(data.take_reminders(), [id]);

        let next = data.plan_meeting(LAUNCH, plan(&data, 60)).expect("planned");
        data.set_quiet(data.now().plus_minutes(200));
        wait(&mut data, 200);
        assert!(data.take_reminders().is_empty(), "{next:?} is over");
    }

    #[test]
    fn a_meeting_is_the_call_in_its_room() {
        let mut data = workspace();
        let id = data.plan_meeting(LAUNCH, plan(&data, 60)).expect("planned");
        assert!(!data.can_join_meeting(id) && data.join_meeting(id).is_none());
        wait(&mut data, 55);
        assert!(data.can_join_meeting(id));
        let call = data.enter_room(BROMO).expect("a call");
        assert_eq!(data.meeting_call(id), Some(call));
        assert!(!data.can_join_meeting(id), "there already");
        assert_eq!(data.call_title(call).as_deref(), Some("Cek rak"));
        assert!(data.let_one_join());
        assert_eq!(data.speakers(), [RANI], "only who is invited");
        assert_eq!(data.take_reminders(), []);

        data.leave_call();
        assert!(data.can_join_meeting(id), "it is not over yet");
        assert_ne!(data.join_meeting(id), Some(call));
    }

    #[test]
    fn a_meeting_goes_out_of_sight_with_its_conversation() {
        let mut data = workspace();
        let id = data.plan_meeting(LAUNCH, plan(&data, 60)).expect("planned");
        if let Some(chat) = data.conversation_mut(LAUNCH) {
            chat.is_archived = true;
        }
        assert!(data.meeting(id).is_none() && data.my_meetings().is_empty());
        wait(&mut data, 50);
        assert!(!data.has_reminders());
    }
}
