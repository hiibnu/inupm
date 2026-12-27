//! What the screen does when the server puts something in place of what someone
//! sees.

use gpui_kit::test::TestWindowExt;
use inupm_domain::MemberId;
use inupm_protocol::Replaced;

use super::{screen::Seen, *};

const DEWI: MemberId = MemberId(2);

fn talking(seq: u64) -> ServerFrame {
    ServerFrame::Hello(Hello {
        protocol: inupm_protocol::PROTOCOL,
        epoch: epoch(),
        seq: inupm_protocol::Seq(seq),
        me: 1_u64.try_into().expect("an ID"),
        capabilities: inupm_protocol::Capability::STEP_3[..16].to_vec(),
        resume: Resume::Continue,
    })
}

/// Says that this server knows everything about talking.
fn reach(heard: &Heard, seq: u64, cx: &mut TestAppContext) {
    heard
        .remote
        .update(cx, |remote, _| remote.phase = Phase::Joining(LINE));
    heard.hear(News::Frame(LINE, talking(seq)), cx);
}

/// Answers the next batch as a server does that takes it.
fn accept(heard: &Heard, replaced: Vec<Replaced>, seq: u64, cx: &mut TestAppContext) {
    let id = heard.remote.update(cx, |remote, _| {
        let replica = remote.replica.as_ref().expect("a copy");
        let id = replica.next_batch().expect("it was saved").id;
        remote.sending = Sending::Batch(id);
        id
    });
    let answer = Answer {
        id,
        epoch: epoch(),
        outcome: Outcome::Accepted,
        replaced,
        replaced_tags: Vec::new(),
        replaced_sections: Vec::new(),
        seq: inupm_protocol::Seq(seq),
    };
    heard.hear(News::Answer(id, Ok(answer)), cx);
}

/// Two people write to each other for the first time at the same moment.
#[gpui_kit::test]
async fn a_chat_that_was_started_twice_goes_on_as_one(cx: &mut TestAppContext) {
    let seen = Seen::open(cx).await;
    reach(&seen.heard, 6, cx);
    Seen::draw(cx);
    seen.act(cx, |shell, window, cx| shell.write_to(DEWI, window, cx));
    let mine = seen.here(cx);
    assert_ne!(mine, GENERAL);
    cx.update_window(seen.main, |_, window, cx| {
        window.input("Belum dikirim", cx);
    })
    .expect("the window stays open");
    Seen::draw(cx);
    seen.heard.workspace.update(cx, |data, cx| {
        data.post(mine, "Halo Dewi").expect("a message");
        cx.notify();
    });
    cx.run_until_parked();

    let kept = ConversationId(77);
    let replaced = Replaced {
        from: mine.0.try_into().expect("an ID"),
        to: kept.0.try_into().expect("an ID"),
    };
    accept(&seen.heard, vec![replaced], 7, cx);
    let gained = json!({
        "frame": "delivery", "from": 6, "to": 7,
        "gained": [{ "scope": "conversation", "id": kept.0, "records": [{
            "record": "conversation", "id": kept.0, "kind": "direct", "name": "",
            "description": "", "members": [2, 1], "managers": [], "posting": "everyone",
            "is_private": true, "is_archived": false,
        }] }],
    });
    let gained = from_value(gained).expect("a delivery");
    seen.heard.hear(News::Frame(LINE, gained), cx);
    Seen::draw(cx);
    assert_eq!(
        seen.here(cx),
        kept,
        "the open place goes on in the one that stays"
    );
    seen.heard.workspace.read_with(cx, |data, _| {
        assert!(data.conversation(mine).is_none());
        assert_eq!(data.direct_with(DEWI), Some(kept));
        let chat = data.conversation(kept).expect("the chat");
        assert_eq!(chat.messages.len(), 1, "what waits goes to it");
    });
    // The words that were not sent are still in the field.
    cx.update_window(seen.main, |_, window, cx| window.press("enter", cx))
        .expect("the window stays open");
    Seen::draw(cx);
    seen.heard.workspace.read_with(cx, |data, _| {
        let said = &data.conversation(kept).expect("the chat").messages;
        let last = said.last().expect("a message");
        assert_eq!((said.len(), &*last.body), (2, "Belum dikirim"));
    });
}
