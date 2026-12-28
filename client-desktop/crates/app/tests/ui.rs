use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, Hsla, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Rgba, ScrollDelta, TestAppContext,
    VisualTestContext, Window, WindowBounds, WindowOptions, black,
    component::{ActiveTheme, IndexPath},
    point, px, rgb, size,
    test::{ClickOptions, TestEventExt, TestWindowExt},
};
use inupm::{Choice, Command, Mode, SHORTCUTS, Shell};
use inupm_chat::FindBar;
use inupm_domain::{
    Conversation, ConversationId, Due, Hit, InboxId, InboxItem, InboxReason, InboxSource, MemberId,
    Message, MessageFilter, MessageId, MessagePath, Presence, ProjectId, Query, ReactionKind,
    RoomId, Task, TaskId, TaskStatus, Workspace, mock,
};
use inupm_inbox::{Filter, InboxView};
use inupm_office::{Entry, Layout as OfficeLayout, NAME_PLATE, OfficeView, Target};
use inupm_search::SearchView;
use inupm_settings::Section;
use inupm_tasks::{Layout, Scope, TasksView};
use inupm_ui::{Appearance, News, Preferences, Scheme, Seeds, Start, TextSize, app_tokens, cmd};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const PROJECT: ProjectId = ProjectId(1);
/// Two cards visible on the board, in different columns.
const NOT_STARTED: TaskId = TaskId(216);
const COMMENT: &str = "composer";
const IN_PROGRESS: TaskId = TaskId(214);

/// The real interface on mock data.
struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(width: f32, cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let shared = workspace.clone();
        let (handle, shell) = cx
            .update(|cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Point::default(),
                        size(px(width), px(860.)),
                    ))),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| Shell::new(shared, window, cx))
                })
            })
            .await
            .expect("open the test window");
        Self {
            window: handle,
            shell,
            workspace,
            cx,
        }
    }

    /// Runs one user action. Events reach their subscribers only once the
    /// update ends, so every action needs its own.
    fn step<R>(&mut self, action: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                action(window, cx)
            })
            .expect("the window stays open")
    }

    fn shell<R>(&mut self, read: impl FnOnce(&Shell, &App) -> R) -> R {
        self.shell.read_with(self.cx, read)
    }

    fn draft(&mut self) -> String {
        self.shell(|shell, cx| {
            let composer = shell.chat().read(cx).composer().read(cx);
            composer.draft(cx).to_string()
        })
    }

    fn launch<R>(&mut self, read: impl FnOnce(&Conversation) -> R) -> R {
        self.workspace.read_with(self.cx, |workspace, _| {
            read(workspace.conversation(LAUNCH).expect("mock conversation"))
        })
    }

    /// A task whose slip is visible when the application opens.
    fn visible_task(&mut self) -> TaskId {
        self.launch(|chat| {
            let mut tasks = chat
                .messages
                .iter()
                .rev()
                .filter_map(|message| message.task);
            tasks.next().expect("a message with a task")
        })
    }

    fn tasks<R>(&mut self, read: impl FnOnce(&TasksView, &App) -> R) -> R {
        let tasks = self.shell(|shell, _| shell.tasks().cloned());
        tasks.expect("a page of tasks").read_with(self.cx, read)
    }

    /// Goes to the end of the inbox, where the older items are.
    fn scroll_inbox(&mut self) {
        let first = self
            .workspace
            .read_with(self.cx, |data, _| data.inbox().next().expect("an item").id);
        self.step(|window, cx| {
            let end = ScrollDelta::Pixels(point(px(0.), px(-2000.)));
            window.scroll(("inbox-item", first.0), end, cx);
        });
    }

    fn open_inbox(&mut self) {
        self.step(|window, cx| window.click("inbox", cx));
    }

    fn inbox<R>(&mut self, read: impl FnOnce(&InboxView, &App) -> R) -> R {
        let inbox = self.shell(|shell, _| shell.inbox().cloned());
        inbox
            .expect("the inbox was opened")
            .read_with(self.cx, read)
    }

    fn item(&mut self, id: InboxId) -> InboxItem {
        self.workspace.read_with(self.cx, |workspace, _| {
            *workspace.inbox_item(id).expect("the item exists")
        })
    }

    /// The newest item that fits.
    fn find_item(&mut self, fits: impl Fn(&InboxItem) -> bool) -> InboxItem {
        self.workspace.read_with(self.cx, |workspace, _| {
            *workspace.inbox().find(|item| fits(item)).expect("an item")
        })
    }

    fn choices(&mut self) -> Vec<Choice> {
        self.shell(|shell, cx| {
            let switcher = shell.switcher().expect("the switcher is open");
            switcher.read(cx).choices().collect()
        })
    }

    fn is_switcher_open(&mut self) -> bool {
        self.cx.run_until_parked();
        self.shell(|shell, _| shell.switcher().is_some())
    }

    /// Opens the quick switcher and types into it.
    fn look_up(&mut self, query: &str) {
        self.press(cmd!("k"));
        self.step(|window, cx| window.input(query, cx));
    }

    fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
    }

    fn task<R>(&mut self, id: TaskId, read: impl FnOnce(&Task) -> R) -> R {
        self.workspace.read_with(self.cx, |workspace, _| {
            read(workspace.task(id).expect("the task exists"))
        })
    }

    fn status(&mut self, id: TaskId) -> TaskStatus {
        self.task(id, |task| task.status)
    }

    /// Lets entering elements reach their place.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.step(|window, cx| {
                window.simulate_next_frame(cx);
            });
            self.cx
                .executor()
                .advance_clock(std::time::Duration::from_millis(250));
            self.cx.run_until_parked();
        }
    }

    /// Makes a task on a project page and returns it.
    fn create(&mut self, title: &str) -> TaskId {
        self.step(|window, cx| window.press("c", cx));
        self.step(|window, cx| window.input(title, cx));
        self.step(|window, cx| window.press("enter", cx));
        let id = self.workspace.read_with(self.cx, |workspace, _| {
            workspace.tasks().next().expect("a task").id
        });
        assert_eq!(self.task(id, |task| task.title.to_string()), title);
        id
    }

    /// Clicks into the text of the comment field, above its buttons.
    fn click_comment(&mut self) {
        let text = ClickOptions::new().with_offset(gpui_kit::point(px(40.), px(20.)));
        self.step(|window, cx| window.click_with_options(COMMENT, text, cx));
    }

    fn open_office(&mut self) {
        self.press(cmd!("shift-o"));
        assert_eq!(self.shell(|shell, _| shell.mode()), Mode::Office);
    }

    fn office<R>(&mut self, read: impl FnOnce(&OfficeView, &App) -> R) -> R {
        let office = self.shell(|shell, _| shell.office().cloned());
        office
            .expect("the office was opened")
            .read_with(self.cx, read)
    }

    fn entry(&mut self, room: RoomId) -> Option<Entry> {
        self.office(|office, _| office.entry(room))
    }

    /// Plays the office until nobody moves any more.
    fn wait_for_office(&mut self) {
        for _ in 0..3000 {
            if !self.office(|office, _| office.is_animating()) {
                return;
            }
            self.play_office(16);
        }
        panic!("someone in the office never stops");
    }

    fn play_office(&mut self, millis: u64) {
        self.cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(millis));
        self.step(Window::simulate_next_frame);
        self.cx.run_until_parked();
    }

    /// Where something on the map was painted.
    fn target(&mut self, target: Target) -> Bounds<Pixels> {
        self.step(|_, _| ());
        let targets = self.office(|office, _| office.targets());
        let found = targets.into_iter().find(|(known, _)| *known == target);
        found.expect("the target is on the map").1
    }

    fn click_map(&mut self, at: Point<Pixels>, count: usize) {
        self.step(|window, cx| {
            let position = at;
            let events = [
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..MouseMoveEvent::default()
                }),
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: count,
                    ..MouseDownEvent::default()
                }),
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: count,
                    ..MouseUpEvent::default()
                }),
            ];
            for event in events {
                window.dispatch_event(event, cx);
            }
        });
    }

    /// The panel that the first click opens has time to appear.
    fn double_click_map(&mut self, at: Point<Pixels>) {
        self.click_map(at, 1);
        self.settle();
        self.click_map(at, 2);
    }

    fn bounds(&mut self, id: impl Into<gpui_kit::ElementId>) -> Bounds<Pixels> {
        let id = id.into();
        self.step(|window, _| window.find(id).bounds())
    }

    fn has_keyboard(&mut self, id: impl Into<gpui_kit::ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| {
            let element = window.try_find(id);
            element.is_some_and(|element| element.focused() == Some(true))
        })
    }

    fn tab_to(&mut self, id: impl Into<gpui_kit::ElementId>) {
        let id = id.into();
        for _ in 0..140 {
            if self.has_keyboard(id.clone()) {
                return;
            }
            self.press("tab");
        }
        panic!("the keyboard never gets to {id:?}");
    }

    fn is_shown(&mut self, id: impl Into<gpui_kit::ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| window.try_find(id).is_some())
    }

    fn label(&mut self, id: &'static str) -> String {
        self.step(|window, _| window.find(id).label().unwrap_or_default().to_owned())
    }

    /// Whether application shortcuts still reach the window.
    fn assert_shortcuts_work(&mut self) {
        let before = self.shell(|shell, _| shell.mode());
        self.step(|window, cx| window.press(cmd!("shift-o"), cx));
        assert_ne!(self.shell(|shell, _| shell.mode()), before);
    }

    /// Opens the warehouse project, as a board if asked.
    fn open_project(&mut self, layout: Layout) {
        self.step(|window, cx| window.click(("project", PROJECT.0), cx));
        if layout == Layout::Board {
            self.step(|window, cx| window.click("layout-board", cx));
        }
        assert_eq!(self.tasks(|tasks, _| tasks.layout()), layout);
    }
}

#[gpui_kit::test]
async fn enter_sends_the_message_and_clears_the_composer(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;
    let before = app.launch(|chat| chat.messages.len());

    app.step(|window, cx| window.input("Rapat pindah ke jam 3", cx));
    app.step(|window, cx| window.press("enter", cx));

    app.launch(|chat| {
        assert_eq!(chat.messages.len(), before + 1);
        let last = chat.messages.last().expect("a message");
        assert_eq!(&*last.body, "Rapat pindah ke jam 3");
    });
    assert_eq!(app.draft(), "");
}

#[gpui_kit::test]
async fn blank_messages_are_not_sent(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;
    let before = app.launch(|chat| chat.messages.len());

    app.step(|window, cx| window.input("   ", cx));
    app.step(|window, cx| window.press("enter", cx));

    assert_eq!(app.launch(|chat| chat.messages.len()), before);
}

#[gpui_kit::test]
async fn each_conversation_keeps_its_own_draft(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;

    app.step(|window, cx| window.input("belum selesai", cx));
    app.step(|window, cx| window.click(("conversation", DESIGN.0), cx));
    assert_eq!(app.draft(), "");

    app.step(|window, cx| window.click(("conversation", LAUNCH.0), cx));
    assert_eq!(app.draft(), "belum selesai");
}

#[gpui_kit::test]
async fn visiting_the_office_keeps_the_draft(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;

    app.step(|window, cx| window.input("belum selesai", cx));
    app.step(|window, cx| window.press(cmd!("shift-o"), cx));
    assert_eq!(app.shell(|shell, _| shell.mode()), Mode::Office);

    app.step(|window, cx| window.press(cmd!("shift-o"), cx));
    assert_eq!(app.shell(|shell, _| shell.mode()), Mode::Work);
    assert_eq!(app.draft(), "belum selesai");
}

#[gpui_kit::test]
async fn an_office_where_nobody_moves_asks_for_no_frames(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;

    app.step(|window, cx| window.press(cmd!("shift-o"), cx));

    let is_animating = app.shell(|shell, cx| {
        let office = shell.office().expect("the office was opened");
        office.read(cx).is_animating()
    });
    assert!(!is_animating);
}

#[gpui_kit::test]
async fn escape_closes_the_task_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;
    let task = app.visible_task();

    app.step(|window, cx| window.click(("task-slip", task.0), cx));
    assert!(app.shell(|shell, _| shell.is_panel_open()));

    app.step(|window, cx| window.press("escape", cx));
    assert!(!app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn a_status_change_shows_in_chat_and_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;
    let id = app.visible_task();
    app.step(|window, cx| window.click(("task-slip", id.0), cx));

    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            assert!(workspace.set_task_status(id, TaskStatus::Done));
            cx.notify();
        });
    });

    let done = inupm_ui::status_label(TaskStatus::Done);
    app.step(|window, _| {
        let slip = window.find(("task-slip", id.0));
        assert!(slip.label().is_some_and(|label| label.ends_with(&*done)));
        assert_eq!(
            window.find("task-status").label(),
            Some(&*format!("Status: {done}"))
        );
    });
}

#[gpui_kit::test]
async fn a_narrow_window_hides_the_sidebar_until_asked(cx: &mut TestAppContext) {
    let mut app = TestApp::open(960., cx).await;
    let row = ("conversation", DESIGN.0);
    let is_shown =
        |window: &mut Window, _: &mut App| window.try_find(row).is_some_and(|row| row.visible());
    assert!(!app.step(is_shown));

    app.step(|window, cx| window.press(cmd!("\\"), cx));

    assert!(app.step(is_shown));
}

#[gpui_kit::test]
async fn leaving_a_conversation_marks_it_read(cx: &mut TestAppContext) {
    const OPERATIONS: ConversationId = ConversationId(2);
    let mut app = TestApp::open(1360., cx).await;
    let mentions = |app: &mut TestApp| {
        app.workspace
            .read_with(app.cx, |workspace, _| workspace.unread_mentions(OPERATIONS))
    };

    app.step(|window, cx| window.click(("conversation", OPERATIONS.0), cx));
    assert!(mentions(&mut app) > 0, "the divider stays while it is open");

    app.step(|window, cx| window.press(cmd!("shift-o"), cx));
    assert_eq!(mentions(&mut app), 0);
}

#[gpui_kit::test]
async fn shortcuts_work_on_pages_without_a_composer(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;
    app.step(|window, cx| window.click("inbox", cx));
    app.step(|window, cx| window.press("alt-down", cx));
    app.step(|window, cx| window.press(cmd!("["), cx));

    app.step(|window, cx| window.press(cmd!("shift-o"), cx));

    assert_eq!(app.shell(|shell, _| shell.mode()), Mode::Office);
}

#[gpui_kit::test]
async fn typing_continues_after_a_restored_draft(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1360., cx).await;
    app.step(|window, cx| window.input("belum", cx));
    app.step(|window, cx| window.click(("conversation", DESIGN.0), cx));
    app.step(|window, cx| window.click(("conversation", LAUNCH.0), cx));

    app.step(|window, cx| window.input(" selesai", cx));

    assert_eq!(app.draft(), "belum selesai");
}

#[gpui_kit::test]
async fn the_side_panel_opens_at_its_full_width(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let task = app.visible_task();
    app.step(|window, cx| window.click(("task-slip", task.0), cx));
    for _ in 0..4 {
        app.step(|window, cx| {
            window.simulate_next_frame(cx);
        });
    }

    assert_eq!(app.shell(Shell::panel_width), Some(px(416.)));
}

#[gpui_kit::test]
async fn a_message_becomes_a_task_and_undo_takes_it_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let linked = |app: &mut TestApp, id: MessageId| {
        app.launch(|chat| {
            let message = chat.messages.iter().find(|message| message.id == id);
            message.expect("the message exists").task
        })
    };
    let message = app.launch(|chat| {
        let mut plain = chat
            .messages
            .iter()
            .rev()
            .filter(|item| item.task.is_none());
        plain.next().expect("a message without a task").id
    });

    app.step(|window, cx| window.click(("more", message.0), cx));
    app.step(|window, cx| window.press("down", cx));
    app.step(|window, cx| window.press("down", cx));
    app.step(|window, cx| window.press("enter", cx));
    app.step(|window, cx| window.press("enter", cx));

    let task = linked(&mut app, message).expect("the message has a task");
    assert_eq!(app.task(task, |task| task.project), PROJECT);
    assert!(app.task(task, |task| !task.title.is_empty()));
    app.step(|window, _| assert!(window.try_find(("task-slip", task.0)).is_some()));

    app.settle();
    app.step(|window, cx| window.click("undo-create", cx));
    assert_eq!(linked(&mut app, message), None);
}

#[gpui_kit::test]
async fn dropping_a_card_moves_it_and_updates_the_chat(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::Board);

    app.step(|window, cx| {
        window.drag_to(("card", IN_PROGRESS.0), ("card", NOT_STARTED.0), cx);
    });

    assert_eq!(app.status(IN_PROGRESS), TaskStatus::NotStarted);
    assert_eq!(app.tasks(|tasks, _| tasks.selected()), Some(IN_PROGRESS));
}

#[gpui_kit::test]
async fn escape_cancels_a_drag(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::Board);
    let center = |app: &mut TestApp, id: TaskId| {
        app.step(|window, _| window.find(("card", id.0)).bounds().center())
    };
    let from = center(&mut app, IN_PROGRESS);
    let to = center(&mut app, NOT_STARTED);

    app.step(|window, cx| {
        let press = MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            click_count: 1,
            ..MouseDownEvent::default()
        };
        window.dispatch_event(PlatformInput::MouseDown(press), cx);
    });
    for position in [from + gpui_kit::point(px(8.), px(8.)), to] {
        app.step(|window, cx| {
            let drag = MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            };
            window.dispatch_event(PlatformInput::MouseMove(drag), cx);
        });
    }
    assert!(app.step(|_, cx| cx.has_active_drag()));

    app.step(|window, cx| window.press("escape", cx));

    assert!(!app.step(|_, cx| cx.has_active_drag()));
    assert_eq!(app.status(IN_PROGRESS), TaskStatus::InProgress);
}

#[gpui_kit::test]
async fn the_board_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::Board);

    app.step(|window, cx| window.press("down", cx));
    let first = app.tasks(|tasks, _| tasks.selected()).expect("a selection");
    app.step(|window, cx| window.press("shift-right", cx));

    assert_eq!(app.status(first), TaskStatus::InProgress);
    assert_eq!(app.tasks(|tasks, _| tasks.selected()), Some(first));

    app.step(|window, cx| window.press("s", cx));
    for _ in 0..5 {
        app.step(|window, cx| window.press("down", cx));
    }
    app.step(|window, cx| window.press("enter", cx));
    assert_eq!(app.status(first), TaskStatus::Done);
}

#[gpui_kit::test]
async fn an_open_task_follows_the_selection(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);

    app.step(|window, cx| window.press("down", cx));
    assert!(!app.shell(|shell, _| shell.is_panel_open()));

    app.step(|window, cx| window.press("space", cx));
    app.step(|window, cx| window.press("down", cx));
    let selected = app.tasks(|tasks, _| tasks.selected());
    assert!(selected.is_some());
    assert_eq!(app.shell(Shell::shown_task), selected);

    app.step(|window, cx| window.press("space", cx));
    assert!(!app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn searching_types_text_and_keeps_the_selection(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    app.step(|window, cx| window.press("down", cx));
    let selected = app.tasks(|tasks, _| tasks.selected());

    app.step(|window, cx| window.press(cmd!("f"), cx));
    app.step(|window, cx| window.input("scanner", cx));

    let shown = app.tasks(|tasks, _| tasks.shown());
    assert_eq!(shown.len(), 1);
    assert_eq!(app.tasks(|tasks, _| tasks.selected()), selected);
}

#[gpui_kit::test]
async fn my_tasks_hold_only_what_i_work_on(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_tasks(Scope::Mine, window, cx));
    });

    let shown = app.tasks(|tasks, _| tasks.shown());
    assert_ne!(shown, Vec::new());
    for id in shown {
        assert!(app.task(id, |task| task.is_worked_on_by(MemberId(1))));
    }
}

#[gpui_kit::test]
async fn enter_folds_a_focused_group_instead_of_opening_a_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    app.step(|window, cx| window.press("down", cx));
    let shown = app.tasks(|tasks, _| tasks.shown().len());

    app.step(|window, cx| window.press("tab", cx));
    app.step(|window, cx| window.press("enter", cx));

    assert!(!app.shell(|shell, _| shell.is_panel_open()));
    assert!(app.tasks(|tasks, _| tasks.shown().len()) < shown);
}

#[gpui_kit::test]
async fn undo_returns_the_keyboard_from_the_closed_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    let id = app.create("Cek stok kardus");
    app.settle();
    app.step(|window, cx| window.press("enter", cx));
    assert_eq!(app.shell(Shell::shown_task), Some(id));

    app.step(|window, cx| window.click("undo-create", cx));

    assert!(!app.shell(|shell, _| shell.is_panel_open()));
    app.assert_shortcuts_work();
}

#[gpui_kit::test]
async fn cancelling_a_task_from_a_message_returns_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let message = app.launch(|chat| {
        let mut plain = chat
            .messages
            .iter()
            .rev()
            .filter(|item| item.task.is_none());
        plain.next().expect("a message without a task").id
    });
    app.step(|window, cx| window.click(("more", message.0), cx));
    app.step(|window, cx| window.press("down", cx));
    app.step(|window, cx| window.press("down", cx));
    app.step(|window, cx| window.press("enter", cx));

    app.step(|window, cx| window.press("escape", cx));
    app.settle();

    app.step(|window, cx| window.input("lanjut", cx));
    assert_eq!(app.draft(), "lanjut");
    app.assert_shortcuts_work();
}

#[gpui_kit::test]
async fn an_unsent_comment_waits_for_its_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    app.step(|window, cx| window.press("down", cx));
    app.step(|window, cx| window.press("enter", cx));
    let first = app.shell(Shell::shown_task).expect("an open task");
    app.click_comment();
    app.step(|window, cx| window.input("hampir", cx));

    app.step(|window, cx| window.click(("task", 198_u64), cx));
    app.click_comment();
    app.step(|window, cx| window.press("enter", cx));
    assert_eq!(app.task(TaskId(198), |task| task.comments.len()), 0);

    app.step(|window, cx| window.click(("task", first.0), cx));
    app.click_comment();
    app.step(|window, cx| window.press("enter", cx));
    let sent = app.task(first, |task| {
        task.comments.last().map(|item| item.body.clone())
    });
    assert_eq!(sent.as_deref(), Some("hampir"));
}

#[gpui_kit::test]
async fn task_shortcuts_work_in_the_open_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    app.step(|window, cx| window.press("down", cx));
    app.step(|window, cx| window.press("enter", cx));
    let id = app.shell(Shell::shown_task).expect("an open task");

    app.step(|window, cx| window.press("s", cx));
    for _ in 0..5 {
        app.step(|window, cx| window.press("down", cx));
    }
    app.step(|window, cx| window.press("enter", cx));

    assert_eq!(app.status(id), TaskStatus::Done);
    app.step(|window, cx| window.press("escape", cx));
    assert!(!app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn moving_down_past_a_hidden_task_keeps_it_close(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::Board);
    let order = |app: &mut TestApp| -> Vec<TaskId> {
        app.workspace.read_with(app.cx, |workspace, _| {
            let tasks = workspace
                .tasks()
                .filter(|task| task.project == PROJECT && task.status == TaskStatus::NotStarted);
            tasks.map(|task| task.id).collect()
        })
    };
    let before = order(&mut app);
    app.step(|window, cx| window.press(cmd!("f"), cx));
    app.step(|window, cx| window.input("layar", cx));
    app.step(|window, cx| window.press("enter", cx));
    // The word hides the cards before the first match and after the second.
    let first = app.tasks(|tasks, _| tasks.selected()).expect("a selection");
    assert_eq!(first, before[1]);

    app.step(|window, cx| window.press("shift-down", cx));

    let after = order(&mut app);
    assert_eq!(after[..3], [before[0], before[2], before[1]]);
    assert_eq!(after[3..], before[3..]);
}

#[gpui_kit::test]
async fn creating_from_the_panel_shows_the_new_task_with_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    app.step(|window, cx| window.press("down", cx));
    app.step(|window, cx| window.press("enter", cx));

    let id = app.create("Cek stok kardus");
    app.settle();

    assert_eq!(app.shell(Shell::shown_task), Some(id));
    app.step(|window, cx| window.press("s", cx));
    app.step(|window, cx| window.press("escape", cx));
    app.assert_shortcuts_work();
}

#[gpui_kit::test]
async fn undo_from_the_keyboard_keeps_shortcuts_working(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    let id = app.create("Cek stok kardus");
    app.settle();
    for _ in 0..80 {
        app.step(|window, cx| window.press("tab", cx));
        if app.step(|window, _| window.find("undo-create").focused() == Some(true)) {
            break;
        }
    }

    app.step(|window, cx| window.press("enter", cx));
    app.settle();

    let is_gone = app
        .workspace
        .read_with(app.cx, |workspace, _| workspace.task(id).is_none());
    assert!(is_gone);
    app.assert_shortcuts_work();
}

#[gpui_kit::test]
async fn a_click_into_a_field_closes_the_menu_and_keeps_the_field(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    app.step(|window, cx| window.press("down", cx));
    app.step(|window, cx| window.press("enter", cx));
    let id = app.shell(Shell::shown_task).expect("an open task");
    app.step(|window, cx| window.press("s", cx));

    app.click_comment();
    app.step(|window, cx| window.input("sapi", cx));
    app.step(|window, cx| window.press("enter", cx));

    let sent = app.task(id, |task| {
        task.comments.last().map(|item| item.body.clone())
    });
    assert_eq!(sent.as_deref(), Some("sapi"));
}

#[gpui_kit::test]
async fn the_inbox_clears_and_returns_by_keyboard_alone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    let all = app.inbox(|inbox, _| inbox.shown());
    assert!(all.len() > 3);

    app.press("down");
    for _ in &all {
        app.press("e");
    }
    assert_eq!(app.inbox(|inbox, _| inbox.shown().len()), 0);
    assert!(!app.item(all[0]).is_read, "cleared is not read");

    for _ in &all {
        app.press(cmd!("z"));
    }
    assert_eq!(app.inbox(|inbox, _| inbox.shown()), all);
    app.assert_shortcuts_work();
}

#[gpui_kit::test]
async fn opening_an_item_reads_it_and_the_badge_follows(cx: &mut TestAppContext) {
    const OPERATIONS: ConversationId = ConversationId(2);
    let mut app = TestApp::open(1440., cx).await;
    let badge = |app: &mut TestApp| {
        app.workspace
            .read_with(app.cx, |workspace, _| workspace.unread_mentions(OPERATIONS))
    };
    let item = app.find_item(
        |item| matches!(item.source, InboxSource::Message { chat, .. } if chat == OPERATIONS),
    );
    app.open_inbox();
    assert_eq!(badge(&mut app), 2);

    app.scroll_inbox();
    app.step(|window, cx| window.click(("inbox-item", item.id.0), cx));
    assert!(app.item(item.id).is_read);
    assert_eq!(badge(&mut app), 1);
    assert_eq!(app.shell(Shell::shown_thread), item.source.thread());

    app.press("u");
    assert!(!app.item(item.id).is_read);
    assert_eq!(badge(&mut app), 2);
}

#[gpui_kit::test]
async fn clearing_moves_an_open_panel_to_the_next_item(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    let all = app.inbox(|inbox, _| inbox.shown());
    app.press("down");
    app.press("space");
    let next = app.item(all[1]);

    app.press("e");

    assert_eq!(app.inbox(|inbox, _| inbox.selected()), Some(all[1]));
    assert!(app.item(all[1]).is_read);
    match next.source {
        InboxSource::Task(task) | InboxSource::Comment(task, _) => {
            assert_eq!(app.shell(Shell::shown_task), Some(task));
        }
        InboxSource::CheckIn(id, _) => {
            assert_eq!(app.shell(|shell, _| shell.shown_goal()), Some(id));
        }
        // Its page would cover the inbox.
        InboxSource::DocComment(..) => {
            assert!(!app.shell(|shell, _| shell.is_panel_open()));
        }
        InboxSource::Approval(id) => assert_eq!(app.shell(Shell::shown_approval), Some(id)),
        InboxSource::Run(..) => assert!(app.shell(|shell, _| shell.is_panel_open())),
        source @ InboxSource::Message { .. } => {
            assert_eq!(app.shell(Shell::shown_thread), source.thread());
        }
    }
    for _ in 1..all.len() {
        app.press("e");
    }
    assert!(!app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn an_unsent_reply_waits_for_its_thread(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let item = app.find_item(
        |item| matches!(item.source, InboxSource::Message { parent, .. } if parent.is_some()),
    );
    let other = app.find_item(|item| item.reason == InboxReason::Assigned);
    let (_, parent) = item.source.thread().expect("a thread");
    let replies = |app: &mut TestApp| {
        app.launch(|chat| {
            let message = chat.messages.iter().find(|message| message.id == parent);
            let replies = &message.expect("the message exists").replies;
            replies.last().map(|reply| reply.body.to_string())
        })
    };
    app.open_inbox();
    app.step(|window, cx| window.click(("inbox-item", item.id.0), cx));
    app.press("enter");
    app.step(|window, cx| window.input("sudah saya coba", cx));

    app.step(|window, cx| window.click(("inbox-item", other.id.0), cx));
    app.step(|window, cx| window.click(("inbox-item", item.id.0), cx));
    app.press("enter");
    app.press("enter");

    assert_eq!(replies(&mut app).as_deref(), Some("sudah saya coba"));
}

#[gpui_kit::test]
async fn escape_returns_from_the_panel_to_the_inbox(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    let all = app.inbox(|inbox, _| inbox.shown());
    app.press("down");
    app.press("enter");
    assert!(app.shell(|shell, _| shell.is_panel_open()));

    app.press("escape");
    assert!(!app.shell(|shell, _| shell.is_panel_open()));

    app.press("down");
    assert_eq!(app.inbox(|inbox, _| inbox.selected()), Some(all[1]));
}

#[gpui_kit::test]
async fn filters_and_clearing_read_items_keep_the_rest(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    let unread: Vec<InboxId> = app.workspace.read_with(app.cx, |workspace, _| {
        let rows = workspace.inbox_rows(InboxItem::is_unread).into_iter();
        rows.map(|row| row.lead.id).collect()
    });

    app.press("right");
    assert_eq!(app.inbox(|inbox, _| inbox.filter()), Filter::Mentions);
    let mentions = app.inbox(|inbox, _| inbox.shown());
    assert_ne!(mentions, Vec::new());
    for id in mentions {
        assert_eq!(app.item(id).reason, InboxReason::Mention);
    }

    app.press("left");
    app.step(|window, cx| window.click("clear-read", cx));
    assert_eq!(app.inbox(|inbox, _| inbox.shown()), unread);

    app.settle();
    app.step(|window, cx| window.click("undo-clear", cx));
    assert!(app.inbox(|inbox, _| inbox.shown().len()) > unread.len());
    app.settle();
    app.assert_shortcuts_work();
}

#[gpui_kit::test]
async fn an_item_leads_to_its_conversation_and_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    app.press("down");
    let first = app.inbox(|inbox, _| inbox.selected()).expect("a selection");
    let (chat, _) = app.item(first).source.thread().expect("a message");

    app.press(cmd!("enter"));
    assert_eq!(
        app.shell(|shell, cx| shell.chat().read(cx).conversation()),
        chat
    );
    app.step(|window, cx| window.input("baik", cx));
    assert_eq!(app.draft(), "baik");

    app.press(cmd!("["));
    app.press("down");
    assert_ne!(app.inbox(|inbox, _| inbox.selected()), Some(first));
}

#[gpui_kit::test]
async fn an_unread_mark_survives_opening_another_conversation(cx: &mut TestAppContext) {
    const OPERATIONS: ConversationId = ConversationId(2);
    let mut app = TestApp::open(1440., cx).await;
    let item = app.find_item(
        |item| matches!(item.source, InboxSource::Message { chat, .. } if chat == OPERATIONS),
    );
    app.step(|window, cx| window.click(("conversation", OPERATIONS.0), cx));
    app.open_inbox();
    app.scroll_inbox();
    app.step(|window, cx| window.click(("inbox-item", item.id.0), cx));
    app.press("u");

    app.step(|window, cx| window.click(("conversation", DESIGN.0), cx));

    assert!(!app.item(item.id).is_read);
}

#[gpui_kit::test]
async fn undo_with_an_open_panel_keeps_the_item_unread(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    for key in ["down", "space", "u"] {
        app.press(key);
    }
    let first = app.inbox(|inbox, _| inbox.selected()).expect("a selection");
    app.press("e");
    assert_ne!(app.inbox(|inbox, _| inbox.selected()), Some(first));

    app.press(cmd!("z"));

    let item = app.item(first);
    assert!(!item.is_read && !item.is_cleared);
    assert_eq!(app.inbox(|inbox, _| inbox.selected()), Some(first));
    assert_eq!(app.shell(Shell::shown_thread), item.source.thread());
}

#[gpui_kit::test]
async fn pressing_undo_twice_restores_one_batch(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    let count = |app: &mut TestApp| app.inbox(|inbox, _| inbox.shown().len());
    let all = count(&mut app);
    for key in ["down", "e", "e"] {
        app.press(key);
    }
    app.settle();

    app.step(|window, cx| window.click("undo-clear", cx));
    app.step(|window, cx| {
        if window.try_find("undo-clear").is_some() {
            window.click("undo-clear", cx);
        }
    });

    assert_eq!(count(&mut app), all - 1);
}

#[gpui_kit::test]
async fn undo_outside_the_inbox_leaves_the_open_thread_alone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    app.press("down");
    let cleared = app.inbox(|inbox, _| inbox.selected()).expect("a selection");
    app.press("e");
    app.step(|window, cx| window.click(("conversation", LAUNCH.0), cx));
    let other = app.launch(|chat| chat.messages.last().expect("a message").id);
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(LAUNCH, other, true, window, cx);
        });
    });
    app.settle();
    app.step(|window, cx| window.input("masih", cx));

    app.step(|window, cx| window.click("undo-clear", cx));
    app.step(|window, cx| window.input(" di sini", cx));
    app.press("enter");

    assert_eq!(app.shell(Shell::shown_thread), Some((LAUNCH, other)));
    let reply = app.launch(|chat| {
        let message = chat.messages.last().expect("a message");
        message.replies.last().map(|reply| reply.body.to_string())
    });
    assert_eq!(reply.as_deref(), Some("masih di sini"));
    let item = app.item(cleared);
    assert!(!item.is_read && !item.is_cleared);
}

#[gpui_kit::test]
async fn tab_leaves_the_inbox_list_and_returns(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    app.press("down");
    let first = app.inbox(|inbox, _| inbox.selected());

    app.press("tab");
    app.press("down");
    assert_eq!(app.inbox(|inbox, _| inbox.selected()), first);

    app.press("shift-tab");
    app.press("down");
    assert_ne!(app.inbox(|inbox, _| inbox.selected()), first);
}

#[gpui_kit::test]
async fn a_long_thread_opens_at_the_right_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let parent = app.launch(|chat| chat.messages[0].id);
    let long = "Daftar rak di gudang ini perlu diperiksa ulang sebelum truk datang. ".repeat(4);
    let replies: Vec<MessageId> = app.workspace.update(app.cx, |workspace, _| {
        let add = |_| workspace.reply(LAUNCH, parent, &long).expect("a reply");
        (0..30).map(add).collect()
    });
    let shell = app.shell.clone();
    let is_visible = |app: &mut TestApp, id: MessageId| {
        app.step(|window, _| {
            let row = window.find(("thread-message", id.0)).bounds();
            row.bottom() > px(140.) && row.top() < px(700.)
        })
    };

    for (message, hidden) in [(replies[15], parent), (parent, replies[15])] {
        app.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_thread(LAUNCH, parent, false, window, cx);
                shell.reveal_reply(message, cx);
            });
        });
        app.settle();
        assert_eq!(app.shell(Shell::panel_width), Some(px(416.)));
        assert!(is_visible(&mut app, message));
        assert!(!is_visible(&mut app, hidden));
    }
}

#[gpui_kit::test]
async fn the_switcher_opens_a_channel_and_leaves_the_keyboard_in_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.look_up("#desa");
    assert_eq!(app.choices()[0], Choice::Go(Hit::Channel(DESIGN)));

    app.press("enter");
    app.step(|window, cx| window.input("halo", cx));

    assert!(!app.is_switcher_open());
    let shown = app.shell(|shell, cx| shell.chat().read(cx).conversation());
    assert_eq!(shown, DESIGN);
    assert_eq!(app.draft(), "halo");
}

#[gpui_kit::test]
async fn closing_the_switcher_gives_the_keyboard_back_at_once(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, cx| window.input("a", cx));

    app.press(cmd!("k"));
    app.press("escape");
    app.step(|window, cx| window.input("b", cx));
    assert_eq!(app.draft(), "ab");
    assert!(!app.is_switcher_open());

    app.press(cmd!("k"));
    app.press(cmd!("k"));
    app.step(|window, cx| window.input("c", cx));
    assert_eq!(app.draft(), "abc");
    assert!(!app.is_switcher_open());
}

#[gpui_kit::test]
async fn escape_clears_the_query_before_it_closes_the_switcher(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.press(cmd!("k"));
    let suggestions = app.choices();
    app.step(|window, cx| window.input("tidak akan ada", cx));
    assert_eq!(app.choices(), []);
    app.press("enter");

    app.press("escape");
    assert_eq!(app.choices(), suggestions);

    app.press("escape");
    assert!(!app.is_switcher_open());
}

#[gpui_kit::test]
async fn the_switcher_opens_a_task_and_escape_returns_to_the_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.look_up("pg214");
    app.press("enter");
    app.settle();
    assert_eq!(app.shell(Shell::shown_task), Some(IN_PROGRESS));

    app.press("escape");
    app.step(|window, cx| window.input("lanjut", cx));

    assert!(!app.shell(|shell, _| shell.is_panel_open()));
    assert_eq!(app.draft(), "lanjut");
}

#[gpui_kit::test]
async fn enter_on_an_empty_switcher_goes_back_to_the_previous_place(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let shown = |app: &mut TestApp| app.shell(|shell, cx| shell.chat().read(cx).conversation());
    app.step(|window, cx| window.click(("conversation", DESIGN.0), cx));

    for expected in [LAUNCH, DESIGN] {
        app.press(cmd!("k"));
        app.press("enter");
        assert_eq!(shown(&mut app), expected);
    }
}

#[gpui_kit::test]
async fn the_switcher_runs_commands_from_the_office_too(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.look_up("kantor");
    assert!(app.choices().contains(&Choice::Run(Command::Office)));
    while app.shell(|shell, cx| {
        let switcher = shell.switcher().expect("still open");
        switcher.read(cx).selected(cx) != Some(Choice::Run(Command::Office))
    }) {
        app.press("down");
    }
    app.press("enter");
    assert_eq!(app.shell(|shell, _| shell.mode()), Mode::Office);

    app.look_up("pindah kerja");
    app.press("enter");
    assert_eq!(app.shell(|shell, _| shell.mode()), Mode::Work);
}

#[gpui_kit::test]
async fn a_new_task_from_the_switcher_starts_in_its_title(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.look_up("tugas baru");
    app.press("enter");
    app.settle();
    app.step(|window, cx| window.input("Pesan rompi tambahan", cx));
    app.step(|window, cx| window.click("create-task", cx));

    let is_made = app.workspace.read_with(app.cx, |workspace, _| {
        workspace
            .tasks()
            .any(|task| &*task.title == "Pesan rompi tambahan")
    });
    assert!(is_made);
}

#[gpui_kit::test]
async fn the_switcher_works_with_the_pointer_alone(cx: &mut TestAppContext) {
    for (width, button) in [(1440., "search"), (1000., "search-icon")] {
        let mut app = TestApp::open(width, cx).await;
        app.step(|window, cx| window.click(button, cx));
        app.settle();
        let row = app
            .choices()
            .iter()
            .position(|choice| *choice == Choice::Run(Command::Inbox))
            .expect("a way to the inbox");

        app.step(|window, cx| window.click(IndexPath::new(row), cx));
        app.settle();

        assert!(!app.is_switcher_open());
        assert!(app.shell(|shell, _| shell.inbox().is_some()));
    }
}

#[gpui_kit::test]
async fn the_previous_place_comes_first_after_going_back_and_in_the_office(
    cx: &mut TestAppContext,
) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, cx| window.click(("conversation", DESIGN.0), cx));
    app.press(cmd!("["));
    app.press(cmd!("k"));
    assert_eq!(app.choices()[0], Choice::Go(Hit::Channel(DESIGN)));
    app.press("enter");

    app.press(cmd!("shift-o"));
    app.press(cmd!("k"));
    let latest = [DESIGN, LAUNCH].map(|id| Choice::Go(Hit::Channel(id)));
    assert_eq!(app.choices()[..2], latest);
    app.press("enter");

    assert_eq!(app.shell(|shell, _| shell.mode()), Mode::Work);
    let shown = app.shell(|shell, cx| shell.chat().read(cx).conversation());
    assert_eq!(shown, DESIGN);
}

#[gpui_kit::test]
async fn the_switcher_closes_an_open_menu(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let has_menu =
        |app: &mut TestApp| app.step(|window, _| window.try_find("popup-menu").is_some());
    app.step(|window, cx| window.click("my-status", cx));
    app.settle();
    assert!(has_menu(&mut app));

    app.press(cmd!("k"));
    app.settle();
    assert!(app.is_switcher_open());
    assert!(!has_menu(&mut app));

    app.step(|window, cx| window.input("#desa", cx));
    app.press("enter");
    app.step(|window, cx| window.input("halo", cx));
    assert_eq!(app.draft(), "halo");

    app.open_project(Layout::Board);
    app.step(|window, cx| window.click(("card", NOT_STARTED.0), cx));
    app.press("s");
    app.settle();
    assert!(has_menu(&mut app));
    app.press(cmd!("k"));
    app.settle();
    assert!(app.is_switcher_open());
    assert!(!has_menu(&mut app));
}

#[gpui_kit::test]
async fn looking_with_the_pointer_does_not_interrupt_a_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, cx| window.input("a", cx));

    app.step(|window, cx| window.click("search", cx));
    app.press("escape");
    app.step(|window, cx| window.input("b", cx));

    assert_eq!(app.draft(), "ab");
}

#[gpui_kit::test]
async fn the_selection_stays_on_its_task_when_results_move(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.look_up("gudang");
    let selected = |app: &mut TestApp| {
        app.shell(|shell, cx| shell.switcher().and_then(|open| open.read(cx).selected(cx)))
    };
    let choices = app.choices();
    let is_task = |choice: &Choice| matches!(choice, Choice::Go(Hit::Task(_)));
    let place = choices.iter().position(is_task).expect("a task");
    for _ in 0..=place {
        app.press("down");
    }
    let first = selected(&mut app);
    let Some(Choice::Go(Hit::Task(task))) = first else {
        panic!("a task is selected");
    };
    let before = app.choices();

    app.workspace.update(app.cx, |workspace, cx| {
        workspace.set_task_status(task, TaskStatus::Done);
        cx.notify();
    });
    app.settle();

    assert_ne!(app.choices(), before);
    assert_eq!(selected(&mut app), first);
}

#[gpui_kit::test]
async fn the_menu_of_a_task_closes_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let has_menu =
        |app: &mut TestApp| app.step(|window, _| window.try_find("popup-menu").is_some());
    app.open_project(Layout::Board);

    for key in ["escape", cmd!("k")] {
        app.step(|window, cx| {
            let options = ClickOptions::new().with_button(MouseButton::Right);
            window.click_with_options(("card", NOT_STARTED.0), options, cx);
        });
        app.settle();
        assert!(has_menu(&mut app));

        app.press(key);
        app.settle();
        assert!(!has_menu(&mut app));
    }
    assert!(app.is_switcher_open());
}

/// Three people meet in this room, which has a channel.
const MERAPI: RoomId = RoomId(1);
const RANI: MemberId = MemberId(2);

#[gpui_kit::test]
async fn a_meeting_lets_people_in_after_a_knock(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");
    assert_eq!(app.office(|office, _| office.layout()), OfficeLayout::List);
    assert_eq!(app.entry(MERAPI), Some(Entry::Shut));

    app.step(|window, cx| window.click(("room-entry", MERAPI.0), cx));
    assert_eq!(app.entry(MERAPI), Some(Entry::Knocking));
    app.wait_for_office();
    assert_eq!(app.entry(MERAPI), Some(Entry::Open));
    assert!(app.label("office-status").contains("Merapi"));

    app.step(|window, cx| window.click(("room-entry", MERAPI.0), cx));
    app.wait_for_office();
    assert_eq!(app.entry(MERAPI), Some(Entry::Inside));
    assert!(!app.is_shown(("room-entry", MERAPI.0)));
    assert!(
        !app.shell(|shell, _| shell.is_panel_open()),
        "only a row opens it"
    );
}

#[gpui_kit::test]
async fn people_speak_in_turn_only_while_someone_can_see_them(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    assert_eq!(app.office(OfficeView::speaker), None);
    app.press("l");
    for _ in 0..2 {
        app.step(|window, cx| window.click(("room-entry", MERAPI.0), cx));
        app.wait_for_office();
    }

    let first = app.office(OfficeView::speaker);
    assert!(first.is_some());
    let has_passed_on = (0..5).any(|_| {
        app.play_office(1000);
        let next = app.office(OfficeView::speaker);
        next.is_some() && next != first
    });
    assert!(has_passed_on);
    assert!(!app.office(|office, _| office.is_animating()));

    app.press(cmd!("shift-o"));
    assert_eq!(app.office(OfficeView::speaker), None);
}

#[gpui_kit::test]
async fn a_wave_reaches_the_people_nearby(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    let waves = |app: &mut TestApp| app.office(|office, _| office.world().waving(RANI).is_some());

    app.press("e");
    assert!(app.label("office-status").contains("Rani"));
    app.play_office(16);
    assert!(!waves(&mut app));
    app.play_office(1000);
    assert!(waves(&mut app));

    app.wait_for_office();
    assert!(!waves(&mut app));
}

#[gpui_kit::test]
async fn the_list_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");

    app.press("down");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("room-entry"), "the first row is a room");

    app.press("escape");
    app.settle();
    for _ in 0..5 {
        app.press("down");
    }
    app.press("enter");
    app.settle();
    assert!(app.is_shown("wave-at-person"), "people follow the rooms");
}

#[gpui_kit::test]
async fn the_channel_of_a_room_opens_and_its_panel_closes(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");
    app.step(|window, cx| window.click(("office-room", MERAPI.0), cx));
    app.settle();

    app.step(|window, cx| window.click("room-channel", cx));

    app.shell(|shell, cx| {
        assert_eq!(shell.mode(), Mode::Work);
        assert_eq!(shell.chat().read(cx).conversation(), LAUNCH);
        assert!(!shell.is_panel_open());
    });
}

#[gpui_kit::test]
async fn the_panel_of_a_room_follows_the_knock(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");
    app.step(|window, cx| window.click(("office-room", MERAPI.0), cx));
    app.settle();
    let knock = app.label("room-entry");

    app.step(|window, cx| window.click("room-entry", cx));
    app.wait_for_office();

    assert_ne!(app.label("room-entry"), knock);
}

#[gpui_kit::test]
async fn a_click_on_the_minimap_moves_only_the_camera(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.step(|_, _| ());
    let before = app.office(|office, _| (office.world().me().position, office.camera_center()));

    app.step(|window, cx| window.click("office-minimap", cx));

    let after = app.office(|office, _| (office.world().me().position, office.camera_center()));
    assert_eq!(before.0, after.0);
    assert_ne!(before.1, after.1);

    app.press("m");
    assert!(!app.is_shown("office-minimap"));
}

#[gpui_kit::test]
async fn a_hidden_office_stands_still(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");
    app.step(|window, cx| window.click(("visit", RANI.0), cx));
    assert!(app.office(|office, _| office.is_animating()));

    app.press(cmd!("shift-o"));
    app.play_office(16);
    let stopped = app.office(|office, _| office.world().me().position);
    app.play_office(500);
    assert_eq!(
        app.office(|office, _| office.world().me().position),
        stopped
    );
    assert!(!app.office(|office, _| office.is_animating()));

    app.press(cmd!("shift-o"));
    app.wait_for_office();
    assert_ne!(
        app.office(|office, _| office.world().me().position),
        stopped
    );
}

fn open_settings(app: &mut TestApp, section: Section) {
    app.step(|window, cx| window.click("settings", cx));
    let settings = app.shell(|shell, _| shell.settings().cloned());
    let settings = settings.expect("the settings page");
    app.step(|_, cx| settings.update(cx, |settings, cx| settings.show(section, cx)));
    app.settle();
}

fn preferences(app: &mut TestApp) -> Preferences {
    app.cx.read(|cx| Preferences::get(cx).clone())
}

#[gpui_kit::test]
async fn settings_are_a_page_with_a_way_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.press(cmd!(","));
    app.settle();
    let section = |app: &mut TestApp| {
        app.shell(|shell, cx| shell.settings().map(|page| page.read(cx).section()))
    };
    assert_eq!(section(&mut app), Some(Section::Profile));
    app.step(|window, cx| window.click("settings-system", cx));
    assert_eq!(section(&mut app), Some(Section::System));

    app.press(cmd!("["));
    app.settle();
    app.step(|window, cx| window.input("halo", cx));
    assert_eq!(app.draft(), "halo");

    app.press(cmd!(","));
    app.settle();
    assert_eq!(section(&mut app), Some(Section::System));
}

#[gpui_kit::test]
async fn a_colour_scheme_applies_at_once(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let link = |app: &mut TestApp| app.cx.read(|cx| cx.theme().link);
    let cobalt = link(&mut app);
    open_settings(&mut app, Section::Appearance);
    app.step(|window, cx| window.click("scheme-forest", cx));
    let forest = link(&mut app);
    assert_ne!(forest, cobalt);

    // One's own scheme starts from the one on screen.
    app.step(|_, cx| Preferences::change(cx, |change| change.scheme = Scheme::Custom));
    app.step(|_, cx| Preferences::change(cx, |change| change.scheme = Scheme::Cobalt));
    assert_eq!(link(&mut app), cobalt);
    app.step(|window, cx| window.click("scheme-forest", cx));
    app.step(|window, cx| window.click("scheme-custom", cx));
    assert_eq!(link(&mut app), forest);
    let forest = Scheme::Forest.seeds().expect("a preset");
    assert_eq!(preferences(&mut app).custom, forest);
}

#[gpui_kit::test]
async fn defaults_can_be_restored_and_brought_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|_, cx| {
        Preferences::change(cx, |change| {
            change.scheme = Scheme::Custom;
            change.custom = Seeds {
                accent: 0x0012_8040,
                frame: 0x0080_4012,
            };
            change.start = Start::Office;
        });
    });
    let mine = preferences(&mut app);
    open_settings(&mut app, Section::System);
    app.step(|window, cx| window.click("restore-defaults", cx));
    assert_eq!(preferences(&mut app), Preferences::default());
    app.settle();
    app.step(|window, cx| window.click("undo-restore", cx));
    app.settle();
    assert_eq!(preferences(&mut app), mine);
}

#[gpui_kit::test]
async fn a_new_name_shows_everywhere_but_never_empty(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let name = |app: &mut TestApp| {
        app.workspace.read_with(app.cx, |workspace, _| {
            let me = workspace.member(workspace.me()).expect("me");
            me.name.to_string()
        })
    };
    // Only an active window reports that a field lost the keyboard.
    app.step(|window, _| window.activate_window());
    app.settle();
    open_settings(&mut app, Section::Profile);
    app.step(|window, cx| window.click("settings-name", cx));
    app.press(cmd!("a"));
    app.step(|window, cx| window.input("Bimo Adi", cx));
    assert_eq!(name(&mut app), "Bimo Adi");
    app.press(cmd!("a"));
    app.press("backspace");
    assert_eq!(name(&mut app), "Bimo Adi");
    app.step(|window, _| assert!(window.try_find("name-missing").is_some()));

    // Leaving the field puts the name back, and so does leaving the page.
    app.press("tab");
    app.settle();
    app.step(|window, _| assert!(window.try_find("name-missing").is_none()));
    app.step(|window, cx| window.click("settings-name", cx));
    app.press(cmd!("a"));
    app.press("backspace");
    app.press(cmd!("["));
    app.settle();
    app.step(|window, _| assert!(window.try_find("settings-name").is_none()));
    app.press(cmd!(","));
    app.settle();
    app.step(|window, _| assert!(window.try_find("name-missing").is_none()));
}

#[gpui_kit::test]
async fn a_status_is_set_and_removed_from_the_settings(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let status = |app: &mut TestApp| {
        app.workspace.read_with(app.cx, |workspace, _| {
            workspace.status(workspace.me()).cloned()
        })
    };
    open_settings(&mut app, Section::Status);
    app.step(|window, cx| window.click("settings.suggest_meeting", cx));
    app.settle();
    app.step(|window, cx| window.click("set-status", cx));
    let set = status(&mut app).expect("a status");
    assert_eq!(&*set.text, "Rapat");
    assert!(set.until.is_some());
    app.settle();
    app.step(|window, cx| window.click("clear-status", cx));
    assert_eq!(status(&mut app), None);
}

#[gpui_kit::test]
async fn enter_can_add_a_line_instead_of_sending(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let count = |app: &mut TestApp| app.launch(|chat| chat.messages.len());
    let before = count(&mut app);
    app.step(|_, cx| Preferences::change(cx, |change| change.enter_sends = false));
    app.step(|window, cx| window.input("satu", cx));
    app.press("enter");
    app.step(|window, cx| window.input("dua", cx));
    assert_eq!(app.draft(), "satu\ndua");
    assert_eq!(count(&mut app), before);
    app.press(cmd!("enter"));
    assert_eq!(count(&mut app), before + 1);

    app.step(|_, cx| Preferences::change(cx, |change| change.enter_sends = true));
    app.step(|window, cx| window.input("tiga", cx));
    app.press("enter");
    assert_eq!(count(&mut app), before + 2);
}

#[gpui_kit::test]
async fn muting_and_quiet_dots_leave_only_what_was_asked_for(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let operations = ConversationId(2);
    app.workspace.update(app.cx, |workspace, cx| {
        workspace.set_muted(operations, true);
        cx.notify();
    });
    app.settle();
    let muted = app.workspace.read_with(app.cx, |workspace, _| {
        (
            workspace
                .conversation(operations)
                .is_some_and(Conversation::is_muted),
            workspace.unread_mentions(operations),
        )
    });
    assert_eq!(muted, (true, 2));

    let loud = app.label("inbox");
    app.step(|_, cx| Preferences::change(cx, |change| change.news = News::Nothing));
    app.settle();
    assert_ne!(app.label("inbox"), loud);
}

#[gpui_kit::test]
fn every_listed_shortcut_is_bound(cx: &mut TestAppContext) {
    cx.update(inupm::init);
    cx.update(|cx| {
        let bindings = cx.key_bindings();
        let bindings = bindings.borrow();
        for keys in SHORTCUTS
            .iter()
            .flat_map(|group| group.items)
            .flat_map(|item| item.1)
        {
            let wanted = gpui_kit::Keystroke::parse(keys).expect("a valid keystroke");
            assert!(
                bindings.bindings().any(|binding| {
                    matches!(binding.keystrokes(), [only] if *only.inner() == wanted)
                }),
                "{keys} does nothing"
            );
        }
    });
}

#[gpui_kit::test]
async fn a_double_click_on_the_map_walks_even_under_a_new_panel(cx: &mut TestAppContext) {
    const NADIA: MemberId = MemberId(3);
    for width in [960., 1200.] {
        let mut app = TestApp::open(width, cx).await;
        app.open_office();
        let at = app.target(Target::Person(NADIA)).center();

        app.double_click_map(at);
        assert!(app.shell(|shell, _| shell.is_panel_open()));
        assert!(app.office(|office, _| office.is_animating()));
        let before = app.office(|office, _| office.world().me().position);
        app.wait_for_office();

        assert_ne!(app.office(|office, _| office.world().me().position), before);
        assert_eq!(app.shell(|shell, _| shell.mode()), Mode::Office);
    }
}

#[gpui_kit::test]
async fn a_double_click_on_knock_only_knocks(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    let at = app.target(Target::Knock(MERAPI)).center();

    app.double_click_map(at);

    assert_eq!(app.entry(MERAPI), Some(Entry::Knocking));
    app.wait_for_office();
    assert_eq!(app.entry(MERAPI), Some(Entry::Open));
}

#[gpui_kit::test]
async fn labels_of_rooms_never_overlap(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    for _ in 0..4 {
        app.press(cmd!("-"));
        app.step(|_, _| ());
        let targets = app.office(|office, _| office.targets());
        let rooms: Vec<_> = targets
            .iter()
            .filter(|(target, _)| matches!(target, Target::Room(_)))
            .map(|(_, bounds)| *bounds)
            .collect();
        for (ix, bounds) in rooms.iter().enumerate() {
            assert!(!rooms[ix + 1..].iter().any(|other| other.intersects(bounds)));
        }
    }
    let at = app.target(Target::Knock(MERAPI)).center();
    app.click_map(at, 1);

    assert_eq!(app.entry(MERAPI), Some(Entry::Knocking));
}

#[gpui_kit::test]
async fn the_bar_of_the_office_fits_next_to_a_panel(cx: &mut TestAppContext) {
    for width in [960., 1240., 1280., 1366., 1440.] {
        let mut app = TestApp::open(width, cx).await;
        app.open_office();
        let at = app.target(Target::Room(MERAPI)).center();
        app.double_click_map(at);
        app.wait_for_office();
        app.settle();
        assert!(app.is_shown("knock-nearby"));

        app.press("k");
        app.wait_for_office();
        app.settle();
        let (map, status) = (app.bounds("office-map"), app.bounds("office-status"));
        let (first, last) = (app.bounds("wave-nearby"), app.bounds("zoom-in"));

        assert!(status.size.width > px(250.), "{width}: {status:?}");
        assert!(first.left() > map.left() && last.right() < map.right());
        assert!(!app.office(|office, _| office.is_animating()));
    }
}

#[gpui_kit::test]
async fn the_office_switch_keeps_its_size_between_map_and_list(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");
    let wide = app.bounds("office-as-list").size;
    app.step(|window, cx| window.click(("office-room", MERAPI.0), cx));
    app.settle();
    let in_list = app.bounds("office-as-list").size;

    app.press("l");
    app.settle();

    assert_eq!(app.bounds("office-as-list").size, in_list);
    assert!(in_list.width < wide.width);
}

#[gpui_kit::test]
async fn a_key_released_elsewhere_stops_the_walk(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    // Without an active window nothing reports that focus moved.
    app.step(|window, _| window.activate_window());
    app.settle();
    app.press("tab");
    app.step(|window, cx| window.key_down("d", false, cx));
    app.play_office(16);
    assert!(app.office(|office, _| office.is_animating()));

    app.step(|window, cx| window.click("search", cx));
    app.settle();

    assert!(!app.office(|office, _| office.is_animating()));
}

#[gpui_kit::test]
async fn a_command_wins_over_a_key_that_stays_down(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    let desk = app.office(|office, _| office.world().me().position);
    app.step(|window, cx| window.key_down("d", false, cx));
    for _ in 0..30 {
        app.play_office(16);
    }

    app.press("h");
    app.step(|window, cx| window.key_down("d", true, cx));
    app.wait_for_office();

    let distance = app.office(|office, _| office.world().me().position.distance(desk));
    assert!(distance < 4., "{distance} away from the desk");
}

#[gpui_kit::test]
async fn going_in_keeps_the_keyboard_on_the_row(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");
    app.press("down");
    app.tab_to(("room-entry", MERAPI.0));
    for _ in 0..2 {
        app.press("enter");
        app.wait_for_office();
    }
    app.settle();

    assert_eq!(app.entry(MERAPI), Some(Entry::Inside));
    assert!(app.has_keyboard(("office-room", MERAPI.0)));
}

#[gpui_kit::test]
async fn a_row_opened_with_enter_gives_its_panel_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");
    app.press("down");
    app.press("enter");
    app.settle();

    app.press("tab");
    app.press("tab");
    assert!(app.has_keyboard("room-entry"));
    for _ in 0..2 {
        app.press("enter");
        app.wait_for_office();
    }
    app.settle();
    assert_eq!(app.entry(MERAPI), Some(Entry::Inside));
    app.press("tab");
    app.press("tab");
    // Being in the room is being in its call.
    assert!(app.has_keyboard("room-call"), "still in the panel");
    app.press("tab");
    assert!(app.has_keyboard("room-channel"));

    app.press("escape");
    app.settle();
    assert!(app.has_keyboard(("office-room", MERAPI.0)));
}

#[gpui_kit::test]
async fn the_list_leaves_the_minimap_alone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_office();
    app.press("l");
    app.press("m");
    app.press("l");

    assert!(app.is_shown("office-minimap"));
}

#[gpui_kit::test]
fn presence_stands_out_on_the_plate_of_a_name(cx: &mut TestAppContext) {
    // The lightest plank of the wooden floor.
    let Rgba { r, g, b, .. } = rgb(0x00ED_DAC0);
    let keep = 1. - black().opacity(NAME_PLATE).a;
    let linear = |channel: f32| ((channel + 0.055) / 1.055).powf(2.4);
    let luminance = |r, g, b| 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    let plate = luminance(r * keep, g * keep, b * keep) + 0.05;
    cx.update(inupm::init);

    assert!(1.05 / plate >= 4.5, "the name");
    for presence in [
        Presence::Open,
        Presence::Focusing,
        Presence::InConversation,
        Presence::Away,
        Presence::Offline,
    ] {
        let color: Hsla = cx.update(|cx| app_tokens(cx).presence_on_dark(presence));
        let Rgba { r, g, b, .. } = color.into();
        assert!((luminance(r, g, b) + 0.05) / plate >= 3., "{presence:?}");
    }
}

#[gpui_kit::test]
async fn shortcuts_close_an_open_menu(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    for key in [cmd!(","), cmd!("["), cmd!("shift-o"), "alt-down"] {
        app.step(|window, cx| window.click("my-status", cx));
        app.settle();
        app.step(|window, _| assert!(window.try_find("popup-menu").is_some()));
        app.press(key);
        app.settle();
        app.step(|window, _| assert!(window.try_find("popup-menu").is_none(), "{key}"));
    }
}

#[gpui_kit::test]
async fn the_settings_never_share_the_page_with_a_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.press(cmd!(","));
    app.press(cmd!("["));
    let task = app.workspace.read_with(app.cx, |workspace, _| {
        workspace.tasks().next().expect("a task").id
    });
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.open_task(task, false, window, cx)));
    assert!(app.shell(|shell, _| shell.is_panel_open()));
    app.press(cmd!("]"));
    app.settle();
    assert!(!app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn a_choice_after_restoring_ends_the_offer_to_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|_, cx| Preferences::change(cx, |change| change.start = Start::Office));
    open_settings(&mut app, Section::System);
    app.step(|window, cx| window.click("restore-defaults", cx));
    app.settle();
    app.step(|window, _| assert!(window.try_find("undo-restore").is_some()));
    app.step(|_, cx| Preferences::change(cx, |change| change.enter_sends = false));
    app.settle();
    app.step(|window, _| assert!(window.try_find("undo-restore").is_none()));
    assert!(!preferences(&mut app).enter_sends);
}

#[gpui_kit::test]
async fn arrows_choose_and_tab_brings_the_control_into_view(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    open_settings(&mut app, Section::Appearance);
    app.step(|window, cx| window.click("appearance-light", cx));
    app.press("right");
    assert_eq!(preferences(&mut app).appearance, Appearance::Dark);

    // Schemes, tinted buttons, text size: one stop each.
    for _ in 0..3 {
        app.press("tab");
        app.settle();
    }
    let bottom = app.step(|window, _| window.find("text_size-normal").bounds().bottom());
    let height = app.step(|window, _| window.viewport_size().height);
    assert!(bottom < height, "{bottom} is below {height}");
    app.press("right");
    assert_eq!(preferences(&mut app).text_size, TextSize::Large);
}

#[gpui_kit::test]
async fn dots_follow_what_is_unread_and_not_muted(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let read = |app: &mut TestApp, keep: InboxReason| {
        app.workspace.update(app.cx, |workspace, cx| {
            let ids: Vec<_> = workspace
                .inbox()
                .map(|item| (item.id, item.reason))
                .collect();
            for (id, reason) in ids {
                workspace.set_inbox_read(id, reason != keep);
            }
            cx.notify();
        });
        app.settle();
    };
    let plain = {
        app.step(|_, cx| Preferences::change(cx, |change| change.news = News::Nothing));
        app.settle();
        (app.label("chat"), app.label("inbox"))
    };
    app.step(|_, cx| Preferences::change(cx, |change| change.news = News::All));
    read(&mut app, InboxReason::Reply);
    // An unread direct message without a mention.
    assert_ne!(app.label("chat"), plain.0);
    assert_ne!(app.label("inbox"), plain.1);

    app.workspace.update(app.cx, |workspace, cx| {
        let ids: Vec<_> = workspace
            .conversations()
            .iter()
            .map(|chat| chat.id)
            .collect();
        for id in ids {
            workspace.set_muted(id, true);
        }
        cx.notify();
    });
    app.settle();
    assert_eq!((app.label("chat"), app.label("inbox")), plain);
}

/// Sends a message and returns it.
fn send(app: &mut TestApp, body: &str) -> MessageId {
    app.step(|window, cx| window.input(body, cx));
    app.press("enter");
    app.settle();
    app.launch(|chat| chat.messages.last().expect("a message").id)
}

fn message<R>(app: &mut TestApp, id: MessageId, read: impl FnOnce(&Message) -> R) -> R {
    app.launch(|chat| {
        let message = chat.messages.iter().find(|message| message.id == id);
        read(message.expect("the message exists"))
    })
}

/// Picks an entry of the menu of a message, counted from the top.
fn choose(app: &mut TestApp, id: MessageId, entry: usize) {
    app.step(|window, cx| window.click(("more", id.0), cx));
    app.settle();
    // The menu may open under the pointer, which would pick an entry.
    app.step(|window, cx| window.hover("find-in-chat", cx));
    for _ in 0..entry {
        app.press("down");
    }
    app.press("enter");
    app.settle();
}

#[gpui_kit::test]
async fn up_edits_the_last_message_and_escape_leaves_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Rapat jam 3");

    app.press("up");
    app.settle();
    app.step(|window, cx| window.input(" sore", cx));
    app.press("escape");
    app.settle();
    assert_eq!(
        message(&mut app, id, |item| item.body.to_string()),
        "Rapat jam 3"
    );
    assert!(!message(&mut app, id, |item| item.is_edited));

    app.press("up");
    app.settle();
    app.step(|window, cx| window.input(" sore", cx));
    app.press("enter");
    app.settle();
    assert_eq!(
        message(&mut app, id, |item| item.body.to_string()),
        "Rapat jam 3 sore"
    );
    assert!(message(&mut app, id, |item| item.is_edited));

    // The keyboard is back in the composer, where Up belongs to the text.
    app.step(|window, cx| window.input("Baru", cx));
    app.press("up");
    app.settle();
    assert_eq!(app.draft(), "Baru");
    app.step(|window, _| assert!(window.try_find("message-editor").is_none()));
}

#[gpui_kit::test]
async fn letters_typed_in_a_change_do_not_act_on_the_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "satu");
    let count = app.launch(|chat| chat.messages.len());
    app.press("up");
    app.settle();
    for key in ["t", "k", "a", "y", "p", "s", "f", "e", "backspace"] {
        app.press(key);
    }
    app.press("enter");
    app.settle();
    assert_eq!(app.launch(|chat| chat.messages.len()), count);
    assert!(!app.shell(|shell, _| shell.is_panel_open()));
    assert!(message(&mut app, id, |item| item.body.starts_with("satu")));
}

#[gpui_kit::test]
async fn a_deleted_message_returns_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Salah kirim");
    send(&mut app, "Yang ini benar");
    let before = app.launch(|chat| chat.messages.iter().map(|item| item.id).collect::<Vec<_>>());

    choose(&mut app, id, 11);
    assert!(!app.launch(|chat| chat.messages.iter().any(|item| item.id == id)));
    app.step(|window, _| assert!(window.try_find(("message", id.0)).is_none()));
    // The keyboard goes on where it was.
    app.step(|window, cx| window.input("lanjut", cx));
    assert_eq!(app.draft(), "lanjut");

    // The undo also works from another conversation.
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_conversation(DESIGN, window, cx));
    });
    app.settle();
    app.step(|window, cx| window.click("undo-delete", cx));
    app.settle();
    let after = app.launch(|chat| chat.messages.iter().map(|item| item.id).collect::<Vec<_>>());
    assert_eq!(after, before);
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_conversation(LAUNCH, window, cx));
    });
    app.settle();
    let rows = app.shell(|shell, cx| {
        let scroller = shell.chat().read(cx).scroller().expect("a timeline");
        scroller.read(cx).item_count()
    });
    assert_eq!(rows, before.len());
}

#[gpui_kit::test]
async fn deleting_the_start_of_an_empty_thread_closes_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Tanpa balasan");
    choose(&mut app, id, 1);
    assert!(app.shell(|shell, _| shell.is_panel_open()));

    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            let path = workspace.last_of_mine(LAUNCH, None).expect("a message");
            assert!(workspace.delete_message(path).is_some());
            cx.notify();
        });
    });
    app.settle();
    assert!(!app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn a_reply_is_changed_inside_its_thread(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Pertanyaan");
    choose(&mut app, id, 1);
    app.step(|window, cx| window.input("Jawaban", cx));
    app.press("enter");
    app.settle();
    app.press("up");
    app.settle();
    app.step(|window, cx| window.input(" lengkap", cx));
    app.press("enter");
    app.settle();
    let reply = message(&mut app, id, |item| {
        let reply = item.replies.last().expect("a reply");
        (reply.body.to_string(), reply.is_edited)
    });
    assert_eq!(reply, ("Jawaban lengkap".to_owned(), true));
}

#[gpui_kit::test]
async fn a_reaction_is_picked_and_taken_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Sudah selesai semua");
    let kinds = |app: &mut TestApp| {
        message(app, id, |item| {
            let reactions = item.reactions.iter();
            reactions
                .map(|reaction| reaction.kind.clone())
                .collect::<Vec<_>>()
        })
    };
    app.step(|window, cx| window.click(("add-reaction", id.0), cx));
    app.settle();
    // Both ends hold the keyboard: past Agree, then past the way to the rest.
    for key in ["left", "right", "left"] {
        app.press(key);
    }
    for _ in 0..8 {
        app.press("right");
    }
    app.press("left");
    app.press("left");
    app.press("enter");
    app.settle();
    assert_eq!(kinds(&mut app), [ReactionKind::Celebrate]);
    app.step(|window, _| assert!(window.try_find("react-Celebrate").is_none()));

    let chip = gpui_kit::SharedString::from(format!("reaction-{}-Celebrate", id.0));
    let label = app.step(|window, _| {
        let chip = window.find(chip.clone());
        chip.label().map(ToOwned::to_owned)
    });
    assert_eq!(label.as_deref(), Some("Rayakan: Anda"));
    app.step(|window, cx| window.click(chip.clone(), cx));
    assert_eq!(kinds(&mut app), [] as [ReactionKind; 0]);
}

#[gpui_kit::test]
async fn an_open_reaction_picker_keeps_its_keys(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Jangan hilang");
    let is_open = |app: &mut TestApp| {
        app.settle();
        app.step(|window, _| window.try_find("react-Agree").is_some())
    };
    app.step(|window, cx| window.click(("add-reaction", id.0), cx));
    for key in ["backspace", "right", "backspace", "delete", "e", "t", "k"] {
        app.press(key);
        assert!(is_open(&mut app), "{key} closed the picker");
    }
    assert_eq!(
        message(&mut app, id, |item| item.body.to_string()),
        "Jangan hilang"
    );
    app.step(|window, _| assert!(window.try_find("message-editor").is_none()));
    assert!(!app.shell(|shell, _| shell.is_panel_open()));

    for _ in 0..8 {
        app.press("tab");
    }
    app.press("escape");
    assert!(!is_open(&mut app));

    app.step(|window, cx| window.click(("add-reaction", id.0), cx));
    assert!(is_open(&mut app));
    app.press(cmd!("k"));
    assert!(!is_open(&mut app));
    assert!(app.is_switcher_open());
}

#[gpui_kit::test]
async fn typing_goes_on_in_a_change_that_scrolled_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, _| window.activate_window());
    for ix in 0..40 {
        send(&mut app, &format!("Pesan {ix}"));
    }
    let id = send(&mut app, "Halo");
    let count = app.launch(|chat| chat.messages.len());
    app.press("up");
    app.settle();
    let scroller = app.shell(|shell, cx| shell.chat().read(cx).scroller().cloned());
    let scroller = scroller.expect("a timeline");
    app.step(|_, cx| scroller.update(cx, |scroller, cx| scroller.scroll_to_item(0, cx)));
    app.settle();
    app.step(|window, _| assert!(window.try_find("message-editor").is_none()));

    app.press("space");
    app.settle();
    app.step(|window, cx| window.input("baru", cx));
    assert_eq!(app.draft(), "");
    app.press("enter");
    app.settle();
    assert_eq!(app.launch(|chat| chat.messages.len()), count);
    assert_eq!(
        message(&mut app, id, |item| item.body.to_string()),
        "Halo baru"
    );
}

#[gpui_kit::test]
async fn a_click_between_messages_keeps_the_keyboard_in_the_composer(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Halo");
    app.step(|window, cx| window.click(("message", id.0), cx));
    app.settle();
    app.step(|window, cx| window.input("lanjut", cx));
    assert_eq!(app.draft(), "lanjut");
}

#[gpui_kit::test]
async fn an_untouched_change_follows_a_newer_text(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "lama");
    app.press("up");
    app.settle();
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |workspace, cx| {
            let path = workspace.last_of_mine(LAUNCH, None).expect("a message");
            assert!(workspace.edit_message(path, "baru dari utas"));
            cx.notify();
        });
    });
    app.settle();
    app.step(|window, cx| window.click("save-edit", cx));
    app.settle();
    let body = |app: &mut TestApp| message(app, id, |item| item.body.to_string());
    assert_eq!(body(&mut app), "baru dari utas");

    app.press("up");
    app.settle();
    app.step(|window, cx| window.input(" juga", cx));
    app.press("enter");
    app.settle();
    assert_eq!(body(&mut app), "baru dari utas juga");
}

#[gpui_kit::test]
async fn escape_on_a_button_of_a_change_only_cancels_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Pertanyaan");
    choose(&mut app, id, 1);
    app.step(|window, cx| window.input("Jawaban", cx));
    app.press("enter");
    app.settle();
    app.press("up");
    app.settle();
    // Past the mention button.
    app.press("tab");
    app.press("tab");
    app.press("escape");
    app.settle();
    app.step(|window, _| assert!(window.try_find("message-editor").is_none()));
    assert!(app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn taking_back_a_reaction_by_keyboard_stays_at_the_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, _| window.activate_window());
    let id = send(&mut app, "Selesai");
    app.step(|window, cx| window.click(("add-reaction", id.0), cx));
    app.settle();
    app.press("right");
    app.press("enter");
    app.settle();
    let count = |app: &mut TestApp| message(app, id, |item| item.reactions.len());
    assert_eq!(count(&mut app), 1);
    let chip = gpui_kit::SharedString::from(format!("reaction-{}-Agree", id.0));
    for _ in 0..80 {
        if app.step(|window, _| window.find(chip.clone()).focused() == Some(true)) {
            break;
        }
        app.press("shift-tab");
    }
    app.press("enter");
    app.settle();
    assert_eq!(count(&mut app), 0);
    app.press("e");
    app.settle();
    app.step(|window, _| assert!(window.try_find("message-editor").is_some()));
}

fn suggested(app: &mut TestApp) -> bool {
    app.settle();
    app.step(|window, _| window.try_find("suggestions").is_some())
}

#[gpui_kit::test]
async fn typing_an_at_sign_offers_names_by_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let count = app.launch(|chat| chat.messages.len());
    app.step(|window, cx| window.input("Halo @", cx));
    assert!(suggested(&mut app));
    app.step(|window, cx| window.input("dew", cx));
    assert!(suggested(&mut app));
    app.press("enter");
    app.settle();
    assert_eq!(app.draft(), "Halo @Dewi ");
    assert!(!suggested(&mut app));
    assert_eq!(app.launch(|chat| chat.messages.len()), count);

    // Down and up go round, so this is the first name again.
    app.step(|window, cx| window.input("@", cx));
    app.settle();
    for key in ["down", "down", "up", "up", "up", "down", "tab"] {
        app.press(key);
    }
    app.settle();
    assert_eq!(app.draft(), "Halo @Dewi @Rani ");
}

#[gpui_kit::test]
async fn names_leave_when_nobody_needs_them(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, cx| window.input("@r", cx));
    assert!(suggested(&mut app));
    app.press("escape");
    assert!(!suggested(&mut app));
    app.step(|window, cx| window.input("a", cx));
    assert!(!suggested(&mut app), "a closed list stays closed");
    app.step(|window, cx| window.input(" @", cx));
    assert!(suggested(&mut app));
    app.press("left");
    assert!(!suggested(&mut app));
    app.press("right");
    assert!(!suggested(&mut app), "only typing opens the list");
    app.press("enter");
    app.settle();
    assert_eq!(app.draft(), "");

    // A complete name sends at once, and an address offers nobody.
    app.step(|window, cx| window.input("tim@contoh.id @Dewi", cx));
    assert!(!suggested(&mut app));
    app.press("enter");
    app.settle();
    assert_eq!(app.draft(), "");

    // A change starts without a list, even right after a name.
    app.press("up");
    assert!(!suggested(&mut app));
    app.press("escape");
    app.settle();
    app.step(|window, _| assert!(window.try_find("message-editor").is_none()));
}

#[gpui_kit::test]
async fn names_can_be_clicked(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, cx| window.input("Tanya", cx));
    app.step(|window, cx| window.click("mention", cx));
    assert!(suggested(&mut app));
    app.step(|window, cx| window.click(("suggestion", 4_u64), cx));
    app.settle();
    let name = app.shell(|shell, cx| shell.chat().read(cx).composer().read(cx).draft(cx));
    assert_eq!(name, "Tanya @Yohanes ");
    app.step(|window, cx| window.input("dulu", cx));
    assert_eq!(app.draft(), "Tanya @Yohanes dulu");
}

#[gpui_kit::test]
async fn text_gets_formats_by_keyboard_and_menu(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.press(cmd!("b"));
    app.step(|window, cx| window.input("Penting", cx));
    app.press(cmd!("b"));
    app.step(|window, cx| window.input(" ya", cx));
    app.settle();
    assert_eq!(app.draft(), "*Penting* ya");
    app.press(cmd!("a"));
    app.press(cmd!("shift-x"));
    app.settle();
    assert_eq!(app.draft(), "~*Penting* ya~");
    app.press(cmd!("shift-x"));
    app.press(cmd!("e"));
    app.press(cmd!("e"));
    app.press(cmd!("i"));
    app.settle();
    assert_eq!(app.draft(), "_*Penting* ya_");
    app.press(cmd!("z"));
    app.settle();
    assert_eq!(app.draft(), "*Penting* ya");

    // The fifth entry is the list. The keyboard returns to the text.
    app.step(|window, cx| window.click("format", cx));
    app.settle();
    for _ in 0..5 {
        app.press("down");
    }
    app.press("enter");
    app.settle();
    assert_eq!(app.draft(), "- *Penting* ya");
    app.press("right");
    app.step(|window, cx| window.input("!", cx));
    assert_eq!(app.draft(), "- *Penting* ya!");
}

#[gpui_kit::test]
async fn names_are_offered_while_changing_a_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let id = send(&mut app, "Tolong cek");
    app.press("up");
    app.settle();
    app.step(|window, cx| window.input(" @dew", cx));
    assert!(suggested(&mut app));

    // Escape closes the names first, and only then the change.
    app.press("escape");
    assert!(!suggested(&mut app));
    assert!(app.is_shown("message-editor"));
    app.step(|window, cx| window.input(" @dew", cx));
    app.press("enter");
    app.settle();
    assert!(app.is_shown("message-editor"));
    app.press(cmd!("enter"));
    app.settle();
    assert_eq!(
        message(&mut app, id, |item| item.body.to_string()),
        "Tolong cek @dew @Dewi"
    );
}

#[gpui_kit::test]
async fn names_and_formats_work_in_a_thread(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let parent = send(&mut app, "Siapa yang ikut?");
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(LAUNCH, parent, true, window, cx);
        });
    });
    app.settle();
    app.press(cmd!("b"));
    app.step(|window, cx| window.input("@agu", cx));
    assert!(suggested(&mut app));
    app.press("tab");
    app.press("escape");
    app.settle();
    assert!(app.shell(|shell, _| !shell.is_panel_open()));

    // Escape closes the names and leaves the panel open.
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(LAUNCH, parent, true, window, cx);
        });
    });
    app.settle();
    app.step(|window, cx| window.input(" @", cx));
    assert!(suggested(&mut app));
    app.press("escape");
    app.settle();
    assert!(app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn names_are_offered_in_a_comment(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    app.press("down");
    app.press("enter");
    let task = app.shell(Shell::shown_task).expect("an open task");
    app.click_comment();
    app.step(|window, cx| window.input("Tolong @may", cx));
    assert!(suggested(&mut app));
    app.press("enter");
    app.press("enter");
    app.settle();
    let sent = app.task(task, |task| {
        task.comments.last().map(|item| item.body.clone())
    });
    assert_eq!(sent.as_deref(), Some("Tolong @Maya"));
}

/// Puts the caret `count` characters before the end.
fn step_back(app: &mut TestApp, count: usize) {
    for _ in 0..count {
        app.press("left");
    }
    app.settle();
}

#[gpui_kit::test]
async fn undoing_a_name_or_a_format_brings_back_the_caret(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, cx| window.input("Halo @dew", cx));
    app.settle();
    app.press("enter");
    app.press(cmd!("z"));
    app.settle();
    app.step(|window, cx| window.input("i", cx));
    app.settle();
    assert_eq!(app.draft(), "Halo @dewi");

    app.press("escape");
    app.step(|window, cx| window.input(" semua", cx));
    app.step(|window, cx| window.click("format", cx));
    app.settle();
    for _ in 0..5 {
        app.press("down");
    }
    app.press("enter");
    app.settle();
    assert_eq!(app.draft(), "- Halo @dewi semua");
    app.press(cmd!("z"));
    app.step(|window, cx| window.input("!", cx));
    assert_eq!(app.draft(), "Halo @dewi semua!");
}

#[gpui_kit::test]
async fn a_name_fits_into_the_middle_of_a_sentence(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, cx| window.input("Halo  ya", cx));
    step_back(&mut app, 3);
    app.step(|window, cx| window.input("@de", cx));
    assert!(suggested(&mut app));
    app.press("enter");
    app.step(|window, cx| window.input("dan", cx));
    assert_eq!(app.draft(), "Halo @Dewi danya");

    app.press(cmd!("a"));
    app.step(|window, cx| window.input(", ya", cx));
    step_back(&mut app, 4);
    app.step(|window, cx| window.input("@de", cx));
    assert!(suggested(&mut app));
    app.press("tab");
    app.settle();
    assert_eq!(app.draft(), "@Dewi, ya");
}

#[gpui_kit::test]
async fn a_new_at_sign_always_offers_names(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, cx| window.input("@r", cx));
    assert!(suggested(&mut app));
    app.press("escape");
    app.press(cmd!("a"));
    app.step(|window, cx| window.input("@", cx));
    assert!(suggested(&mut app));

    // The button also works right after a name, known or not.
    for name in ["@Dewi", "@bukansiapa"] {
        app.press(cmd!("a"));
        app.step(|window, cx| window.input(name, cx));
        assert!(!suggested(&mut app));
        app.step(|window, cx| window.click("mention", cx));
        assert!(suggested(&mut app));
        assert_eq!(app.draft(), format!("{name} @"));
    }
}

#[gpui_kit::test]
async fn names_stay_where_they_were_scrolled(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.step(|window, _| window.activate_window());
    app.step(|window, cx| window.input("@", cx));
    assert!(suggested(&mut app));
    let first = ("suggestion", 2_u64);
    let before = app.bounds(first).top();
    let list = app.bounds("suggestions").center();
    app.step(|window, cx| {
        window.dispatch_event(
            PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: list,
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-120.))),
                ..Default::default()
            }),
            cx,
        );
    });
    app.settle();
    let scrolled = app.bounds(first).top();
    assert!(scrolled < before);
    // Long enough for the caret to blink.
    for _ in 0..4 {
        app.cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(400));
        app.settle();
    }
    assert_eq!(app.bounds(first).top(), scrolled);
}

#[gpui_kit::test]
async fn a_chosen_name_keeps_the_words_around_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    for (before, after) in [
        ("tolong cek", "@Dewi tolong cek"),
        ("wi cek", "@Dewi cek"),
        ("@Rani tolong", "@Dewi @Rani tolong"),
        ("*penting* ya", "@Dewi *penting* ya"),
        (", halo", "@Dewi, halo"),
    ] {
        app.press(cmd!("a"));
        app.step(|window, cx| window.input(before, cx));
        app.press("home");
        app.step(|window, cx| window.input("@de", cx));
        assert!(suggested(&mut app), "{before}");
        app.press("enter");
        app.settle();
        assert_eq!(app.draft(), after);
    }
}

#[gpui_kit::test]
async fn the_mention_button_keeps_formats_and_selected_words(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    for (before, after) in [
        ("*Penting*", "*Penting* @"),
        ("Halo!", "Halo! @"),
        ("(", "(@"),
        ("*", "*@"),
    ] {
        app.press(cmd!("a"));
        app.step(|window, cx| window.input(before, cx));
        app.settle();
        app.step(|window, cx| window.click("mention", cx));
        assert!(suggested(&mut app), "{before}");
        assert_eq!(app.draft(), after);
        app.press("escape");
    }

    app.press(cmd!("a"));
    app.step(|window, cx| window.input("dua", cx));
    app.press(cmd!("a"));
    app.press(cmd!("b"));
    app.settle();
    app.step(|window, cx| window.click("mention", cx));
    assert!(suggested(&mut app));
    assert_eq!(app.draft(), "*dua* @");

    // A bare sign typed again offers names again.
    app.press("escape");
    app.press(cmd!("a"));
    app.step(|window, cx| window.input("@", cx));
    assert!(suggested(&mut app));
    app.press("escape");
    app.press(cmd!("a"));
    app.step(|window, cx| window.input("@", cx));
    assert!(suggested(&mut app));
}

const OPERATIONS: ConversationId = ConversationId(2);

impl TestApp<'_> {
    fn search<R>(&mut self, read: impl FnOnce(&SearchView, &App) -> R) -> R {
        let search = self.shell(|shell, _| shell.search().cloned());
        search
            .expect("the search page was opened")
            .read_with(self.cx, read)
    }

    fn shown_chat(&mut self) -> ConversationId {
        self.shell(|shell, cx| shell.chat().read(cx).conversation())
    }

    /// Writes a message in the open conversation.
    fn say(&mut self, body: &str) {
        self.step(|window, cx| window.input(body, cx));
        self.press("enter");
    }

    fn find_bar<R>(&mut self, read: impl FnOnce(&FindBar) -> R) -> Option<R> {
        self.shell(|shell, cx| {
            let bar = shell.chat().read(cx).find_bar();
            bar.map(|bar| read(bar.read(cx)))
        })
    }

    /// Adds a reply by the current member and returns where it is.
    fn add_reply(&mut self, body: &str) -> MessagePath {
        let parent = self.launch(|chat| chat.messages[0].id);
        self.workspace.update(self.cx, |workspace, cx| {
            workspace.reply(LAUNCH, parent, body);
            cx.notify();
            workspace.find_messages(&Query::new(body), MessageFilter::default())[0]
        })
    }
}

#[gpui_kit::test]
async fn a_search_goes_to_a_reply_and_back_to_the_results(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let reply = app.add_reply("Palet zebra ada di rak 7");
    app.step(|window, cx| window.click(("conversation", DESIGN.0), cx));

    app.press(cmd!("shift-f"));
    app.step(|window, cx| window.input("zebra", cx));
    assert_eq!(app.search(|search, _| search.found()), [reply]);
    assert!(app.is_shown(("found", reply.id.0)));
    app.press("enter");

    assert_eq!(app.shown_chat(), LAUNCH);
    let thread = app.shell(Shell::shown_thread);
    assert_eq!(thread, reply.parent.map(|parent| (LAUNCH, parent)));
    app.step(|window, cx| window.input("halo", cx));
    assert_eq!(app.draft(), "halo");

    app.press(cmd!("["));
    assert!(app.is_shown(("found", reply.id.0)));
    app.step(|window, cx| window.input("xyzzy", cx));
    assert!(app.search(|search, _| search.found().is_empty()));
}

#[gpui_kit::test]
async fn search_filters_apply_and_leave_the_keyboard_in_the_field(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.press(cmd!("shift-f"));
    assert!(app.search(|search, _| search.found().is_empty()));

    // The first person after "everyone" is the current member.
    app.step(|window, cx| window.click("search-author", cx));
    app.settle();
    app.press("down");
    app.press("down");
    app.press("enter");
    app.settle();

    let author = app
        .search(|search, _| search.filter().author)
        .expect("a person was chosen");
    let found = app.search(|search, _| search.found());
    assert!(found.len() > 1);
    app.workspace.read_with(app.cx, |workspace, _| {
        for path in &found {
            let message = workspace.message_at(*path).expect("the message exists");
            assert_eq!(message.author, author);
        }
    });

    app.step(|window, cx| window.input("xyzzy", cx));
    app.step(|window, cx| window.click("clear-search-filter", cx));
    app.settle();
    assert_eq!(
        app.search(|search, _| search.filter()),
        MessageFilter::default()
    );
    app.press("escape");
    app.step(|window, cx| window.input("oke", cx));
    assert!(app.search(|search, _| search.found().len()) > 100);

    let second = app.search(|search, _| search.found()[1]);
    app.press("down");
    assert_eq!(app.search(|search, _| search.selected()), Some(second));
}

#[gpui_kit::test]
async fn results_follow_changes_to_messages(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let reply = app.add_reply("zebra satu");
    app.press(cmd!("shift-f"));
    app.step(|window, cx| window.input("zebra", cx));
    assert_eq!(app.search(|search, _| search.selected()), Some(reply));

    app.workspace.update(app.cx, |workspace, cx| {
        workspace.delete_message(reply);
        cx.notify();
    });
    app.settle();

    assert!(app.search(|search, _| search.found().is_empty()));
    assert_eq!(app.search(|search, _| search.selected()), None);
    app.press("enter");
    assert!(app.shell(Shell::shown_thread).is_none());
}

#[gpui_kit::test]
async fn the_switcher_finds_messages_and_leads_to_all_of_them(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let reply = app.add_reply("Palet zebra ada di rak 7");
    app.look_up("zebra");
    assert_eq!(app.choices(), [Choice::Read(reply)]);
    app.press("enter");
    assert!(app.shell(Shell::shown_thread).is_some());

    app.look_up("forklift");
    assert_eq!(app.choices().last(), Some(&Choice::AllMessages));
    app.press("up");
    app.press("enter");
    app.settle();

    assert!(!app.is_switcher_open());
    assert!(app.search(|search, _| search.found().len()) > 3);
    app.step(|window, cx| window.input("zebra", cx));
    assert_eq!(app.search(|search, _| search.found()), [reply]);
}

#[gpui_kit::test]
async fn find_steps_through_the_open_conversation(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    for body in ["zebra satu", "zebra dua", "zebra tiga"] {
        app.say(body);
    }
    app.step(|window, cx| window.input("belum selesai", cx));
    let newest: Vec<_> =
        app.launch(|chat| chat.messages.iter().rev().take(3).map(|m| m.id).collect());
    let current = |app: &mut TestApp| app.find_bar(FindBar::current).flatten();

    app.press(cmd!("f"));
    app.step(|window, cx| window.input("zebra", cx));
    assert_eq!(
        app.find_bar(|bar| bar.found().to_vec()),
        Some(newest.clone())
    );
    assert_eq!(app.label("find-count"), "1 dari 3");
    for (key, expected) in [
        ("enter", newest[1]),
        ("up", newest[2]),
        ("enter", newest[0]),
        ("shift-enter", newest[2]),
        ("down", newest[1]),
    ] {
        app.press(key);
        assert_eq!(current(&mut app), Some(expected), "{key}");
    }

    // More letters keep the place while it still fits.
    app.step(|window, cx| window.input(" dua", cx));
    assert_eq!(current(&mut app), Some(newest[1]));
    app.step(|window, cx| window.input("x", cx));
    assert_eq!(app.label("find-count"), "Tidak ada");

    app.press("escape");
    assert!(app.find_bar(|_| ()).is_none());
    app.step(|window, cx| window.input("!", cx));
    assert_eq!(app.draft(), "belum selesai!");
}

#[gpui_kit::test]
async fn find_closes_with_its_conversation_and_goes_on_in_threads(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let reply = app.add_reply("zebra di utas");
    app.press(cmd!("f"));
    app.step(|window, cx| window.input("zebra", cx));
    assert_eq!(app.find_bar(|bar| bar.found().len()), Some(0));

    app.step(|window, cx| window.click("find-all", cx));
    assert_eq!(app.search(|search, _| search.found()), [reply]);
    assert_eq!(app.search(|search, _| search.filter().place), Some(LAUNCH));

    app.step(|window, cx| window.click(("conversation", OPERATIONS.0), cx));
    assert!(app.find_bar(|_| ()).is_none());
    app.step(|window, cx| window.click("find-in-chat", cx));
    app.step(|window, cx| window.input("forklift", cx));
    let found = app
        .find_bar(|bar| bar.found().len())
        .expect("the bar is open");
    assert!(found > 100);
}

#[gpui_kit::test]
async fn the_find_shortcut_works_where_it_means_something(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    let reply = app.add_reply("zebra");
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            let parent = reply.parent.expect("a reply");
            shell.open_thread(LAUNCH, parent, true, window, cx);
        });
    });
    app.settle();
    app.press(cmd!("f"));
    assert!(app.find_bar(|_| ()).is_some());
    app.press("escape");

    app.open_project(Layout::List);
    app.press(cmd!("f"));
    app.step(|window, cx| window.input("label", cx));
    app.press(cmd!("f"));
    assert!(app.find_bar(|_| ()).is_none());

    app.press(cmd!("shift-f"));
    app.step(|window, cx| window.input("zebra", cx));
    app.press(cmd!("f"));
    app.step(|window, cx| window.input("oke", cx));
    assert!(app.search(|search, _| search.found().len()) > 100);
    app.press(cmd!("k"));
    assert!(app.is_switcher_open());
}

/// Opens the thread of the first message in the channel.
fn open_first_thread(app: &mut TestApp) {
    let parent = app.launch(|chat| chat.messages[0].id);
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(LAUNCH, parent, true, window, cx);
        });
    });
    app.settle();
}

#[gpui_kit::test]
async fn the_find_bar_fits_beside_a_panel(cx: &mut TestAppContext) {
    for width in [960., 1240., 1300., 1440.] {
        let mut app = TestApp::open(width, cx).await;
        open_first_thread(&mut app);
        app.press(cmd!("f"));
        app.step(|window, cx| window.input("a", cx));
        app.settle();

        let bar = app.bounds("find-bar");
        let count = app.bounds("find-count");
        assert!(
            count.left() - bar.left() > px(120.),
            "{width}: room for words"
        );
        assert!(count.right() <= app.bounds("find-older").left(), "{width}");
        for id in ["find-older", "find-newer", "find-all", "find-close"] {
            assert!(app.bounds(id).right() <= bar.right(), "{width}: {id}");
        }
        app.step(|window, cx| window.click("find-close", cx));
        assert!(
            app.find_bar(|_| ()).is_none(),
            "{width}: the button is free"
        );
    }
}

#[gpui_kit::test]
async fn the_search_page_has_no_panel_and_keeps_its_tools_inside(cx: &mut TestAppContext) {
    for width in [960., 1100., 1240., 1440.] {
        let mut app = TestApp::open(width, cx).await;
        app.add_reply("zebra");
        app.press(cmd!("shift-f"));
        app.step(|window, cx| window.input("zebra", cx));
        app.press("enter");
        assert!(app.shell(Shell::shown_thread).is_some());
        app.press(cmd!("["));
        app.settle();

        assert!(app.shell(Shell::shown_thread).is_none(), "{width}");
        assert!(
            app.bounds("search-place").right() <= px(width - 24.),
            "{width}"
        );
        app.step(|window, cx| window.input("oke", cx));
        assert!(app.search(|search, _| search.found().len()) > 100);
    }
}

#[gpui_kit::test]
async fn a_click_beside_the_controls_leaves_the_keyboard_in_the_field(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.press(cmd!("shift-f"));
    app.step(|window, cx| window.input("forklift", cx));
    let second = app.search(|search, _| search.found()[1]);
    app.step(|window, cx| window.click("search-summary", cx));
    app.press("down");
    assert_eq!(app.search(|search, _| search.selected()), Some(second));

    app.step(|window, cx| window.click(("conversation", OPERATIONS.0), cx));
    app.press(cmd!("f"));
    app.step(|window, cx| window.input("forklift", cx));
    app.step(|window, cx| window.click("find-bar", cx));
    app.press("escape");
    assert!(app.find_bar(|_| ()).is_none());
}

#[gpui_kit::test]
async fn find_keeps_its_place_when_the_message_goes_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    for body in ["zebra satu", "zebra dua", "zebra tiga", "zebra empat"] {
        app.say(body);
    }
    app.press(cmd!("f"));
    app.step(|window, cx| window.input("zebra", cx));
    app.press("enter");
    let found = app.find_bar(|bar| bar.found().to_vec()).expect("the bar");
    app.workspace.update(app.cx, |workspace, cx| {
        workspace.delete_message(MessagePath {
            chat: LAUNCH,
            parent: None,
            id: found[1],
        });
        cx.notify();
    });
    app.settle();

    assert_eq!(app.find_bar(FindBar::current).flatten(), Some(found[2]));
    assert_eq!(app.label("find-count"), "2 dari 3");
    app.step(|window, cx| window.input(" empat", cx));
    assert_eq!(app.find_bar(FindBar::current).flatten(), Some(found[0]));
}

#[gpui_kit::test]
async fn new_results_do_not_move_a_reader_who_scrolled(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.press(cmd!("shift-f"));
    app.step(|window, cx| window.input("forklift", cx));
    let newest = app.search(|search, _| search.found()[0]);
    let add = |app: &mut TestApp| {
        let parent = app.launch(|chat| chat.messages[0].id);
        app.workspace.update(app.cx, |workspace, cx| {
            workspace.reply(LAUNCH, parent, "forklift baru");
            cx.notify();
        });
        app.settle();
    };

    // At the top the new one comes into view.
    let before = app.bounds(("found", newest.id.0)).top();
    add(&mut app);
    assert!(app.bounds(("found", newest.id.0)).top() > before);

    for _ in 0..30 {
        app.press("down");
    }
    app.settle();
    let selected = app.search(|search, _| search.selected()).expect("a choice");
    let before = app.bounds(("found", selected.id.0));
    add(&mut app);
    assert_eq!(app.search(|search, _| search.selected()), Some(selected));
    assert_eq!(app.bounds(("found", selected.id.0)), before);
}

#[gpui_kit::test]
async fn the_find_button_moves_a_floating_panel_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1100., cx).await;
    open_first_thread(&mut app);
    app.tab_to("find-in-chat");
    app.press("enter");
    app.settle();

    assert!(app.shell(Shell::shown_thread).is_none());
    app.step(|window, cx| window.click("find-close", cx));
    assert!(app.find_bar(|_| ()).is_none());
}

// The details of a task

impl TestApp<'_> {
    /// Opens a task of the project with the keyboard in its panel.
    fn open_details(&mut self, id: TaskId) {
        self.open_project(Layout::List);
        self.step(|window, cx| window.click(("task", id.0), cx));
        self.press("enter");
        assert_eq!(self.shell(Shell::shown_task), Some(id));
    }

    /// Only an active window tells its views that the keyboard moved.
    fn activate(&mut self) {
        self.step(|window, _| window.activate_window());
        self.settle();
    }

    fn deactivate(&mut self) {
        VisualTestContext::from_window(self.window, self.cx).deactivate_window();
        self.settle();
    }

    fn retitle(&mut self, title: &str) {
        self.step(|window, cx| window.click("task-title", cx));
        self.press(cmd!("a"));
        self.step(|window, cx| window.input(title, cx));
    }

    fn title(&mut self, id: TaskId) -> String {
        self.task(id, |task| task.title.to_string())
    }

    fn description(&mut self, id: TaskId) -> String {
        self.task(id, |task| task.description.to_string())
    }

    fn due_day(&mut self, id: TaskId) -> Option<u32> {
        self.task(id, |task| task.due.map(Due::day))
    }

    fn today(&mut self) -> u32 {
        self.workspace
            .read_with(self.cx, |data, _| data.now().day())
    }

    fn has_task(&mut self, id: TaskId) -> bool {
        self.workspace
            .read_with(self.cx, |data, _| data.task(id).is_some())
    }
}

#[gpui_kit::test]
async fn a_title_is_changed_where_it_stands(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    let before = app.title(IN_PROGRESS);

    app.retitle("Batal");
    app.press("escape");
    assert_eq!(app.title(IN_PROGRESS), before);
    assert!(app.shell(|shell, _| shell.is_panel_open()));

    app.retitle("   ");
    app.press("enter");
    assert_eq!(app.title(IN_PROGRESS), before);

    app.retitle("Cari rak  lebih cepat ");
    app.press("enter");
    assert_eq!(app.title(IN_PROGRESS), "Cari rak lebih cepat");

    // The keyboard is back in the panel, where letters are shortcuts.
    app.press("e");
    assert!(app.is_shown("message-editor"));
}

#[gpui_kit::test]
async fn a_typed_title_is_kept_when_another_task_opens(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);

    app.retitle("Judul baru");
    app.step(|window, cx| window.click(("task", 198_u64), cx));
    app.settle();

    assert_eq!(app.title(IN_PROGRESS), "Judul baru");
    assert_eq!(app.shell(Shell::shown_task), Some(TaskId(198)));
    assert_ne!(app.title(TaskId(198)), "Judul baru");
}

#[gpui_kit::test]
async fn a_title_changed_elsewhere_shows_in_the_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    app.workspace.clone().update(app.cx, |data, cx| {
        data.rename_task(IN_PROGRESS, "Dari orang lain");
        cx.notify();
    });
    app.settle();

    // Leaving the untouched field must not bring the old title back.
    app.step(|window, cx| window.click("task-title", cx));
    app.press("enter");
    assert_eq!(app.title(IN_PROGRESS), "Dari orang lain");
}

#[gpui_kit::test]
async fn a_description_is_written_changed_and_removed(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(NOT_STARTED);
    assert_eq!(app.description(NOT_STARTED), "");

    app.step(|window, cx| window.click("add-description", cx));
    app.step(|window, cx| window.input("Satu", cx));
    // Enter starts a new line here, whatever it does in the chat.
    app.press("enter");
    app.step(|window, cx| window.input("Dua", cx));
    app.press(cmd!("enter"));
    assert_eq!(app.description(NOT_STARTED), "Satu\nDua");
    assert!(!app.is_shown("message-editor"));

    app.press("e");
    app.step(|window, cx| window.input("tidak jadi", cx));
    app.press("escape");
    assert_eq!(app.description(NOT_STARTED), "Satu\nDua");
    assert!(app.shell(|shell, _| shell.is_panel_open()));

    app.press("e");
    app.press(cmd!("a"));
    app.press("backspace");
    // The page brings the field into view.
    app.settle();
    app.step(|window, cx| window.click("save-edit", cx));
    assert_eq!(app.description(NOT_STARTED), "");
    assert!(app.is_shown("add-description"));
}

#[gpui_kit::test]
async fn an_unsaved_description_waits_for_its_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(NOT_STARTED);
    app.press("e");
    app.step(|window, cx| window.input("setengah jadi", cx));
    app.settle();

    app.step(|window, cx| window.click(("task", 198_u64), cx));
    assert!(!app.is_shown("message-editor"));
    app.step(|window, cx| window.click(("task", NOT_STARTED.0), cx));
    // The page brings the field into view.
    app.settle();
    app.step(|window, cx| window.click("save-edit", cx));

    assert_eq!(app.description(NOT_STARTED), "setengah jadi");
}

#[gpui_kit::test]
async fn any_day_is_chosen_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    let today = app.today();
    assert_eq!(app.due_day(IN_PROGRESS), Some(today));

    app.press("d");
    // Up from the first choice goes round to the last, past the separator,
    // the rhythm, and the start date.
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("enter");
    assert!(app.is_shown("calendar"));
    assert_eq!(app.label("days"), "Jum, 8 Januari 2027");

    // A shortcut of the panel means nothing in the calendar.
    app.press("s");
    app.press("right");
    app.press("down");
    app.press("pagedown");
    assert_eq!(app.label("days"), "Sel, 16 Februari 2027");
    app.press("enter");
    app.settle();

    assert!(!app.is_shown("calendar"));
    assert_eq!(app.due_day(IN_PROGRESS), Some(today + 39));
    app.press("e");
    assert!(app.is_shown("message-editor"));
}

#[gpui_kit::test]
async fn escape_closes_only_the_calendar(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    let due = app.due_day(IN_PROGRESS);
    app.press("d");
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("enter");

    app.tab_to("next-month");
    app.press("enter");
    assert_eq!(app.label("days"), "Sen, 8 Februari 2027");
    app.press("escape");

    assert!(!app.is_shown("calendar"));
    assert!(app.shell(|shell, _| shell.is_panel_open()));
    assert_eq!(app.due_day(IN_PROGRESS), due);
}

#[gpui_kit::test]
async fn the_calendar_keeps_to_the_days_of_a_shorter_month(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    let today = app.today();
    app.workspace.clone().update(app.cx, |data, cx| {
        // Sunday, 31 January.
        data.set_task_due(IN_PROGRESS, Some(Due::on(today + 23)));
        cx.notify();
    });
    app.press("d");
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("enter");

    app.step(|window, cx| window.click("next-month", cx));
    assert_eq!(app.label("days"), "Min, 28 Februari 2027");
    for _ in 0..5 {
        app.step(|window, cx| window.click("previous-month", cx));
    }
    // Nothing comes before the first month.
    assert_eq!(app.label("days"), "Rab, 28 Oktober 2026");
    app.step(|window, cx| window.click(("day", 0_u32), cx));
    assert_eq!(app.due_day(IN_PROGRESS), Some(0));
}

#[gpui_kit::test]
async fn a_new_task_takes_a_description_and_any_day(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    let today = app.today();
    app.press("c");
    app.step(|window, cx| window.input("Pesan rak", cx));
    app.press("tab");
    app.step(|window, cx| window.input("Untuk dua gudang", cx));
    app.step(|window, cx| window.click("new-task-due", cx));
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("enter");
    app.press("down");
    app.press("down");
    app.press("enter");
    assert!(!app.is_shown("calendar"));
    assert!(app.is_shown("create-task"));
    app.step(|window, cx| window.click("create-task", cx));

    let id = app
        .tasks(|tasks, _| tasks.selected())
        .expect("the new task");
    assert_eq!(app.title(id), "Pesan rak");
    assert_eq!(app.description(id), "Untuk dua gudang");
    assert_eq!(app.due_day(id), Some(today + 14));
}

#[gpui_kit::test]
async fn a_deleted_task_comes_back_with_its_unsent_text(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    app.click_comment();
    app.step(|window, cx| window.input("hampir", cx));
    app.tab_to("delete-task");
    app.press("enter");
    app.settle();
    assert!(!app.has_task(IN_PROGRESS));
    assert!(!app.shell(|shell, _| shell.is_panel_open()));

    app.step(|window, cx| window.click("undo-delete-task", cx));
    app.settle();

    assert!(app.has_task(IN_PROGRESS));
    assert_eq!(app.shell(Shell::shown_task), Some(IN_PROGRESS));
    assert_eq!(app.tasks(|tasks, _| tasks.selected()), Some(IN_PROGRESS));
    app.click_comment();
    app.press("enter");
    let sent = app.task(IN_PROGRESS, |task| {
        task.comments.last().map(|item| item.body.clone())
    });
    assert_eq!(sent.as_deref(), Some("hampir"));
}

#[gpui_kit::test]
async fn deleting_from_the_list_goes_on_with_the_next_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_project(Layout::List);
    let shown = app.tasks(|tasks, _| tasks.shown());
    app.press("down");
    app.press("backspace");
    assert!(!app.has_task(shown[0]));
    assert_eq!(app.tasks(|tasks, _| tasks.selected()), Some(shown[1]));

    app.press("backspace");
    assert!(!app.has_task(shown[1]));
    assert_eq!(app.tasks(|tasks, _| tasks.selected()), Some(shown[2]));
    app.press("down");
    assert_eq!(app.tasks(|tasks, _| tasks.selected()), Some(shown[3]));
}

#[gpui_kit::test]
async fn backspace_in_a_field_of_the_panel_deletes_no_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(NOT_STARTED);
    app.click_comment();
    app.press("backspace");
    app.press("delete");
    app.retitle("ab");
    app.press("backspace");
    app.press("backspace");
    app.press("backspace");
    assert!(app.has_task(NOT_STARTED));
}

#[gpui_kit::test]
async fn the_calendar_returns_the_keyboard_to_its_button(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    let open_calendar = |app: &mut TestApp| {
        app.press("enter");
        app.press("up");
        app.press("up");
        app.press("up");
        app.press("enter");
        assert!(app.is_shown("calendar"));
    };
    app.tab_to("task-due");
    open_calendar(&mut app);
    app.press("escape");
    assert!(app.has_keyboard("task-due"));

    app.press("escape");
    app.press("c");
    app.tab_to("new-task-due");
    open_calendar(&mut app);
    app.press("escape");
    assert!(app.has_keyboard("new-task-due"));
    assert!(app.is_shown("create-task"));
}

#[gpui_kit::test]
async fn the_calendar_closes_when_the_keyboard_goes_elsewhere(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.activate();
    app.open_details(IN_PROGRESS);
    app.press("d");
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("enter");
    assert!(app.is_shown("calendar"));

    app.press(cmd!("k"));
    app.settle();

    assert!(app.is_switcher_open());
    assert!(!app.is_shown("calendar"));
    // The switcher has the keyboard, not the button of the calendar.
    let before = app.choices();
    app.step(|window, cx| window.input("gudang", cx));
    assert_ne!(app.choices(), before);
}

#[gpui_kit::test]
async fn letters_on_the_save_button_are_no_shortcuts(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(NOT_STARTED);
    app.press("e");
    app.step(|window, cx| window.input("Penting", cx));
    app.tab_to("save-edit");
    app.press("backspace");
    assert!(app.has_task(NOT_STARTED));
    app.press("enter");
    assert_eq!(app.description(NOT_STARTED), "Penting");
}

#[gpui_kit::test]
async fn the_description_scrolls_into_view_when_it_is_edited(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.workspace.clone().update(app.cx, |data, cx| {
        data.rename_task(NOT_STARTED, &"panjang sekali ".repeat(20));
        cx.notify();
    });
    app.open_details(NOT_STARTED);
    app.press("e");
    app.settle();
    for _ in 0..30 {
        app.press("enter");
    }
    app.settle();

    let save = app.bounds("save-edit");
    let comment = app.bounds(COMMENT);
    assert!(save.bottom() <= comment.top());
}

#[gpui_kit::test]
async fn undoing_a_delete_leaves_an_open_task_alone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    app.press("backspace");
    app.settle();
    app.step(|window, cx| window.click(("task", 198_u64), cx));

    app.step(|window, cx| window.click("undo-delete-task", cx));
    app.settle();

    assert!(app.has_task(IN_PROGRESS));
    assert_eq!(app.shell(Shell::shown_task), Some(TaskId(198)));
    assert_eq!(app.tasks(|tasks, _| tasks.selected()), Some(TaskId(198)));
}

#[gpui_kit::test]
async fn undoing_a_delete_on_another_page_opens_nothing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_details(IN_PROGRESS);
    app.press("backspace");
    app.settle();
    app.press(cmd!(","));

    app.step(|window, cx| window.click("undo-delete-task", cx));
    app.settle();

    assert!(app.has_task(IN_PROGRESS));
    assert!(!app.shell(|shell, _| shell.is_panel_open()));
}

#[gpui_kit::test]
async fn leaving_the_title_saves_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.activate();
    app.open_details(IN_PROGRESS);
    let before = app.title(IN_PROGRESS);

    app.retitle("Judul baru");
    assert_eq!(app.title(IN_PROGRESS), before);
    app.click_comment();
    app.settle();

    assert_eq!(app.title(IN_PROGRESS), "Judul baru");
}

#[gpui_kit::test]
async fn another_application_interrupts_neither_title_nor_calendar(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.activate();
    app.open_details(IN_PROGRESS);
    app.retitle("Cari rak");
    app.deactivate();
    assert_eq!(app.title(IN_PROGRESS), "Cari rak");
    app.activate();
    app.step(|window, cx| window.input(" cepat", cx));
    app.press("enter");
    assert_eq!(app.title(IN_PROGRESS), "Cari rak cepat");

    app.press("d");
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("enter");
    app.press("pagedown");
    app.deactivate();
    app.activate();
    assert!(app.is_shown("calendar"));
    assert_eq!(app.label("days"), "Sen, 8 Februari 2027");
}

#[gpui_kit::test]
async fn a_title_goes_on_after_the_switcher_closes(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.activate();
    app.open_details(IN_PROGRESS);
    app.retitle("Cari rak ");
    app.press(cmd!("k"));
    app.settle();
    app.press("escape");
    app.settle();
    app.step(|window, cx| window.input("!", cx));
    app.press("enter");
    assert_eq!(app.title(IN_PROGRESS), "Cari rak!");
}

#[gpui_kit::test]
async fn deleting_a_task_keeps_the_place_in_the_inbox(cx: &mut TestAppContext) {
    let mut app = TestApp::open(1440., cx).await;
    app.open_inbox();
    let rows = app.inbox(|inbox, _| inbox.shown());
    let item = app.find_item(|item| matches!(item.source, InboxSource::Task(_)));
    let ix = rows.iter().position(|id| *id == item.id).expect("a row");
    for _ in 0..=ix {
        app.press("down");
    }
    assert_eq!(app.inbox(|inbox, _| inbox.selected()), Some(item.id));
    app.press("enter");
    app.tab_to("delete-task");
    app.press("enter");
    app.settle();
    assert_eq!(app.inbox(|inbox, _| inbox.selected()), Some(rows[ix + 1]));

    app.step(|window, cx| window.click("undo-delete-task", cx));
    app.settle();
    assert_eq!(app.inbox(|inbox, _| inbox.selected()), Some(item.id));
    assert_eq!(app.inbox(|inbox, _| inbox.shown()), rows);
}
