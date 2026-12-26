//! Meetings that people plan in a conversation. Joining one is the same call as
//! any other, see [`crate::Call`].

use crate::codec::stored;
use inupm_protocol::Capability;
use std::sync::Arc;

use crate::{
    CallId, CallState, ChatLine, Connection, Conversation, ConversationId, MeetingId, MemberId,
    MessageId, Moment, Permission, RoomId, RoomKind, Workspace,
};

/// The minutes a meeting can take.
pub const LENGTHS: [u32; 6] = [15, 30, 45, 60, 90, 120];
/// How many minutes before a meeting people hear of it.
pub const REMINDER: u32 = 10;
const LONGEST_TITLE: usize = 80;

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
    /// It would begin in the past.
    Past,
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
    pub(crate) call: Option<CallId>,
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
    /// Once they no longer work here, whoever looks after the channel or the
    /// members does it instead.
    pub fn can_change_meeting(&self, id: MeetingId) -> bool {
        let now = self.now();
        let meeting = self.meeting(id);
        meeting.is_some_and(|it| {
            let is_mine = it.by == self.me || !self.is_active(it.by) && self.stands_in(it.chat);
            is_mine && it.end() > now
        })
    }

    fn stands_in(&self, chat: ConversationId) -> bool {
        let chat = self.conversation(chat);
        self.may(Permission::ManageMembers) || chat.is_some_and(|chat| self.can_manage(chat))
    }

    /// Whether the current member can go there now.
    pub fn can_join_meeting(&self, id: MeetingId) -> bool {
        let can_go = match self.meeting_call(id) {
            Some(call) => self.can_join_call(call),
            None => self.connection == Connection::Online,
        };
        can_go && self.is_meeting_open(id)
    }

    /// Whether people go there: from the reminder on until its end, or as long
    /// as they still talk. Without a connection the way in waits.
    pub fn is_meeting_open(&self, id: MeetingId) -> bool {
        self.meeting(id)
            .is_some_and(|it| self.is_on(it) || self.meeting_call(it.id).is_some())
            && self.my_call().is_none_or(|call| call.meeting != Some(id))
    }

    fn is_on(&self, meeting: &Meeting) -> bool {
        let now = self.now();
        meeting.at <= now.plus_minutes(REMINDER) && now < meeting.end()
    }

    /// The call of a meeting while it runs.
    pub fn meeting_call(&self, id: MeetingId) -> Option<CallId> {
        let call = self.call(self.any_meeting(id)?.call?)?;
        call.is_running().then_some(call.id)
    }

    /// The rooms of the office that a meeting can take, and whether each is
    /// free at that time.
    pub fn meeting_rooms(&self, plan: &MeetingPlan, id: Option<MeetingId>) -> Vec<(RoomId, bool)> {
        let rooms = self.floor.rooms.iter();
        let rooms = rooms.filter(|room| room.kind == RoomKind::Meeting);
        rooms
            .map(|room| (room.id, self.is_room_free(room.id, plan, id)))
            .collect()
    }

    /// Also counts meetings in conversations that the current member cannot
    /// see. The room is taken all the same.
    fn is_room_free(&self, room: RoomId, plan: &MeetingPlan, except: Option<MeetingId>) -> bool {
        !self.meetings.iter().any(|it| {
            !it.is_cancelled && Some(it.id) != except && it.room == Some(room) && it.overlaps(plan)
        })
    }

    fn check_meeting(
        &self,
        chat: ConversationId,
        id: Option<MeetingId>,
        mut plan: MeetingPlan,
    ) -> Result<MeetingPlan, MeetingProblem> {
        let title = plan.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Err(MeetingProblem::NoTitle);
        }
        if title.chars().count() > LONGEST_TITLE {
            return Err(MeetingProblem::LongTitle);
        }
        let before = id.and_then(|id| self.meeting(id)).map(|it| it.at);
        if plan.at < self.now() && before != Some(plan.at) {
            return Err(MeetingProblem::Past);
        }
        if let Some(room) = plan.room
            && !self.is_room_free(room, &plan, id)
        {
            return Err(MeetingProblem::RoomTaken);
        }
        plan.title = title.into();
        plan.note = plan.note.trim().into();
        let members = self
            .conversation(chat)
            .map_or_default(|it: &Conversation| it.members.clone());
        let by = id
            .and_then(|id| self.meeting(id))
            .map_or(self.me, |it| it.by);
        plan.people.retain(|it| members.contains(it) && *it != by);
        plan.people.insert(0, by);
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
        let id = self.add_meeting(chat, self.me, plan);
        let line = self.tell(chat, ChatLine::Meeting(id));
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
        let is_reminded = self.is_close(&plan);
        self.meetings.push(Meeting {
            id,
            chat,
            by,
            plan,
            line: None,
            call: None,
            is_cancelled: false,
            is_reminded,
        });
        id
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
        self.give_back(id, |meeting| {
            meeting.is_reminded &= meeting.plan.at == plan.at;
            let is_changed = meeting.plan != plan;
            meeting.plan = plan;
            is_changed
        })
    }

    fn give_back(&mut self, id: MeetingId, change: impl FnOnce(&mut Meeting) -> bool) -> bool {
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

    /// Goes to a meeting: into its call, which begins with the first person.
    pub fn join_meeting(&mut self, id: MeetingId) -> Option<CallId> {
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
        self.meeting_mut(id)?.call = Some(call);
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
        let reminders = self.waits_to_remind().map(|it| {
            let day = Moment::new(it.at.day(), 0, 0);
            let minutes = it.at.minutes_since(day);
            match minutes.checked_sub(REMINDER) {
                Some(minutes) => day.plus_minutes(minutes),
                None => day,
            }
        });
        reminders.chain(ends)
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
    struct Meeting { id, chat, by, plan, line, call, is_cancelled, is_reminded }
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
            title: "a".repeat(LONGEST_TITLE + 1).into(),
            ..good.clone()
        };
        let past = MeetingPlan {
            at: Moment::new(data.now().day(), 8, 0),
            ..good.clone()
        };
        for (plan, problem) in [
            (blank, MeetingProblem::NoTitle),
            (long, MeetingProblem::LongTitle),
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
