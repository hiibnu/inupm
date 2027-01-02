//! Faults that a review of the shell found, each with what should happen.

#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, component::Root};
use inupm::{Mode, Shell, Subject};
use inupm_domain::{ConversationId, DocHome, MemberId, Moment, TaskId, Workspace};
use inupm_settings::Span;
use inupm_ui::{ShowPerson, cmd};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
/// A private channel.
const FINANCE: ConversationId = ConversationId(4);
const RANI: MemberId = MemberId(2);

impl TestApp<'_> {
    fn edit<R>(&mut self, edit: impl FnOnce(&mut Workspace) -> R) -> R {
        let result = self.workspace.update(self.cx, |data, cx| {
            cx.notify();
            edit(data)
        });
        self.cx.run_until_parked();
        self.settle();
        result
    }

    fn here(&mut self) -> ConversationId {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.active_chat().read(cx).conversation()
        })
    }

    fn open_apart(&mut self, subject: Subject) -> AnyWindowHandle {
        let (shell, main) = (self.shell.clone(), self.window);
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_apart(subject, window, cx));
        });
        self.turn_to_other(main);
        main
    }

    /// Goes on in the window that was opened next to the main one.
    fn turn_to_other(&mut self, main: AnyWindowHandle) {
        self.cx.run_until_parked();
        let windows = self.cx.update(|cx| cx.windows());
        let other = windows.into_iter().find(|window| *window != main);
        self.window = other.expect("a second window");
        self.settle();
    }

    /// The shell of the window that the test goes on in.
    fn shell_here(&mut self) -> Entity<Shell> {
        self.step(|window, cx| {
            let root = window.root::<Root>().flatten().expect("a root");
            let view = root.read(cx).view().clone();
            view.downcast::<Shell>().expect("a shell")
        })
    }
}

#[gpui_kit::test]
async fn an_own_window_leads_to_someone_in_the_office(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let main = app.open_apart(Subject::Conversation(DESIGN));
    app.step(|window, cx| window.dispatch_action(Box::new(ShowPerson { member: RANI }), cx));
    app.settle();
    let shown = app
        .shell_here()
        .read_with(app.cx, |shell, _| shell.shown_person());
    assert_eq!(shown, Some(RANI));
    app.click("visit-person");
    app.window = main;
    app.settle();
    let mode = app.shell.read_with(app.cx, |shell, _| shell.mode());
    assert_eq!(mode, Mode::Office);
}

#[gpui_kit::test]
async fn a_channel_left_in_another_window_goes_off_screen(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(FINANCE);
    app.edit(|data| data.leave_chat(FINANCE).expect("left"));
    assert_ne!(app.here(), FINANCE);
    app.press(cmd!("["));
    assert_ne!(app.here(), FINANCE);
    app.send("Masih bisa menulis");
    let here = app.here();
    assert_eq!(app.last_message(here), "Masih bisa menulis");
}

#[gpui_kit::test]
async fn back_leads_elsewhere_after_leaving_a_channel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.visit(FINANCE);
    app.visit(LAUNCH);
    app.edit(|data| data.leave_chat(FINANCE).expect("left"));
    app.press(cmd!("["));
    app.settle();
    assert_eq!(app.here(), DESIGN);
}

#[gpui_kit::test]
async fn the_notice_of_a_message_does_not_lead_into_a_thread(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    let parent = app.chat(LAUNCH, |chat| {
        chat.messages
            .iter()
            .find(|it| !it.replies.is_empty())
            .expect("a thread")
            .id
    });
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(LAUNCH, parent, true, window, cx);
        });
    });
    app.settle();
    app.edit(|data| data.say_by(LAUNCH, None, RANI, "Label sudah siap."));
    app.press(cmd!("shift-i"));
    app.settle();
    app.send("Terima kasih");
    assert_eq!(app.last_message(LAUNCH), "Terima kasih");
}

#[gpui_kit::test]
async fn an_own_window_says_that_its_channel_was_left(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let main = app.window;
    // The last entry opens the conversation in a window of its own.
    app.open_menu(("conversation", FINANCE.0));
    app.press("up");
    app.pick(0);
    app.turn_to_other(main);
    let left = app.edit(|data| data.leave_chat(FINANCE).expect("left"));
    assert!(app.is_shown("close-window"));
    app.edit(|data| data.undo_chat_change(&left));
    assert!(!app.is_shown("close-window"));
}

#[gpui_kit::test]
async fn back_skips_a_document_that_was_deleted_elsewhere(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let doc = app.data(|data| {
        let docs = data.docs_in(DocHome::Channel(LAUNCH));
        docs.first().expect("a document").id
    });
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.open_doc(doc, window, cx)));
    app.settle();
    app.visit(DESIGN);
    app.edit(|data| data.delete_doc(doc));
    app.press(cmd!("["));
    app.settle();
    assert_eq!(app.here(), LAUNCH);
    app.send("Di sini");
    assert_eq!(app.last_message(LAUNCH), "Di sini");
}

#[gpui_kit::test]
async fn hiding_the_sidebar_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    for page in [false, true] {
        if page {
            app.click("my-tasks");
        }
        for count in 1..6 {
            for _ in 0..count {
                app.press("shift-tab");
            }
            app.press(cmd!("\\"));
            app.settle();
            let is_somewhere =
                app.step(|window, cx| window.focused(cx).is_some_and(|it| it.is_rendered(window)));
            assert!(is_somewhere, "page: {page}, steps: {count}");
            app.press(cmd!("\\"));
            app.settle();
        }
    }
}

#[gpui_kit::test]
async fn the_thread_of_a_channel_that_was_left_closes(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let me = app.data(Workspace::me);
    let by = app.chat(FINANCE, |chat| {
        let mut members = chat.members.iter().copied();
        members.find(|id| *id != me).expect("someone else")
    });
    let said = app.edit(|data| data.say_by(FINANCE, None, by, "Angka bulan ini"));
    let parent = said.expect("a message").id;
    app.edit(|data| data.say_by(FINANCE, Some(parent), by, "@Bima, tolong cek"));
    app.click("inbox");
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(FINANCE, parent, true, window, cx);
        });
    });
    app.settle();
    app.edit(|data| data.leave_chat(FINANCE).expect("left"));
    let shown = |app: &mut TestApp<'_>| {
        let shell = app.shell.clone();
        shell.read_with(app.cx, Shell::shown_thread)
    };
    assert_eq!(shown(&mut app), None);
    // The notice about it leads nowhere any more.
    app.press(cmd!("shift-i"));
    app.settle();
    assert_eq!(shown(&mut app), None);
}

#[gpui_kit::test]
async fn a_channel_left_in_the_office_is_not_there_afterwards(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(FINANCE);
    app.press(cmd!("shift-o"));
    app.edit(|data| data.leave_chat(FINANCE).expect("left"));
    app.press(cmd!("shift-o"));
    app.settle();
    let here = app.here();
    assert_ne!(here, FINANCE);
    app.input("Halo");
    app.press("enter");
    assert_eq!(app.last_message(here), "Halo");
}

#[gpui_kit::test]
async fn a_chosen_end_that_has_passed_does_not_swallow_the_next_status(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!(","));
    app.click("settings-status");
    let shell = app.shell.clone();
    let page = shell.read_with(app.cx, |shell, _| shell.settings().expect("a page").clone());
    // Chosen for an earlier status, on a page that stayed as it was.
    let passed = Moment::new(0, 9, 0);
    app.click("settings.suggest_meeting");
    page.update(app.cx, |page, cx| page.set_span(Span::Until(passed), cx));
    app.click("set-status");
    assert!(app.data(|data| data.status(data.me()).is_some()));
}

#[gpui_kit::test]
async fn a_closed_dialog_gives_the_keyboard_back_to_where_it_came_from(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    let task = TaskId(209);
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_task(task, true, window, cx));
    });
    app.settle();
    for close in ["escape", "enter"] {
        // Shares the task that has the keyboard.
        app.press("f");
        app.settle();
        assert!(app.is_shown("confirm-form"));
        if close == "enter" {
            app.input("desain");
            app.press("enter");
            app.settle();
        }
        app.press(close);
        app.settle();
        assert!(!app.is_shown("confirm-form"));
    }
    app.press("f");
    app.settle();
    assert!(app.is_shown("confirm-form"));
}
