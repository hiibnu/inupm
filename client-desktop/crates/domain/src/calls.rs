//! Calls. There is one rule for all of them, whether they start in a
//! conversation, at a planned meeting, or in a room of the office: a meeting
//! room and the call in it are the same thing. Here they are only played, without
//! sound or picture. Those of a server are in `served.rs`.

mod others;
mod served;

use inupm_protocol::Capability;

pub use served::CallerFacts;
pub(crate) use served::Served;

use crate::codec::stored;
use crate::{
    CallId, ChatLine, Connection, ConversationId, ConversationKind, DocHome, DocId, DraftPlace,
    MeetingId, MemberId, MessageId, MessagePath, Moment, Presence, ReactionKind, RoomId, RoomKind,
    SendPlace, TaskId, Workspace,
};

/// How many colleagues come to a talk that nobody planned.
const COMING: usize = 2;
const COMING_TO_MEETING: usize = 3;
/// What a message says that asks for a call.
const CALL_ME: [&str; 9] = [
    "telepon saya",
    "telpon saya",
    "telepon balik",
    "telpon balik",
    "panggil saya",
    "panggil balik",
    "hubungi saya",
    "call me",
    "call back",
];

/// Whether a message asks a colleague to call.
pub(crate) fn asks_for_call(text: &str) -> bool {
    let text = text.to_lowercase();
    CALL_ME.iter().any(|words| text.contains(words))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallEnd {
    Talked,
    /// Nobody picked up, or the caller gave up.
    Unanswered,
    Declined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    /// The current member waits until the other one picks up.
    Ringing,
    /// Someone calls the current member.
    Coming,
    Running,
    Over(CallEnd),
}

/// Someone in a call.
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
#[derive(Clone, Debug)]
pub struct Caller {
    pub member: MemberId,
    pub is_muted: bool,
    pub has_camera: bool,
    pub has_hand_up: bool,
    /// Only known on a server. See [`Workspace::speakers`].
    pub is_speaking: bool,
    /// Shown for a moment.
    pub reaction: Option<ReactionKind>,
    /// What they told others before the call.
    pub(crate) before: Option<Presence>,
}

impl Caller {
    fn new(member: MemberId) -> Self {
        Self {
            member,
            is_muted: false,
            has_camera: false,
            has_hand_up: false,
            is_speaking: false,
            reaction: None,
            before: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Call {
    pub id: CallId,
    /// A room of the office can be without a conversation.
    pub chat: Option<ConversationId>,
    pub room: Option<RoomId>,
    pub meeting: Option<MeetingId>,
    pub by: MemberId,
    pub state: CallState,
    /// When people could talk, or when it rang.
    pub started: Moment,
    pub ended: Option<Moment>,
    /// Whoever is in it now, in the order they came.
    pub people: Vec<Caller>,
    /// Everyone who was in it at some time.
    pub guests: Vec<MemberId>,
    /// Its line in the conversation. The replies to it are the chat of the
    /// call.
    pub line: Option<MessageId>,
    pub sharing: Option<MemberId>,
    pub(crate) notes: Option<DocId>,
    pub(crate) tasks: Vec<TaskId>,
    /// Whether colleagues may still come because the current member began it.
    pub(crate) is_awaited: bool,
}

impl Call {
    pub fn is_running(&self) -> bool {
        self.state == CallState::Running
    }

    pub fn is_over(&self) -> bool {
        matches!(self.state, CallState::Over(_))
    }

    pub fn caller(&self, member: MemberId) -> Option<&Caller> {
        self.people.iter().find(|it| it.member == member)
    }

    /// How long people have talked, or did.
    pub fn minutes(&self, now: Moment) -> u32 {
        self.ended.unwrap_or(now).minutes_since(self.started)
    }

    /// Where its chat is.
    pub fn path(&self) -> Option<MessagePath> {
        Some(MessagePath::in_chat(self.chat?, self.line?))
    }
}

impl Workspace {
    pub fn call(&self, id: CallId) -> Option<&Call> {
        self.calls.iter().find(|call| call.id == id)
    }

    fn call_mut(&mut self, id: CallId) -> Option<&mut Call> {
        self.calls.iter_mut().find(|call| call.id == id)
    }

    /// The call that the current member is in, or where they wait for an
    /// answer. On a server only if they are in it with this device.
    pub fn my_call(&self) -> Option<&Call> {
        let mut calls = self.calls.iter().rev();
        calls.find(|call| {
            matches!(call.state, CallState::Ringing | CallState::Running)
                && call.caller(self.me).is_some()
                && (!self.is_on_server() || self.seated_call() == Some(call.id))
        })
    }

    /// The call that rings for the current member.
    pub fn incoming_call(&self) -> Option<&Call> {
        let mut calls = self.calls.iter().rev();
        // On a computer alone nobody calls someone who wants to be left alone, and
        // without a connection nobody knows whether it still rings.
        let can_ring =
            !self.is_on_server() || self.can_reach_calls() && self.quiet_until(self.me).is_none();
        calls.find(|call| can_ring && call.state == CallState::Coming && !self.is_hushed(call.id))
    }

    /// The call that runs in a conversation, one's own first, and that of a
    /// meeting last.
    pub fn call_in_chat(&self, chat: ConversationId) -> Option<&Call> {
        let is_there = |call: &&Call| call.is_running() && call.chat == Some(chat);
        let mine = self.my_call().filter(is_there);
        let others = self.calls.iter().rev().filter(is_there);
        mine.or_else(|| others.min_by_key(|call| call.meeting.is_some()))
    }

    pub fn call_in_room(&self, room: RoomId) -> Option<&Call> {
        let mut calls = self.calls.iter();
        calls.find(|call| call.is_running() && call.room == Some(room))
    }

    /// Everyone in a call that has a room, with that room. They sit there in
    /// the office.
    pub fn seated(&self) -> Vec<(MemberId, RoomId)> {
        let calls = self.calls.iter().filter(|call| call.is_running());
        let rooms = calls.filter_map(|call| Some((call, call.room?)));
        rooms
            .flat_map(|(call, room)| call.people.iter().map(move |it| (it.member, room)))
            .collect()
    }

    pub(crate) fn is_talking(&self, member: MemberId) -> bool {
        let mut calls = self.calls.iter().filter(|call| !call.is_over());
        calls.any(|call| call.caller(member).is_some())
    }

    pub(crate) fn can_reach_calls(&self) -> bool {
        self.offers(Capability::Calls) && self.connection == Connection::Online
    }

    /// Whether the current member could call everyone in a conversation.
    pub fn can_call(&self, chat: ConversationId) -> bool {
        self.can_reach_calls() && self.can_post(chat)
    }

    /// Whether the current member could join a call that runs.
    pub fn can_join_call(&self, id: CallId) -> bool {
        let is_connected = if self.is_on_server() {
            self.can_reach_calls()
        } else {
            self.connection != Connection::Offline
        };
        is_connected
            && self.call(id).is_some_and(|call| {
                call.is_running() && call.chat.is_none_or(|chat| self.can_write(chat))
            })
    }

    /// Calls the other person of a chat, or opens a talk that everyone in a
    /// conversation can join. Joins the one that runs there already. On a server
    /// that is a request, and this only tells of a call that is one's own
    /// already.
    pub fn start_call(&mut self, chat: ConversationId) -> Option<CallId> {
        if let Some(call) = self.my_call().filter(|call| call.chat == Some(chat)) {
            return Some(call.id);
        }
        if self.is_on_server() {
            return None;
        }
        if let Some(id) = self.call_in_chat(chat).map(|call| call.id) {
            return self.join_call(id).then_some(id);
        }
        if !self.can_call(chat) {
            return None;
        }
        // Whoever is called rings here already.
        if self.incoming_call().is_some_and(|it| it.chat == Some(chat)) {
            return self.accept_call();
        }
        self.leave_call();
        let kind = self.conversation(chat)?.kind;
        let state = if matches!(kind, ConversationKind::Direct(_)) {
            CallState::Ringing
        } else {
            CallState::Running
        };
        let room = self.free_room_of(chat);
        let id = self.open_call((Some(chat), room), None, (self.me, state));
        self.announce(id);
        self.wait_for_others(id);
        Some(id)
    }

    fn free_room_of(&self, chat: ConversationId) -> Option<RoomId> {
        let mut rooms = self.floor.rooms.iter();
        let is_free = |id| self.call_in_room(id).is_none();
        let room = rooms.find(|room| {
            room.kind == RoomKind::Meeting && room.channel == Some(chat) && is_free(room.id)
        });
        room.map(|room| room.id)
    }

    pub(crate) fn wait_for_others(&mut self, id: CallId) {
        if let Some(call) = self.call_mut(id) {
            call.is_awaited = true;
        }
    }

    pub(crate) fn open_call(
        &mut self,
        (chat, room): (Option<ConversationId>, Option<RoomId>),
        meeting: Option<MeetingId>,
        (by, state): (MemberId, CallState),
    ) -> CallId {
        let id = CallId(self.next_keep());
        self.calls.push(Call {
            id,
            chat,
            room,
            meeting,
            by,
            state,
            started: self.now(),
            ended: None,
            people: Vec::new(),
            guests: Vec::new(),
            line: None,
            sharing: None,
            notes: None,
            tasks: Vec::new(),
            is_awaited: false,
        });
        self.come_in(id, by);
        id
    }

    /// Lets the conversation of a call tell about it, once.
    pub(crate) fn announce(&mut self, id: CallId) -> Option<MessagePath> {
        let call = self.call(id)?;
        if call.line.is_some() {
            return call.path();
        }
        let (chat, by) = (call.chat?, call.by);
        let line = self.tell_by(chat, by, ChatLine::Call(id));
        let call = self.call_mut(id)?;
        call.line = line;
        call.path()
    }

    /// Where the chat of the current member's call is. It begins with the first
    /// look at it if the call was only a visit to a room so far.
    pub fn open_call_chat(&mut self) -> Option<MessagePath> {
        let call = self.my_call()?;
        let (id, chat) = (call.id, call.chat?);
        if !self.can_write(chat) {
            return None;
        }
        self.announce(id)
    }

    /// Adds someone to a call. They tell everyone that they are talking once it
    /// runs.
    pub(crate) fn come_in(&mut self, id: CallId, member: MemberId) {
        let Some(call) = self.call_mut(id) else {
            return;
        };
        if call.caller(member).is_none() {
            call.people.push(Caller::new(member));
        }
        if !call.guests.contains(&member) {
            call.guests.push(member);
        }
        if !call.is_running() {
            return;
        }
        // A visit to a room becomes a talk with the second person.
        let is_talk = call.people.len() > 1;
        self.start_talking(id);
        if is_talk {
            self.announce(id);
        }
    }

    fn start_talking(&mut self, id: CallId) {
        let Some(ix) = self.calls.iter().position(|call| call.id == id) else {
            return;
        };
        for caller in &mut self.calls[ix].people {
            if caller.before.is_none()
                && let Some(&member) = self.member_ix.get(&caller.member)
            {
                let presence = &mut self.members[member].presence;
                caller.before = Some(*presence);
                *presence = Presence::InConversation;
            }
        }
    }

    /// Gives someone back what they told others before the call, unless they
    /// said something else in the meantime.
    fn stop_talking(&mut self, caller: &Caller) {
        let ix = self.member_ix.get(&caller.member);
        if let (Some(before), Some(&ix)) = (caller.before, ix) {
            let presence = &mut self.members[ix].presence;
            if *presence == Presence::InConversation {
                *presence = before;
            }
        }
    }

    /// Joins a call that runs. There is only one call at a time, so this leaves
    /// another one.
    pub fn join_call(&mut self, id: CallId) -> bool {
        if !self.can_join_call(id) {
            return false;
        }
        if self.my_call().is_some_and(|call| call.id == id) {
            return true;
        }
        if self.is_on_server() {
            return false;
        }
        self.leave_call();
        self.come_in(id, self.me);
        true
    }

    /// Goes into a room of the office. In a meeting room this is the call in it,
    /// which begins with the first person.
    pub fn enter_room(&mut self, room: RoomId) -> Option<CallId> {
        let place = self.floor.rooms.iter().find(|it| it.id == room)?;
        if place.kind != RoomKind::Meeting || self.connection == Connection::Offline {
            return None;
        }
        let channel = place.channel.filter(|chat| self.can_call(*chat));
        if let Some(call) = self.my_call().filter(|call| call.room == Some(room)) {
            return Some(call.id);
        }
        if let Some(id) = self.call_in_room(room).map(|call| call.id) {
            return self.join_call(id).then_some(id);
        }
        if let Some(meeting) = self.meeting_now(room) {
            return self.join_meeting(meeting);
        }
        // Whoever talks already takes the call along.
        let mine = self
            .my_call()
            .filter(|it| it.is_running() && it.room.is_none());
        if let Some(id) = mine.map(|call| call.id) {
            self.call_mut(id)?.room = Some(room);
            return Some(id);
        }
        self.leave_call();
        let place = (channel, Some(room));
        Some(self.open_call(place, None, (self.me, CallState::Running)))
    }

    /// Goes out of a room, which leaves the call in it.
    pub fn leave_room(&mut self, room: RoomId) -> bool {
        self.my_call().is_some_and(|call| call.room == Some(room)) && self.leave_call()
    }

    /// Leaves the call, or stops calling. A talk between two is over then, and
    /// so is one that the current member began. Any other goes on. On a server
    /// only this device gets up, see [`Workspace::call_seat`].
    pub fn leave_call(&mut self) -> bool {
        if self.is_on_server() {
            return self.give_up_seat();
        }
        let Some(call) = self.my_call() else {
            return false;
        };
        let (id, state) = (call.id, call.state);
        let ends = call.by == self.me || call.people.len() <= 2;
        if state == CallState::Ringing {
            self.end_call(id, CallEnd::Unanswered);
        } else if ends {
            self.end_call(id, CallEnd::Talked);
        } else {
            let me = self.me;
            let Some(call) = self.call_mut(id) else {
                return false;
            };
            call.sharing = call.sharing.filter(|it| *it != me);
            let ix = call.people.iter().position(|it| it.member == me);
            if let Some(caller) = ix.map(|ix| call.people.remove(ix)) {
                self.stop_talking(&caller);
            }
        }
        true
    }

    /// Nobody goes on talking in a conversation that they cannot write in.
    pub(crate) fn leave_call_in(&mut self, chat: ConversationId) {
        if self.my_call().is_some_and(|call| call.chat == Some(chat)) {
            self.leave_call();
        }
    }

    /// Whoever is no longer in a conversation is not in its call either.
    pub(crate) fn clear_calls_in(&mut self, chat: ConversationId) {
        if !self.can_write(chat) {
            self.leave_call_in(chat);
        }
        let Some(members) = self.conversation(chat).map(|it| &it.members) else {
            return;
        };
        let calls = self.calls.iter();
        let calls = calls.filter(|call| !call.is_over() && call.chat == Some(chat));
        let people = calls.flat_map(|call| &call.people).map(|it| it.member);
        let gone: Vec<_> = people.filter(|it| !members.contains(it)).collect();
        for member in gone {
            self.drop_from_calls(member);
        }
    }

    /// Leaves everything that needs the current member here: their call, and
    /// the one that rings for them. Says whether there was any.
    pub(crate) fn hang_up(&mut self) -> bool {
        let has_left = self.leave_call();
        if self.is_on_server() {
            return has_left;
        }
        let coming = self.incoming_call().map(|call| call.id);
        coming.is_some_and(|id| self.stop_ringing(id)) || has_left
    }

    /// Takes someone who no longer works here out of the call they are in, or
    /// ends the one that rings for them.
    pub(crate) fn drop_from_calls(&mut self, member: MemberId) {
        if self.is_on_server() {
            return;
        }
        if self.callee() == Some(member) {
            self.leave_call();
        }
        let calls = self.calls.iter();
        let mut calls = calls.filter(|call| !call.is_over());
        let Some(call) = calls.find(|call| call.caller(member).is_some()) else {
            return;
        };
        let id = call.id;
        if call.people.len() <= 2 {
            self.end_call(id, CallEnd::Talked);
            return;
        }
        let Some(call) = self.call_mut(id) else {
            return;
        };
        call.sharing = call.sharing.filter(|it| *it != member);
        let ix = call.people.iter().position(|it| it.member == member);
        if let Some(caller) = ix.map(|ix| call.people.remove(ix)) {
            self.stop_talking(&caller);
        }
    }

    fn end_call(&mut self, id: CallId, end: CallEnd) {
        let now = self.now();
        let Some(call) = self.call_mut(id) else {
            return;
        };
        call.state = CallState::Over(end);
        call.ended = Some(now);
        call.is_awaited = false;
        call.sharing = None;
        let people = std::mem::take(&mut call.people);
        let was_alone = call.guests.len() < 2 && call.notes.is_none() && call.tasks.is_empty();
        let path = call.path().filter(|_| was_alone && end == CallEnd::Talked);
        for caller in &people {
            self.stop_talking(caller);
        }
        // Nobody came and nothing came of it, so there is nothing to tell. What
        // someone began to write there needs the line.
        if let Some(path) = path
            && self
                .message_at(path)
                .is_some_and(|it| it.replies.is_empty())
            && self.draft(DraftPlace::Thread(path.chat, path.id)).is_none()
            && self
                .scheduled_for(SendPlace::thread(path.chat, path.id))
                .is_empty()
        {
            self.remove_line(path.chat, path.id);
            if let Some(call) = self.call_mut(id) {
                call.line = None;
            }
        }
    }

    /// Everyone who could be heard right now, without the current member and
    /// whoever is muted. On a server those who are heard.
    pub fn speakers(&self) -> Vec<MemberId> {
        let call = self.my_call().filter(|call| call.is_running());
        let people = call.map_or_default(|call| call.people.as_slice());
        let others = people.iter().filter(|it| it.member != self.me);
        let is_heard = |it: &&Caller| !it.is_muted && (it.is_speaking || !self.is_on_server());
        let others = others.filter(is_heard);
        others.map(|it| it.member).collect()
    }

    // In the call

    fn my_part(&mut self) -> Option<&mut Caller> {
        let (me, id) = (self.me, self.my_call()?.id);
        let mut people = self.call_mut(id)?.people.iter_mut();
        people.find(|it| it.member == me)
    }

    pub fn toggle_mute(&mut self) -> bool {
        self.my_part()
            .map(|me| me.is_muted = !me.is_muted)
            .is_some()
    }

    pub fn toggle_camera(&mut self) -> bool {
        self.my_part()
            .map(|me| me.has_camera = !me.has_camera)
            .is_some()
    }

    pub fn toggle_hand(&mut self) -> bool {
        self.my_part()
            .map(|me| me.has_hand_up = !me.has_hand_up)
            .is_some()
    }

    /// Shows a reaction above the current member, or takes it away.
    pub fn react_in_call(&mut self, kind: Option<ReactionKind>) -> bool {
        self.my_part().map(|me| me.reaction = kind).is_some()
    }

    /// Only one person can share a screen. Whoever starts takes over.
    pub fn toggle_sharing(&mut self) -> bool {
        let me = self.me;
        let id = self.my_call().filter(|it| it.is_running()).map(|it| it.id);
        let Some(call) = id.and_then(|id| self.call_mut(id)) else {
            return false;
        };
        call.sharing = (call.sharing != Some(me)).then_some(me);
        true
    }

    // What comes of it

    /// The notes of a call, while they exist.
    pub fn call_notes(&self, id: CallId) -> Option<DocId> {
        let notes = self.call(id)?.notes?;
        self.doc(notes).map(|doc| doc.id)
    }

    /// Whether the conversation of a call can hold its notes.
    pub fn can_note_call(&self, id: CallId) -> bool {
        let chat = self.call(id).and_then(|call| call.chat);
        let chat = chat.filter(|_| !self.is_on_server());
        chat.is_some_and(|chat| self.can_write_docs(DocHome::Channel(chat)))
    }

    /// Opens the notes of a call. The first look makes them.
    pub fn write_call_notes(&mut self, id: CallId, title: &str) -> Option<DocId> {
        if let Some(notes) = self.call_notes(id) {
            return Some(notes);
        }
        let home = DocHome::Channel(self.call(id)?.chat?);
        let notes = self.create_doc(home, title, "")?;
        self.call_mut(id)?.notes = Some(notes);
        self.announce(id);
        Some(notes)
    }

    /// The tasks that people noted during a call and that still exist.
    pub fn call_tasks(&self, id: CallId) -> impl Iterator<Item = TaskId> {
        let tasks = self.call(id).map_or_default(|call| call.tasks.as_slice());
        let tasks = tasks.iter().copied();
        tasks.filter(|id| self.task(*id).is_some())
    }

    pub fn note_call_task(&mut self, id: CallId, task: TaskId) {
        // Nobody else would understand the line of a private task, and the line
        // of a server holds no tasks.
        if self.is_on_server() || self.is_private_task(task) {
            return;
        }
        if let Some(call) = self.call_mut(id) {
            call.tasks.push(task);
            self.announce(id);
        }
    }
}

stored! {
    struct Call {
        id, chat, room, meeting, by, state, started, ended, people, guests, line, sharing, notes,
        tasks, is_awaited,
    }
    struct Caller {
        member, is_muted, has_camera, has_hand_up, reaction, before,
    } except { is_speaking = false }
}

stored! {
    enum CallState { Ringing, Coming, Running, Over(it) }
    enum CallEnd { Talked, Unanswered, Declined }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InboxReason, ProjectId, TaskDraft, WorkClock, mock};

    const LAUNCH: ConversationId = ConversationId(1);
    const OPERATIONS: ConversationId = ConversationId(2);
    const WITH_RANI: ConversationId = ConversationId(102);
    const RANI: MemberId = MemberId(2);
    const MERAPI: RoomId = RoomId(1);
    const RINJANI: RoomId = RoomId(2);
    const BROMO: RoomId = RoomId(3);

    fn presence(data: &Workspace, id: MemberId) -> Presence {
        data.member(id).expect("a member").presence
    }

    fn mine(data: &Workspace) -> &Call {
        data.my_call().expect("a call")
    }

    fn wait(data: &mut Workspace, minutes: u32) {
        data.clock = WorkClock::starting_at(data.now().plus_minutes(minutes));
    }

    #[test]
    fn a_call_rings_until_the_other_one_picks_up() {
        let mut data = mock::workspace();
        let id = data.start_call(WITH_RANI).expect("a call");
        assert_eq!(mine(&data).state, CallState::Ringing);
        assert_eq!(data.callee(), Some(RANI));
        assert_eq!(presence(&data, data.me()), Presence::Open, "not yet");

        assert!(data.pick_up());
        assert_eq!(presence(&data, data.me()), Presence::InConversation);
        assert_eq!(presence(&data, RANI), Presence::InConversation);
        assert_eq!(data.speakers(), [RANI]);

        wait(&mut data, 7);
        assert!(data.leave_call());
        let call = data.call(id).expect("it");
        assert_eq!(call.state, CallState::Over(CallEnd::Talked));
        assert_eq!(call.minutes(data.now()), 7);
        assert_eq!(call.guests, [data.me(), RANI]);
        assert_eq!(presence(&data, data.me()), Presence::Open);
        assert_eq!(presence(&data, RANI), Presence::Open);
        assert!(data.message_at(call.path().expect("a line")).is_some());
    }

    #[test]
    fn whoever_is_away_or_quiet_does_not_pick_up() {
        for member in [MemberId(5), MemberId(3), MemberId(4), MemberId(10)] {
            let mut data = mock::workspace();
            let chat = data.start_chat(&[member]).expect("a chat");
            let id = data.start_call(chat).expect("a call");
            assert!(!data.pick_up(), "{member:?}");
            assert!(data.stop_ringing(id));
            let state = data.call(id).map(|call| call.state);
            assert_eq!(state, Some(CallState::Over(CallEnd::Unanswered)));
            assert!(data.my_call().is_none());
            let chat = data.conversation(chat).expect("the chat");
            assert!(!chat.is_unread(), "one's own call is no news");
        }
    }

    #[test]
    fn a_call_without_a_room_comes_along() {
        let mut data = mock::workspace();
        let id = data.start_call(WITH_RANI);
        assert!(data.pick_up());
        assert_eq!(data.enter_room(BROMO), id);
        assert_eq!(data.seated().last(), Some(&(RANI, BROMO)));
        assert!(data.leave_room(BROMO) && data.my_call().is_none());
    }

    #[test]
    fn a_status_chosen_during_a_call_stays() {
        let mut data = mock::workspace();
        data.start_call(OPERATIONS);
        assert_eq!(presence(&data, data.me()), Presence::InConversation);
        data.set_my_presence(Presence::Focusing);
        data.leave_call();
        assert_eq!(presence(&data, data.me()), Presence::Focusing);
    }

    #[test]
    fn a_talk_in_a_channel_fills_up_one_by_one_and_ends_with_its_host() {
        let mut data = mock::workspace();
        data.start_call(OPERATIONS);
        assert_eq!(mine(&data).room, Some(RINJANI), "the room of the channel");
        assert!(data.awaits_others());
        assert!(data.let_one_join() && data.let_one_join());
        assert!(!data.let_one_join() && !data.awaits_others());
        let others = data.speakers();
        assert_eq!(others.len(), COMING);
        data.leave_call();
        assert!(data.call_in_chat(OPERATIONS).is_none());
        for id in others {
            assert_eq!(presence(&data, id), Presence::Open);
        }
    }

    #[test]
    fn a_talk_that_nobody_came_to_leaves_no_line() {
        let mut data = mock::workspace();
        let count = |data: &Workspace| data.conversation(OPERATIONS).expect("it").messages.len();
        let before = count(&data);
        data.start_call(OPERATIONS);
        assert_eq!(count(&data), before + 1);
        data.leave_call();
        assert_eq!(count(&data), before);

        let id = data.start_call(OPERATIONS).expect("a call");
        let path = data.open_call_chat().expect("its chat");
        data.reply(OPERATIONS, path.id, "Saya tunggu di sini.");
        data.leave_call();
        assert_eq!(count(&data), before + 1, "something was said");
        assert_eq!(data.call(id).and_then(Call::path), Some(path));
    }

    #[test]
    fn a_running_talk_can_be_joined_and_goes_on_without_the_guest() {
        let mut data = mock::workspace();
        let id = data.call_in_chat(LAUNCH).expect("colleagues talk").id;
        assert_eq!(data.start_call(LAUNCH), Some(id), "joins instead");
        assert_eq!(mine(&data).people.len(), 4);
        assert!(!data.awaits_others(), "it is not one's own");
        data.toggle_sharing();
        data.leave_call();
        let call = data.call_in_chat(LAUNCH).expect("it goes on");
        assert_eq!((call.people.len(), call.guests.len()), (3, 4));
        assert_eq!(call.sharing, None);
        assert_eq!(presence(&data, MemberId(4)), Presence::InConversation);
    }

    #[test]
    fn a_meeting_room_and_the_call_in_it_are_the_same() {
        let mut data = mock::workspace();
        let talk = data.call_in_chat(LAUNCH).map(|call| call.id);
        assert_eq!(data.enter_room(MERAPI), talk);
        assert_eq!(data.enter_room(MERAPI), talk, "once is enough");
        assert_eq!(mine(&data).people.len(), 4);

        assert!(!data.leave_room(BROMO), "that is another room");
        let next = data.enter_room(BROMO);
        assert_ne!(next, talk);
        assert_eq!(mine(&data).chat, None);
        assert_eq!(data.call_in_room(MERAPI).map(|it| it.people.len()), Some(3));
        assert!(data.leave_room(BROMO));
        assert!(data.my_call().is_none());

        assert_eq!(data.enter_room(RoomId(4)), None, "the quiet room");
        assert_eq!(data.enter_room(RoomId(5)), None, "the pantry");
    }

    #[test]
    fn a_visit_to_an_empty_room_tells_nobody_until_someone_comes() {
        let mut data = mock::workspace();
        let id = data.enter_room(RINJANI).expect("a call");
        assert_eq!(mine(&data).line, None);
        assert_eq!(data.seated().len(), 4);
        assert!(!data.awaits_others());
        data.come_in(id, RANI);
        assert!(mine(&data).line.is_some());
    }

    #[test]
    fn there_is_one_call_at_a_time() {
        let mut data = mock::workspace();
        let first = data.start_call(WITH_RANI).expect("a call");
        data.pick_up();
        let second = data.start_call(LAUNCH).expect("another");
        assert!(data.call(first).is_some_and(Call::is_over));
        assert_eq!(mine(&data).id, second);
        assert_eq!(presence(&data, data.me()), Presence::InConversation);
        data.leave_call();
        assert_eq!(presence(&data, data.me()), Presence::Open);
    }

    #[test]
    fn a_colleague_calls_back_only_when_that_is_welcome() {
        let mut data = mock::workspace();
        data.set_quiet(data.now().plus_minutes(30));
        assert_eq!(data.ring_by(RANI), None);
        data.end_quiet();
        assert!(data.ring_by(RANI).is_some());
        assert_eq!(data.ring_by(MemberId(6)), None, "one at a time");
        assert!(data.my_call().is_none(), "not before it is accepted");
        assert!(data.accept_call().is_some());
        assert_eq!(mine(&data).people.len(), 2);
        assert_eq!(data.ring_by(MemberId(6)), None, "talking already");
        data.leave_call();

        data.conversation_mut(WITH_RANI).expect("it").first_unread = None;
        data.ring_by(RANI);
        assert!(data.decline_call() && !data.decline_call());
        let id = data.ring_by(RANI).expect("again");
        assert!(data.stop_ringing(id));
        let chat = data.conversation(WITH_RANI).expect("the chat");
        let line = data.call(id).and_then(|call| call.line);
        assert_eq!(chat.first_unread, line, "a missed call is news");
        let missed = |data: &Workspace| {
            let items = data
                .inbox()
                .filter(|it| it.reason == InboxReason::MissedCall);
            items.map(|it| (it.from, it.is_read)).collect::<Vec<_>>()
        };
        assert_eq!(missed(&data), [(RANI, false)], "but not a declined one");
        assert_eq!(data.unread_mentions(WITH_RANI), 1);
        data.mark_read(WITH_RANI);
        assert_eq!(missed(&data), [(RANI, true)]);
    }

    #[test]
    fn asking_for_a_call_brings_one() {
        let mut data = mock::workspace();
        data.post(WITH_RANI, "Tolong telepon balik kalau sempat");
        let cue = data.take_cue().expect("something to answer");
        data.answer_cue(cue);
        assert_eq!(data.take_callback(), Some(RANI));
        assert_eq!(data.take_callback(), None);

        data.post(WITH_RANI, "Truk sudah sampai");
        let cue = data.take_cue().expect("something to answer");
        data.answer_cue(cue);
        assert_eq!(data.take_callback(), None);
    }

    #[test]
    fn what_someone_does_in_a_call_ends_with_it() {
        let mut data = mock::workspace();
        assert!(!data.toggle_mute() && !data.toggle_hand(), "no call");
        data.start_call(LAUNCH);
        data.toggle_mute();
        data.toggle_camera();
        data.toggle_hand();
        data.react_in_call(Some(ReactionKind::Agree));
        data.toggle_sharing();
        let (me, call) = (data.me(), mine(&data));
        let part = call.caller(me).expect("me");
        assert!(part.is_muted && part.has_camera && part.has_hand_up);
        assert!(part.reaction.is_some() && call.sharing == Some(me));
        data.react_in_call(None);
        data.leave_call();
        data.start_call(LAUNCH);
        let part = mine(&data).caller(me).expect("me");
        assert!(!part.is_muted && !part.has_camera && !part.has_hand_up);
    }

    #[test]
    fn notes_and_tasks_stay_with_the_call() {
        let mut data = mock::workspace();
        let id = data.start_call(OPERATIONS).expect("a call");
        assert!(data.can_note_call(id));
        let notes = data.write_call_notes(id, "Catatan").expect("notes");
        assert_eq!(data.write_call_notes(id, "Catatan"), Some(notes));
        let draft = TaskDraft {
            title: "Pesan kardus".into(),
            ..TaskDraft::blank(ProjectId(1), data.me())
        };
        let task = data.create_task(&draft).expect("a task");
        data.note_call_task(id, task);
        data.leave_call();
        assert!(data.call(id).is_some_and(|call| call.line.is_some()));
        assert_eq!(data.call_tasks(id).collect::<Vec<_>>(), [task]);
        data.delete_doc(notes);
        data.delete_task(task);
        assert_eq!(data.call_notes(id), None);
        assert_eq!(data.call_tasks(id).count(), 0);

        let direct = data.start_call(WITH_RANI).expect("a call");
        assert!(!data.can_note_call(direct), "two people have no documents");
    }

    #[test]
    fn nobody_calls_where_they_cannot_write() {
        let mut data = mock::workspace();
        assert_eq!(data.start_call(ConversationId(5)), None, "announcements");
        data.set_connection(Connection::Offline);
        assert_eq!(data.start_call(WITH_RANI), None);
        assert_eq!(data.enter_room(RINJANI), None);
        data.set_connection(Connection::Failing);
        let id = data.enter_room(RINJANI).expect("people sit there");
        assert_eq!(data.call(id).and_then(|call| call.chat), None);
    }
}
