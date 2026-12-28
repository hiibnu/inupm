//! Drafts and the page that lists them, in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{ConversationId, DraftPlace, MessageId, TaskId, Workspace, mock};
use inupm_inbox::DraftsView;
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| {
            let mut data = mock::workspace();
            // Every draft here is written by the test itself.
            let kept: Vec<_> = data.drafts().map(|draft| draft.place).collect();
            for place in kept {
                data.discard_draft(place);
            }
            data
        });
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(1440.), px(900.)));
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| Shell::new(shared, window, cx))
                })
            })
            .await
            .expect("open the test window");
        Self {
            window,
            shell,
            workspace,
            cx,
        }
    }

    fn step<R>(&mut self, action: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self
            .cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                action(window, cx)
            })
            .expect("the window stays open");
        self.cx.run_until_parked();
        result
    }

    fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
    }

    fn input(&mut self, words: &str) {
        self.step(|window, cx| window.input(words, cx));
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.step(|window, cx| window.click(id, cx));
    }

    /// Lets entering elements reach their place.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.step(Window::simulate_next_frame);
            self.cx
                .executor()
                .advance_clock(std::time::Duration::from_millis(250));
            self.cx.run_until_parked();
        }
    }

    fn is_shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| window.try_find(id).is_some())
    }

    fn here(&mut self) -> ConversationId {
        self.shell
            .read_with(self.cx, |shell, cx| shell.chat().read(cx).conversation())
    }

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn visit(&mut self, id: ConversationId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_conversation(id, window, cx));
        });
    }

    fn list<R>(&mut self, read: impl FnOnce(&DraftsView) -> R) -> R {
        self.shell.read_with(self.cx, |shell, cx| {
            read(shell.drafts().expect("the page").read(cx))
        })
    }

    fn open_page(&mut self) {
        self.click("drafts");
        self.settle();
    }

    fn draft(&mut self, place: DraftPlace) -> Option<String> {
        self.data(|data| data.draft(place).map(|draft| draft.text.to_string()))
    }

    /// The text of the field in the conversation on screen.
    fn typed(&mut self) -> String {
        self.shell.read_with(self.cx, |shell, cx| {
            let composer = shell.chat().read(cx).composer().read(cx);
            composer.draft(cx).to_string()
        })
    }

    fn first_message(&mut self, chat: ConversationId) -> MessageId {
        self.data(|data| data.conversation(chat).expect("it exists").messages[0].id)
    }

    fn first_task(&mut self) -> TaskId {
        self.data(|data| data.tasks().next().expect("a task").id)
    }

    /// Writes in a thread or on a task without sending.
    fn write_in(&mut self, place: DraftPlace, words: &str) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_draft(place, window, cx));
        });
        self.settle();
        self.input(words);
    }
}

#[gpui_kit::test]
async fn the_page_lists_every_kind_of_draft(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let thread = DraftPlace::Thread(LAUNCH, app.first_message(LAUNCH));
    let task = DraftPlace::Task(app.first_task());
    app.visit(LAUNCH);
    app.input("Halo semua");
    app.write_in(thread, "Setuju");
    app.write_in(task, "Sudah dicek");
    assert_eq!(app.draft(task).as_deref(), Some("Sudah dicek"));
    app.open_page();
    let chat = DraftPlace::Chat(LAUNCH);
    assert_eq!(app.list(|list| list.shown().clone()), [task, thread, chat]);

    // Each one opens where it was written, with the keyboard after it.
    app.press("down");
    app.press("enter");
    app.settle();
    app.input(" lagi");
    assert_eq!(app.draft(task).as_deref(), Some("Sudah dicek lagi"));
    app.click("drafts");
    app.press("down");
    app.press("enter");
    app.settle();
    app.input(" sekali");
    assert_eq!(app.draft(thread).as_deref(), Some("Setuju sekali"));
    app.open_page();
    // The one changed last moved to the top.
    assert_eq!(app.list(|list| list.shown().clone()), [thread, task, chat]);
    app.click(("chat-draft", LAUNCH.0));
    app.settle();
    app.input("!");
    assert_eq!(app.typed(), "Halo semua!");
    app.press("enter");
    app.settle();
    assert_eq!(app.draft(chat), None);
    assert_eq!(app.typed(), "");
    app.open_page();
    assert_eq!(app.list(|list| list.shown().clone()), [thread, task]);
}

#[gpui_kit::test]
async fn a_discarded_draft_leaves_its_field_and_returns_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let place = DraftPlace::Chat(LAUNCH);
    let thread = DraftPlace::Thread(LAUNCH, app.first_message(LAUNCH));
    app.visit(LAUNCH);
    app.input("satu");
    app.write_in(thread, "dua");
    app.open_page();
    for key in ["down", "backspace"] {
        app.press(key);
    }
    app.press("backspace");
    app.settle();
    assert_eq!(app.list(|list| list.shown().len()), 0);
    assert_eq!(app.typed(), "");
    app.press(cmd!("z"));
    assert_eq!(app.list(DraftsView::selected), Some(place));
    assert_eq!(app.typed(), "satu");
    app.press(cmd!("z"));
    assert_eq!(app.list(|list| list.shown().clone()), [thread, place]);

    app.step(|window, cx| window.hover(("chat-draft", LAUNCH.0), cx));
    app.click(("discard-chat", LAUNCH.0));
    app.settle();
    app.visit(LAUNCH);
    assert_eq!(app.typed(), "");
    // Undo from the notice never replaces newer words.
    app.input("baru");
    app.click("undo-discard");
    app.settle();
    assert_eq!(app.typed(), "baru");
    assert_eq!(app.draft(place).as_deref(), Some("baru"));
}

#[gpui_kit::test]
async fn a_thread_or_task_opened_again_shows_its_draft(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let first = DraftPlace::Thread(LAUNCH, app.first_message(LAUNCH));
    let other = DraftPlace::Thread(DESIGN, app.first_message(DESIGN));
    let task = DraftPlace::Task(app.first_task());
    for place in [first, other, task] {
        app.write_in(place, "Halo");
    }
    for place in [first, other, task] {
        app.write_in(place, " lagi");
        assert_eq!(app.draft(place).as_deref(), Some("Halo lagi"));
    }
}

#[gpui_kit::test]
async fn the_list_follows_what_is_written_beside_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.first_task();
    let task = DraftPlace::Task(id);
    app.write_in(task, "Halo");
    app.open_page();
    app.click(("task-draft", id.0));
    app.settle();
    // The page stays, and the panel opens next to it.
    assert!(app.is_shown(("task-draft", id.0)));
    app.input(" semua");
    assert!(app.is_shown(("task-draft", id.0)));
    app.press("enter");
    app.settle();
    assert!(!app.is_shown(("task-draft", id.0)));
    assert_eq!(app.draft(task), None);
}

#[gpui_kit::test]
async fn an_empty_page_takes_every_key(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_page();
    for key in ["down", "up", "enter", "backspace", cmd!("z")] {
        app.press(key);
    }
    assert_eq!(app.list(DraftsView::selected), None);
    // A blank message is no draft.
    app.visit(LAUNCH);
    app.input("  ");
    app.open_page();
    assert!(app.list(|list| list.shown().is_empty()));
    assert_eq!(app.here(), LAUNCH);
}
