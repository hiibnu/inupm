//! What a role takes away is gone everywhere, not only on one page.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{TestAppContext, component::WindowExt};
use inupm_domain::{
    Access, ConversationId, Deed, RuleHome, RulePlan, Trigger, Weekdays, WorkspaceId, mock,
};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const HOME: WorkspaceId = WorkspaceId(0);
const FARM: WorkspaceId = WorkspaceId(1);

impl TestApp<'_> {
    fn become_guest(&mut self) {
        self.workspace.update(self.cx, |data, cx| {
            let me = data.me();
            data.set_access(me, Access::Guest).expect("another owner");
            cx.notify();
        });
        self.settle();
    }

    fn open_goals(&mut self) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_goals(window, cx));
        });
        self.settle();
    }

    fn switch(&mut self, id: WorkspaceId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.switch_workspace(id, window, cx));
        });
        self.settle();
    }
}

#[gpui_kit::test]
async fn neither_history_nor_a_shortcut_brings_a_guest_to_a_closed_page(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_goals();
    assert!(app.is_shown("new-goal"));
    app.visit(LAUNCH);
    app.become_guest();

    app.press(cmd!("["));
    app.settle();
    assert!(!app.is_shown("goal-list") && !app.is_shown("new-goal"));

    app.press(cmd!("shift-l"));
    app.settle();
    let shell = app.shell.clone();
    assert!(shell.read_with(app.cx, |shell, _| shell.channels().is_none()));
}

#[gpui_kit::test]
async fn the_switcher_offers_a_guest_no_closed_page_from_before(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_goals();
    app.visit(LAUNCH);
    app.become_guest();
    app.press(cmd!("k"));
    app.settle();
    assert!(app.step(WindowExt::has_active_dialog));
    app.press("enter");
    app.settle();
    assert!(!app.is_shown("new-goal"));
}

#[gpui_kit::test]
async fn a_guest_makes_no_goals_on_a_page_that_is_still_open(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_goals();
    app.become_guest();
    assert!(!app.is_shown("new-goal"));
    app.press("c");
    app.settle();
    assert!(!app.step(WindowExt::has_active_dialog));
}

#[gpui_kit::test]
async fn a_rule_that_was_due_elsewhere_runs_on_return(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rule = app.workspace.update(app.cx, |data, cx| {
        let at = data.now().plus_minutes(60);
        let plan = RulePlan {
            name: "Rekap".into(),
            home: RuleHome::Channel(LAUNCH),
            trigger: Trigger::Time {
                days: Weekdays::new(0..7).expect("days"),
                minute: at.hour() * 60 + at.minute(),
            },
            conditions: Vec::new(),
            deeds: vec![Deed::Post {
                chat: LAUNCH,
                text: "Waktunya rekap".into(),
            }],
        };
        cx.notify();
        data.make_rule(&plan).expect("complete").0
    });
    app.settle();
    app.switch(FARM);
    app.workspace.update(app.cx, |data, cx| {
        mock::skip(data, 90);
        cx.notify();
    });
    app.settle();
    app.switch(HOME);
    assert_eq!(app.data(|data| data.runs_of(rule).count()), 1);
    assert_eq!(app.last_message(LAUNCH), "Waktunya rekap");
}

#[gpui_kit::test]
async fn a_guest_does_not_stay_on_the_page_of_rules(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    let message = app.chat(LAUNCH, |chat| chat.messages.last().map(|it| it.id.0));
    let message = ("message", message.expect("mock"));
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_rules(None, window, cx));
    });
    app.settle();
    assert!(!app.is_shown(message));
    app.become_guest();
    assert!(app.is_shown(message));
    app.press(cmd!("["));
    app.settle();
    assert!(app.is_shown(message), "no step leads back");
}
