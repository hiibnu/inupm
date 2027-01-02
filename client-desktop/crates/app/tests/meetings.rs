//! Planned meetings: their form.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::TestAppContext;
use inupm_domain::{ConversationId, Workspace};
use inupm_ui::cmd;

const DESIGN: ConversationId = ConversationId(3);

#[gpui_kit::test]
async fn whoever_takes_over_a_meeting_stays_in_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let planned = |app: &mut TestApp| app.data(|data| data.meetings_ahead(DESIGN)[0].clone());
    let before = planned(&mut app);
    let me = app.data(Workspace::me);
    assert!(before.by != me && before.people.contains(&me));
    let by = before.by;
    app.workspace.update(app.cx, |data, cx| {
        data.deactivate(by).expect("they leave");
        cx.notify();
    });
    app.settle();
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_meeting(before.id, true, window, cx);
        });
    });
    app.settle();
    app.click("edit-meeting");
    app.settle();
    app.press(cmd!("a"));
    app.input("Revisi label");
    app.press("enter");
    app.settle();
    let after = planned(&mut app);
    assert_eq!(&*after.title, "Revisi label");
    assert_eq!(after.people[0], before.by);
    assert!(after.people.contains(&me));
}
