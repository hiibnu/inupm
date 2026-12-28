//! Goals and check-ins, in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{
    Goal, GoalId, GoalStatus, KeyResult, Measure, ProjectId, Quarter, Workspace, mock,
};
use inupm_tasks::Scope;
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

    fn input(&mut self, text: &str) {
        let text = text.to_owned();
        self.step(move |window, cx| window.input(&text, cx));
        self.settle();
    }

    fn goals(&mut self) -> Vec<GoalId> {
        self.data(|data| {
            let now = Quarter::of(data.now());
            data.goals(now).map(|goal| goal.id).collect()
        })
    }

    fn goal(&mut self, id: GoalId) -> Goal {
        self.data(|data| data.goal(id).expect("it exists").clone())
    }

    fn shown(&mut self) -> Option<GoalId> {
        self.shell(|shell, _, _| shell.shown_goal())
    }
}

#[gpui_kit::test]
async fn the_page_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("goals");
    let goals = app.goals();
    app.press("down");
    app.press("space");
    assert_eq!(app.shown(), Some(goals[0]));
    app.press("down");
    assert_eq!(app.shown(), Some(goals[1]));
    // Another quarter has other goals, so the panel closes.
    app.press("right");
    assert_eq!(app.shown(), None);
    assert!(!app.is_shown(("goal", goals[0].0)));
    app.press("left");
    assert!(app.is_shown(("goal", goals[0].0)));
}

#[gpui_kit::test]
async fn a_new_goal_needs_a_title_and_a_result(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_goals);
    let before = app.goals();
    app.press("c");
    app.click("confirm-form");
    assert!(app.is_shown("goal-problem"));
    app.input("Pengiriman lebih tepat waktu");
    app.click("confirm-form");
    // The keyboard is on the first result now.
    app.input("Kiriman tepat waktu");
    app.click("confirm-form");
    // And then on the number to reach.
    app.input("95");
    app.click("confirm-form");
    let now = app.goals();
    assert_eq!(now.len(), before.len() + 1);
    let goal = app.goal(now[before.len()]);
    assert_eq!(&*goal.plan.title, "Pengiriman lebih tepat waktu");
    assert_eq!(goal.plan.results.len(), 1);
    app.click("undo-setup");
    assert_eq!(app.goals(), before);
}

#[gpui_kit::test]
async fn a_check_in_moves_a_number_and_can_be_deleted(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_goals);
    let id = app.goals()[0];
    app.press("down");
    app.press("enter");
    app.click("goal-check-in");
    app.press(cmd!("a"));
    app.input("banyak");
    app.click("confirm-form");
    assert!(app.is_shown("value-problem"));
    app.press(cmd!("a"));
    app.input("3");
    app.click("say-on-track");
    app.click("confirm-form");
    let goal = app.goal(id);
    assert_eq!(goal.status(), Some(GoalStatus::OnTrack));
    let first = |goal: &Goal| {
        let result: &KeyResult = &goal.plan.results[0];
        goal.value(result)
    };
    assert_eq!(first(&goal), Some(inupm_domain::Amount::whole(3)));

    let news = goal.check_ins().next().expect("just said").id;
    let others: Vec<_> = goal.check_ins().skip(1).map(|it| it.id).collect();
    // The first offer to undo goes away, so the next one is alone.
    for _ in 0..12 {
        app.settle();
    }
    app.click(("delete-check-in", news.0));
    assert_eq!(app.goal(id).status(), Some(GoalStatus::AtRisk));
    // Nobody takes back what others said.
    for other in others {
        assert!(!app.is_shown(("delete-check-in", other.0)));
    }
    app.click("undo-setup");
    assert_eq!(app.goal(id).status(), Some(GoalStatus::OnTrack));
}

#[gpui_kit::test]
async fn editing_keeps_what_was_said(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_goals);
    let id = app.goals()[0];
    let before = app.goal(id);
    app.press("down");
    app.press("e");
    app.press(cmd!("a"));
    app.input("Semua gudang memakai portal");
    app.click("confirm-form");
    let after = app.goal(id);
    assert_eq!(&*after.plan.title, "Semua gudang memakai portal");
    assert_eq!(after.plan.results, before.plan.results);
    assert_eq!(after.check_ins().count(), before.check_ins().count());
    app.click("undo-setup");
    assert_eq!(app.goal(id), before);
}

#[gpui_kit::test]
async fn a_deleted_goal_closes_its_panel_and_comes_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_goals);
    let goals = app.goals();
    app.press("down");
    app.press("space");
    app.press("backspace");
    assert_eq!(app.goals(), goals[1..]);
    assert_eq!(app.shown(), None);
    app.click("undo-setup");
    assert_eq!(app.goals(), goals);
}

#[gpui_kit::test]
async fn a_task_can_be_linked_and_unlinked(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    // This one has no project, so every task is offered.
    let id = app.data(|data| {
        let mut goals = data.goals(Quarter::of(data.now()));
        goals
            .find(|goal| goal.plan.projects.is_empty())
            .expect("one")
            .id
    });
    let before = app.goal(id).plan.tasks;
    app.shell(|shell, window, cx| shell.visit_goal(id, window, cx));
    app.click("link-goal-task");
    app.input("PG-214");
    app.press("enter");
    let tasks = app.goal(id).plan.tasks;
    assert_eq!(tasks.len(), before.len() + 1);
    app.click("undo-setup");
    assert_eq!(app.goal(id).plan.tasks, before);
}

#[gpui_kit::test]
async fn a_project_leads_to_its_goals(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let project = ProjectId(1);
    let id = app.data(|data| data.goals_of(project).next().expect("a goal").id);
    app.shell(|shell, window, cx| shell.open_tasks(Scope::Project(project), window, cx));
    app.click("layout-overview");
    let end = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-2000.)));
    app.step(|window, cx| window.scroll("overview-blocked", end, cx));
    app.settle();
    app.click(("overview-goal", id.0));
    assert_eq!(app.shown(), Some(id));
    assert!(app.is_shown(("goal", id.0)));
    let counts = |result: &KeyResult| result.measure == Measure::Tasks;
    assert!(app.goal(id).plan.results.iter().any(counts));
}
