//! The calendar of tasks, in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Pixels, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{Due, Month, ProjectId, TaskId, Workspace, mock};
use inupm_tasks::{Layout, Scope, TasksView};

const PROJECT: Scope = Scope::Project(ProjectId(1));
/// Friday, 8 January 2027.
const TODAY: u32 = 99;
/// One of three tasks due today.
const DUE_TODAY: TaskId = TaskId(214);
const DUE_LAST: TaskId = TaskId(219);
const LATE: TaskId = TaskId(209);
const UNDATED: TaskId = TaskId(211);

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        Self::open_at(1440., 900., cx).await
    }

    async fn open_at(width: f32, height: f32, cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(width), px(height)));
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

    fn open_calendar(&mut self, scope: Scope) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_tasks(scope, window, cx));
        });
        self.click("layout-calendar");
        self.settle();
        assert_eq!(self.tasks(TasksView::layout), Layout::Calendar);
    }

    fn tasks<R>(&mut self, read: impl FnOnce(&TasksView) -> R) -> R {
        self.shell.read_with(self.cx, |shell, cx| {
            read(shell.tasks().expect("the page").read(cx))
        })
    }

    fn due(&mut self, id: TaskId) -> Option<u32> {
        self.data(|data| Some(data.task(id)?.due?.day()))
    }

    fn select(&mut self, id: TaskId) {
        let shell = self.shell.clone();
        self.step(|_, cx| {
            let tasks = shell.read(cx).tasks().expect("the page").clone();
            tasks.update(cx, |tasks, cx| tasks.select(id, cx));
        });
    }

    fn set_due(&mut self, id: TaskId, day: Option<u32>) {
        let workspace = self.workspace.clone();
        self.step(|_, cx| {
            workspace.update(cx, |data, cx| {
                data.set_task_due(id, day.map(Due::on));
                cx.notify();
            });
        });
    }

    fn open_panel(&mut self, id: TaskId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_task(id, false, window, cx));
        });
        self.settle();
    }

    fn bounds(&mut self, id: impl Into<ElementId>) -> Bounds<Pixels> {
        let id = id.into();
        self.step(|window, _| window.find(id).bounds())
    }

    fn drag(&mut self, id: TaskId, to: impl Into<ElementId>) {
        let to = to.into();
        self.step(|window, cx| window.drag_to(("calendar-task", id.0), to, cx));
        self.settle();
    }
}

impl TestApp<'_> {
    fn fill(&mut self, due: Option<u32>) -> Vec<TaskId> {
        let workspace = self.workspace.clone();
        self.step(|_, cx| {
            workspace.update(cx, |data, cx| {
                mock::add_tasks(data, ProjectId(1), 30);
                for id in (1..=30).map(|ix| TaskId(10_000 + ix)) {
                    data.set_task_due(id, due.map(Due::on));
                }
                cx.notify();
            });
        });
        self.settle();
        let shown = self.tasks(TasksView::shown);
        shown
            .into_iter()
            .filter(|id| self.due(*id) == due)
            .collect()
    }

    fn assert_in_sight(&mut self, area: &'static str) {
        let id = self.tasks(TasksView::selected).expect("a selection");
        let (area, task) = (self.bounds(area), self.bounds(("calendar-task", id.0)));
        let is_inside = task.top() >= area.top() && task.bottom() <= area.bottom();
        assert!(is_inside, "{id:?} at {task:?} is outside {area:?}");
    }
}

fn day(day: u32) -> (&'static str, u64) {
    ("calendar-day", u64::from(day))
}

fn month(year: u32, number: u32) -> Month {
    Month { year, number }
}

#[gpui_kit::test]
async fn dropping_a_task_on_a_day_moves_its_due_date(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    let changes =
        |app: &mut TestApp, id| app.data(|data| data.task(id).expect("there").history.len());
    let before = changes(&mut app, LATE);

    app.drag(LATE, day(TODAY + 3));
    assert_eq!(app.due(LATE), Some(TODAY + 3));
    assert_eq!(app.tasks(TasksView::selected), Some(LATE));
    assert_eq!(changes(&mut app, LATE), before + 1);

    // The same day again is no change.
    app.drag(LATE, day(TODAY + 3));
    assert_eq!(changes(&mut app, LATE), before + 1);

    app.drag(LATE, "calendar-undated");
    assert_eq!(app.due(LATE), None);
    app.drag(UNDATED, day(TODAY));
    assert_eq!(app.due(UNDATED), Some(TODAY));
}

#[gpui_kit::test]
async fn the_calendar_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    app.select(LATE);

    app.press("shift-right");
    assert_eq!(app.due(LATE), Some(98));
    app.press("shift-down");
    assert_eq!(app.due(LATE), Some(105));
    app.press("shift-left");
    app.press("shift-up");
    assert_eq!(app.due(LATE), Some(97));

    // Days without tasks are skipped.
    app.press("left");
    let before = app.tasks(TasksView::selected).expect("a selection");
    assert_eq!(app.due(before), Some(95));
    app.press("right");
    assert_eq!(app.tasks(TasksView::selected), Some(LATE));

    // The month follows a task that leaves it.
    app.select(DUE_LAST);
    for _ in 0..4 {
        app.press("shift-down");
    }
    assert_eq!(app.due(DUE_LAST), Some(138));
    assert_eq!(app.tasks(TasksView::month), month(2027, 2));
    assert!(app.is_shown(("calendar-task", DUE_LAST.0)));

    // And the selection goes on into other months.
    app.press("up");
    assert_eq!(app.tasks(TasksView::month), month(2027, 1));

    app.select(UNDATED);
    app.press("shift-right");
    assert_eq!(app.due(UNDATED), None);
}

#[gpui_kit::test]
async fn months_turn_and_today_leads_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    app.press("pageup");
    assert_eq!(app.tasks(TasksView::month), month(2026, 12));
    app.press("pagedown");
    app.press("pagedown");
    assert_eq!(app.tasks(TasksView::month), month(2027, 2));
    // Nothing is due there, so there is a way to what is.
    assert_eq!(app.tasks(|tasks| tasks.shown().len()), 2);
    app.click("calendar-nearest");
    assert_eq!(app.tasks(TasksView::month), month(2027, 1));
    assert!(!app.is_shown("calendar-nearest"));

    for _ in 0..12 {
        app.click("calendar-previous");
    }
    assert_eq!(app.tasks(TasksView::month), month(2026, 10));
    app.click("calendar-today");
    assert_eq!(app.tasks(TasksView::month), month(2027, 1));
}

#[gpui_kit::test]
async fn a_full_day_opens_and_always_shows_the_selected_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    let today = app.data(|data| {
        let tasks = data.tasks().filter(|task| {
            task.project == ProjectId(1) && task.due.is_some_and(|due| due.day() == TODAY)
        });
        tasks.map(|task| task.id).collect::<Vec<_>>()
    });
    assert_eq!((today.len(), today[0]), (3, DUE_TODAY));
    let drawn = |app: &mut TestApp| {
        let drawn = today
            .iter()
            .filter(|id| app.is_shown(("calendar-task", id.0)));
        drawn.count()
    };
    assert_eq!(drawn(&mut app), 1);
    app.select(today[2]);
    assert!(app.is_shown(("calendar-task", today[2].0)));

    app.click(("calendar-more", u64::from(TODAY)));
    assert_eq!(drawn(&mut app), 3);
    // The keyboard still belongs to the tasks.
    app.press("up");
    assert_eq!(app.tasks(TasksView::selected), Some(today[1]));
    app.click(("calendar-more", u64::from(TODAY)));
    assert_eq!(drawn(&mut app), 1);
}

#[gpui_kit::test]
async fn a_day_offers_a_task_with_its_date(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    app.step(|window, cx| window.hover(day(TODAY + 5), cx));
    app.click(("new-task-on", TODAY + 5));
    app.settle();
    app.input("Cek stok akhir");
    app.press("enter");
    app.settle();
    let due = app.data(|data| {
        let task = data.tasks().find(|task| &*task.title == "Cek stok akhir");
        task.and_then(|task| task.due).map(Due::day)
    });
    assert_eq!(due, Some(TODAY + 5));
}

#[gpui_kit::test]
async fn my_tasks_have_a_calendar_across_projects(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(Scope::Mine);
    assert!(app.is_shown("layout-board"));
    let shown = app.tasks(TasksView::shown);
    let (is_mine, projects) = app.data(|data| {
        let tasks: Vec<_> = shown.iter().filter_map(|id| data.task(*id)).collect();
        let projects: std::collections::HashSet<_> =
            tasks.iter().map(|task| task.project).collect();
        (
            tasks.iter().all(|task| task.is_worked_on_by(data.me())),
            projects.len(),
        )
    });
    assert!(is_mine && projects > 1);
}

#[gpui_kit::test]
async fn the_selection_stays_in_sight_in_an_opened_row(cx: &mut TestAppContext) {
    for (due, more, area) in [
        (
            Some(TODAY),
            ElementId::from(("calendar-more", u64::from(TODAY))),
            "month",
        ),
        (None, "calendar-more-undated".into(), "undated-tasks"),
    ] {
        let mut app = TestApp::open(cx).await;
        app.open_calendar(PROJECT);
        let workspace = app.workspace.clone();
        app.step(|_, cx| {
            workspace.update(cx, |data, cx| {
                mock::add_tasks(data, ProjectId(1), 30);
                cx.notify();
            });
        });
        let ids = app.data(|data| {
            let tasks = data.tasks().filter(|task| task.project == ProjectId(1));
            tasks.map(|task| task.id).take(36).collect::<Vec<_>>()
        });
        for id in ids {
            app.set_due(id, due);
        }
        app.settle();
        app.click(more);
        app.settle();
        let shown: Vec<_> = app.tasks(TasksView::shown);
        let mut ids = Vec::new();
        for id in shown {
            if app.due(id) == due {
                ids.push(id);
            }
        }
        app.select(ids[0]);
        for id in &ids[1..] {
            app.press("down");
            app.settle();
            assert_eq!(app.tasks(TasksView::selected), Some(*id));
            let (area, task) = (app.bounds(area), app.bounds(("calendar-task", id.0)));
            let is_inside = task.top() >= area.top() && task.bottom() <= area.bottom();
            assert!(is_inside, "{task:?} is outside {area:?}");
        }
    }
}

#[gpui_kit::test]
async fn a_search_reaches_a_match_in_another_month(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.set_due(LATE, Some(200));
    app.open_calendar(PROJECT);
    app.click("task-search");
    app.input("PG-209");
    app.press("enter");
    app.settle();
    assert_eq!(app.tasks(TasksView::selected), Some(LATE));
    assert!(app.is_shown(("calendar-task", LATE.0)));
}

#[gpui_kit::test]
async fn the_calendar_follows_a_link_and_a_new_date_to_another_month(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.set_due(LATE, Some(200));
    app.open_calendar(PROJECT);
    app.select(DUE_LAST);
    app.open_panel(DUE_LAST);
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.visit_task(LATE, window, cx)));
    assert_eq!(app.tasks(TasksView::selected), Some(LATE));
    assert!(app.is_shown(("calendar-task", LATE.0)));

    app.set_due(LATE, Some(TODAY));
    assert_eq!(app.tasks(TasksView::month), month(2027, 1));
    // But a month that someone turned to stays.
    app.click("calendar-next");
    app.set_due(LATE, Some(TODAY + 1));
    assert_eq!(app.tasks(TasksView::month), month(2027, 2));
}

#[gpui_kit::test]
async fn going_back_from_an_undated_task_stays_in_the_month_on_screen(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    app.set_due(DUE_LAST, Some(TODAY + 35));
    app.set_due(LATE, Some(TODAY + 150));
    for key in ["left", "up"] {
        app.select(UNDATED);
        app.press("pagedown");
        app.press(key);
        assert_eq!(app.tasks(TasksView::selected), Some(DUE_LAST));
        app.press("pageup");
    }
}

#[gpui_kit::test]
async fn the_bar_and_the_undated_row_fit_a_narrow_page(cx: &mut TestAppContext) {
    let mut app = TestApp::open_at(1240., 800., cx).await;
    app.step(|_, cx| {
        inupm_ui::Preferences::change(cx, |saved| saved.text_size = inupm_ui::TextSize::Larger);
    });
    app.open_calendar(PROJECT);
    app.open_panel(DUE_TODAY);
    let (lane, note) = (
        app.bounds("calendar-undated"),
        app.bounds("calendar-more-undated"),
    );
    assert!(note.right() <= lane.right());
    let january = app.bounds("calendar-month").size.width;
    for _ in 0..7 {
        app.click("calendar-next");
    }
    assert!(app.bounds("calendar-month").size.width >= january);
    let (lane, today) = (app.bounds("calendar-undated"), app.bounds("calendar-today"));
    assert!(today.right() <= lane.right());
}

#[gpui_kit::test]
async fn a_property_menu_brings_its_task_back_into_view(cx: &mut TestAppContext) {
    let mut app = TestApp::open_at(960., 640., cx).await;
    app.open_calendar(PROJECT);
    app.select(LATE);
    app.settle();
    app.step(|window, cx| {
        let end = ScrollDelta::Pixels(point(px(0.), px(-2000.)));
        window.scroll("month", end, cx);
    });
    app.settle();
    assert!(app.bounds(("calendar-task", LATE.0)).top() < app.bounds("month").top());
    app.press("s");
    app.settle();
    assert!(app.bounds(("calendar-task", LATE.0)).top() >= app.bounds("month").top());
}

#[gpui_kit::test]
async fn a_key_between_two_frames_is_still_revealed(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    let ids = app.fill(Some(TODAY));
    app.click(("calendar-more", u64::from(TODAY)));
    app.settle();
    app.select(ids[0]);
    app.settle();
    let view = app
        .shell
        .read_with(app.cx, |shell, _| shell.tasks().expect("the page").clone());
    app.select(ids[ids.len() - 2]);
    // The step draws that task first. Then a key arrives before the next frame.
    app.step(|window, cx| {
        view.update(cx, |tasks, cx| tasks.select(ids[0], cx));
        window.simulate_next_frame(cx);
    });
    app.settle();
    app.assert_in_sight("month");
}

#[gpui_kit::test]
async fn the_selection_after_a_deletion_is_in_sight(cx: &mut TestAppContext) {
    let mut app = TestApp::open_at(960., 640., cx).await;
    app.open_calendar(PROJECT);
    app.set_due(DUE_LAST, Some(TODAY + 21));
    let first = app.tasks(TasksView::shown)[0];
    for id in app.tasks(TasksView::shown) {
        if id != first && id != DUE_LAST {
            app.set_due(id, Some(TODAY + 100));
        }
    }
    app.press("down");
    app.select(first);
    app.settle();
    app.assert_in_sight("month");
    app.press("backspace");
    app.settle();
    assert_eq!(app.tasks(TasksView::selected), Some(DUE_LAST));
    app.assert_in_sight("month");
}

#[gpui_kit::test]
async fn opening_a_day_keeps_its_selected_task_in_sight(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    let ids = app.fill(Some(TODAY));
    app.select(ids[ids.len() - 1]);
    app.settle();
    app.assert_in_sight("month");
    app.click(("calendar-more", u64::from(TODAY)));
    app.settle();
    app.assert_in_sight("month");
}

#[gpui_kit::test]
async fn opening_the_selected_task_keeps_it_in_sight(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    let ids = app.fill(None);
    app.click("calendar-more-undated");
    app.settle();
    app.select(ids[ids.len() - 1]);
    app.settle();
    app.assert_in_sight("undated-tasks");
    app.press("enter");
    app.settle();
    app.assert_in_sight("undated-tasks");
}

#[gpui_kit::test]
async fn the_note_about_the_rest_stays_in_its_day(cx: &mut TestAppContext) {
    let mut wide = Vec::new();
    for size in [inupm_ui::TextSize::Normal, inupm_ui::TextSize::Larger] {
        for (width, height) in [(1240., 800.), (1440., 900.)] {
            let mut app = TestApp::open_at(width, height, cx).await;
            app.step(|_, cx| {
                inupm_ui::Preferences::change(cx, |saved| saved.text_size = size);
            });
            app.open_calendar(PROJECT);
            app.open_panel(DUE_TODAY);
            let note = ("calendar-more", u64::from(TODAY));
            for state in ["more", "less"] {
                let (day, bounds) = (app.bounds(day(TODAY)), app.bounds(note));
                if bounds.right() > day.right() {
                    let over = bounds.right() - day.right();
                    wide.push(format!(
                        "{size:?} {width} {state}: {over:?} over {:?}",
                        day.size.width
                    ));
                }
                app.click(note);
            }
        }
    }
    assert!(wide.is_empty(), "{wide:#?}");
}

#[gpui_kit::test]
async fn a_property_menu_does_not_cover_the_task_it_scrolled_back_to(cx: &mut TestAppContext) {
    let mut app = TestApp::open_at(960., 640., cx).await;
    app.open_calendar(PROJECT);
    app.select(LATE);
    app.settle();
    app.step(|window, cx| {
        let end = ScrollDelta::Pixels(point(px(0.), px(-2000.)));
        window.scroll("month", end, cx);
    });
    app.settle();
    app.press("s");
    app.settle();
    let (menu, task) = (
        app.bounds("popup-menu"),
        app.bounds(("calendar-task", LATE.0)),
    );
    assert!(!menu.contains(&task.center()), "{menu:?} covers {task:?}");
}

#[gpui_kit::test]
async fn closing_a_full_day_keeps_it_in_view(cx: &mut TestAppContext) {
    let mut app = TestApp::open_at(960., 640., cx).await;
    app.open_calendar(PROJECT);
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |data, cx| {
            mock::add_tasks(data, ProjectId(1), 30);
            cx.notify();
        });
    });
    let ids = app.data(|data| {
        let tasks = data.tasks().filter(|task| task.project == ProjectId(1));
        tasks.map(|task| task.id).take(36).collect::<Vec<_>>()
    });
    for id in ids {
        app.set_due(id, Some(TODAY));
    }
    let note = ("calendar-more", u64::from(TODAY));
    app.click(note);
    app.settle();
    let step = app.bounds("month").bottom() - app.bounds(note).bottom() - px(20.);
    app.step(|window, cx| {
        window.scroll("month", ScrollDelta::Pixels(point(px(0.), step)), cx);
    });
    app.settle();
    app.click(note);
    app.settle();
    let (area, day) = (app.bounds("month"), app.bounds(day(TODAY)));
    assert!(
        day.bottom() > area.top() && day.top() < area.bottom(),
        "{day:?} is outside {area:?}"
    );
}

#[gpui_kit::test]
async fn opening_a_day_below_another_opened_one(cx: &mut TestAppContext) {
    for (width, height) in [(1440., 900.), (960., 640.)] {
        let mut app = TestApp::open_at(width, height, cx).await;
        app.open_calendar(PROJECT);
        app.fill(Some(TODAY));
        let later = TODAY + 7;
        for ix in 1..=14 {
            app.set_due(TaskId(10_000 + ix), Some(later));
        }
        app.click(("calendar-more", u64::from(TODAY)));
        app.settle();
        let note = ("calendar-more", u64::from(later));
        let step = app.bounds("month").bottom() - app.bounds(note).bottom() - px(20.);
        app.step(|window, cx| {
            window.scroll("month", ScrollDelta::Pixels(point(px(0.), step)), cx);
        });
        app.settle();
        app.click(note);
        app.settle();
        let (after, area) = (app.bounds(day(later)), app.bounds("month"));
        assert!(after.top() >= area.top() && after.top() < area.bottom());
    }
}

#[gpui_kit::test]
async fn opening_a_day_while_the_undated_row_is_open(cx: &mut TestAppContext) {
    let mut app = TestApp::open_at(1240., 800., cx).await;
    app.open_calendar(PROJECT);
    app.fill(Some(TODAY));
    for ix in 1..=8 {
        app.set_due(TaskId(10_000 + ix), None);
    }
    app.set_due(DUE_LAST, Some(TODAY + 7));
    app.select(DUE_LAST);
    app.settle();
    app.click("calendar-more-undated");
    app.settle();
    app.assert_in_sight("month");
    app.click(("calendar-more", u64::from(TODAY)));
    app.settle();
    let (after, area) = (app.bounds(day(TODAY)), app.bounds("month"));
    assert!(after.top() >= area.top(), "{after:?} {area:?}");
}

#[gpui_kit::test]
async fn finishing_a_task_in_an_opened_day(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_calendar(PROJECT);
    let ids = app.fill(Some(TODAY));
    app.click(("calendar-more", u64::from(TODAY)));
    app.settle();
    app.select(ids[0]);
    app.settle();
    app.assert_in_sight("month");
    app.press("s");
    app.settle();
    for _ in 0..5 {
        app.press("down");
    }
    app.press("enter");
    app.settle();
    app.assert_in_sight("month");
}
