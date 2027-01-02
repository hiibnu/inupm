//! Faults that a review of calls, meetings, and commands found.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::time::Duration;

use common::TestApp;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, component::Root, px, size,
};
use inupm::{Shell, Subject};
use inupm_domain::{
    CallState, Connection, Conversation, ConversationId, DraftPlace, MeetingId, MemberId,
    MessageId, Workspace, WorkspaceId, mock,
};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
/// Only its managers write there, and the current member is none.
const NEWS: ConversationId = ConversationId(5);
const RANI: MemberId = MemberId(2);
/// Someone who picks up.
const BIMA: MemberId = MemberId(6);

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

    fn wait(&mut self, millis: u64) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(millis));
        self.cx.run_until_parked();
        self.settle();
    }

    fn act(
        &mut self,
        then: impl FnOnce(&mut Shell, &mut gpui_kit::Window, &mut gpui_kit::Context<Shell>),
    ) {
        let shell = self.shell.clone();
        self.step(|window, cx| shell.update(cx, |shell, cx| then(shell, window, cx)));
        self.settle();
    }

    fn state(&mut self) -> Option<CallState> {
        self.data(|data| data.my_call().map(|call| call.state))
    }

    fn draft(&mut self, place: DraftPlace) -> String {
        self.data(|data| {
            data.draft(place)
                .map_or_default(|draft| draft.text.to_string())
        })
    }

    /// Goes to a few minutes before the meeting of today, and is reminded.
    fn reminded(&mut self) -> MeetingId {
        let id = self.change(soon);
        assert!(self.is_shown("join-reminder"));
        id
    }

    fn open_apart(&mut self, subject: Subject) -> AnyWindowHandle {
        let main = self.window;
        self.act(|shell, window, cx| shell.open_apart(subject, window, cx));
        let windows = self.cx.update(|cx| cx.windows());
        let other = windows.into_iter().find(|window| *window != main);
        self.window = other.expect("a second window");
        self.shell = self.step(|window, cx| {
            let root = window.root::<Root>().flatten().expect("a root");
            let view = root.read(cx).view().clone();
            view.downcast::<Shell>().expect("a shell")
        });
        self.settle();
        main
    }
}

fn soon(data: &mut Workspace) -> MeetingId {
    let meeting = data.meetings_ahead(LAUNCH)[0];
    let (id, left) = (meeting.id, meeting.at.minutes_since(data.now()));
    mock::skip(data, left - 8);
    id
}

/// Opens the window with data that is ready for something.
async fn open_with(
    cx: &mut TestAppContext,
    ready: impl FnOnce(&mut Workspace),
) -> (AnyWindowHandle, Entity<Shell>, Entity<Workspace>) {
    cx.update(inupm::init);
    let workspace = cx.new(|_| {
        let mut data = mock::workspace();
        ready(&mut data);
        data
    });
    let shared = workspace.clone();
    let opening = cx.update(|cx| {
        let bounds = Bounds::new(Point::default(), size(px(1440.), px(1100.)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| Shell::new(shared, window, cx))
        })
    });
    let (window, shell) = opening.await.expect("open the test window");
    (window, shell, workspace)
}

// Meetings

#[gpui_kit::test]
async fn a_meeting_that_is_due_at_the_start_is_told(cx: &mut TestAppContext) {
    let (window, shell, workspace) = open_with(cx, |data| {
        soon(data);
    })
    .await;
    let mut app = TestApp {
        window,
        shell,
        workspace,
        cx,
    };
    app.settle();
    assert!(app.is_shown("join-reminder"));
    app.click("join-reminder");
    assert!(app.is_shown("call-page"));
}

#[gpui_kit::test]
async fn a_reminder_goes_when_its_meeting_moves(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.reminded();
    app.change(|data| {
        let mut plan = data.meeting(id).expect("it").plan.clone();
        plan.at = plan.at.plus_minutes(180);
        data.edit_meeting(id, plan).expect("changed");
    });
    assert!(!app.is_shown("join-reminder"), "it is hours away");
    // It is told again in time.
    app.change(|data| mock::skip(data, 180));
    assert!(app.is_shown("join-reminder"));
}

#[gpui_kit::test]
async fn a_reminder_goes_with_the_conversation(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.reminded();
    app.change(|data| data.leave_chat(LAUNCH).expect("left"));
    assert!(!app.is_shown("join-reminder"));
}

#[gpui_kit::test]
async fn a_reminder_goes_once_someone_is_there(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.reminded();
    app.act(|shell, window, cx| shell.join_meeting(id, window, cx));
    assert!(app.is_shown("call-page"));
    assert!(!app.is_shown("join-reminder"));
}

#[gpui_kit::test]
async fn nobody_is_sent_to_a_meeting_that_is_over(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.reminded();
    app.change(|data| mock::skip(data, 90));
    assert!(!app.is_shown("join-reminder"), "there is nowhere to go");
    assert!(app.is_shown("show-reminder"), "but it was missed");
}

// Calls

#[gpui_kit::test]
async fn one_call_rings_while_another_goes_out(cx: &mut TestAppContext) {
    cx.update(inupm::let_colleagues_answer);
    let mut app = TestApp::open(cx).await;
    app.change(|data| data.ring_by(RANI).expect("she calls"));
    app.act(|shell, window, cx| shell.call_person(BIMA, window, cx));
    assert_eq!(app.state(), Some(CallState::Ringing));
    app.wait(3000);
    assert_eq!(app.state(), Some(CallState::Running), "they pick up");
    assert!(app.is_shown("answer-call"), "she still calls");
    app.wait(26_000);
    assert!(app.data(|data| data.incoming_call().is_none()));
    assert!(!app.is_shown("answer-call"));
    assert_eq!(app.state(), Some(CallState::Running));
}

#[gpui_kit::test]
async fn a_call_that_rang_is_gone_after_another_workspace(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let here = app.data(Workspace::id);
    app.change(|data| data.ring_by(RANI).expect("she calls"));
    for id in [WorkspaceId(1), here] {
        app.act(|shell, window, cx| shell.switch_workspace(id, window, cx));
    }
    assert_eq!(app.data(Workspace::id), here);
    assert!(!app.is_shown("answer-call"));
}

// Commands

#[gpui_kit::test]
async fn a_crowd_is_asked_about_before_it_gets_a_later_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.send("/kirimnanti @kanal Besok libur");
    app.settle();
    assert!(app.is_shown("crowd-question"));
    assert_eq!(app.draft(DraftPlace::Chat(LAUNCH)), "@kanal Besok libur");
    // The second time answers, and only the time is left to choose.
    app.press("enter");
    app.settle();
    assert!(!app.is_shown("crowd-question"));
    assert_eq!(app.draft(DraftPlace::Chat(LAUNCH)), "@kanal Besok libur");
}

#[gpui_kit::test]
async fn a_status_is_one_line(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.input("/status Di gudang");
    app.press("shift-enter");
    app.send("sampai sore");
    app.settle();
    let status = app.data(|data| data.status(data.me()).map(|it| it.text.to_string()));
    assert_eq!(status.as_deref(), Some("Di gudang sampai sore"));
}

#[gpui_kit::test]
async fn someone_is_called_from_a_thread_where_only_managers_post(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let parent = app.chat(NEWS, |chat| {
        let mut said = chat.messages.iter().filter(|it| it.is_said());
        said.next().map_or(MessageId(0), |it| it.id)
    });
    app.act(|shell, window, cx| shell.open_thread(NEWS, parent, true, window, cx));
    app.send("/panggil");
    app.settle();
    assert_eq!(app.state(), None);
    let place = DraftPlace::Thread(NEWS, parent);
    assert_eq!(app.draft(place), "/panggil", "nothing happened");
    app.press(cmd!("a"));
    app.send("/panggil rani");
    app.settle();
    assert_eq!(app.state(), Some(CallState::Ringing));
    assert_eq!(app.draft(place), "");
}

#[gpui_kit::test]
async fn commands_work_in_a_window_of_its_own(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_apart(Subject::Conversation(DESIGN));
    app.send("/tugas Dari jendela lain");
    app.settle();
    assert!(app.is_shown("create-task"));
    app.click("create-task");
    assert!(app.data(|data| {
        let mut tasks = data.tasks();
        tasks.any(|task| &*task.title == "Dari jendela lain")
    }));
    assert_eq!(app.draft(DraftPlace::Chat(DESIGN)), "");

    app.send("/bisukan");
    app.settle();
    assert!(app.chat(DESIGN, Conversation::is_muted));
    app.click("undo-mute");
    assert!(!app.chat(DESIGN, Conversation::is_muted));

    app.act(|shell, window, cx| shell.open_conversation(DESIGN, window, cx));
    app.send("/rapat Cek kemasan");
    app.settle();
    assert!(app.is_shown("meeting-form"));
    app.click("confirm-form");
    assert_eq!(app.draft(DraftPlace::Chat(DESIGN)), "");

    app.act(|shell, window, cx| shell.open_conversation(DESIGN, window, cx));
    app.send("/panggil rani");
    app.settle();
    assert_eq!(app.state(), Some(CallState::Ringing));
    assert!(app.is_shown("call-page"));
    app.click("call-leave");
    assert!(!app.is_shown("call-page"));
    app.send("Masih di sini");
    assert_eq!(app.last_message(DESIGN), "Masih di sini");
}

#[gpui_kit::test]
async fn a_command_that_cannot_run_keeps_its_words(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.change(|data| data.set_connection(Connection::Offline));
    app.send("/panggil rani");
    app.settle();
    assert_eq!(app.state(), None);
    assert_eq!(app.draft(DraftPlace::Chat(LAUNCH)), "/panggil rani");
}

#[gpui_kit::test]
async fn words_on_several_lines_fit_the_title_of_a_form(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.input("/tugas Pesan lakban");
    app.press("shift-enter");
    app.send("dan kardus");
    app.settle();
    app.click("create-task");
    let titles = app.data(|data| {
        let tasks = data.tasks().filter(|it| it.title.contains("lakban"));
        tasks.map(|it| it.title.to_string()).collect::<Vec<_>>()
    });
    assert_eq!(titles, ["Pesan lakban dan kardus"]);
}
