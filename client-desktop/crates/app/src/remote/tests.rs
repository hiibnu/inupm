//! What is decided here, without a network: the answers are put in by hand. The
//! threads and a real server are in `backend/scripts/two_apps.py`.

mod account;
mod approvals;
mod docs;
mod goals;
mod inbox;
mod own;
mod rules;
mod screen;
mod server;
mod talk;
mod work;

use std::{cell::RefCell, rc::Rc, time::Duration};

use gpui_kit::TestAppContext;
use inupm_domain::{Connection, ConversationId, mock};
use inupm_protocol::{
    Answer, Epoch, Hello, Outcome, Refusal, RefusalReason, Resume, ServerFrame, Snapshot,
};
use serde_json::{Value, from_value, json};

use super::{network::News, *};

const LINE: u64 = 7;
const COMPANY: u64 = (1 << 31) + 7;
/// The workspace that every answer here is about.
fn company() -> inupm_protocol::WorkspaceId {
    COMPANY.try_into().expect("an ID")
}

const GENERAL: ConversationId = ConversationId(1);

struct Heard {
    remote: Entity<Remote>,
    workspace: Entity<Workspace>,
    events: Rc<RefCell<Vec<RemoteEvent>>>,
    /// How often the workspace asked for a new frame.
    changes: Rc<RefCell<usize>>,
}

fn all(seq: u64) -> Snapshot {
    let channel = json!({
        "record": "conversation", "id": GENERAL.0, "kind": "channel", "name": "umum",
        "description": "", "members": [1, 2], "managers": [1], "posting": "everyone",
        "is_private": false, "is_archived": false,
    });
    let snapshot = json!({
        "epoch": "ab".repeat(16), "seq": seq, "me": 1,
        "capabilities": ["messages", "channel_members", "tasks"],
        "scopes": [
            { "scope": "workspace", "records": [
                { "record": "workspace", "id": COMPANY, "name": "Rakit",
                    "utc_offset_minutes": 420 },
                { "record": "member", "id": 1, "name": "Rani", "job": "",
                    "access": "owner", "is_active": true },
                { "record": "member", "id": 2, "name": "Dewi", "job": "",
                    "access": "member", "is_active": true },
            ] },
            { "scope": "conversation", "id": GENERAL.0, "records": [channel] },
        ],
    });
    from_value(snapshot).expect("a snapshot")
}

fn delivery(from: u64, to: u64, records: &Value) -> ServerFrame {
    let frame = json!({ "frame": "delivery", "from": from, "to": to, "records": records });
    from_value(frame).expect("a delivery")
}

fn message(id: u64) -> Value {
    json!([{
        "record": "message", "id": id, "conversation": GENERAL.0, "position": 1,
        "author": 2, "at": 1_798_260_612_846_u64,
        "content": { "type": "text", "body": "Halo", "is_edited": false },
    }])
}

impl Heard {
    /// One that is connected and misses nothing, with its workspace on screen.
    fn online(cx: &mut TestAppContext) -> Self {
        let heard = Self::new(cx);
        heard.hear(News::Snapshot(company(), Ok(all(5))), cx);
        assert_eq!(*heard.events.borrow(), [RemoteEvent::Ready]);
        heard.open(cx);
        heard.remote.update(cx, |remote, _| {
            remote.phase = Phase::Joining(LINE);
        });
        heard.hear(News::Frame(LINE, hello(5)), cx);
        heard.events.borrow_mut().clear();
        *heard.changes.borrow_mut() = 0;
        heard
    }

    fn new(cx: &mut TestAppContext) -> Self {
        let address = Address::new("http://127.0.0.1:1").expect("an address");
        let me = 1_u64.try_into().expect("an ID");
        let replica = Replica::new(address.server().clone(), company(), me);
        let workspace = cx.new(|_| mock::workspace());
        let shown = workspace.clone();
        let remote = cx.new(|cx| Remote::new(address, Some(replica), None, shown, cx));
        let (events, changes) = (Rc::default(), Rc::default());
        let (told, counted): (Rc<RefCell<Vec<_>>>, Rc<RefCell<usize>>) =
            (Rc::clone(&events), Rc::clone(&changes));
        cx.update(|cx| {
            cx.subscribe(&remote, move |_, event: &RemoteEvent, _| {
                told.borrow_mut().push(event.clone());
            })
            .detach();
            cx.observe(&workspace, move |_, _| *counted.borrow_mut() += 1)
                .detach();
        });
        Self {
            remote,
            workspace,
            events,
            changes,
        }
    }

    fn hear(&self, news: News, cx: &mut TestAppContext) {
        self.remote.update(cx, |remote, cx| remote.hear(news, cx));
        cx.run_until_parked();
    }

    fn open(&self, cx: &mut TestAppContext) {
        let remote = self.remote.clone();
        self.workspace.update(cx, |data, cx| {
            remote.update(cx, |remote, _| remote.open(data));
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn connection(&self, cx: &mut TestAppContext) -> Connection {
        self.workspace.read_with(cx, |data, _| data.connection())
    }

    fn said(&self, cx: &mut TestAppContext) -> usize {
        self.workspace.read_with(cx, |data, _| {
            data.conversation(GENERAL).map_or(0, |it| it.messages.len())
        })
    }
}

fn epoch() -> Epoch {
    from_value(json!("ab".repeat(16))).expect("an epoch")
}

fn hello(seq: u64) -> ServerFrame {
    ServerFrame::Hello(Hello {
        protocol: inupm_protocol::PROTOCOL,
        epoch: epoch(),
        seq: inupm_protocol::Seq(seq),
        me: 1_u64.try_into().expect("an ID"),
        capabilities: inupm_protocol::Capability::STEP_1.to_vec(),
        resume: Resume::Continue,
    })
}

#[gpui_kit::test]
fn what_others_did_repaints_and_nothing_else_does(cx: &mut TestAppContext) {
    let heard = Heard::online(cx);
    // Something this person may not see still moves the number on.
    heard.hear(News::Frame(LINE, delivery(5, 9, &json!([]))), cx);
    cx.executor().advance_clock(Duration::from_mins(10));
    cx.run_until_parked();
    assert_eq!(*heard.changes.borrow(), 0, "an idle window paints nothing");
    heard.hear(News::Frame(LINE, delivery(9, 10, &message(50))), cx);
    assert_eq!(heard.said(cx), 1);
    assert!(*heard.changes.borrow() > 0);
}

#[gpui_kit::test]
fn only_the_last_connection_counts(cx: &mut TestAppContext) {
    let heard = Heard::online(cx);
    heard.hear(News::Frame(LINE - 1, delivery(5, 6, &message(50))), cx);
    heard.hear(News::Closed(LINE - 1, Failure::Unreachable), cx);
    assert_eq!(heard.said(cx), 0);
    assert_eq!(heard.connection(cx), Connection::Online);
    heard.hear(News::Closed(LINE, Failure::Unreachable), cx);
    assert_eq!(heard.connection(cx), Connection::Offline);
}

/// Everyone comes back at once after the server was away, and some have to wait.
#[gpui_kit::test]
fn a_server_that_is_full_is_asked_again(cx: &mut TestAppContext) {
    let heard = Heard::online(cx);
    heard.workspace.update(cx, |data, cx| {
        data.post(GENERAL, "Halo").expect("a message");
        cx.notify();
    });
    cx.run_until_parked();
    let next = |remote: &Remote| remote.replica.as_ref()?.next_batch().map(|it| it.id);
    let id = heard.remote.update(cx, |remote, _| {
        let id = next(remote).expect("it was saved");
        remote.sending = Sending::Batch(id);
        id
    });
    heard.hear(News::Answer(id, Err(Failure::TooMany(900))), cx);
    let is_resting = |heard: &Heard, cx: &mut TestAppContext| {
        heard.remote.read_with(cx, |remote, _| {
            assert_eq!(next(remote), Some(id), "it still waits");
            matches!(remote.sending, Sending::Pausing { .. })
        })
    };
    assert!(is_resting(&heard, cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(!is_resting(&heard, cx), "it goes out again soon");

    for news in [
        News::Closed(LINE, Failure::TooMany(2)),
        News::Snapshot(company(), Err(Failure::TooMany(2))),
        News::Session(Err(Failure::TooMany(2))),
    ] {
        heard
            .remote
            .update(cx, |remote, _| remote.phase = Phase::Live(LINE));
        heard.hear(news, cx);
        heard.remote.read_with(cx, |remote, _| {
            assert!(matches!(remote.phase, Phase::Pausing { .. }));
        });
        assert_eq!(heard.connection(cx), Connection::Offline);
    }
    assert_eq!(heard.said(cx), 1);
    assert_eq!(*heard.events.borrow(), []);
}

#[gpui_kit::test]
fn an_ended_session_is_told_once_and_ends_the_tries(cx: &mut TestAppContext) {
    let heard = Heard::online(cx);
    heard.hear(News::Closed(LINE, Failure::SignedOut), cx);
    heard.hear(News::Snapshot(company(), Err(Failure::SignedOut)), cx);
    let stopped = [RemoteEvent::Stopped(Stop::SignedOut)];
    assert_eq!(*heard.events.borrow(), stopped);
    assert_eq!(heard.connection(cx), Connection::Ended);
    heard.workspace.read_with(cx, |data, _| {
        assert!(data.conversation(GENERAL).is_some(), "everything stays");
    });
}

#[gpui_kit::test]
fn a_refused_message_leaves_the_screen_and_gives_its_words_back(cx: &mut TestAppContext) {
    let heard = Heard::online(cx);
    heard.workspace.update(cx, |data, cx| {
        data.post(GENERAL, "Usul saya").expect("a message");
        cx.notify();
    });
    cx.run_until_parked();
    let id = heard.remote.update(cx, |remote, _| {
        let replica = remote.replica.as_ref().expect("a copy");
        let id = replica.next_batch().expect("it was saved").id;
        remote.sending = Sending::Batch(id);
        id
    });
    let answer = Answer {
        id,
        epoch: epoch(),
        outcome: Outcome::Refused(Refusal {
            command: 0,
            reason: RefusalReason::Unavailable,
        }),
        replaced: Vec::new(),
        replaced_tags: Vec::new(),
        replaced_sections: Vec::new(),
        seq: inupm_protocol::Seq(5),
    };
    heard.hear(News::Answer(id, Ok(answer)), cx);
    assert_eq!(heard.said(cx), 0);
    let events = heard.events.take();
    let [RemoteEvent::Refused { refused, words }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(refused.reason, RefusalReason::Unavailable);
    assert_eq!(words[0].text, "Usul saya");
    heard.remote.update(cx, |remote, cx| {
        assert_eq!(remote.replica.as_ref().expect("a copy").unsent(), words);
        remote.let_go(words, cx);
        assert_eq!(remote.left_unsent(), []);
    });
}

/// The session decides, not the copy that was written last.
#[gpui_kit::test]
fn a_session_of_someone_else_takes_the_old_workspace_away(cx: &mut TestAppContext) {
    let heard = Heard::online(cx);
    let session = json!({
        "memberships": [{ "workspace": COMPANY, "member": 2, "name": "Rakit" }],
    });
    let session = from_value(session).expect("a session");
    heard.hear(News::Session(Ok(session)), cx);
    assert_eq!(*heard.events.borrow(), [RemoteEvent::Left]);
    heard.workspace.read_with(cx, |data, _| {
        let all = data.workspaces();
        assert!(all.iter().all(|it| it.id.0 != COMPANY), "{all:?}");
    });
}
