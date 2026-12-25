//! The timeline of tasks, in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Pixels, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{Moment, ProjectId, TaskId, Workspace, mock};
use inupm_tasks::{Layout, Scope, TasksView, Zoom};

const PROJECT: Scope = Scope::Project(ProjectId(1));
/// Friday, 8 January 2027.
const TODAY: u32 = 99;
/// Due today, without a start.
const DUE_TODAY: TaskId = TaskId(214);
/// From the 12th to the 14th.
const LONG: TaskId = TaskId(218);
const UNDATED: TaskId = TaskId(211);

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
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
        let mut app = Self {
            window,
            shell,
            workspace,
            cx,
        };
        let shell = app.shell.clone();
        app.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_tasks(PROJECT, window, cx));
        });
        app.click("layout-timeline");
        app.settle();
        assert_eq!(app.tasks(TasksView::layout), Layout::Timeline);
        app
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

    fn tasks<R>(&mut self, read: impl FnOnce(&TasksView) -> R) -> R {
        self.shell.read_with(self.cx, |shell, cx| {
            read(shell.tasks().expect("the page").read(cx))
        })
    }

    /// Start and due day.
    fn days(&mut self, id: TaskId) -> (Option<u32>, Option<u32>) {
        self.data(|data| {
            let dates = data.task(id).expect("it exists").dates();
            (
                dates.start.map(Moment::day),
                dates.due.map(inupm_domain::Due::day),
            )
        })
    }

    fn select(&mut self, id: TaskId) {
        let shell = self.shell.clone();
        self.step(|_, cx| {
            let tasks = shell.read(cx).tasks().expect("the page").clone();
            tasks.update(cx, |tasks, cx| tasks.select(id, cx));
        });
        self.settle();
    }

    fn bounds(&mut self, id: impl Into<ElementId>) -> Bounds<Pixels> {
        let id = id.into();
        self.step(|window, _| window.find(id).bounds())
    }

    /// Drags something that is drawn by so many days.
    fn drag(&mut self, id: impl Into<ElementId>, days: f32) {
        let from = self.bounds(id).center();
        self.drag_by(from, days);
    }

    fn drag_by(&mut self, from: Point<Pixels>, days: f32) {
        let day = px(16. * 1.125);
        let to = from + point(day * days, px(0.));
        self.step(|window, cx| window.drag(from, to, cx));
        self.settle();
    }
}

fn bar(id: TaskId) -> (&'static str, u64) {
    ("timeline-bar", id.0)
}

#[gpui_kit::test]
async fn dragging_a_bar_moves_both_dates(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    assert_eq!(app.days(LONG), (Some(TODAY + 3), Some(TODAY + 6)));
    app.drag(bar(LONG), 4.);
    assert_eq!(app.days(LONG), (Some(TODAY + 7), Some(TODAY + 10)));
    assert_eq!(app.tasks(TasksView::selected), Some(LONG));

    app.drag(bar(DUE_TODAY), -3.);
    assert_eq!(app.days(DUE_TODAY), (None, Some(TODAY - 3)));

    // Straight up or down changes nothing.
    let changes =
        |app: &mut TestApp| app.data(|data| data.task(LONG).expect("it exists").history.len());
    let before = changes(&mut app);
    let from = app.bounds(bar(LONG)).center();
    app.step(|window, cx| window.drag(from, from + point(px(0.), px(60.)), cx));
    assert_eq!(changes(&mut app), before);
}

#[gpui_kit::test]
async fn dragging_an_end_changes_one_date(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.step(|window, cx| window.hover(bar(LONG), cx));
    app.drag(("timeline-start", LONG.0), -2.);
    assert_eq!(app.days(LONG), (Some(TODAY + 1), Some(TODAY + 6)));
    app.step(|window, cx| window.hover(bar(LONG), cx));
    app.drag(("timeline-due", LONG.0), 3.);
    assert_eq!(app.days(LONG), (Some(TODAY + 1), Some(TODAY + 9)));

    // A single day becomes several once an end is pulled.
    app.step(|window, cx| window.hover(bar(DUE_TODAY), cx));
    app.drag(("timeline-due", DUE_TODAY.0), 2.);
    assert_eq!(app.days(DUE_TODAY), (Some(TODAY), Some(TODAY + 2)));
}

#[gpui_kit::test]
async fn escape_ends_a_drag_without_a_change(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let before = app.days(LONG);
    let from = app.bounds(bar(LONG)).center();
    app.select(LONG);
    app.step(|window, cx| {
        let shift = |x| from + point(px(x), px(0.));
        window.dispatch_event(
            gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                button: gpui_kit::MouseButton::Left,
                position: from,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        for x in [10., 60.] {
            window.dispatch_event(
                gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
                    position: shift(x),
                    pressed_button: Some(gpui_kit::MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            window.render_frame(cx);
        }
        assert!(cx.has_active_drag());
        window.press("escape", cx);
        assert!(!cx.has_active_drag());
    });
    assert_eq!(app.days(LONG), before);
}

#[gpui_kit::test]
async fn a_task_gets_its_date_on_the_timeline_and_loses_it_in_the_row(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    assert!(!app.is_shown(bar(UNDATED)));
    let from = app.bounds(("calendar-task", UNDATED.0)).center();
    let to = app.bounds(bar(DUE_TODAY)).center();
    app.step(|window, cx| window.drag(from, to, cx));
    app.settle();
    assert_eq!(app.days(UNDATED), (None, Some(TODAY)));
    assert!(app.is_shown(("timeline-task", UNDATED.0)));

    app.step(|window, cx| window.drag_to(bar(LONG), "calendar-undated", cx));
    app.settle();
    assert_eq!(app.days(LONG).1, None);
    assert!(app.is_shown(("calendar-task", LONG.0)));
    assert!(!app.is_shown(("timeline-task", LONG.0)));
}

#[gpui_kit::test]
async fn the_timeline_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(LONG);
    app.press("shift-right");
    app.press("shift-down");
    assert_eq!(app.days(LONG), (Some(TODAY + 11), Some(TODAY + 14)));
    app.press("shift-up");
    app.press("shift-left");
    app.press("alt-right");
    app.press("alt-shift-left");
    assert_eq!(app.days(LONG), (Some(TODAY + 2), Some(TODAY + 7)));
    app.press("alt-left");
    app.press("alt-shift-right");
    assert_eq!(app.days(LONG), (Some(TODAY + 3), Some(TODAY + 6)));

    // The selection goes down the rows and on to the tasks without a date.
    let shown = app.tasks(TasksView::shown);
    app.select(shown[0]);
    for id in &shown[1..] {
        app.press("down");
        app.settle();
        assert_eq!(app.tasks(TasksView::selected), Some(*id));
        assert!(
            app.is_shown(("timeline-task", id.0)) || app.is_shown(("calendar-task", id.0)),
            "{id:?} is out of sight"
        );
    }
    assert_eq!(
        app.data(|data| data.task(shown[shown.len() - 1]).and_then(|it| it.due)),
        None
    );
    // One without a date stays without.
    app.press("shift-right");
    app.press("alt-right");
    assert_eq!(app.days(*shown.last().expect("tasks")).1, None);
}

#[gpui_kit::test]
async fn the_look_changes_and_the_days_move(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let before = app.bounds(bar(DUE_TODAY));
    app.press("+");
    assert_eq!(app.tasks(TasksView::zoom), Zoom::Day);
    app.press("+");
    assert_eq!(app.tasks(TasksView::zoom), Zoom::Day);
    // Today stays about where it was.
    let after = app.bounds(bar(DUE_TODAY));
    assert!((after.center().x - before.center().x).abs() < px(40.));
    app.click("timeline-by-month");
    assert_eq!(app.tasks(TasksView::zoom), Zoom::Month);
    app.press("+");
    assert_eq!(app.tasks(TasksView::zoom), Zoom::Week);

    let at = app.bounds(bar(DUE_TODAY)).left();
    app.press("left");
    let moved = app.bounds(bar(DUE_TODAY)).left();
    assert!(moved > at);
    app.press("right");
    assert_eq!(app.bounds(bar(DUE_TODAY)).left(), at);
    app.step(|window, cx| {
        let delta = ScrollDelta::Pixels(point(px(-50.), px(4.)));
        window.scroll("timeline", delta, cx);
    });
    assert_eq!(app.bounds(bar(DUE_TODAY)).left(), at - px(50.));

    // Far away, a row says where its task is, and leads there.
    for _ in 0..3 {
        app.press("pagedown");
    }
    assert!(!app.is_shown(bar(DUE_TODAY)));
    app.click(("timeline-way", DUE_TODAY.0));
    app.settle();
    assert_eq!(app.tasks(TasksView::selected), Some(DUE_TODAY));
    assert!(app.is_shown(bar(DUE_TODAY)));
    app.press("pageup");
    app.click("timeline-today");
    assert!(app.is_shown(bar(DUE_TODAY)));
}

#[gpui_kit::test]
async fn a_view_keeps_the_timeline(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    let (scope, workspace) = (PROJECT, app.workspace.clone());
    let id = app.step(|_, cx| {
        let setup = inupm_domain::ViewSetup {
            layout: Layout::Timeline,
            ..inupm_domain::ViewSetup::first(scope)
        };
        workspace.update(cx, |data, cx| {
            cx.notify();
            data.save_view(scope, "Jadwal rilis", &setup).expect("free")
        })
    });
    app.click("layout-list");
    app.step(|_, cx| {
        let tasks = shell.read(cx).tasks().expect("the page").clone();
        tasks.update(cx, |tasks, cx| tasks.show_view(Some(id), cx));
    });
    assert_eq!(app.tasks(TasksView::layout), Layout::Timeline);
}

#[gpui_kit::test]
async fn an_empty_project_has_an_empty_timeline(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |data, cx| {
            let tasks = data.tasks().filter(|task| task.project == ProjectId(1));
            let ids: Vec<_> = tasks.map(|task| (task.id, task.due.is_some())).collect();
            for (id, _) in ids.iter().filter(|(_, is_dated)| *is_dated) {
                data.delete_task(*id);
            }
            cx.notify();
        });
    });
    app.settle();
    assert!(app.is_shown("timeline"));
    let from = app.bounds(("calendar-task", UNDATED.0)).center();
    let to = app.bounds("timeline").center();
    app.step(|window, cx| window.drag(from, to, cx));
    app.settle();
    assert!(app.days(UNDATED).1.is_some());
}

#[gpui_kit::test]
async fn a_timeline_at_rest_asks_for_no_frames(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press("down");
    for _ in 0..4 {
        app.settle();
    }

    let asked = app.step(Window::simulate_next_frame);
    assert_eq!(asked, 0);
}
