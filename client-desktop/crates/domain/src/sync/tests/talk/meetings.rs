//! Sections 81 to 84 of the contract: meetings that people plan.

use inupm_protocol::{
    self as wire, CallPass, CallSeat, CallState, Command, RefusalReason, Timestamp, limits,
};

use super::{
    device::{Device, member},
    server::{Server, standing_meeting},
};
use crate::{
    ChannelDraft, ChannelSettings, ChatLine, Connection, ConversationId, MeetingId, MeetingPlan,
    MeetingProblem, MemberId, Posting, Workspace, clock::still, sync::UnsentPlace,
};

const RANI: u64 = 1;
const DEWI: u64 = 2;
/// Friday, 1 January 2027, at noon where they work.
const NOON: i64 = 1_798_779_600_000;

fn at(minutes: i64) {
    let time = Timestamp::from_unix_millis(NOON + minutes * 60_000);
    still::TIME.set(Some(time));
}

pub(super) struct Team {
    pub server: Server,
    pub rani: Device,
    pub dewi: Device,
    /// The second computer of Rani.
    pub laptop: Device,
    pub chat: ConversationId,
}

impl Team {
    pub fn new() -> Self {
        at(0);
        let mut server = Server::new(&[(RANI, "Rani"), (DEWI, "Dewi")], 10);
        let mut rani = Device::new(RANI, 1, &server);
        let draft = ChannelDraft {
            name: "toko".into(),
            is_private: true,
            members: vec![MemberId(DEWI)],
            ..ChannelDraft::default()
        };
        let chat = rani.act(|it| it.create_channel(&draft).expect("a free name"));
        rani.settle(&mut server);
        let mut team = Self {
            dewi: Device::new(DEWI, 2, &server),
            laptop: Device::new(RANI, 3, &server),
            server,
            rani,
            chat,
        };
        for device in team.devices() {
            device.root.set_connection(Connection::Online);
        }
        team.meet();
        team
    }

    fn devices(&mut self) -> [&mut Device; 3] {
        [&mut self.rani, &mut self.dewi, &mut self.laptop]
    }

    pub fn meet(&mut self) {
        for _ in 0..2 {
            for device in [&mut self.rani, &mut self.dewi, &mut self.laptop] {
                device.settle(&mut self.server);
            }
        }
    }

    fn plan(&mut self, ahead: u32) -> MeetingId {
        let plan = plan(&self.rani.root, "Cek rak", ahead);
        let chat = self.chat;
        let id = self.rani.act(|it| it.plan_meeting(chat, plan));
        id.expect("it makes sense")
    }

    /// More than a device holds after it.
    fn talk_on(&mut self) {
        for n in 0..15 {
            let chat = self.chat;
            self.dewi.act(|it| it.post(chat, &format!("kata {n}")));
        }
        self.meet();
    }
}

pub(super) fn plan(data: &Workspace, title: &str, ahead: u32) -> MeetingPlan {
    MeetingPlan {
        title: title.into(),
        at: data.now().plus_minutes(ahead),
        minutes: 30,
        people: vec![MemberId(DEWI), MemberId(DEWI), MemberId(99)],
        room: Some(crate::RoomId(3)),
        note: " Bawa daftar. ".into(),
    }
}

fn title(device: &Device, id: MeetingId) -> Option<&str> {
    device.root.meeting(id).map(|it| &*it.title)
}

#[test]
fn everyone_sees_what_was_planned_and_changed() {
    let mut team = Team::new();
    let id = team.plan(60);
    let known = team.rani.root.meeting(id).expect("at once").clone();
    assert_eq!(known.line.map(|it| it.0), Some(id.0), "named by its line");
    let last = team.rani.chat(team.chat).messages.last().expect("a line");
    assert_eq!(last.id.0, id.0);
    assert_eq!(last.event.as_deref(), Some(&ChatLine::Meeting(id)));
    team.meet();
    for device in team.devices() {
        let meeting = device.root.meeting(id).expect("everywhere");
        assert_eq!(meeting.plan, known.plan);
        assert_eq!(meeting.people, [MemberId(RANI), MemberId(DEWI)]);
        assert_eq!((&*meeting.note, meeting.room), ("Bawa daftar.", None));
        assert_eq!(device.root.my_meetings().len(), 1);
        let last = device.root.conversation(meeting.chat).expect("in sight");
        let last = last.messages.last().expect("a line");
        assert_eq!(last.event.as_deref(), Some(&ChatLine::Meeting(id)));
    }
    assert!(!team.dewi.root.can_change_meeting(id));

    let later = plan(&team.rani.root, "Cek gudang", 90);
    let before = team.rani.act(|it| it.edit_meeting(id, later));
    let before = before.expect("one's own");
    team.meet();
    assert_eq!(title(&team.dewi, id), Some("Cek gudang"));
    assert!(team.rani.act(|it| it.restore_plan(id, before)));
    team.meet();
    for device in team.devices() {
        assert_eq!(device.root.meeting(id).expect("it").plan, known.plan);
        assert_eq!(device.refused, []);
    }
}

#[test]
fn a_cancelled_one_can_return_also_when_its_line_is_far_up() {
    let mut team = Team::new();
    let id = team.plan(60);
    team.meet();
    assert!(team.rani.act(|it| it.cancel_meeting(id)));
    team.meet();
    for device in team.devices() {
        assert!(title(device, id).is_none());
        let known = device.root.any_meeting(id).expect("its line tells");
        assert!(known.is_cancelled && device.root.my_meetings().is_empty());
    }
    team.talk_on();
    team.rani.save();
    team.rani.restart();
    team.meet();
    // One that comes only now holds neither the line nor the record.
    let mut fresh = Device::new(DEWI, 7, &team.server);
    assert!(fresh.root.any_meeting(id).is_none());
    assert!(team.rani.act(|it| it.restore_meeting(id)));
    team.meet();
    fresh.settle(&mut team.server);
    for device in [&team.rani, &team.dewi, &team.laptop, &fresh] {
        assert_eq!(title(device, id), Some("Cek rak"));
        assert_eq!(device.refused, []);
    }
}

#[test]
fn everything_can_be_taken_back_without_a_connection() {
    let mut team = Team::new();
    team.rani.cut();
    let id = team.plan(60);
    let later = plan(&team.rani.root, "Cek gudang", 90);
    let before = team.rani.act(|it| it.edit_meeting(id, later));
    assert!(team.rani.act(|it| it.cancel_meeting(id)));
    team.rani.save();
    team.rani.restart();
    let line = team.rani.chat(team.chat).messages.last().expect("a line");
    assert_eq!(line.id.0, id.0, "a cancelled one keeps its line");
    // Nobody can change a cancelled one.
    let before = before.expect("one's own");
    assert!(!team.rani.act(|it| it.restore_plan(id, before.clone())));
    assert!(team.rani.act(|it| it.restore_meeting(id)));
    assert!(team.rani.act(|it| it.restore_plan(id, before)));
    assert_eq!(title(&team.rani, id), Some("Cek rak"));
    let queue = team.rani.replica.queue.iter();
    let commands: Vec<_> = queue.flat_map(|it| &it.batch.commands).collect();
    assert!(matches!(
        commands[..],
        [
            Command::PlanMeeting(_),
            Command::ChangeMeeting { .. },
            Command::CancelMeeting { .. },
            Command::RestoreMeeting { .. },
            Command::ChangeMeeting { .. },
        ]
    ));
    team.rani.root.set_connection(Connection::Online);
    team.meet();
    for device in team.devices() {
        assert_eq!(title(device, id), Some("Cek rak"));
        assert_eq!(device.refused, []);
    }
}

#[test]
fn taking_back_a_new_one_before_the_answer_cancels_it() {
    let mut team = Team::new();
    let id = team.plan(60);
    team.rani.save();
    assert!(team.rani.send());
    team.rani.reach(&mut team.server);
    // The delivery comes before the answer.
    team.rani.stream(&team.server);
    assert!(team.rani.receive());
    assert!(team.rani.act(|it| it.cancel_meeting(id)));
    team.rani.hear();
    assert!(title(&team.rani, id).is_none());
    team.meet();
    for device in team.devices() {
        assert!(title(device, id).is_none());
        let chat = device.root.conversations[0].messages.iter();
        assert_eq!(chat.filter(|it| it.id.0 == id.0).count(), 1);
    }
}

#[test]
fn the_other_computer_of_the_planner_may_change_it() {
    let mut team = Team::new();
    let id = team.plan(60);
    team.meet();
    let later = plan(&team.laptop.root, "Cek toko", 120);
    let changed = team.laptop.act(|it| it.edit_meeting(id, later));
    changed.expect("the same person");
    team.meet();
    assert_eq!(title(&team.rani, id), Some("Cek toko"));
    // Both cancel it, and one takes that back.
    assert!(team.rani.act(|it| it.cancel_meeting(id)));
    assert!(team.laptop.act(|it| it.cancel_meeting(id)));
    team.meet();
    assert!(team.laptop.act(|it| it.restore_meeting(id)));
    team.meet();
    for device in team.devices() {
        assert_eq!(title(device, id), Some("Cek toko"));
        assert_eq!(device.refused, []);
    }
}

#[test]
fn what_is_refused_leaves_no_meeting_and_keeps_the_words() {
    let mut team = Team::new();
    team.rani.cut();
    let id = team.plan(60);
    assert!(team.rani.act(|it| it.cancel_meeting(id)));
    // It is over before anybody could hear of it.
    at(200);
    team.meet();
    let refused = &team.rani.refused[0];
    assert_eq!(refused.reason, RefusalReason::Invalid);
    assert_eq!(refused.batches.len(), 2, "the second makes no sense alone");
    assert!(team.rani.root.any_meeting(id).is_none());
    assert!(!team.rani.act(|it| it.restore_meeting(id)));
    let words = &team.rani.replica.unsent()[0];
    let conversation = team.chat.on_wire().expect("on the server");
    assert_eq!(words.place, UnsentPlace::Message { conversation });
    assert_eq!(words.text, "Cek rak\nBawa daftar.");
    let mut messages = team.rani.chat(team.chat).messages.iter();
    assert!(messages.all(|it| it.id.0 != id.0));
}

#[test]
fn a_refused_change_shows_what_the_server_has() {
    let mut team = Team::new();
    let id = team.plan(60);
    team.meet();
    team.rani.cut();
    let later = plan(&team.rani.root, "Cek gudang", 90);
    let changed = team.rani.act(|it| it.edit_meeting(id, later));
    changed.expect("one's own");
    assert!(team.laptop.act(|it| it.cancel_meeting(id)));
    team.laptop.settle(&mut team.server);
    team.meet();
    assert_eq!(team.rani.refused[0].reason, RefusalReason::Unavailable);
    let known = team.rani.root.any_meeting(id).expect("its line");
    assert!(known.is_cancelled && &*known.title == "Cek rak");
    let [words] = team.rani.replica.unsent() else {
        panic!("only the title is new");
    };
    assert!(matches!(words.place, UnsentPlace::Message { .. }));
    assert_eq!(words.text, "Cek gudang");
}

#[test]
fn a_refused_change_keeps_only_what_was_typed_and_only_once() {
    let mut team = Team::new();
    let (id, moved) = (team.plan(60), team.plan(60));
    team.meet();
    team.rani.cut();
    let first = plan(&team.rani.root, "Cek gudang", 60);
    let second = MeetingPlan {
        note: "Bawa kunci.".into(),
        ..plan(&team.rani.root, "Cek gudang", 90)
    };
    for change in [first, second] {
        let changed = team.rani.act(|it| it.edit_meeting(id, change));
        changed.expect("one's own");
    }
    let later = plan(&team.rani.root, "Cek rak", 90);
    let changed = team.rani.act(|it| it.edit_meeting(moved, later));
    changed.expect("one's own");
    for id in [id, moved] {
        assert!(team.laptop.act(|it| it.cancel_meeting(id)));
    }
    team.laptop.settle(&mut team.server);
    team.meet();
    assert_eq!(team.rani.refused.len(), 3);
    let words = team.rani.replica.unsent().iter();
    let words: Vec<_> = words.map(|it| it.text.as_str()).collect();
    assert_eq!(words, ["Cek gudang\nBawa kunci."]);
}

#[test]
fn only_who_may_post_goes_into_a_meeting_first() {
    let mut team = Team::new();
    let settings = ChannelSettings {
        posting: Posting::Managers,
        ..team
            .rani
            .root
            .channel_settings(team.chat)
            .expect("a channel")
    };
    let chat = team.chat;
    let changed = team.rani.act(|it| it.edit_channel(chat, &settings));
    changed.expect("a manager may");
    let id = team.plan(5);
    team.meet();
    assert!(team.rani.root.can_join_meeting(id));
    assert!(team.dewi.root.is_meeting_open(id) && !team.dewi.root.can_join_meeting(id));
    team.server.tell_call(&wire::Call {
        id: wire::MessageId::new(700).expect("small"),
        conversation: chat.on_wire().expect("on the server"),
        by: member(RANI),
        meeting: id.on_wire(),
        state: CallState::Running,
        started: Timestamp::from_unix_millis(NOON),
        ended: None,
        people: vec![member(RANI)],
        guests: vec![member(RANI)],
    });
    team.meet();
    assert!(team.dewi.root.can_join_meeting(id), "somebody is there");
}

#[test]
fn a_lost_conversation_takes_its_meetings_along() {
    let mut team = Team::new();
    let (first, second) = (team.plan(60), team.plan(120));
    assert!(team.rani.act(|it| it.cancel_meeting(second)));
    team.meet();
    let chat = team.chat;
    let gone = |it: &mut Workspace| it.remove_person(chat, MemberId(DEWI));
    team.rani.act(gone).expect("a manager may");
    team.meet();
    assert!(team.dewi.root.meetings.is_empty());
    assert!(team.dewi.replica.base.meetings.is_empty());
    assert!(!String::from_utf8_lossy(&team.dewi.saved_files()).contains("Cek rak"));

    team.rani.act(|it| it.leave_chat(chat));
    team.meet();
    // Nobody is left who could be told.
    let back = team.rani.root.conversation(chat).is_some();
    assert_eq!(team.rani.root.any_meeting(first).is_some(), back);
    assert_eq!(team.rani.root.any_meeting(second).is_some(), back);
}

#[test]
fn whoever_is_asked_is_reminded_once_on_each_device() {
    let mut team = Team::new();
    let id = team.plan(5);
    team.meet();
    // It begins right away, which only this device knows already.
    assert_eq!(team.rani.root.take_reminders(), []);
    for device in [&mut team.dewi, &mut team.laptop] {
        assert_eq!(device.root.take_reminders(), [id]);
        assert_eq!(device.root.take_reminders(), []);
    }
    let later = plan(&team.rani.root, "Cek rak", 60);
    let moved = team.rani.act(|it| it.edit_meeting(id, later));
    moved.expect("one's own");
    team.meet();
    at(50);
    for device in team.devices() {
        assert_eq!(device.root.take_reminders(), [id], "the new time counts");
        let chat = device.root.conversations[0].id;
        device.act(|it| it.post(chat, "ya"));
        assert_eq!(device.root.take_reminders(), []);
    }
    team.dewi.save();
    team.dewi.restart();
    assert_eq!(team.dewi.root.take_reminders(), [id], "after a start");
    at(200);
    assert!(!team.dewi.root.has_reminders());
}

#[test]
fn others_see_the_call_of_a_meeting() {
    let mut team = Team::new();
    let id = team.plan(60);
    team.meet();
    assert!(!team.dewi.root.can_join_meeting(id));
    at(50);
    assert!(team.dewi.root.can_join_meeting(id));
    assert_eq!(team.dewi.act(|it| it.join_meeting(id)), None, "a request");
    team.dewi.root.set_connection(Connection::Offline);
    assert!(!team.dewi.root.can_join_meeting(id) && team.dewi.root.is_meeting_open(id));
    team.dewi.root.set_connection(Connection::Online);

    let call = wire::Call {
        id: wire::MessageId::new(700).expect("small"),
        conversation: team.chat.on_wire().expect("on the server"),
        by: member(RANI),
        meeting: id.on_wire(),
        state: CallState::Running,
        started: Timestamp::from_unix_millis(NOON),
        ended: None,
        people: vec![member(RANI)],
        guests: vec![member(RANI)],
    };
    let seat = CallSeat {
        member: member(RANI),
        stay: wire::ContentId::new(5).expect("small"),
    };
    let pass = CallPass {
        call: call.clone(),
        seat,
        url: String::new(),
        token: String::new(),
    };
    assert!(team.rani.root.joined_call(&pass));
    team.server.tell_call(&call);
    team.meet();
    let there = team.rani.root.my_call().expect("in it").id;
    assert_eq!(team.rani.act(|it| it.join_meeting(id)), Some(there));
    assert!(!team.rani.root.can_join_meeting(id));
    for device in [&team.dewi, &team.laptop] {
        assert_eq!(device.root.meeting_call(id), Some(there));
        assert_eq!(device.root.call_title(there).as_deref(), Some("Cek rak"));
        assert!(device.root.incoming_call().is_none());
        assert!(device.root.can_join_meeting(id));
    }
    // The talk of the conversation itself comes before it.
    let own = wire::Call {
        id: wire::MessageId::new(600).expect("small"),
        meeting: None,
        ..call.clone()
    };
    team.server.tell_call(&own);
    team.meet();
    let shown = team.dewi.root.call_in_chat(team.chat).expect("it runs");
    assert_eq!(shown.meeting, None);
    let over = wire::Call {
        state: CallState::Talked,
        people: Vec::new(),
        ended: Some(call.started),
        ..call
    };
    team.server.tell_call(&over);
    team.meet();
    assert_eq!(team.dewi.root.meeting_call(id), None);
    assert!(team.dewi.root.can_join_meeting(id), "it is not over yet");
}

#[test]
fn the_server_takes_whatever_the_form_took() {
    let mut team = Team::new();
    let chat = team.chat;
    let good = plan(&team.rani.root, "Cek rak", 60);
    assert_eq!(team.rani.root.meeting_rooms(&good, None), []);
    let day = 24 * 60;
    let most = MeetingPlan {
        title: format!(" a\0 {} ", "b".repeat(limits::MEETING_TITLE - 2)).into(),
        note: format!("\n{}\0 ", "é".repeat(limits::MEETING_NOTE)).into(),
        minutes: 100 * day,
        at: team.rani.root.now().plus_minutes(730 * day),
        ..good.clone()
    };
    let id = team.rani.act(|it| it.plan_meeting(chat, most));
    let id = id.expect("the most there can be");
    let least = MeetingPlan {
        minutes: 0,
        at: team.rani.root.now(),
        ..good.clone()
    };
    let least = team.rani.act(|it| it.plan_meeting(chat, least));
    least.expect("the least there can be");
    team.meet();
    assert_eq!(team.rani.refused, []);
    assert_eq!(team.dewi.root.meeting(id).expect("it").minutes, day);

    // Shorter than it lasts already.
    let id = team.plan(10);
    team.meet();
    at(30);
    let short = MeetingPlan {
        minutes: 15,
        ..team.rani.root.meeting(id).expect("it").plan.clone()
    };
    let changed = team.rani.act(|it| it.edit_meeting(id, short));
    assert_eq!(changed, Err(MeetingProblem::Past));
    let kept = team.server.now().messages.values();
    let kept = kept.filter_map(|it| standing_meeting(&it.it));
    assert_eq!(kept.count(), 3);
    at(60);
    assert!(!team.rani.act(|it| it.cancel_meeting(id)));
    assert!(!team.rani.act(|it| it.restore_meeting(id)));
}
