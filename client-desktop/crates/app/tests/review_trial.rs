//! Faults that long journeys through the whole application found.

#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{
    AnyWindowHandle, Entity, Focusable, TestAppContext,
    component::{Root, WindowExt},
    test::TestWindowExt,
};
use inupm::{Shell, Subject};
use inupm_chat::ComposerEvent;
use inupm_domain::{ConversationId, DocHome, DocId, MemberId, ProjectId, TaskStatus, Workspace};
use inupm_tasks::Scope;
use inupm_ui::{Preferences, TextSize, cmd};

const LAUNCH: ConversationId = ConversationId(1);
const PORTAL: ProjectId = ProjectId(1);
const RANI: MemberId = MemberId(2);
/// How far down it is in the menu of a message.
const MAKE_TASK: usize = 2;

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

    /// Opens a blank document of the channel, ready to be written.
    fn blank_doc(&mut self) -> DocId {
        let before = self.data(|data| data.all_docs().len());
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.new_doc(DocHome::Channel(LAUNCH), window, cx);
            });
        });
        self.settle();
        assert_eq!(self.data(|data| data.all_docs().len()), before + 1);
        self.data(|data| {
            let docs = data.all_docs().into_iter();
            docs.map(|doc| doc.id).max_by_key(|id| id.0).expect("it")
        })
    }

    fn has_doc(&mut self, id: DocId) -> bool {
        self.data(|data| data.all_docs().iter().any(|doc| doc.id == id))
    }

    /// Does something with the shell of the window that the test goes on in.
    fn on_shell(
        &mut self,
        act: impl FnOnce(&mut Shell, &mut gpui_kit::Window, &mut gpui_kit::Context<Shell>),
    ) {
        self.step(|window, cx| {
            let root = window.root::<Root>().flatten().expect("a root");
            let view = root.read(cx).view().clone();
            let shell: Entity<Shell> = view.downcast().expect("a shell");
            shell.update(cx, |shell, cx| act(shell, window, cx));
        });
        self.settle();
    }
}

#[gpui_kit::test]
async fn a_key_means_the_task_with_the_outline(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.on_shell(|shell, window, cx| {
        shell.open_tasks(Scope::Project(PORTAL), window, cx);
    });
    let done = |data: &Workspace| {
        let tasks = data.tasks();
        tasks
            .filter(|it| it.project == PORTAL && it.status == TaskStatus::Done)
            .count()
    };
    let before = app.data(done);
    app.press("s");
    app.settle();
    // The first task has not begun, and the last status is the end.
    app.press("up");
    app.press("enter");
    app.settle();
    assert_eq!(app.data(done), before + 1);
}

#[gpui_kit::test]
async fn a_key_means_the_request_with_the_outline(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.on_shell(Shell::open_approvals);
    assert!(app.shell.read_with(app.cx, Shell::shown_approval).is_none());
    app.press("space");
    app.settle();
    assert!(app.shell.read_with(app.cx, Shell::shown_approval).is_some());
}

#[gpui_kit::test]
async fn the_shortcuts_work_from_a_notice(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rani = app.data(|data| data.direct_with(RANI)).expect("a chat");
    app.visit(LAUNCH);
    app.edit(|data| data.say_by(rani, None, RANI, "Jadi jam berapa?"));
    let notices = app.step(|window, cx| window.notifications(cx).len());
    assert_eq!(notices, 1);
    app.step(|window, cx| {
        let shell = window.context_stack();
        assert!(shell.iter().any(|it| it.contains("Shell")));
        // Tab goes on to the notice after everything in the window.
        for _ in 0..200 {
            window.focus_next(cx);
            window.render_frame(cx);
            let stack = window.context_stack();
            if !stack.iter().any(|it| it.contains("Shell")) {
                return;
            }
        }
        panic!("the keyboard never left the shell");
    });
    app.press(cmd!("k"));
    app.settle();
    assert!(app.is_shown("switcher"));
}

#[gpui_kit::test]
async fn the_sides_of_a_channel_open_from_its_call(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.click("chat-call");
    assert!(app.is_shown("call-page"));
    app.press(cmd!("3"));
    app.settle();
    assert!(!app.is_shown("call-page"));
    let list = app.shell.read_with(app.cx, |shell, _| {
        shell.docs(DocHome::Channel(LAUNCH)).is_some()
    });
    assert!(list);
}

#[gpui_kit::test]
async fn a_time_asked_from_the_page_leads_back_to_its_field(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.on_shell(Shell::open_threads);
    app.press("down");
    app.press("enter");
    app.settle();
    assert!(app.shell.read_with(app.cx, Shell::shown_thread).is_some());
    app.on_shell(|shell, window, cx| {
        let page = shell.threads().expect("the page").clone();
        page.focus_handle(cx).focus(window, cx);
    });
    app.press("r");
    app.settle();
    app.input("Nanti saja");
    let field = app.shell.read_with(app.cx, |shell, cx| {
        let page = shell.threads().expect("the page").read(cx);
        page.reply_field().expect("an answer").clone()
    });
    field.update(app.cx, |_, cx| cx.emit(ComposerEvent::Later(None)));
    app.cx.run_until_parked();
    app.settle();
    app.press("escape");
    app.settle();
    let is_back =
        app.step(|window, cx| field.read(cx).field_focus(cx).contains_focused(window, cx));
    assert!(is_back);
}

#[gpui_kit::test]
async fn the_last_words_before_a_channel_closes_are_kept(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let doc = app.blank_doc();
    app.input("Rencana baru");
    app.edit(|data| data.set_archived(LAUNCH, true));
    let title = app.data(|data| data.doc(doc).expect("it").title().to_string());
    assert_eq!(title, "Rencana baru");
    assert!(!app.data(|data| data.can_write_docs(DocHome::Channel(LAUNCH))));
}

#[gpui_kit::test]
async fn a_blank_document_stays_while_a_window_shows_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let doc = app.blank_doc();
    let main = app.window;
    app.on_shell(|shell, window, cx| shell.open_apart(Subject::Doc(doc), window, cx));
    let windows = app.cx.update(|cx| cx.windows());
    let other: AnyWindowHandle = windows
        .into_iter()
        .find(|it| *it != main)
        .expect("a window");
    app.settle();
    // The main window goes elsewhere.
    app.visit(ConversationId(3));
    assert!(app.has_doc(doc));
    app.window = other;
    app.settle();
    assert!(app.has_doc(doc));
    // The last one takes it along.
    app.press(cmd!("w"));
    app.window = main;
    app.settle();
    assert!(!app.has_doc(doc));
}

#[gpui_kit::test]
async fn the_kinds_of_a_request_fit_with_the_largest_text(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.cx
        .update(|cx| Preferences::change(cx, |it| it.text_size = TextSize::Larger));
    app.settle();
    app.on_shell(Shell::open_approvals);
    app.press("c");
    app.settle();
    let (kinds, content) = app.step(|window, _| {
        (
            window.find("ask-other").bounds(),
            window.find("dialog-content").bounds(),
        )
    });
    assert!(kinds.right() <= content.right(), "{kinds:?} in {content:?}");
}

/// A message becomes a task, the task gets its status, and the talk goes on in
/// the same field.
#[gpui_kit::test]
async fn a_message_becomes_a_task_while_the_talk_goes_on(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let words = "Pesan label untuk gudang Cikarang";
    app.visit(LAUNCH);
    app.send(words);
    let id = app.chat(LAUNCH, |chat| chat.messages.last().expect("it").id);
    app.open_menu(("message", id.0));
    app.pick(MAKE_TASK);
    app.press("enter");
    app.settle();
    let found = app.data(|data| {
        let mut tasks = data.tasks();
        tasks.find(|task| &*task.title == words).map(|task| task.id)
    });
    let task = found.expect("the task");
    app.on_shell(|shell, window, cx| shell.open_task(task, true, window, cx));
    app.press("s");
    app.settle();
    app.pick(2);
    let status = app.data(|data| data.task(task).expect("it").status);
    assert_eq!(status, TaskStatus::InProgress);
    app.press("escape");
    app.settle();
    app.send("Sudah saya buatkan tugas");
    assert_eq!(app.last_message(LAUNCH), "Sudah saya buatkan tugas");
}
