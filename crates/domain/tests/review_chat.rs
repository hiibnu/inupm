//! Faults that a review of calls and conversations found.

use inupm_domain::{Call, CallState, ConversationId, DraftPlace, MemberId, mock};

const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
const RANI: MemberId = MemberId(2);

#[test]
fn calling_someone_who_rings_answers_them() {
    let mut data = mock::workspace();
    let id = data.ring_by(RANI).expect("she calls");
    let chat = data.call(id).and_then(|call| call.chat).expect("a chat");
    assert_eq!(data.start_call(chat), Some(id));
    assert_eq!(
        data.my_call().map(|call| call.state),
        Some(CallState::Running)
    );
    assert!(data.incoming_call().is_none());
}

#[test]
fn whoever_leaves_a_channel_leaves_its_call() {
    let mut data = mock::workspace();
    data.start_call(LAUNCH).expect("a call");
    data.leave_chat(LAUNCH).expect("left");
    assert!(data.my_call().is_none());

    let mut data = mock::workspace();
    data.start_call(LAUNCH).expect("a call");
    data.set_archived(LAUNCH, true).expect("archived");
    assert!(data.my_call().is_none());
}

#[test]
fn a_draft_in_the_chat_of_a_call_outlives_the_call() {
    let mut data = mock::workspace();
    let id = data.start_call(OPERATIONS).expect("a call");
    let path = data.call(id).and_then(Call::path).expect("a line");
    let place = DraftPlace::Thread(OPERATIONS, path.id);
    data.set_draft(place, "Tautan denahnya");
    data.leave_call();
    let drafts: Vec<_> = data.drafts().map(|draft| draft.place).collect();
    assert!(drafts.contains(&place), "the words can still be reached");
}
