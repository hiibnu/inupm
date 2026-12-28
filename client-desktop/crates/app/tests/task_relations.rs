//! Moving and copying tasks, and tying them to people and other tasks, in the
//! real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Focusable, Pixels, Point,
    ScrollDelta, TestAppContext, Window, WindowBounds, WindowOptions, point, px, size,
    test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{MemberId, ProjectId, Relation, Task, TaskId, TaskStatus, Workspace, mock};
use inupm_tasks::{Layout, Scope};
use inupm_ui::cmd;

/// Has three subtasks and two helpers.
const WHOLE: TaskId = TaskId(214);
/// Part of [`WHOLE`].
const PART: TaskId = TaskId(199);
/// Stands alone, without helpers or links.
const PLAIN: TaskId = TaskId(218);
/// Stands alone and could take parts.
const OTHER: TaskId = TaskId(205);
/// Waits for two open tasks.
const WAITING: TaskId = TaskId(198);
/// The current member helps with it.
const HELPED: TaskId = TaskId(1041);
const SITE: ProjectId = ProjectId(2);

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        Self::sized(1440., cx).await
    }

    async fn sized(width: f32, cx: &'a mut TestAppContext) -> Self {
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

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn task<R>(&mut self, id: TaskId, read: impl FnOnce(&Task) -> R) -> R {
        self.data(|data| read(data.task(id).expect("it exists")))
    }

    fn parts(&mut self, id: TaskId) -> Vec<TaskId> {
        self.data(|data| data.subtasks(id).map(|part| part.id).collect())
    }

    fn shown_task(&mut self) -> Option<TaskId> {
        self.shell.read_with(self.cx, Shell::shown_task)
    }

    fn selected(&mut self) -> Option<TaskId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.tasks().and_then(|tasks| tasks.read(cx).selected())
        })
    }

    fn shown_rows(&mut self) -> Vec<TaskId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.tasks().expect("a page of tasks").read(cx).shown()
        })
    }

    fn bounds(&mut self, id: impl Into<ElementId>) -> Bounds<Pixels> {
        let id = id.into();
        self.step(|window, _| window.find(id).bounds())
    }

    /// Opens the warehouse project.
    fn open_project(&mut self) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_tasks(Scope::Project(ProjectId(1)), window, cx);
            });
        });
        self.settle();
    }

    fn open_details(&mut self, id: TaskId) {
        self.open_project();
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_task(id, true, window, cx));
        });
        self.settle();
    }

    /// Scrolls the panel until an element is well inside it.
    fn scroll_to(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        let by = |y: f32| ScrollDelta::Pixels(point(px(0.), px(y)));
        self.step(|window, cx| window.scroll("task-details", by(9000.), cx));
        for _ in 0..40 {
            self.settle();
            let is_inside = self.step(|window, _| {
                let view = window.find("task-details").bounds();
                window.try_find(id.clone()).is_some_and(|element| {
                    let bounds = element.bounds();
                    bounds.top() >= view.top() && bounds.bottom() <= view.bottom()
                })
            });
            if is_inside {
                return;
            }
            self.step(|window, cx| window.scroll("task-details", by(-150.), cx));
        }
        panic!("{id:?} never comes into view");
    }

    fn key(&mut self, id: TaskId) -> String {
        self.task(id, |task| task.key.to_string())
    }

    fn helpers(&mut self, id: TaskId) -> Vec<MemberId> {
        self.task(id, |task| task.helpers().collect())
    }

    fn relation(&mut self, id: TaskId, other: TaskId) -> Option<Relation> {
        self.data(|data| data.relation(id, other))
    }

    fn whole_of(&mut self, id: TaskId) -> Option<TaskId> {
        self.data(|data| data.parent_of(id).map(|whole| whole.id))
    }

    /// Puts the keyboard on a row of the warehouse project.
    fn select(&mut self, id: TaskId) {
        self.open_project();
        self.select_here(id);
    }

    fn select_here(&mut self, id: TaskId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            let tasks = shell.read(cx).tasks().expect("a page of tasks").clone();
            tasks.update(cx, |tasks, cx| tasks.select(id, cx));
            tasks.focus_handle(cx).focus(window, cx);
        });
        self.settle();
    }

    /// Presses a key, and waits for whatever opens or moves.
    fn strike(&mut self, key: &str) {
        self.press(key);
        self.settle();
    }

    fn tap(&mut self, id: impl Into<ElementId>) {
        self.click(id);
        self.settle();
    }

    /// Chooses a project from the menu that is open.
    fn choose_project(&mut self, place: usize) {
        // The pointer would choose an item of its own.
        self.step(|window, cx| window.hover("settings", cx));
        for _ in 0..place {
            self.press("down");
        }
        self.strike("enter");
    }
}

/// The company website, counted from the top of the menu.
const SITE_ITEM: usize = 2;

#[gpui_kit::test]
async fn a_task_moves_by_key_and_returns_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(WHOLE);
    let place = app.shown_rows();
    let parts = app.parts(WHOLE);
    app.strike("m");
    app.choose_project(SITE_ITEM);
    assert_eq!(app.key(WHOLE), "SP-48");
    assert_eq!(app.parts(WHOLE), parts);
    // The keyboard goes on with what is left on the page.
    let selected = app.selected().expect("another task");
    assert!(app.shown_rows().contains(&selected));
    app.tap("undo-place");
    assert_eq!(app.key(WHOLE), "PG-214");
    assert_eq!(app.shown_rows(), place);
    assert_eq!(app.selected(), Some(WHOLE));
}

#[gpui_kit::test]
async fn the_panel_moves_a_subtask_away_from_its_parent(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PART);
    app.tap("task-project");
    app.choose_project(SITE_ITEM);
    assert_eq!(app.key(PART), "SP-48");
    assert_eq!(app.whole_of(PART), None);
    assert_eq!(app.shown_task(), Some(PART));
    assert!(!app.is_shown("go-to-parent"));
    app.tap("undo-place");
    assert_eq!(app.whole_of(PART), Some(WHOLE));
    assert!(app.is_shown("go-to-parent"));
}

#[gpui_kit::test]
async fn an_old_key_finds_the_task_in_both_searches(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_tasks(Scope::Project(SITE), window, cx);
        });
    });
    app.settle();
    app.press(cmd!("f"));
    app.input("PG-210");
    app.settle();
    assert_eq!(app.shown_rows(), [TaskId(1046)]);
    app.strike(cmd!("k"));
    app.input("pg210");
    app.settle();
    app.strike("enter");
    assert_eq!(app.shown_task(), Some(TaskId(1046)));
}

#[gpui_kit::test]
async fn a_copy_is_selected_and_goes_away_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(PLAIN);
    let before = app.shown_rows();
    app.strike(cmd!("d"));
    let copy = app.selected().expect("the copy");
    assert_ne!(copy, PLAIN);
    let rows = app.shown_rows();
    let place = rows
        .iter()
        .position(|id| *id == PLAIN)
        .expect("on the page");
    assert_eq!(rows[place + 1], copy);
    let title = app.task(copy, |task| task.title.to_string());
    assert!(title.ends_with(" (salinan)"), "{title}");
    app.tap("undo-duplicate");
    assert_eq!(app.shown_rows(), before);
    assert_eq!(app.selected(), Some(PLAIN));
}

#[gpui_kit::test]
async fn a_copy_takes_its_subtasks_along_when_asked(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(WHOLE);
    let count = app.data(|data| data.tasks().count());
    app.strike(cmd!("shift-d"));
    let copy = app.shown_task().expect("the panel follows");
    assert_ne!(copy, WHOLE);
    assert_eq!(app.parts(copy).len(), 3);
    app.tap("undo-duplicate");
    assert_eq!(app.shown_task(), Some(WHOLE));
    assert_eq!(app.data(|data| data.tasks().count()), count);
    // The keyboard is still in the panel.
    app.strike(cmd!("d"));
    let copy = app.shown_task().expect("the panel follows");
    assert_ne!(copy, WHOLE);
    assert_eq!(app.parts(copy), []);
    app.strike("s");
    app.strike("escape");
    assert_eq!(app.shown_task(), Some(copy));
}

#[gpui_kit::test]
async fn tasks_are_linked_opened_and_unlinked(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    app.scroll_to("relate-task");
    app.tap("relate-task");
    app.input("PG-205");
    app.settle();
    app.strike("enter");
    assert_eq!(app.relation(PLAIN, OTHER), Some(Relation::Related));
    app.scroll_to(("relation", OTHER.0));
    app.tap(("relation", OTHER.0));
    assert_eq!(app.shown_task(), Some(OTHER));
    app.scroll_to(("remove-relation", PLAIN.0));
    app.tap(("remove-relation", PLAIN.0));
    assert_eq!(app.relation(PLAIN, OTHER), None);
    assert!(!app.is_shown(("relation", PLAIN.0)));
    app.tap("undo-relation");
    assert_eq!(app.relation(PLAIN, OTHER), Some(Relation::Related));
}

#[gpui_kit::test]
async fn a_blocker_is_chosen_with_the_keyboard_alone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(PLAIN);
    app.strike("r");
    // Back from the field: "Blocks", then "Blocked by".
    app.strike("shift-tab");
    app.strike("shift-tab");
    app.strike("space");
    app.input("PG-205");
    app.settle();
    app.strike("enter");
    assert_eq!(app.relation(PLAIN, OTHER), Some(Relation::BlockedBy));
    assert!(app.is_shown(("task-waits", PLAIN.0)));
    // The keyboard is back on the row.
    app.strike("space");
    assert_eq!(app.shown_task(), Some(PLAIN));
}

#[gpui_kit::test]
async fn a_circle_is_refused_with_a_reason(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |data, cx| {
            data.set_relation(PLAIN, WAITING, Some(Relation::BlockedBy))
                .expect("no circle yet");
            cx.notify();
        });
    });
    app.open_details(PLAIN);
    app.strike("r");
    app.tap("relate-as-blocking");
    app.input("PG-214");
    app.settle();
    app.strike("enter");
    assert!(app.is_shown("relation-problem"));
    assert_eq!(app.relation(PLAIN, WHOLE), None);
    // Another choice clears it.
    app.tap("relate-as-related");
    assert!(!app.is_shown("relation-problem"));
    app.strike("enter");
    assert_eq!(app.relation(PLAIN, WHOLE), Some(Relation::Related));
}

#[gpui_kit::test]
async fn the_mark_of_a_waiting_task_follows_its_blockers(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project();
    app.select_here(WAITING);
    let mark = ("task-waits", WAITING.0);
    assert!(app.is_shown(mark));
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |data, cx| {
            for blocker in [WHOLE, TaskId(201)] {
                data.set_task_status(blocker, TaskStatus::Done);
            }
            cx.notify();
        });
    });
    assert!(!app.is_shown(mark));
    let shell = app.shell.clone();
    app.step(|_, cx| {
        let tasks = shell.read(cx).tasks().expect("a page of tasks").clone();
        tasks.update(cx, |tasks, cx| tasks.set_layout(Layout::Board, cx));
    });
    app.settle();
    assert!(!app.is_shown(mark));
}

#[gpui_kit::test]
async fn helpers_are_chosen_and_taken_away_again(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(PLAIN);
    app.strike("h");
    app.input("Rani");
    app.settle();
    app.press("enter");
    app.input("Bima");
    app.settle();
    app.press("enter");
    app.strike("enter");
    // The current member can help too.
    assert_eq!(app.helpers(PLAIN), [MemberId(2), MemberId(1)]);
    assert!(!app.is_shown("confirm-form"));

    app.open_details(PLAIN);
    app.tap("task-helpers");
    app.press("backspace");
    app.press("backspace");
    app.tap("confirm-form");
    assert_eq!(app.helpers(PLAIN), []);
}

#[gpui_kit::test]
async fn closing_the_people_changes_nothing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(WHOLE);
    let before = app.helpers(WHOLE);
    app.strike("h");
    app.press("backspace");
    app.strike("escape");
    assert_eq!(app.helpers(WHOLE), before);
    assert!(!app.is_shown("confirm-form"));
    // The keyboard is back in the panel.
    app.strike("h");
    assert!(app.is_shown("confirm-form"));
}

#[gpui_kit::test]
async fn my_tasks_include_what_i_help_with(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_tasks(Scope::Mine, window, cx));
    });
    app.settle();
    assert!(app.shown_rows().contains(&HELPED));
    app.select_here(HELPED);
    let label = app.step(|window, _| {
        let row = window.find(("task", HELPED.0));
        row.label().map(ToString::to_string)
    });
    assert!(label.expect("a label").contains("Lestari"));
}

#[gpui_kit::test]
async fn a_task_becomes_a_subtask_and_stands_alone_again(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(PLAIN);
    app.strike("i");
    app.input("PG-205");
    app.settle();
    app.strike("enter");
    assert_eq!(app.whole_of(PLAIN), Some(OTHER));
    app.strike("i");
    assert_eq!(app.whole_of(PLAIN), None);
    app.tap("undo-place");
    assert_eq!(app.whole_of(PLAIN), Some(OTHER));

    app.open_details(PLAIN);
    app.tap("leave-parent");
    assert_eq!(app.whole_of(PLAIN), None);
}

#[gpui_kit::test]
async fn a_task_with_subtasks_says_why_it_cannot_join(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(WHOLE);
    app.scroll_to("delete-task");
    assert!(!app.is_shown("join-task"));
    app.strike("i");
    // No dialog took the keyboard.
    app.strike("s");
    app.strike("escape");
    assert_eq!(app.shown_task(), Some(WHOLE));
    assert_eq!(app.whole_of(WHOLE), None);
    app.open_details(PLAIN);
    app.scroll_to("join-task");
    app.tap("join-task");
    app.input("PG-205");
    app.settle();
    assert!(app.is_shown(("attach-to", OTHER.0)));
    app.strike("escape");
    assert!(!app.is_shown(("attach-to", OTHER.0)));
    assert_eq!(app.shown_task(), Some(PLAIN));
}

#[gpui_kit::test]
async fn deleting_a_linked_task_hides_the_link_until_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(WAITING);
    app.scroll_to(("relation", WHOLE.0));
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.delete_task(WHOLE, window, cx));
    });
    app.settle();
    assert!(!app.is_shown(("relation", WHOLE.0)));
    app.tap("undo-delete-task");
    assert!(app.is_shown(("relation", WHOLE.0)));
}

#[gpui_kit::test]
async fn the_panel_fits_on_a_small_window(cx: &mut TestAppContext) {
    let mut app = TestApp::sized(960., cx).await;
    app.open_details(TaskId(2012));
    let panel = app.bounds("task-details");
    for id in ["task-helpers", "task-project", "share-task", "delete-task"] {
        app.scroll_to(id);
        let bounds = app.bounds(id);
        assert!(bounds.right() <= panel.right() - px(8.), "{id}");
    }
}
