//! What reaches someone who is not looking at the window: the sound of a notice, the
//! notices of the system, and the application that opens with the computer.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::{
    cell::Cell,
    io,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use common::TestApp;
use gpui_kit::{
    SystemNotification, SystemNotificationResponse, TestAppContext, VisualTestContext,
    component::WindowExt,
};
use inupm_domain::{Attention, ConversationId, MemberId, Workspace, WorkspaceId, mock};
use inupm_media::AutostartError;
use inupm_settings::Section;
use inupm_ui::{Chime, News, Preferences, cmd};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const RANI: MemberId = MemberId(2);

impl TestApp<'_> {
    fn with_rani(&mut self) -> ConversationId {
        self.data(|data| data.direct_with(RANI).expect("a chat with Rani"))
    }

    fn change<R>(&mut self, edit: impl FnOnce(&mut Workspace) -> R) -> R {
        let result = self.workspace.update(self.cx, |data, cx| {
            cx.notify();
            edit(data)
        });
        self.cx.run_until_parked();
        self.settle();
        result
    }

    fn work_here(&mut self) {
        self.step(|window, _| window.activate_window());
    }

    fn work_elsewhere(&mut self) {
        VisualTestContext::from_window(self.window, self.cx).deactivate_window();
        assert!(!self.step(|window, _| window.is_window_active()));
    }

    fn here(&mut self) -> ConversationId {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.active_chat().read(cx).conversation()
        })
    }

    fn notices(&mut self) -> usize {
        self.step(|window, cx| window.notifications(cx).len())
    }

    /// What the system shows now.
    fn outside(&self) -> Vec<SystemNotification> {
        self.cx.delivered_system_notifications()
    }

    fn choose(&mut self, notice: &SystemNotification) {
        let tag = notice.tag.clone();
        let chosen = SystemNotificationResponse {
            tag,
            action_id: None,
        };
        self.cx.simulate_system_notification_response(chosen);
        self.cx.run_until_parked();
        self.settle();
    }

    /// Counts how often a notice rings.
    fn count_rings(&mut self) -> Rc<Cell<usize>> {
        let rings = Rc::new(Cell::new(0));
        let count = rings.clone();
        let ring = move || count.set(count.get() + 1);
        self.cx.update(|cx| inupm::let_notices_ring(cx, ring));
        rings
    }
}

// Notices of the system

#[gpui_kit::test]
async fn words_that_nobody_sees_are_told_by_the_system(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.work_here();
    app.change(|data| data.say_by(rani, None, RANI, "Satu"));
    assert_eq!((app.notices(), app.outside().len()), (1, 0));

    app.work_elsewhere();
    app.change(|data| data.say_by(rani, None, RANI, "Denahnya\nsudah saya kirim."));
    let told = app.outside();
    assert_eq!(told.len(), 1);
    let name = app.data(|data| data.member(RANI).expect("Rani").name.to_string());
    assert_eq!(told[0].title, name);
    assert_eq!(told[0].body, "Denahnya sudah saya kirim.");

    // The next words take the place of the last, and lead there.
    app.change(|data| data.say_by(rani, None, RANI, "Sudah masuk?"));
    let told = app.outside();
    assert_eq!((told.len(), told[0].body.as_str()), (1, "Sudah masuk?"));
    app.choose(&told[0]);
    assert_eq!((app.here(), app.notices()), (rani, 0));
    assert!(app.step(|window, _| window.is_window_active()));
}

#[gpui_kit::test]
async fn words_of_others_are_never_tags(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.change(|data| data.say_by(rani, None, RANI, "<img src=\"x\"> & <b>"));
    let expected = if cfg!(any(target_os = "macos", windows)) {
        "<img src=\"x\"> & <b>"
    } else {
        "&lt;img src=\"x\"&gt; &amp; &lt;b&gt;"
    };
    assert_eq!(app.outside()[0].body, expected);
}

#[gpui_kit::test]
async fn a_lot_at_once_is_one_notice_that_leads_to_the_inbox(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.change(|data| {
        for chat in [rani, DESIGN, ConversationId(2)] {
            data.say_by(chat, None, RANI, "Ada kabar");
        }
    });
    let told = app.outside();
    assert_eq!(told.len(), 1);
    app.choose(&told[0]);
    assert!(
        app.shell
            .read_with(app.cx, |shell, _| shell.inbox().is_some())
    );
    assert_eq!(app.notices(), 0);
}

#[gpui_kit::test]
async fn whoever_wants_quiet_hears_and_sees_nothing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rings = app.count_rings();
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.change(|data| {
        data.set_attention(rani, Attention::Nothing);
        data.say_by(rani, None, RANI, "Satu");
    });
    app.change(|data| data.set_attention(rani, Attention::All));
    app.cx
        .update(|cx| Preferences::change(cx, |it| it.news = News::Mentions));
    app.change(|data| data.say_by(rani, None, RANI, "Dua"));
    app.cx
        .update(|cx| Preferences::change(cx, |it| it.news = News::All));
    app.press(cmd!("shift-m"));
    app.change(|data| data.say_by(rani, None, RANI, "Tiga"));
    assert_eq!((app.outside().len(), rings.get()), (0, 0));
}

#[gpui_kit::test]
async fn a_call_is_told_as_long_as_it_rings(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rings = app.count_rings();
    app.change(|data| data.ring_by(RANI).expect("she calls"));
    let told = app.outside();
    assert_eq!((told.len(), rings.get()), (1, 1));
    // The buttons are in the window.
    app.choose(&told[0]);
    assert!(app.is_shown("answer-call"));

    app.work_elsewhere();
    app.click("decline-call");
    app.change(|data| data.ring_by(RANI).expect("she calls again"));
    assert_eq!(app.outside().len(), 1);
    app.click("decline-call");
    assert_eq!(app.outside().len(), 0);
}

#[gpui_kit::test]
async fn a_reminder_outside_leads_to_its_meeting(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rings = app.count_rings();
    let meeting = app.data(|data| data.my_meetings().first().map(|it| (it.id, it.at)));
    let (id, at) = meeting.expect("a meeting");
    app.change(|data| mock::skip(data, at.minutes_since(data.now()) - 8));
    let told = app.outside();
    let told = told.iter().find(|it| it.tag == format!("meeting-{}", id.0));
    let told = told.expect("a reminder").clone();
    assert!(rings.get() > 0);
    app.choose(&told);
    let shown = app
        .shell
        .read_with(app.cx, |shell, _| shell.shown_meeting());
    assert_eq!(shown, Some(id));
}

#[gpui_kit::test]
async fn another_workspace_takes_the_notices_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.change(|data| data.say_by(rani, None, RANI, "Satu"));
    let told = app.outside();
    assert_eq!(told.len(), 1);
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.switch_workspace(WorkspaceId(1), window, cx);
        });
    });
    app.settle();
    assert!(app.outside().iter().all(|it| it.tag != told[0].tag));
    // One that the system still showed only brings the window to the front.
    let here = app.here();
    app.choose(&told[0]);
    assert_eq!(app.here(), here);
    assert!(app.step(|window, _| window.is_window_active()));
}

// The sound

#[gpui_kit::test]
async fn a_notice_rings_unless_the_settings_say_no(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rings = app.count_rings();
    let rani = app.with_rani();
    app.visit(LAUNCH);
    app.change(|data| data.say_by(rani, None, RANI, "Satu"));
    assert_eq!(rings.get(), 1);
    app.cx
        .update(|cx| Preferences::change(cx, |it| it.chime = Chime::Off));
    app.change(|data| data.say_by(rani, None, RANI, "Dua"));
    assert_eq!((rings.get(), app.notices()), (1, 1));
}

// With the computer

/// Plays the system, which notes what starts by itself.
#[derive(Default)]
struct Computer {
    starts: AtomicBool,
    refuses: AtomicBool,
    asked: AtomicUsize,
}

impl inupm::Starter for Computer {
    fn is_on(&self) -> io::Result<bool> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        Ok(self.starts.load(Ordering::Relaxed))
    }

    fn set(&self, is_on: bool) -> Result<(), AutostartError> {
        if self.refuses.load(Ordering::Relaxed) {
            return Err(AutostartError::NotInstalled);
        }
        self.starts.store(is_on, Ordering::Relaxed);
        Ok(())
    }
}

#[gpui_kit::test]
async fn the_settings_say_whether_it_opens_with_the_computer(cx: &mut TestAppContext) {
    let computer = Arc::new(Computer::default());
    let starts = || computer.starts.load(Ordering::Relaxed);
    cx.update(|cx| inupm::let_it_start_itself(cx, computer.clone()));
    let mut app = TestApp::open(cx).await;
    // Nobody asks the computer before someone opens the settings.
    assert_eq!(computer.asked.load(Ordering::Relaxed), 0);
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(Some(Section::System), window, cx);
        });
    });
    app.settle();
    app.click("autostart");
    assert!(starts());
    app.click("autostart");
    assert!(!starts());

    // It was switched on in the settings of the computer meanwhile.
    app.work_elsewhere();
    computer.starts.store(true, Ordering::Relaxed);
    app.work_here();
    app.settle();
    app.click("autostart");
    assert!(!starts());

    // What the computer refuses does not look as if it was done.
    computer.refuses.store(true, Ordering::Relaxed);
    app.click("autostart");
    computer.refuses.store(false, Ordering::Relaxed);
    app.click("autostart");
    assert!(starts());
}

#[gpui_kit::test]
async fn without_a_way_to_start_there_is_no_switch(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(Some(Section::System), window, cx);
        });
    });
    app.settle();
    assert!(app.is_shown("enter-sends") && !app.is_shown("autostart"));
}
