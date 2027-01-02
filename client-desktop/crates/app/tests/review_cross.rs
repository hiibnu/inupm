//! Faults that came from changes made apart from each other.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::time::Duration;

use common::TestApp;
use gpui_kit::TestAppContext;
use inupm::{Shell, let_colleagues_answer};
use inupm_domain::{CallState, Connection, ConversationId, MemberId, TalkPlace, Workspace, mock};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const RANI: MemberId = MemberId(2);

impl TestApp<'_> {
    fn change<R>(&mut self, edit: impl FnOnce(&mut Workspace) -> R) -> R {
        let result = self.workspace.update(self.cx, |data, cx| {
            cx.notify();
            edit(data)
        });
        self.cx.run_until_parked();
        self.settle();
        result
    }

    fn act(
        &mut self,
        then: impl FnOnce(&mut Shell, &mut gpui_kit::Window, &mut gpui_kit::Context<Shell>),
    ) {
        let shell = self.shell.clone();
        self.step(|window, cx| shell.update(cx, |shell, cx| then(shell, window, cx)));
        self.settle();
    }

    fn wait(&mut self, millis: u64) {
        let executor = self.cx.executor();
        executor.advance_clock(Duration::from_millis(millis));
        self.cx.run_until_parked();
    }

    fn here(&mut self) -> ConversationId {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.active_chat().read(cx).conversation()
        })
    }

    fn draft(&mut self) -> String {
        self.shell.read_with(self.cx, |shell, cx| {
            let composer = shell.active_chat().read(cx).composer().clone();
            composer.read(cx).draft(cx).to_string()
        })
    }
}

#[gpui_kit::test]
async fn nobody_types_for_ever_after_signing_out(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.cx.update(let_colleagues_answer);
    let rani = app.data(|data| data.direct_with(RANI)).expect("a chat");
    app.visit(rani);
    app.send("Sudah sampai?");
    app.wait(1300);
    let place = TalkPlace::Chat(rani);
    assert_eq!(app.data(|data| data.typing_in(place)), Some(RANI));
    app.act(Shell::sign_out);
    app.change(|data| mock::sign_in(data, mock::ACCOUNT));
    app.wait(10_000);
    assert_eq!(app.data(|data| data.typing_in(place)), None);
}

#[gpui_kit::test]
async fn back_never_leads_to_a_call_that_ended_elsewhere(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.visit(LAUNCH);
    app.act(|shell, window, cx| shell.call_in(DESIGN, window, cx));
    app.visit(LAUNCH);
    // Another window hangs up.
    app.change(Workspace::leave_call);
    app.press(cmd!("["));
    app.settle();
    assert_eq!(app.here(), DESIGN);
}

#[gpui_kit::test]
async fn one_step_back_leads_somewhere_else_after_a_call(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.visit(LAUNCH);
    app.act(|shell, window, cx| shell.call_in(LAUNCH, window, cx));
    app.visit(LAUNCH);
    app.act(Shell::leave_call);
    app.press(cmd!("["));
    app.settle();
    assert_eq!(app.here(), DESIGN);
}

#[gpui_kit::test]
async fn an_answered_call_is_in_sight_while_a_workspace_is_being_made(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.act(Shell::open_new_workspace);
    app.change(|data| data.ring_by(RANI).expect("it rings"));
    app.click("answer-call");
    let state = app.data(|data| data.my_call().map(|call| call.state));
    assert_eq!(state, Some(CallState::Running));
    let is_covered = app.shell.read_with(app.cx, |shell, _| shell.is_covered());
    assert!(!is_covered && app.is_shown("call-page"));
}

#[gpui_kit::test]
async fn another_workspace_has_the_same_connection(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let other = app.data(|data| data.workspaces()[1].id);
    app.change(|data| data.set_connection(Connection::Offline));
    app.act(|shell, window, cx| shell.switch_workspace(other, window, cx));
    assert_eq!(app.data(Workspace::connection), Connection::Offline);
}

#[gpui_kit::test]
async fn buttons_in_the_field_do_their_work_and_leave_the_keyboard_there(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.input("Halo ");
    // A name from the list above the field.
    app.click("mention");
    assert!(app.is_shown("suggestions"));
    app.press("enter");
    app.input("satu");
    let draft = app.draft();
    assert!(
        draft.starts_with("Halo @") && draft.ends_with("satu"),
        "{draft}"
    );

    // The panel has a field of its own.
    app.click("emoji-button");
    assert!(app.is_shown("emoji-panel"));
    app.input("truk");
    app.settle();
    assert!(!app.draft().contains("truk"));
    app.press("enter");
    app.settle();
    app.input("dua");
    assert!(app.draft().ends_with("dua"), "{}", app.draft());

    // The question before many people.
    app.act(|shell, window, cx| {
        let composer = shell.active_chat().read(cx).composer().clone();
        composer.update(cx, |it, cx| it.set_draft("@kanal rapat".into(), window, cx));
    });
    app.press("escape");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("crowd-question"));
    app.click("crowd-back");
    assert!(!app.is_shown("crowd-question"));
    app.input(" dimulai");
    assert_eq!(app.draft(), "@kanal rapat dimulai");
}

#[gpui_kit::test]
async fn an_edited_message_is_saved_with_the_pointer(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.send("Rak satu");
    app.press("up");
    app.settle();
    app.input(" dan dua");
    app.click("save-edit");
    assert_eq!(app.last_message(LAUNCH), "Rak satu dan dua");
    app.send("Lanjut");
    assert_eq!(app.last_message(LAUNCH), "Lanjut");
}

#[gpui_kit::test]
async fn letters_in_the_reason_answer_nothing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.act(Shell::open_approvals);
    app.press("down");
    app.press("enter");
    app.settle();
    let shown = app.shell.read_with(app.cx, Shell::shown_approval);
    let id = shown.expect("an open request");
    let me = app.data(Workspace::me);
    let is_open = |data: &Workspace| data.approval(id).is_some_and(|it| it.is_turn_of(me));
    app.press("d");
    app.settle();
    app.press("a");
    app.press("d");
    assert!(app.data(is_open));
    app.click("decline-approval");
    let reason = app.data(|data| {
        let approvers = &data.approval(id).expect("it").approvers;
        let mine = approvers.iter().find(|it| it.member == me);
        mine.and_then(|it| it.answer.clone())
            .map(|it| it.reason.to_string())
    });
    assert_eq!(reason.as_deref(), Some("ad"));
}

#[gpui_kit::test]
async fn the_title_can_be_written_right_after_the_kind(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.act(Shell::open_approvals);
    app.click("new-approval");
    app.click("ask-other");
    app.input("Akses gudang malam");
    app.click("confirm-form");
    // Only the approver is missing, and the keyboard is where that is chosen.
    app.input("Hendra");
    app.press("enter");
    app.click("confirm-form");
    let is_asked = app.data(|data| {
        let mut mine = data.my_approvals().into_iter();
        mine.any(|it| &*it.title == "Akses gudang malam")
    });
    assert!(is_asked);
}
