//! Requests for approval on a server: what whoever asks, an approver, and
//! everyone else has on screen.

use gpui_kit::{component::WindowExt, test::TestWindowExt};
use inupm_domain::{ApprovalId, ApprovalState, MessageId, MessagePath};
use inupm_protocol::{Batch, Command, limits};
use inupm_ui::{cmd, message_words, text};

use super::{
    own::{answer, click, next, open, press, refuse, shows, told},
    screen::Seen,
    *,
};
use crate::{Shell, approvals::Origin, panel::Panel};

const AT: u64 = 1_798_260_612_846;
const CARD: u64 = 60;
const REQUEST: u64 = 90;

fn card() -> Value {
    json!({
        "record": "message", "id": CARD, "conversation": GENERAL.0, "position": 1,
        "author": 2, "at": AT, "asks_approval": true,
        "content": { "type": "text", "body": "", "is_edited": false },
    })
}

/// Dewi asks this person.
fn request() -> Value {
    json!({
        "record": "approval", "id": REQUEST, "by": 2, "at": AT,
        "what": { "kind": "other" }, "title": "Akses gudang",
        "approvers": [{ "member": 1 }], "card": CARD,
    })
}

fn item() -> [Value; 2] {
    let some = json!({ "rows": 1, "unread": 1 });
    let none = json!({ "rows": 0, "unread": 0 });
    [
        json!({
            "record": "inbox_item", "id": 5_001, "reason": "approval",
            "source": { "about": "approval", "approval": REQUEST },
            "from": 2, "at": AT, "shown_at": AT, "raised": 7,
        }),
        json!({ "record": "inbox_counts", "all": some, "mentions": none, "tasks": none,
            "later": none }),
    ]
}

fn bring(seen: &Seen, from: u64, records: &[Value], cx: &mut TestAppContext) {
    let frame = delivery(from, from + 1, &json!(records));
    seen.heard.hear(News::Frame(LINE, frame), cx);
    Seen::draw(cx);
}

fn notices(seen: &Seen, cx: &mut TestAppContext) -> usize {
    cx.update_window(seen.main, |_, window, cx| {
        let count = window.notifications(cx).len();
        window.clear_notifications(cx);
        count
    })
    .expect("the window stays open")
}

fn is_there(seen: &Seen, id: (&'static str, u64), cx: &mut TestAppContext) -> bool {
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .expect("the window stays open")
}

fn write(seen: &Seen, words: &str, cx: &mut TestAppContext) {
    press(seen, cx, |window, cx| window.input(words, cx));
}

fn waiting(seen: &Seen, cx: &mut TestAppContext) -> usize {
    seen.heard.remote.read_with(cx, |remote, _| {
        remote.replica.as_ref().expect("a copy").waiting()
    })
}

/// Asks Dewi in the channel, through the form.
fn ask(seen: &Seen, cx: &mut TestAppContext) -> Batch {
    seen.act(cx, |shell, window, cx| {
        let origin = Origin {
            title: "Akses gudang".into(),
            task: None,
            chat: Some((GENERAL, None)),
        };
        shell.ask_approval(origin, window, cx);
    });
    // The keyboard goes to where someone is missing.
    click(seen, "confirm-form", cx);
    write(seen, "Dewi", cx);
    press(seen, cx, |window, cx| window.press("enter", cx));
    click(seen, "confirm-form", cx);
    assert!(!shows(seen, "approval-form", cx));
    next(&seen.heard, cx)
}

#[gpui_kit::test]
async fn a_card_that_is_for_others_says_only_that_someone_asks(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    bring(&seen, 6, &[card()], cx);
    assert!(is_there(&seen, ("approval-unseen", CARD), cx));
    seen.heard.workspace.read_with(cx, |data, _| {
        let path = MessagePath::in_chat(GENERAL, MessageId(CARD));
        let message = data.message_at(path).expect("the card");
        assert_eq!(message_words(message), &*text("approval.unseen"));
        assert!(data.quote_of(path).is_none(), "there is nothing to pass on");
        assert_eq!(data.approvals_for_me().len(), 0);
    });

    // Then this person is one of the approvers after all.
    bring(&seen, 7, &[request()], cx);
    assert!(!is_there(&seen, ("approval-unseen", CARD), cx));
    assert!(is_there(&seen, ("approval-slip", REQUEST), cx));
}

#[gpui_kit::test]
async fn an_approver_hears_of_it_once_and_answers(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    notices(&seen, cx);
    let [item, counts] = item();
    bring(&seen, 6, &[card(), request(), item, counts], cx);
    assert_eq!(notices(&seen, cx), 1, "not one for the card as well");
    click(&seen, "approvals", cx);
    assert!(is_there(&seen, ("approval", REQUEST), cx));
    let id = ApprovalId(REQUEST);
    press(&seen, cx, |window, cx| {
        window.click(("approval", REQUEST), cx);
    });
    assert_eq!(seen.shell.read_with(cx, Shell::shown_approval), Some(id));
    let read = next(&seen.heard, cx);
    assert!(
        matches!(&read.commands[..], [Command::ReadInbox { .. }]),
        "{read:?}"
    );
    answer(&seen.heard, Outcome::Accepted, 7, cx);

    // Too long a reason stays where it was written.
    click(&seen, "decline-approval", cx);
    write(&seen, &"a".repeat(limits::APPROVAL_REASON + 1), cx);
    click(&seen, "decline-approval", cx);
    assert!(shows(&seen, "approval-reason-missing", cx));
    assert_eq!(waiting(&seen, cx), 0);
    press(&seen, cx, |window, cx| window.press("backspace", cx));
    click(&seen, "decline-approval", cx);
    let batch = next(&seen.heard, cx);
    let [
        Command::AnswerApproval {
            approval,
            is_yes: false,
            reason,
        },
    ] = &batch.commands[..]
    else {
        panic!("{batch:?}");
    };
    assert_eq!(approval.get(), REQUEST);
    assert_eq!(reason.len(), limits::APPROVAL_REASON);
}

#[gpui_kit::test]
async fn a_request_goes_out_with_its_card_and_its_words_come_back(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let batch = ask(&seen, cx);
    let [Command::AskApproval(new)] = &batch.commands[..] else {
        panic!("{batch:?}");
    };
    assert_eq!(new.approvers.len(), 1);
    let card = new.card.expect("a card");
    assert_eq!(card.conversation.get(), GENERAL.0);
    let shown = new.id.get();
    assert!(is_there(&seen, ("approval-slip", shown), cx));

    refuse(&seen.heard, RefusalReason::Unavailable, cx);
    assert!(!is_there(&seen, ("approval-slip", shown), cx));
    assert_eq!(seen.heard.said(cx), 0);
    assert_eq!(told(&seen, cx), ["Akses gudang"]);
    let titles = seen.shell.read_with(cx, Shell::untaken_titles);
    assert!(titles[0].contains(&*text("server.why_ask")), "{titles:?}");
}

#[gpui_kit::test]
async fn a_note_that_is_too_long_stays_in_the_form(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    seen.act(cx, |shell, window, cx| {
        let origin = Origin {
            title: "Akses gudang".into(),
            ..Origin::default()
        };
        shell.ask_approval(origin, window, cx);
    });
    click(&seen, "ask-other", cx);
    press(&seen, cx, |window, cx| window.press("tab", cx));
    write(&seen, &"a".repeat(limits::APPROVAL_NOTE + 1), cx);
    click(&seen, "confirm-form", cx);
    write(&seen, "Dewi", cx);
    press(&seen, cx, |window, cx| window.press("enter", cx));
    click(&seen, "confirm-form", cx);
    assert!(shows(&seen, "approval-problem", cx));
    assert_eq!(waiting(&seen, cx), 0);
    // The keyboard is in the note.
    press(&seen, cx, |window, cx| window.press("backspace", cx));
    click(&seen, "confirm-form", cx);
    let batch = next(&seen.heard, cx);
    let [Command::AskApproval(new)] = &batch.commands[..] else {
        panic!("{batch:?}");
    };
    assert_eq!(new.note.len(), limits::APPROVAL_NOTE);
}

#[gpui_kit::test]
async fn an_answer_that_came_first_keeps_the_request(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let mine = json!({
        "record": "approval", "id": REQUEST, "by": 1, "at": AT,
        "what": { "kind": "other" }, "title": "Akses gudang",
        "approvers": [{ "member": 2 }],
    });
    bring(&seen, 6, std::slice::from_ref(&mine), cx);
    seen.act(cx, |shell, window, cx| {
        shell.withdraw_approval(ApprovalId(REQUEST), window, cx);
    });
    let state = |cx: &mut TestAppContext| {
        seen.heard.workspace.read_with(cx, |data, _| {
            data.approval(ApprovalId(REQUEST))
                .map(inupm_domain::Approval::state)
        })
    };
    assert_eq!(state(cx), Some(ApprovalState::Withdrawn));
    // Dewi was faster.
    next(&seen.heard, cx);
    let mut answered = mine;
    answered["approvers"][0]["answer"] = json!({ "is_yes": true, "at": AT + 1 });
    bring(&seen, 7, &[answered], cx);
    refuse(&seen.heard, RefusalReason::Unavailable, cx);
    assert_eq!(state(cx), Some(ApprovalState::Approved));
    let titles = seen.shell.read_with(cx, Shell::untaken_titles);
    assert!(
        titles[0].contains(&*text("server.why_approval")),
        "{titles:?}"
    );
}

#[gpui_kit::test]
async fn a_reason_that_nobody_waits_for_any_more_can_still_be_copied(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    bring(&seen, 6, &[request()], cx);
    let show = |cx: &mut TestAppContext| {
        seen.act(cx, |shell, window, cx| {
            shell.open_approval(ApprovalId(REQUEST), true, window, cx);
        });
    };
    show(cx);
    click(&seen, "decline-approval", cx);
    write(&seen, "Harganya", cx);
    assert!(!shows(&seen, "approval-reason-unsent", cx));

    // Dewi does not need it any more, while this person writes on.
    let mut withdrawn = request();
    withdrawn["is_withdrawn"] = json!(true);
    bring(&seen, 7, &[withdrawn], cx);
    assert!(shows(&seen, "approval-reason-unsent", cx));
    assert!(!shows(&seen, "approve-approval", cx));
    write(&seen, " naik", cx);
    press(&seen, cx, |window, cx| {
        window.press(cmd!("a"), cx);
        window.press(cmd!("c"), cx);
    });
    let copied = cx.read_from_clipboard().and_then(|it| it.text());
    assert_eq!(copied.as_deref(), Some("Harganya naik"));

    // Something else in the panel does not take it away.
    seen.act(cx, |shell, window, cx| {
        shell.open_panel(Panel::Conversation(GENERAL), window, cx);
    });
    assert!(!shows(&seen, "approval-reason-unsent", cx));
    show(cx);
    assert!(shows(&seen, "approval-reason-unsent", cx));
}

#[gpui_kit::test]
async fn a_request_that_was_undone_too_late_says_why_it_was_refused(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    ask(&seen, cx);
    click(&seen, "undo-setup", cx);
    refuse(&seen.heard, RefusalReason::Unavailable, cx);
    assert_eq!(told(&seen, cx), ["Akses gudang"]);
    let titles = seen.shell.read_with(cx, Shell::untaken_titles);
    assert!(titles[0].contains(&*text("server.why_ask")), "{titles:?}");
}

#[gpui_kit::test]
async fn a_refused_undo_is_about_the_request_and_not_its_card(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    ask(&seen, cx);
    answer(&seen.heard, Outcome::Accepted, 7, cx);
    click(&seen, "undo-setup", cx);
    refuse(&seen.heard, RefusalReason::Unavailable, cx);
    let titles = seen.shell.read_with(cx, Shell::untaken_titles);
    assert!(
        titles[0].contains(&*text("server.why_approval")),
        "{titles:?}"
    );
}
