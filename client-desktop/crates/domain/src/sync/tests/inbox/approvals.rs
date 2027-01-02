//! What the inbox and the notices say about requests for approval.

use super::*;
use crate::{
    ApprovalDraft, ApprovalId, ApprovalKind, Away, ConversationId, DraftPlace, InboxReason,
    LeaveType, MemberId, MessageId, SetupChange,
};

const REQUEST: (InboxReason, u64) = (InboxReason::Approval, RANI);

fn ask(client: &mut Client, approvers: &[u64]) -> (ApprovalId, SetupChange) {
    ask_in(client, approvers, (chat(GENERAL), None))
}

fn ask_in(
    client: &mut Client,
    approvers: &[u64],
    place: (ConversationId, Option<MessageId>),
) -> (ApprovalId, SetupChange) {
    let draft = ApprovalDraft {
        kind: ApprovalKind::Document,
        title: "Timbangan".into(),
        note: String::new(),
        files: Vec::new(),
        approvers: approvers.iter().copied().map(MemberId).collect(),
        is_in_order: true,
        task: None,
        chat: Some(place),
    };
    let (id, change) = client.act(|it| it.ask_approval(draft)).expect("complete");
    (id, change.expect("new"))
}

fn answer(client: &mut Client, id: ApprovalId) -> SetupChange {
    let change = client.act(|it| it.answer_approval(id, true, ""));
    change.expect("their turn")
}

#[test]
fn an_item_is_there_as_long_as_what_it_says() {
    let (mut server, mut clients) = company();
    let (id, _) = ask(&mut clients[0], &[DEWI, BUDI]);
    assert!(clients[0].heard().is_empty(), "the server makes them");
    meet(&mut server, &mut clients);
    assert_eq!(clients[2].heard(), [REQUEST]);
    assert!(clients[3].heard().is_empty(), "not his turn");

    let yes = answer(&mut clients[2], id);
    meet(&mut server, &mut clients);
    assert_eq!(clients[3].heard(), [REQUEST]);
    for device in [0, 1] {
        assert_eq!(clients[device].heard(), [(InboxReason::Answered, DEWI)]);
    }
    assert_eq!(clients[2].heard(), [REQUEST], "it stays after the answer");
    let last = answer(&mut clients[3], id);
    meet(&mut server, &mut clients);
    assert_eq!(clients[0].heard(), [(InboxReason::Answered, BUDI)]);

    assert!(clients[3].act(|it| it.undo_setup(last)));
    meet(&mut server, &mut clients);
    assert_eq!(clients[0].heard(), [(InboxReason::Answered, DEWI)]);
    assert!(clients[2].act(|it| it.undo_setup(yes)));
    meet(&mut server, &mut clients);
    assert!(clients[0].heard().is_empty() && clients[3].heard().is_empty());
    assert_eq!(clients[2].heard(), [REQUEST]);
}

#[test]
fn an_item_goes_with_a_request_that_is_undone() {
    let (mut server, mut clients) = company();
    let (_, asked) = ask(&mut clients[0], &[DEWI]);
    meet(&mut server, &mut clients);
    assert_eq!(clients[2].heard(), [REQUEST]);
    assert!(clients[0].act(|it| it.undo_setup(asked)));
    meet(&mut server, &mut clients);
    assert_eq!(clients[2].heard(), []);
}

#[test]
fn a_request_is_told_once_and_not_as_a_message_too() {
    let (mut server, mut clients) = company();
    for client in &mut clients {
        client.told();
    }
    ask(&mut clients[0], &[DEWI]);
    meet(&mut server, &mut clients);
    let reasons = |client: &mut Client| {
        let news = client.told().1;
        news.iter().map(|it| it.reason).collect::<Vec<_>>()
    };
    assert_eq!(reasons(&mut clients[2]), [Some(InboxReason::Approval)]);
    // It is a message like others to him, which says nothing about it.
    let told = clients[3].told().1;
    assert!(
        told.iter()
            .all(|it| !format!("{it:?}").contains("Timbangan"))
    );
}

#[test]
fn a_card_in_a_thread_is_not_told_beside_its_request() {
    let (mut server, mut clients) = company();
    let general = chat(GENERAL);
    clients[2].say(GENERAL, "timbangan rusak");
    meet(&mut server, &mut clients);
    let root = path(&clients[0], GENERAL, "timbangan rusak");
    clients[3].act(|it| it.reply(general, root.id, "sudah tua"));
    meet(&mut server, &mut clients);
    for client in &mut clients {
        client.told();
    }
    ask_in(&mut clients[0], &[DEWI], (general, Some(root.id)));
    meet(&mut server, &mut clients);
    let reasons = |client: &mut Client| {
        let news = client.told().1;
        news.iter().map(|it| it.reason).collect::<Vec<_>>()
    };
    assert_eq!(reasons(&mut clients[2]), [Some(InboxReason::Approval)]);
    // He takes part in the thread, and nobody asks him.
    assert_eq!(reasons(&mut clients[3]), [Some(InboxReason::Reply)]);
}

#[test]
fn a_draft_below_the_card_of_a_refused_request_is_handed_back() {
    let (mut server, mut clients) = company();
    let money = chat(MONEY);
    clients[0].act(|it| it.remove_person(money, MemberId(DEWI)));
    clients[0].settle(&mut server);
    let dewi = &mut clients[2];
    let (id, _) = ask_in(dewi, &[RANI], (money, None));
    let card = dewi.root.approval(id).and_then(|it| it.card).expect("it");
    let place = DraftPlace::Thread(money, card.id);
    dewi.act(|it| {
        it.set_draft(place, "kata penting");
        it.leave_draft(place);
    });
    dewi.settle(&mut server);
    let words = dewi.replica.unsent().iter();
    let words: Vec<_> = words.map(|it| it.text.as_str()).collect();
    assert_eq!(words, ["Timbangan", "kata penting"]);
}

#[test]
fn everyone_sees_who_is_away_once_it_is_approved() {
    let (mut server, mut clients) = company();
    // The Monday after next, so that it is soon whatever day it is.
    let now = clients[0].root.now();
    let from = now.day() + 14 - now.weekday();
    let draft = ApprovalDraft {
        kind: ApprovalKind::Leave {
            from,
            to: from + 1,
            leave: Some(LeaveType::Sick),
        },
        title: "Kontrol ke dokter".into(),
        note: String::new(),
        files: Vec::new(),
        approvers: vec![MemberId(DEWI)],
        is_in_order: false,
        task: None,
        chat: None,
    };
    let asked = clients[0].act(|it| it.ask_approval(draft));
    let (id, _) = asked.expect("complete");
    meet(&mut server, &mut clients);
    assert_eq!(clients[3].root.away().len(), 0);

    let yes = answer(&mut clients[2], id);
    meet(&mut server, &mut clients);
    let expected = Away {
        member: MemberId(RANI),
        from,
        to: from + 1,
    };
    for client in &clients {
        assert_eq!(client.root.away(), [expected], "member {}", client.me);
    }
    // He learns the days, and nothing of the request.
    assert!(clients[3].root.approval(id).is_none());

    assert!(clients[2].act(|it| it.undo_setup(yes)));
    meet(&mut server, &mut clients);
    assert_eq!(clients[3].root.away().len(), 0);
}
