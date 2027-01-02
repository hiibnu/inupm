//! The overview of a project, in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{Concern, Layout, ProjectId, Scope, TaskStatus, Workspace, mock};
use inupm_tasks::{TasksView, project_report};
use inupm_ui::cmd;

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

    fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
        self.settle();
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.step(|window, cx| window.click(id, cx));
        self.settle();
    }

    fn is_shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| window.try_find(id).is_some())
    }

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn shell<R>(
        &mut self,
        act: impl FnOnce(&mut Shell, &mut Window, &mut gpui_kit::Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let result = self.step(|window, cx| shell.update(cx, |shell, cx| act(shell, window, cx)));
        self.settle();
        result
    }

    fn open_overview(&mut self, project: ProjectId) {
        self.shell(|shell, window, cx| shell.open_tasks(Scope::Project(project), window, cx));
        self.click("layout-overview");
    }

    fn tasks<R>(&mut self, read: impl FnOnce(&TasksView) -> R) -> R {
        self.shell.read_with(self.cx, |shell, cx| {
            read(shell.tasks().expect("the page").read(cx))
        })
    }
}

const PROJECT: ProjectId = ProjectId(1);

#[gpui_kit::test]
async fn a_heading_opens_the_tasks_it_counts(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    for (heading, concern) in [
        ("overview-blocked", Concern::Blocked),
        ("overview-late", Concern::Late),
        ("overview-week", Concern::ThisWeek),
    ] {
        app.open_overview(PROJECT);
        let mut wanted = app.data(|data| {
            let overview = data.overview(PROJECT);
            let mut concerns = overview.concerns.into_iter();
            let (_, tasks) = concerns.find(|(it, _)| *it == concern).expect("one");
            tasks
        });
        app.click(heading);
        assert_eq!(app.tasks(TasksView::layout), Layout::List);
        let mut listed = app.tasks(TasksView::shown);
        wanted.sort();
        listed.sort();
        assert_eq!(listed, wanted);
    }
}

#[gpui_kit::test]
async fn a_named_task_opens_next_to_the_overview(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_overview(PROJECT);
    let task = app.data(|data| {
        let mut tasks = data.tasks().filter(|task| task.project == PROJECT);
        tasks
            .find(|task| task.status == TaskStatus::Blocked)
            .expect("one")
            .id
    });
    app.click(("overview-blocked-task", task.0));
    assert_eq!(app.shell(|shell, _, cx| shell.shown_task(cx)), Some(task));
    assert_eq!(app.tasks(TasksView::layout), Layout::Overview);
}

#[gpui_kit::test]
async fn the_overview_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_overview(PROJECT);
    // The line about the project comes first, then its people, the report, and
    // the first concern.
    app.press("down");
    app.press("down");
    app.press("down");
    app.press("down");
    app.press("enter");
    assert_eq!(app.tasks(TasksView::layout), Layout::List);
    app.open_overview(PROJECT);
    app.press(cmd!("f"));
    assert_eq!(app.tasks(TasksView::layout), Layout::List);
}

#[gpui_kit::test]
async fn a_report_is_copied(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_overview(PROJECT);
    app.click("overview-report");
    assert!(app.is_shown("notice"));
    let copied = app.step(|_, cx| cx.read_from_clipboard().and_then(|it| it.text()));
    let wanted = app.data(|data| project_report(data, PROJECT, None));
    assert!(wanted.is_some());
    assert_eq!(copied, wanted);
}

#[gpui_kit::test]
async fn my_tasks_have_no_overview(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(|shell, window, cx| shell.open_tasks(Scope::Mine, window, cx));
    assert!(!app.is_shown("layout-overview"));
}

#[gpui_kit::test]
async fn a_task_needs_attention_once(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.data(|data| {
        let blocked = data
            .tasks()
            .filter(|task| task.status == TaskStatus::Blocked);
        let late = blocked.filter(|task| task.is_late(data.now()));
        assert!(late.count() > 0);
        let concerns = data.overview(PROJECT).concerns;
        let mut tasks: Vec<_> = concerns.into_iter().flat_map(|(_, tasks)| tasks).collect();
        let count = tasks.len();
        tasks.sort();
        tasks.dedup();
        assert_eq!(tasks.len(), count);
    });
}

#[gpui_kit::test]
async fn a_linked_channel_is_one_click_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_overview(ProjectId(1));
    app.step(|window, cx| {
        let down = ScrollDelta::Pixels(point(px(0.), px(-2000.)));
        window.scroll("overview", down, cx);
    });
    let channel = app.data(|data| data.channels_of(ProjectId(1)).next().map(|chat| chat.id));
    let channel = channel.expect("a linked channel");
    app.click(("overview-channel", channel.0));
    let here = app.shell(|shell, _, cx| shell.active_chat().read(cx).conversation());
    assert_eq!(here, channel);
}
