//! Messages about tasks, and tasks shared to others, in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{
    ConversationId, Destination, MemberId, MessageId, MessagePath, TaskId, Workspace, mock,
};
use inupm_tasks::Scope;
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const TASK: TaskId = TaskId(209);
const KEY: &str = "pg209";

/// Entries of the menu of a message, counted from the top.
const ATTACH: usize = 3;
const DETACH: usize = 2;

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        Self::open_at(1440., cx).await
    }

    async fn open_at(width: f32, cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(width), px(900.)));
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

    /// Types a message and sends it, which works only if the keyboard is in
    /// the composer.
    fn send(&mut self, words: &str) {
        self.input(words);
        self.press("enter");
    }

    /// Picks an entry of the menu of a message.
    fn choose(&mut self, id: MessageId, entry: usize) {
        self.click(("more", id.0));
        self.settle();
        // The menu may open under the pointer, which would pick an entry.
        self.step(|window, cx| window.hover("find-in-chat", cx));
        for _ in 0..entry {
            self.press("down");
        }
        self.press("enter");
        self.settle();
    }

    /// Sends a message in the conversation on screen.
    fn write(&mut self, words: &str) -> MessagePath {
        self.send(words);
        self.settle();
        let chat = self.here();
        self.last(chat)
    }

    fn last(&mut self, chat: ConversationId) -> MessagePath {
        self.data(|data| {
            let messages = &data.conversation(chat).expect("it exists").messages;
            MessagePath::in_chat(chat, messages.last().expect("a message").id)
        })
    }

    fn text(&mut self, path: MessagePath) -> String {
        self.data(|data| {
            let message = data.message_at(path).expect("it is there");
            message.text().into_owned()
        })
    }

    fn linked(&mut self, path: MessagePath) -> Option<TaskId> {
        self.data(|data| data.message_at(path).expect("it is there").task)
    }

    fn show(&mut self, task: TaskId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_task(task, true, window, cx));
        });
        self.settle();
    }

    /// Picks the design channel for what is being sent, and sends it.
    fn send_to_design(&mut self, note: &str) -> MessagePath {
        self.input("desain");
        self.press("enter");
        self.settle();
        self.input(note);
        self.press("enter");
        self.settle();
        assert!(!self.is_shown("confirm-form"));
        self.last(DESIGN)
    }
}

#[gpui_kit::test]
async fn a_message_is_attached_from_its_menu_and_taken_off(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.settle();
    let path = app.write("Vendor sudah memberi akses");
    app.choose(path.id, ATTACH);
    app.input(KEY);
    app.press("enter");
    app.settle();
    assert_eq!(app.linked(path), Some(TASK));
    assert!(app.is_shown(("task-slip", TASK.0)));
    app.click("undo-attach");
    app.settle();
    assert_eq!(app.linked(path), None);

    app.choose(path.id, ATTACH);
    app.input(KEY);
    app.settle();
    app.click(("attach-to", TASK.0));
    app.settle();
    assert_eq!(app.linked(path), Some(TASK));
    // The keyboard is back in the composer.
    let next = app.write("Kita lanjut besok");
    assert_eq!(app.text(next), "Kita lanjut besok");

    app.choose(path.id, DETACH);
    assert_eq!(app.linked(path), None);
    app.click("undo-attach");
    app.settle();
    assert_eq!(app.linked(path), Some(TASK));
}

#[gpui_kit::test]
async fn attaching_works_with_the_keyboard_alone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.settle();
    let path = app.write("Lewat keyboard");
    // Back from the composer to the last control of the message.
    for _ in 0..12 {
        app.press("shift-tab");
        app.press("a");
        app.settle();
        if app.is_shown("attach-list") || app.is_shown(("attach-to", TASK.0)) {
            break;
        }
    }
    app.input("zirkonium");
    app.settle();
    assert!(!app.is_shown(("attach-to", TASK.0)));
    // Nothing was found, so Enter changes nothing and the field stays.
    app.press("enter");
    app.settle();
    assert_eq!(app.linked(path), None);
    app.press(cmd!("a"));
    app.input(KEY);
    app.settle();
    assert!(app.is_shown(("attach-to", TASK.0)));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown(("attach-to", TASK.0)));
    // The keyboard is on the same message again.
    app.press("a");
    app.settle();
    app.press("down");
    app.press("enter");
    app.settle();
    assert!(app.linked(path).is_some());
}

#[gpui_kit::test]
async fn a_task_is_shared_from_its_details(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.show(TASK);
    let before = app.last(DESIGN);
    app.press("f");
    app.settle();
    let sent = app.send_to_design("Mohon dicek");
    assert_eq!(app.linked(sent), Some(TASK));
    assert!(app.text(sent).starts_with("Mohon dicek\nPG-209 "));
    // The reader stays where they were.
    assert_eq!(app.here(), LAUNCH);
    app.click("undo-forward");
    app.settle();
    assert_eq!(app.last(DESIGN), before);

    app.press("f");
    app.settle();
    let sent = app.send_to_design("");
    app.visit(DESIGN);
    app.settle();
    app.click(("task-slip", TASK.0));
    app.settle();
    let shown = app.shell.read_with(app.cx, Shell::shown_task);
    assert_eq!(shown, Some(TASK));
    assert!(app.is_shown(("message", sent.id.0)));
}

#[gpui_kit::test]
async fn a_task_is_shared_from_the_list(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_tasks(Scope::Mine, window, cx));
    });
    app.settle();
    app.press("down");
    app.press("f");
    app.settle();
    let sent = app.send_to_design("");
    let task = app.linked(sent).expect("a task");
    // The keyboard is back in the list.
    app.press("enter");
    app.settle();
    let shown = app.shell.read_with(app.cx, Shell::shown_task);
    assert_eq!(shown, Some(task));
}

#[gpui_kit::test]
async fn a_task_lists_its_messages_and_leads_to_them(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.settle();
    let paths: Vec<_> = ["satu", "dua", "tiga", "empat"]
        .into_iter()
        .map(|words| app.write(words))
        .collect();
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            for path in &paths {
                assert!(workspace.link_task(path.chat, path.id, TASK));
            }
            cx.notify();
        });
    });
    app.visit(LAUNCH);
    app.show(TASK);
    let last = paths[3];
    assert!(!app.is_shown(("talk", last.id.0)));
    app.step(|window, cx| {
        window.scroll(
            "task-details",
            ScrollDelta::Pixels(point(px(0.), px(-9000.))),
            cx,
        );
    });
    app.settle();
    app.click("all-talk");
    app.settle();
    assert!(app.is_shown(("talk", last.id.0)));
    app.click(("talk", last.id.0));
    app.settle();
    assert_eq!(app.here(), DESIGN);
}

#[gpui_kit::test]
async fn a_shared_task_leaves_its_name_behind(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let workspace = app.workspace.clone();
    let path = app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            cx.notify();
            let to = Destination::Conversation(DESIGN);
            workspace.share_task(TASK, to, "").expect("sent")
        })
    });
    app.visit(DESIGN);
    app.settle();
    assert!(app.is_shown(("task-slip", TASK.0)));
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.delete_task(TASK, window, cx));
    });
    app.settle();
    assert!(!app.is_shown(("task-slip", TASK.0)));
    assert!(app.is_shown(("task-gone", path.id.0)));
    app.click("undo-delete-task");
    app.settle();
    assert!(app.is_shown(("task-slip", TASK.0)));
}

#[gpui_kit::test]
async fn sharing_from_the_menu_of_a_task_keeps_the_keyboard(cx: &mut TestAppContext) {
    /// "Share to chat…", counted from the top of the menu with its separators.
    const SHARE: usize = 15;
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_tasks(Scope::Mine, window, cx));
    });
    app.settle();
    let task = app.shell.read_with(app.cx, |shell, cx| {
        shell.tasks().expect("the page").read(cx).shown()[0]
    });
    app.step(|window, cx| window.right_click(("task", task.0), cx));
    app.settle();
    app.click(SHARE);
    app.settle();
    assert!(app.is_shown("confirm-form"));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("confirm-form"));
    app.press("enter");
    app.settle();
    let shown = app.shell.read_with(app.cx, Shell::shown_task);
    assert_eq!(shown, Some(task));
}

#[gpui_kit::test]
async fn a_floating_panel_makes_way_for_the_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open_at(1100., cx).await;
    let workspace = app.workspace.clone();
    let path = app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            cx.notify();
            let to = Destination::Conversation(DESIGN);
            workspace.share_task(TASK, to, "").expect("sent")
        })
    });
    app.visit(LAUNCH);
    app.show(TASK);
    app.step(|window, cx| {
        let end = ScrollDelta::Pixels(point(px(0.), px(-9000.)));
        window.scroll("task-details", end, cx);
    });
    app.settle();
    app.click(("talk", path.id.0));
    app.settle();
    assert_eq!(app.here(), DESIGN);
    let is_open = app
        .shell
        .read_with(app.cx, |shell, _| shell.is_panel_open());
    assert!(!is_open);
}

#[gpui_kit::test]
async fn messages_to_different_people_can_be_told_apart(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let workspace = app.workspace.clone();
    let paths = [2, 3].map(|person| {
        app.step(|_, cx| {
            workspace.update(cx, |workspace, cx| {
                cx.notify();
                let to = Destination::Member(MemberId(person));
                workspace.share_task(TASK, to, "").expect("sent")
            })
        })
    });
    app.show(TASK);
    let [first, second] = paths.map(|path| {
        app.step(|window, _| {
            let row = window.find(("talk", path.id.0));
            row.label().map(ToString::to_string)
        })
    });
    assert!(first.is_some());
    assert_ne!(first, second);
}
