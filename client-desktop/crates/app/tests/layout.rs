//! Arranging the sidebar, two conversations beside each other, and windows of
//! their own, in the real interface.

#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{AnyWindowHandle, Modifiers, TestAppContext, test::TestWindowExt};
use inupm::Subject;
use inupm_domain::{ChatTab, ConversationId, DocHome, SectionId, Shelf, TaskId, Workspace};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
/// Has unread messages with two mentions.
const OPERATIONS: ConversationId = ConversationId(2);
const DESIGN: ConversationId = ConversationId(3);
const FINANCE: ConversationId = ConversationId(4);
const TASK: TaskId = TaskId(214);

impl TestApp<'_> {
    fn is_listed(&mut self, id: ConversationId) -> bool {
        self.is_shown(("conversation", id.0))
    }

    fn top(&mut self, id: ConversationId) -> f32 {
        self.step(|window, _| {
            let row = window.find(("conversation", id.0));
            f32::from(row.bounds().origin.y)
        })
    }

    fn shelf(&mut self, id: ConversationId) -> Shelf {
        self.data(|data| data.shelf(data.conversation(id).expect("it exists")))
    }

    fn add_section(&mut self, name: &str) -> SectionId {
        let workspace = self.workspace.clone();
        let id = self.step(|_, cx| {
            workspace.update(cx, |data, cx| {
                cx.notify();
                data.create_section(name)
            })
        });
        self.settle();
        id.expect("a new name")
    }

    fn drag(&mut self, from: impl Into<gpui_kit::ElementId>, to: impl Into<gpui_kit::ElementId>) {
        let (from, to) = (from.into(), to.into());
        self.step(|window, cx| window.drag_to(from, to, cx));
        self.settle();
    }

    /// Walks through the sidebar until `key` does something.
    fn press_on_the_way(&mut self, key: &str, is_done: impl Fn(&mut Self) -> bool) {
        for _ in 0..120 {
            self.press("shift-tab");
            self.press(key);
            if is_done(self) {
                return;
            }
        }
        panic!("the keyboard never got there");
    }

    fn click_beside(&mut self, id: ConversationId) {
        self.step(|window, cx| {
            let modifiers = Modifiers::secondary_key(cx);
            window.click_with_modifiers(("conversation", id.0), modifiers, cx);
        });
        self.settle();
    }

    fn sides(&mut self) -> (ConversationId, Option<ConversationId>) {
        self.shell.read_with(self.cx, |shell, cx| {
            (shell.chat().read(cx).conversation(), shell.beside())
        })
    }

    fn active(&mut self) -> ConversationId {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.active_chat().read(cx).conversation()
        })
    }

    fn windows(&mut self) -> usize {
        self.cx.update(|cx| cx.windows().len())
    }

    /// Opens something in its own window and goes on there.
    fn open_apart(&mut self, subject: Subject) -> AnyWindowHandle {
        let (shell, main) = (self.shell.clone(), self.window);
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_apart(subject, window, cx));
        });
        self.cx.run_until_parked();
        let windows = self.cx.update(|cx| cx.windows());
        let other = windows.into_iter().find(|window| *window != main);
        self.window = other.expect("a second window");
        self.settle();
        main
    }
}

#[gpui_kit::test]
async fn a_folded_part_keeps_what_is_new(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    assert!(app.is_listed(FINANCE));
    app.click(("channels-heading", 0_u64));
    assert!(app.data(|data| data.is_folded(Shelf::Channels)));
    // The one on screen and the ones with news stay.
    assert!(app.is_listed(LAUNCH) && app.is_listed(OPERATIONS));
    assert!(!app.is_listed(FINANCE));
    // Stepping goes through what is shown.
    app.press("alt-down");
    assert_eq!(app.active(), OPERATIONS);
    app.click(("channels-heading", 0_u64));
    assert!(app.is_listed(FINANCE));
}

#[gpui_kit::test]
async fn only_unread_conversations_are_listed(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("shift-u"));
    app.settle();
    assert!(app.is_listed(LAUNCH) && app.is_listed(OPERATIONS));
    assert!(!app.is_listed(FINANCE) && !app.is_shown(("projects-heading", 0_u64)));
    // One that was opened stays until something else is on screen.
    app.visit(OPERATIONS);
    assert!(app.is_listed(OPERATIONS));
    app.visit(LAUNCH);
    assert!(!app.is_listed(OPERATIONS));
    app.click("show-all-rows");
    assert!(!app.data(Workspace::is_unread_only));
    assert!(app.is_listed(OPERATIONS));
    assert!(app.is_listed(FINANCE));
    app.click("unread-only");
    assert!(!app.is_listed(FINANCE));
}

#[gpui_kit::test]
async fn a_part_is_sorted_by_name(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_menu(("channels-heading", 0_u64));
    app.pick(3);
    let mut names = app.data(|data| {
        let chats = [LAUNCH, OPERATIONS, DESIGN, FINANCE];
        chats.map(|id| {
            (
                data.conversation(id).expect("it exists").name.to_string(),
                id,
            )
        })
    });
    names.sort();
    let tops = names.map(|(_, id)| app.top(id));
    assert!(tops.is_sorted(), "{tops:?}");
}

#[gpui_kit::test]
async fn a_row_is_dragged_to_another_place(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    assert!(app.top(FINANCE) > app.top(DESIGN));
    app.drag(("conversation", FINANCE.0), ("conversation", LAUNCH.0));
    assert!(app.top(FINANCE) < app.top(DESIGN));

    let section = app.add_section("Penting");
    app.drag(("conversation", DESIGN.0), ("section-heading", section.0));
    assert_eq!(app.shelf(DESIGN), Shelf::Section(section));

    // A channel has no place among the chats.
    let before = app.data(|data| data.sections().to_vec());
    app.drag(("conversation", LAUNCH.0), ("chats-heading", 0_u64));
    assert_eq!(app.shelf(LAUNCH), Shelf::Channels);
    assert_eq!(app.data(|data| data.sections().to_vec()), before);
}

#[gpui_kit::test]
async fn a_section_is_dragged_behind_another(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let first = app.add_section("Satu");
    let second = app.add_section("Dua");
    app.drag(("section-heading", second.0), ("section-heading", first.0));
    assert_eq!(app.data(|data| data.sections()[0].id), second);
}

#[gpui_kit::test]
async fn the_keyboard_moves_rows_and_sections(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let first = app.add_section("Satu");
    let second = app.add_section("Dua");
    app.press_on_the_way("alt-shift-up", |app| {
        app.data(|data| data.sections()[0].id) == second
    });
    // The keyboard stays on what moved.
    app.press("alt-shift-down");
    assert_eq!(app.data(|data| data.sections()[0].id), first);

    app.visit(LAUNCH);
    app.press_on_the_way("alt-shift-up", |app| {
        [LAUNCH, OPERATIONS, DESIGN, FINANCE]
            .into_iter()
            .any(|id| matches!(app.shelf(id), Shelf::Section(_)))
    });
}

#[gpui_kit::test]
async fn two_conversations_stand_beside_each_other(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.input("draf kiri");
    app.click_beside(DESIGN);
    assert_eq!(app.sides(), (LAUNCH, Some(DESIGN)));
    assert_eq!(app.active(), DESIGN);
    app.send("Dari kanan");
    assert_eq!(app.last_message(DESIGN), "Dari kanan");

    // Each side keeps its own draft.
    app.visit(LAUNCH);
    assert_eq!(app.active(), LAUNCH);
    app.press("enter");
    assert_eq!(app.last_message(LAUNCH), "draf kiri");

    // Shortcuts act on the side with the keyboard.
    app.visit(DESIGN);
    app.press("alt-up");
    assert_eq!(app.sides().0, LAUNCH);
    let right = app.sides().1.expect("two sides");
    assert!(right != DESIGN && right != LAUNCH);
    app.press(cmd!("["));
    assert_eq!(app.sides(), (LAUNCH, Some(DESIGN)));

    app.press(cmd!("w"));
    app.settle();
    assert_eq!(app.sides(), (LAUNCH, None));
    app.send("Sendiri lagi");
    assert_eq!(app.last_message(LAUNCH), "Sendiri lagi");
}

#[gpui_kit::test]
async fn closing_the_left_side_keeps_the_right_one(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click_beside(DESIGN);
    app.input("belum selesai");
    app.visit(LAUNCH);
    app.press(cmd!("w"));
    app.settle();
    assert_eq!(app.sides(), (DESIGN, None));
    app.press("enter");
    assert_eq!(app.last_message(DESIGN), "belum selesai");
}

#[gpui_kit::test]
async fn a_page_hides_the_second_side_until_it_is_left(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click_beside(DESIGN);
    app.click("my-tasks");
    assert_eq!(app.sides().1, None);
    app.press(cmd!("["));
    app.settle();
    assert_eq!(app.sides(), (LAUNCH, Some(DESIGN)));
    // The left side comes to what stood on the right.
    app.press(cmd!("w"));
    app.settle();
    assert_eq!(app.sides().1, None);
}

#[gpui_kit::test]
async fn each_side_has_its_own_tab(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click_beside(DESIGN);
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.show_tab(ChatTab::Tasks, window, cx));
    });
    app.settle();
    let tabs = app.data(|data| (data.chat_tab(LAUNCH), data.chat_tab(DESIGN)));
    assert_eq!(tabs, (ChatTab::Messages, ChatTab::Tasks));
    let tasks = shell.read_with(app.cx, |shell, _| shell.tasks().is_some());
    assert!(tasks);
    app.visit(LAUNCH);
    app.send("Masih di sini");
    assert_eq!(app.last_message(LAUNCH), "Masih di sini");
}

#[gpui_kit::test]
async fn the_switcher_opens_a_conversation_beside(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let name = app.chat(DESIGN, |chat| chat.name.to_string());
    app.press(cmd!("k"));
    app.settle();
    app.input(&name);
    app.settle();
    app.press(cmd!("enter"));
    app.settle();
    assert_eq!(app.sides(), (LAUNCH, Some(DESIGN)));
}

#[gpui_kit::test]
async fn the_menu_of_a_row_opens_it_beside(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_menu(("conversation", DESIGN.0));
    app.pick(5);
    assert_eq!(app.sides(), (LAUNCH, Some(DESIGN)));
    // Both sides have a way to close them.
    app.step(|window, cx| window.within("right-side").click("close-side", cx));
    app.settle();
    assert_eq!(app.sides(), (LAUNCH, None));
}

#[gpui_kit::test]
async fn a_conversation_has_a_window_of_its_own(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let main = app.open_apart(Subject::Conversation(DESIGN));
    assert_eq!(app.windows(), 2);
    assert!(!app.is_shown(("conversation", LAUNCH.0)));
    // It has the same data, and the keyboard is in its composer.
    app.send("Dari jendela lain");
    assert_eq!(app.last_message(DESIGN), "Dari jendela lain");
    // Nothing but the subject has a place here.
    app.press(cmd!("b"));
    app.settle();
    assert!(!app.is_shown(("conversation", LAUNCH.0)));

    app.step(|window, cx| window.press(cmd!("w"), cx));
    app.window = main;
    app.settle();
    assert_eq!(app.windows(), 1);
    app.send("Kembali di sini");
    assert_eq!(app.last_message(LAUNCH), "Kembali di sini");
}

#[gpui_kit::test]
async fn the_same_thing_opens_one_window(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let main = app.open_apart(Subject::Task(TASK));
    let first = app.window;
    app.window = main;
    app.open_apart(Subject::Task(TASK));
    assert_eq!(app.windows(), 2);
    assert_eq!(app.window, first);
}

#[gpui_kit::test]
async fn a_task_window_keeps_what_was_typed(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let main = app.open_apart(Subject::Task(TASK));
    app.click("task-title");
    app.press(cmd!("a"));
    app.input("Judul dari jendela");
    app.step(|window, cx| window.press(cmd!("w"), cx));
    app.window = main;
    app.settle();
    let title = app.data(|data| data.task(TASK).expect("it exists").title.to_string());
    assert_eq!(title, "Judul dari jendela");
}

#[gpui_kit::test]
async fn a_deleted_task_says_so_in_its_window(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_apart(Subject::Task(TASK));
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |data, cx| {
            data.delete_task(TASK).expect("it was there");
            cx.notify();
        });
    });
    app.settle();
    assert!(app.is_shown("close-window"));
}

#[gpui_kit::test]
async fn a_document_has_a_window_of_its_own(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let doc = app.data(|data| {
        let docs = data.docs_in(DocHome::Channel(LAUNCH));
        docs.first().expect("a document").id
    });
    let main = app.open_apart(Subject::Doc(doc));
    assert!(app.is_shown("doc-menu"));
    app.step(|window, cx| window.press(cmd!("w"), cx));
    app.window = main;
    app.settle();
    assert_eq!(app.windows(), 1);
}
