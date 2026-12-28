//! Calls of a server on the screen.

use inupm_protocol::{self as wire, CallPass, CallSeat, CallState as Wire, Timestamp};

use super::{
    device::{Device, member},
    server::Server,
};
use crate::{
    CallEnd, CallState, CallerFacts, Connection, ConversationId, MemberId, ReactionKind, Workspace,
};

const RANI: u64 = 1;
const DEWI: u64 = 2;

struct Two {
    server: Server,
    rani: Device,
    dewi: Device,
    chat: ConversationId,
}

impl Two {
    fn new() -> Self {
        let mut server = Server::new(&[(RANI, "Rani"), (DEWI, "Dewi")], 50);
        let mut rani = Device::new(RANI, 1, &server);
        let mut dewi = Device::new(DEWI, 2, &server);
        let chat = rani.act(|it| it.start_chat(&[MemberId(DEWI)]).expect("a chat"));
        rani.act(|it| it.post(chat, "halo"));
        rani.settle(&mut server);
        dewi.settle(&mut server);
        let chat = dewi.root.direct_with(MemberId(RANI)).expect("a chat");
        for device in [&mut rani, &mut dewi] {
            device.root.set_connection(Connection::Online);
        }
        Self {
            server,
            rani,
            dewi,
            chat,
        }
    }

    fn call(&self, state: Wire, people: &[u64]) -> wire::Call {
        let started = Timestamp::from_unix_millis(1_770_000_100_000);
        wire::Call {
            id: wire::MessageId::new(700).expect("small"),
            conversation: self.chat.on_wire().expect("on the server"),
            by: member(RANI),
            meeting: None,
            state,
            started,
            ended: state.is_over().then_some(started),
            people: people.iter().map(|it| member(*it)).collect(),
            guests: vec![member(RANI)],
        }
    }

    fn tell(&mut self, call: &wire::Call) {
        self.server.tell_call(call);
        self.rani.settle(&mut self.server);
        self.dewi.settle(&mut self.server);
    }
}

fn pass(call: &wire::Call, who: u64) -> CallPass {
    CallPass {
        call: call.clone(),
        seat: CallSeat {
            member: member(who),
            stay: wire::ContentId::new(5).expect("small"),
        },
        url: String::new(),
        token: String::new(),
    }
}

fn state(data: &Workspace) -> Option<CallState> {
    data.my_call().map(|it| it.state)
}

#[test]
fn a_call_rings_runs_and_ends_on_both_sides() {
    let mut two = Two::new();
    let ringing = two.call(Wire::Ringing, &[RANI]);
    // The answer comes before the record, and a write in between keeps it.
    assert!(two.rani.root.joined_call(&pass(&ringing, RANI)));
    two.rani.act(|it| it.post(two.chat, "angkat ya"));
    assert_eq!(state(&two.rani.root), Some(CallState::Ringing));
    assert_eq!(two.rani.root.callee(), Some(MemberId(DEWI)));
    two.tell(&ringing);
    assert_eq!(state(&two.rani.root), Some(CallState::Ringing));
    assert!(two.dewi.root.incoming_call().is_some() && two.dewi.root.my_call().is_none());

    let running = two.call(Wire::Running, &[RANI, DEWI]);
    assert!(two.dewi.root.joined_call(&pass(&running, DEWI)));
    // Whoever answered stays in it, although the record still rings.
    two.dewi.act(|it| it.post(two.chat, "ya?"));
    assert_eq!(state(&two.dewi.root), Some(CallState::Running));
    two.tell(&running);
    assert!(two.dewi.root.incoming_call().is_none());
    for data in [&two.rani.root, &two.dewi.root] {
        assert_eq!(state(data), Some(CallState::Running));
        assert_eq!(data.my_call().expect("a call").people.len(), 2);
    }
    // The line is there, and leads to the chat of the call.
    let path = two.rani.root.open_call_chat().expect("a line");
    assert!(two.rani.root.message_at(path).is_some());

    two.tell(&two.call(Wire::Talked, &[]));
    for data in [&two.rani.root, &two.dewi.root] {
        assert!(data.my_call().is_none() && data.call_seat().is_none());
        assert!(data.call_in_chat(two.chat).is_none());
        let call = data.call(crate::CallId(700)).expect("its line");
        assert_eq!(call.state, CallState::Over(CallEnd::Talked));
    }
}

#[test]
fn a_call_outlasts_the_connection_and_a_start() {
    let mut two = Two::new();
    let running = two.call(Wire::Running, &[RANI, DEWI]);
    assert!(two.rani.root.joined_call(&pass(&running, RANI)));
    two.tell(&running);
    // Whoever has no seat here is in it elsewhere, and can come over.
    assert!(two.dewi.root.my_call().is_none());
    let id = two.dewi.root.call_in_chat(two.chat).expect("it runs").id;
    assert!(two.dewi.root.can_join_call(id));

    // One that was taken over by another device leaves them in the call.
    assert!(two.dewi.root.joined_call(&pass(&running, DEWI)));
    assert!(two.dewi.root.lose_seat() && !two.dewi.root.lose_seat());
    assert!(two.dewi.root.my_call().is_none());
    assert_eq!(two.dewi.root.call(id).expect("it runs").people.len(), 2);

    two.rani.root.set_connection(Connection::Offline);
    assert_eq!(state(&two.rani.root), Some(CallState::Running));
    two.rani.root.set_connection(Connection::Ended);
    assert!(two.rani.root.my_call().is_none() && two.rani.root.call_seat().is_none());

    two.dewi.save();
    two.dewi.restart();
    assert!(two.dewi.root.call_in_chat(two.chat).is_some());
}

#[test]
fn the_media_say_who_is_heard() {
    let mut two = Two::new();
    let running = two.call(Wire::Running, &[RANI, DEWI]);
    assert!(two.rani.root.joined_call(&pass(&running, RANI)));
    two.tell(&running);
    let dewi = MemberId(DEWI);
    let facts = CallerFacts {
        member: dewi,
        is_muted: false,
        has_camera: true,
        has_hand_up: false,
        is_sharing: true,
    };
    let data = &mut two.rani.root;
    assert!(data.hear_callers(&[facts]) && !data.hear_callers(&[facts]));
    assert!(data.speakers().is_empty() && data.hear_speakers(&[dewi]));
    assert_eq!(data.speakers(), [dewi]);
    assert!(data.show_reaction(dewi, Some(&ReactionKind::Love)));
    // A record that comes later takes nothing of it away.
    two.rani.act(|it| it.post(two.chat, "ya"));
    let call = two.rani.root.my_call().expect("a call");
    let caller = call.caller(dewi).expect("in it");
    assert!(caller.has_camera && caller.is_speaking && caller.reaction.is_some());
    assert_eq!(call.sharing, Some(dewi));

    two.tell(&two.call(Wire::Running, &[RANI]));
    assert_eq!(two.rani.root.my_call().expect("a call").sharing, None);
}

#[test]
fn whoever_says_no_hears_it_no_more() {
    let mut two = Two::new();
    let ringing = two.call(Wire::Ringing, &[RANI]);
    two.tell(&ringing);
    // Without a connection nobody knows whether it still rings.
    two.dewi.root.set_connection(Connection::Offline);
    assert!(two.dewi.root.incoming_call().is_none());
    two.dewi.root.set_connection(Connection::Online);
    assert!(two.dewi.root.decline_call());
    assert!(two.dewi.root.incoming_call().is_none());
    two.tell(&two.call(Wire::Declined, &[]));
    let call = two.rani.root.call(crate::CallId(700)).expect("its line");
    assert_eq!(call.state, CallState::Over(CallEnd::Declined));
}
