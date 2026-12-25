//! Calls and meetings while everything around them changes.

use std::collections::HashSet;

use inupm_domain::{
    Call, CallEnd, CallState, ChatChange, Connection, ConversationId, MeetingId, MeetingPlan,
    MemberId, Presence, RoomId, StaffChange, Workspace, WorkspaceId, mock,
};

/// Numbers that look random and are the same in every run (`SplitMix64`).
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut it = self.0;
        it = (it ^ (it >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        it = (it ^ (it >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((it ^ (it >> 31)) % sides.max(1) as u64).expect("a small number")
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        let ix = self.roll(from.len());
        from.get(ix).cloned()
    }
}

struct Walk {
    data: Workspace,
    dice: Dice,
    chats: Vec<ChatChange>,
    staff: Vec<StaffChange>,
    plans: Vec<(MeetingId, MeetingPlan)>,
    meetings: Vec<MeetingId>,
}

impl Walk {
    fn chat(&mut self) -> Option<ConversationId> {
        let all: Vec<_> = self.data.visible_conversations().map(|it| it.id).collect();
        self.dice.pick(&all)
    }

    fn person(&mut self) -> Option<MemberId> {
        let all: Vec<_> = self.data.members().iter().map(|it| it.id).collect();
        self.dice.pick(&all)
    }

    fn room(&mut self) -> RoomId {
        RoomId(1 + self.dice.roll(4) as u64)
    }

    fn call(&mut self) -> Option<&'static str> {
        let (chat, person, room) = (self.chat()?, self.person()?, self.room());
        let data = &mut self.data;
        Some(match self.dice.roll(13) {
            0 | 1 => {
                data.start_call(chat);
                "start"
            }
            2 => {
                data.pick_up();
                "pick up"
            }
            3 => {
                data.let_one_join();
                "come"
            }
            4 => {
                data.leave_call();
                "leave"
            }
            5 => {
                data.ring_by(person);
                "ring"
            }
            6 => {
                data.accept_call();
                "accept"
            }
            7 => {
                data.decline_call();
                "decline"
            }
            8 => {
                let id = data.incoming_call().or(data.my_call())?.id;
                data.stop_ringing(id);
                "give up"
            }
            9 => {
                data.enter_room(room);
                "enter"
            }
            10 => {
                data.leave_room(room);
                "leave room"
            }
            11 => {
                data.open_call_chat();
                "side chat"
            }
            _ => {
                let id = data.my_call()?.id;
                data.write_call_notes(id, "Catatan");
                data.toggle_sharing();
                data.toggle_mute();
                "notes"
            }
        })
    }

    fn manage(&mut self) -> Option<&'static str> {
        let (chat, person) = (self.chat()?, self.person()?);
        let change = match self.dice.roll(11) {
            0 => self.data.leave_chat(chat),
            1 => self.data.join_channel(chat),
            2 => {
                let is_archived = self.data.conversation(chat)?.is_archived;
                self.data.set_archived(chat, !is_archived)
            }
            3 => self.data.add_people(chat, &[person]),
            4 => self.data.remove_person(chat, person),
            5 | 6 => {
                let ix = self.dice.roll(self.chats.len());
                if ix < self.chats.len() {
                    let change = self.chats.remove(ix);
                    self.data.undo_chat_change(&change);
                }
                return Some("undo chat");
            }
            7 => {
                self.staff.extend(self.data.deactivate(person));
                return Some("deactivate");
            }
            8 => {
                let ix = self.dice.roll(self.staff.len());
                if ix < self.staff.len() {
                    let change = self.staff.remove(ix);
                    self.data.undo_staff_change(&change);
                }
                return Some("undo staff");
            }
            9 => {
                let all = [
                    Connection::Online,
                    Connection::Online,
                    Connection::Offline,
                    Connection::Failing,
                ];
                self.data.set_connection(self.dice.pick(&all)?);
                return Some("connection");
            }
            _ => {
                let all = [Presence::Open, Presence::Away, Presence::Focusing];
                self.data.set_my_presence(self.dice.pick(&all)?);
                return Some("presence");
            }
        };
        self.chats.extend(change);
        Some("chat")
    }

    fn meet(&mut self) -> Option<&'static str> {
        let (chat, person, room) = (self.chat()?, self.person()?, self.room());
        let ahead = u32::try_from(self.dice.roll(90)).expect("few");
        let plan = MeetingPlan {
            title: "Cek".into(),
            at: self.data.now().plus_minutes(ahead),
            minutes: 30,
            people: vec![person],
            room: (room.0 < 4).then_some(room),
            note: "".into(),
        };
        let id = self.dice.pick(&self.meetings);
        Some(match self.dice.roll(9) {
            0 | 1 => {
                self.meetings.extend(self.data.plan_meeting(chat, plan));
                "plan"
            }
            2 => {
                let old = self.data.edit_meeting(id?, plan).ok()?;
                self.plans.push((id?, old));
                "edit"
            }
            3 => {
                self.data.cancel_meeting(id?);
                "cancel"
            }
            4 => {
                self.data.restore_meeting(id?);
                "restore"
            }
            5 => {
                let ix = self.dice.roll(self.plans.len());
                if ix < self.plans.len() {
                    let (id, plan) = self.plans.remove(ix);
                    self.data.restore_plan(id, plan);
                }
                "undo plan"
            }
            6 => {
                self.data.join_meeting(id?);
                "join meeting"
            }
            7 => {
                mock::skip(&mut self.data, ahead);
                "wait"
            }
            _ => {
                for id in self.data.take_reminders() {
                    assert!(self.data.meeting(id).is_some());
                }
                "remind"
            }
        })
    }

    fn check(&self, what: &str) {
        let data = &self.data;
        let mut busy = HashSet::new();
        if data.connection() == Connection::Offline {
            let is_quiet = data.my_call().is_none() && data.incoming_call().is_none();
            assert!(is_quiet, "{what}: a call without a connection");
        }
        if let Some(call) = data.my_call() {
            let chat = call.chat;
            assert!(
                chat.is_none_or(|it| data.can_write(it)),
                "{what}: in a call without its conversation"
            );
            let members = chat.and_then(|it| data.conversation(it));
            let members = members.map(|it| &it.members);
            for caller in &call.people {
                assert!(data.is_active(caller.member), "{what}: a former member");
                assert!(
                    members.is_none_or(|it| it.contains(&caller.member)),
                    "{what}: someone from outside"
                );
                assert!(busy.insert(caller.member), "{what}: twice in a call");
            }
            assert!(!call.is_over());
            if call.is_running() {
                assert!(call.started <= data.now());
            }
            if let Some(path) = call.path() {
                assert!(data.message_at(path).is_some(), "{what}: the line is gone");
            }
        }
        if let Some(call) = data.incoming_call() {
            assert!(data.is_active(call.by), "{what}: a former member calls");
            assert!(
                data.seated().iter().all(|(who, _)| *who != call.by),
                "{what}: calls while they talk"
            );
        }
        let seated = data.seated();
        let people: HashSet<_> = seated.iter().map(|(who, _)| *who).collect();
        assert_eq!(people.len(), seated.len(), "{what}: in two rooms");
        for (who, _) in seated {
            assert!(data.is_active(who), "{what}: a former member sits there");
        }
        for (ix, id) in self.meetings.iter().enumerate() {
            let Some(one) = data.any_meeting(*id).filter(|it| !it.is_cancelled) else {
                continue;
            };
            for other in &self.meetings[ix + 1..] {
                let Some(other) = data.any_meeting(*other).filter(|it| !it.is_cancelled) else {
                    continue;
                };
                let is_apart = one.end() <= other.at || other.end() <= one.at;
                assert!(
                    one.room.is_none() || one.room != other.room || is_apart,
                    "{what}: two meetings in one room"
                );
            }
        }
    }
}

#[test]
fn calls_keep_their_promises_whatever_happens() {
    for seed in 0..500 {
        let mut walk = Walk {
            data: mock::workspace(),
            dice: Dice(seed),
            chats: Vec::new(),
            staff: Vec::new(),
            plans: Vec::new(),
            meetings: Vec::new(),
        };
        let mut trail = Vec::new();
        for _ in 0..80 {
            let what = match walk.dice.roll(10) {
                0..5 => walk.call(),
                5..8 => walk.manage(),
                _ => walk.meet(),
            };
            trail.extend(what);
            let first = trail.len().saturating_sub(6);
            walk.check(&format!("seed {seed}, {:?}", &trail[first..]));
        }
        // Once all is over nobody goes on looking busy.
        walk.data.decline_call();
        walk.data.leave_call();
        let me = walk.data.member(walk.data.me()).expect("me");
        assert_ne!(me.presence, Presence::InConversation, "seed {seed}");
        for person in walk.data.members() {
            let is_talking = person.presence == Presence::InConversation;
            assert!(
                !is_talking || walk.data.seated().iter().any(|(who, _)| *who == person.id),
                "seed {seed}: {} looks busy",
                person.name
            );
        }
    }
}

const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
const RANI: MemberId = MemberId(2);
/// Sits in the call of the launch.
const YOHANES: MemberId = MemberId(4);

#[test]
fn a_call_that_rings_does_not_outlive_the_workspace_on_screen() {
    let mut data = mock::workspace();
    let here = data.id();
    let id = data.ring_by(RANI).expect("she calls");
    assert!(data.switch_workspace(WorkspaceId(1)) || data.switch_workspace(WorkspaceId(2)));
    assert!(data.switch_workspace(here));
    assert!(data.incoming_call().is_none(), "she gave up long ago");
    let state = data.call(id).map(|call| call.state);
    assert_eq!(state, Some(CallState::Over(CallEnd::Unanswered)));

    let id = data.ring_by(RANI).expect("she calls again");
    data.sign_out();
    assert!(mock::sign_in(&mut data, mock::ACCOUNT));
    assert!(data.call(id).is_some_and(Call::is_over));
}

#[test]
fn whoever_talks_already_does_not_call_and_does_not_promise_it() {
    let mut data = mock::workspace();
    let chat = data.start_chat(&[YOHANES]).expect("a chat");
    assert_eq!(data.ring_by(YOHANES), None);
    data.post(chat, "Tolong telepon balik");
    let cue = data.take_cue().expect("something to answer");
    assert!(data.answer_cue(cue));
    assert_eq!(data.take_callback(), None);
    let last = data.conversation(chat).and_then(|it| it.messages.last());
    assert!(last.is_some_and(|it| it.body.contains("panggilan lain")));
}

#[test]
fn someone_whose_work_ends_is_not_called_any_more() {
    let mut data = mock::workspace();
    let chat = data.direct_with(RANI).expect("a chat");
    let id = data.start_call(chat).expect("it rings");
    data.deactivate(RANI).expect("gone");
    assert!(data.my_call().is_none());
    assert!(data.call(id).is_some_and(Call::is_over));
}

#[test]
fn whoever_is_taken_out_of_a_channel_leaves_its_call() {
    let mut data = mock::workspace();
    data.start_call(LAUNCH).expect("a call");
    let is_there = |data: &Workspace| {
        let call = data.my_call().expect("it goes on");
        call.caller(YOHANES).is_some()
    };
    assert!(is_there(&data));
    data.remove_person(LAUNCH, YOHANES).expect("removed");
    assert!(!is_there(&data));
}

#[test]
fn taking_back_that_one_joined_ends_the_call_there() {
    let mut data = mock::workspace();
    let open = data
        .visible_conversations()
        .find(|it| it.is_channel() && !it.is_archived && !data.is_in(it));
    let open = open.map(|it| it.id).expect("a channel to join");
    let change = data.join_channel(open).expect("joined");
    data.start_call(open).expect("a call");
    assert!(data.undo_chat_change(&change));
    assert!(data.my_call().is_none());
}

#[test]
fn a_cancelled_meeting_brings_nobody_who_was_not_asked() {
    let mut data = mock::workspace();
    let plan = MeetingPlan {
        title: "Berdua".into(),
        at: data.now(),
        minutes: 30,
        people: vec![RANI],
        room: None,
        note: "".into(),
    };
    let id = data.plan_meeting(OPERATIONS, plan).expect("planned");
    data.join_meeting(id).expect("its call");
    assert!(data.cancel_meeting(id));
    while data.let_one_join() {}
    let call = data.my_call().expect("the call");
    assert!(
        call.people
            .iter()
            .all(|it| it.member == data.me() || it.member == RANI)
    );
}

#[test]
fn the_end_of_a_meeting_is_noticed() {
    let mut data = mock::workspace();
    let meeting = data.meetings_ahead(LAUNCH)[0].clone();
    let left = meeting.at.minutes_since(data.now());
    mock::skip(&mut data, left + 36);
    assert_eq!(data.take_reminders(), [meeting.id]);
    assert!(data.can_join_meeting(meeting.id));
    // Nothing else tells the window that the way in is closed.
    assert!(data.next_wake() <= meeting.minutes - 36);
}

#[test]
fn a_lost_connection_ends_what_needs_one() {
    let mut data = mock::workspace();
    let way = data.member(data.me()).expect("me").presence;
    let id = data.start_call(OPERATIONS).expect("a call");
    assert!(data.let_one_join());
    // A server that only refuses messages is still there.
    data.set_connection(Connection::Failing);
    assert!(data.my_call().is_some() && !data.take_lost_call());
    assert!(data.set_connection(Connection::Offline));
    assert!(data.my_call().is_none());
    let state = data.call(id).map(|call| call.state);
    assert_eq!(state, Some(CallState::Over(CallEnd::Talked)));
    assert_eq!(data.member(data.me()).expect("me").presence, way);
    // Told once, and nothing leads back until the connection returns.
    assert!(data.take_lost_call() && !data.take_lost_call());
    assert!(data.start_call(OPERATIONS).is_none() && data.enter_room(RoomId(2)).is_none());
    data.set_connection(Connection::Online);
    assert!(data.start_call(OPERATIONS).is_some());
}

#[test]
fn a_call_of_others_goes_on_without_whoever_is_offline() {
    let mut data = mock::workspace();
    let id = data.call_in_chat(LAUNCH).expect("others talk there").id;
    let people = data.call(id).expect("there").people.len();
    assert!(people > 1);
    assert!(data.join_call(id));
    data.set_connection(Connection::Offline);
    let call = data.call(id).expect("there");
    assert!(call.is_running() && call.people.len() == people);
    assert!(!data.can_join_call(id) && !data.join_call(id));
    assert_eq!(data.start_call(LAUNCH), None);
    data.set_connection(Connection::Online);
    assert!(data.can_join_call(id) && data.join_call(id));
}

#[test]
fn what_rings_stops_with_the_connection() {
    let mut data = mock::workspace();
    let chat = data.direct_with(RANI).expect("a chat");
    let id = data.ring_by(RANI).expect("she calls");
    data.set_connection(Connection::Offline);
    assert!(data.incoming_call().is_none() && data.take_lost_call());
    let state = |data: &Workspace, id| data.call(id).map(|call: &Call| call.state);
    let unanswered = Some(CallState::Over(CallEnd::Unanswered));
    assert_eq!(state(&data, id), unanswered);
    // A missed call is news.
    assert!(data.conversation(chat).expect("a chat").is_unread());
    assert_eq!(data.ring_by(RANI), None);
    data.set_connection(Connection::Online);
    let id = data.start_call(chat).expect("it rings");
    data.set_connection(Connection::Offline);
    assert_eq!(state(&data, id), unanswered);
    // Without a call there is nothing to tell.
    assert!(data.take_lost_call());
    data.set_connection(Connection::Online);
    data.set_connection(Connection::Offline);
    assert!(!data.take_lost_call());
}

#[test]
fn a_meeting_waits_for_the_connection() {
    let mut data = mock::workspace();
    let meeting = data.meetings_ahead(LAUNCH)[0].clone();
    let left = meeting.at.minutes_since(data.now());
    mock::skip(&mut data, left + 1);
    let first = data.join_meeting(meeting.id).expect("its call");
    data.set_connection(Connection::Offline);
    assert!(data.call(first).is_some_and(Call::is_over));
    assert!(!data.can_join_meeting(meeting.id) && data.is_meeting_open(meeting.id));
    assert_eq!(data.join_meeting(meeting.id), None);
    data.set_connection(Connection::Online);
    assert!(data.can_join_meeting(meeting.id));
    assert!(data.join_meeting(meeting.id).is_some_and(|id| id != first));
}
