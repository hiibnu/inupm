//! Views, groups, filters, templates, repeating tasks, and what a project sets
//! up for itself, in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Focusable, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{
    FieldKind, FieldValue, Layout, MemberId, Priority, ProjectId, Repeat, Scope, StageId, TaskId,
    TaskStatus, Workspace, mock,
};
use inupm_ui::cmd;

const PORTAL: ProjectId = ProjectId(1);
const AUDIT: ProjectId = ProjectId(3);
/// Not started, high, with me, due today, in Cikarang.
const CHECK: TaskId = TaskId(216);
/// Not started, without a tag.
const PLAIN: TaskId = TaskId(218);
/// In the status that the audit made for itself.
const SIGNING: TaskId = TaskId(2014);
/// Comes back every month.
const MONTHLY: TaskId = TaskId(2009);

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

    /// Lets notifications go away, so the next one is alone.
    fn wait(&mut self) {
        for _ in 0..12 {
            self.settle();
        }
    }

    fn is_shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| window.try_find(id).is_some())
    }

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn change<R>(&mut self, change: impl FnOnce(&mut Workspace) -> R) -> R {
        let workspace = self.workspace.clone();
        let result = self.step(|_, cx| {
            workspace.update(cx, |data, cx| {
                cx.notify();
                change(data)
            })
        });
        self.settle();
        result
    }

    fn open_scope(&mut self, scope: Scope) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_tasks(scope, window, cx));
        });
        self.settle();
    }

    fn open_details(&mut self, id: TaskId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_task(id, true, window, cx));
        });
        self.settle();
    }

    fn tap(&mut self, id: impl Into<ElementId>) {
        self.click(id);
        self.settle();
    }

    /// Opens a menu and chooses an entry, counted from 1.
    fn choose(&mut self, button: impl Into<ElementId>, steps: usize) {
        self.tap(button);
        self.pick(steps);
    }

    fn pick(&mut self, steps: usize) {
        for _ in 0..steps {
            self.press("down");
        }
        self.press("enter");
        self.settle();
    }

    /// Opens the menu for filters, and in it the choices of one of them.
    fn choose_filter(&mut self, facet: usize, steps: usize) {
        self.tap("task-filter");
        for _ in 0..facet {
            self.press("down");
        }
        self.press("right");
        self.settle();
        self.pick(steps);
    }

    fn type_name(&mut self, name: &str) {
        self.press(cmd!("a"));
        self.input(name);
        self.press("enter");
        self.settle();
    }

    fn rows(&mut self) -> Vec<TaskId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.tasks().expect("a page of tasks").read(cx).shown()
        })
    }

    fn layout(&mut self) -> Layout {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.tasks().expect("a page of tasks").read(cx).layout()
        })
    }

    fn selected(&mut self) -> Option<TaskId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.tasks().and_then(|tasks| tasks.read(cx).selected())
        })
    }

    fn select(&mut self, id: TaskId) {
        let shell = self.shell.clone();
        self.step(|_, cx| {
            let tasks = shell.read(cx).tasks().expect("a page of tasks").clone();
            tasks.update(cx, |tasks, cx| tasks.select(id, cx));
        });
        self.settle();
    }

    fn count(&mut self) -> usize {
        self.data(|data| data.tasks().count())
    }

    fn views(&mut self, scope: Scope) -> Vec<String> {
        self.data(|data| {
            data.views(scope)
                .map(|view| view.name.to_string())
                .collect()
        })
    }

    fn stages(&mut self, project: ProjectId) -> Vec<StageId> {
        self.data(|data| data.stages(project).map(|stage| stage.id).collect())
    }

    fn status(&mut self, id: TaskId) -> TaskStatus {
        self.data(|data| data.task(id).expect("it exists").status)
    }

    fn drag(&mut self, from: impl Into<ElementId>, to: impl Into<ElementId>) {
        let (from, to) = (from.into(), to.into());
        self.step(|window, cx| window.drag_to(from, to, cx));
        self.settle();
    }

    fn has_page_keyboard(&mut self) -> bool {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            let tasks = shell.read(cx).tasks().expect("a page of tasks").clone();
            tasks.focus_handle(cx).is_focused(window)
        })
    }
}

const PORTAL_PAGE: Scope = Scope::Project(PORTAL);

#[gpui_kit::test]
async fn filters_combine_and_go_away_one_by_one(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(PORTAL_PAGE);
    let all = app.rows().len();
    assert!(!app.is_shown("filter-chips"));

    // Priority: any, urgent, high, normal.
    app.choose_filter(2, 2);
    let high = app.rows();
    assert!(!high.is_empty() && high.len() < all);
    let is_high = app.data(|data| {
        let mut tasks = high.iter().filter_map(|id| data.task(*id));
        tasks.all(|task| task.priority == Priority::High)
    });
    assert!(is_high);

    // Due: any, late, today.
    app.choose_filter(3, 2);
    let both = app.rows();
    assert!(both.contains(&CHECK) && both.len() < high.len());
    assert!(app.is_shown("filter-chips"));

    // The second one is the due date. The keyboard goes on from the tasks.
    app.tap(("filter-chip", 2_usize));
    assert_eq!(app.rows(), high);
    assert!(app.has_page_keyboard());
    app.tap("clear-filters");
    assert_eq!(app.rows().len(), all);
    assert!(!app.is_shown("filter-chips"));
}

#[gpui_kit::test]
async fn a_field_of_the_project_is_a_filter(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(PORTAL_PAGE);
    // After the status, the priority, and the due date.
    app.choose_filter(4, 1);
    let shown = app.rows();
    assert!(shown.contains(&CHECK));
    assert!(!shown.contains(&PLAIN));
    // Deleting the field lets everything through again.
    app.change(|data| {
        let field = data.fields(PORTAL).next().expect("a field").id;
        data.delete_field(field).expect("it was there");
    });
    assert!(app.rows().contains(&PLAIN));
    assert!(!app.is_shown("filter-chips"));
}

#[gpui_kit::test]
async fn narrow_pages_keep_every_filter_in_one_menu(cx: &mut TestAppContext) {
    let mut app = TestApp::sized(960., cx).await;
    app.open_scope(PORTAL_PAGE);
    assert!(!app.is_shown("task-owner-filter"));
    // Everyone, then me.
    app.choose_filter(4, 1);
    let me = app.data(Workspace::me);
    let shown = app.rows();
    assert_ne!(shown, []);
    let is_mine = app.data(|data| {
        let mut tasks = shown.iter().filter_map(|id| data.task(*id));
        tasks.all(|task| task.owner == me)
    });
    assert!(is_mine);
    assert!(app.is_shown(("filter-chip", 3_usize)));
}

#[gpui_kit::test]
async fn a_view_is_saved_changed_and_deleted(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(PORTAL_PAGE);
    let before = app.views(PORTAL_PAGE).len();
    app.tap("layout-board");

    // All tasks, the view that is there, save as. Another layout alone is
    // no change to undo.
    app.press("v");
    app.settle();
    app.pick(3);
    assert!(app.is_shown("confirm-name"));
    // A name is needed.
    app.press("enter");
    app.settle();
    assert!(app.is_shown("confirm-name"));
    app.type_name("Papan saya");
    assert!(!app.is_shown("confirm-name"));
    assert_eq!(app.views(PORTAL_PAGE).len(), before + 1);

    // Leaving it and coming back shows the board again.
    app.choose("task-views", 1);
    assert_eq!(app.layout(), Layout::List);
    app.choose("task-views", 3);
    assert_eq!(app.layout(), Layout::Board);

    // The list replaces the board in the view.
    app.tap("layout-list");
    app.choose("task-views", 4);
    let saved = |app: &mut TestApp| {
        app.data(|data| {
            let view = data.views(PORTAL_PAGE).last().expect("a view");
            view.setup.layout
        })
    };
    assert_eq!(saved(&mut app), Layout::List);
    app.tap("undo-setup");
    assert_eq!(saved(&mut app), Layout::Board);

    // Deleting it comes last.
    app.tap("task-views");
    app.press("up");
    app.press("enter");
    app.settle();
    assert_eq!(app.views(PORTAL_PAGE).len(), before);
    app.tap("undo-setup");
    assert_eq!(app.views(PORTAL_PAGE).len(), before + 1);
}

#[gpui_kit::test]
async fn my_tasks_have_views_of_their_own(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(Scope::Mine);
    let all = app.rows().len();
    app.choose("task-views", 2);
    let shown = app.rows();
    assert!(!shown.is_empty() && shown.len() < all);
    // Escape closes the menu alone, and returns the keyboard.
    app.press("v");
    app.settle();
    app.press("escape");
    app.settle();
    assert!(app.has_page_keyboard());
}

#[gpui_kit::test]
async fn a_card_takes_over_what_its_column_stands_for(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(PORTAL_PAGE);
    app.tap("layout-board");
    // Status, owner, priority, tag.
    app.choose("task-grouping", 3);
    app.drag(("card", CHECK.0), ("board-column", 0_usize));
    let priority = app.data(|data| data.task(CHECK).expect("it exists").priority);
    assert_eq!(priority, Priority::Urgent);
    // The keyboard moves it back.
    app.press("shift-right");
    app.settle();
    let priority = app.data(|data| data.task(CHECK).expect("it exists").priority);
    assert_eq!(priority, Priority::High);

    app.choose("task-grouping", 2);
    let owner = app.data(|data| data.task(CHECK).expect("it exists").owner);
    app.step(|window, cx| window.press("shift-right", cx));
    app.settle();
    let new = app.data(|data| data.task(CHECK).expect("it exists").owner);
    assert_ne!(owner, new);

    // A task made in a column belongs there.
    app.tap(("new-task-in", 1_usize));
    app.input("Tugas di kolom");
    app.press("enter");
    app.settle();
    let made = app.selected().expect("the new task");
    let held = app.data(|data| data.task(made).expect("it exists").owner);
    assert_eq!(held, app.column_owner());
}

impl TestApp<'_> {
    /// Whoever has the second column while the board shows one for each owner.
    fn column_owner(&mut self) -> MemberId {
        self.data(|data| {
            use inupm_domain::{Group, Grouping, Sort, grouped, select};
            let filter = inupm_domain::Filter::default();
            let tasks = select(data, PORTAL_PAGE, &filter, Sort::Manual);
            match grouped(data, &tasks, PORTAL_PAGE, Grouping::Owner)[1].0 {
                Group::Owner(id) => id,
                group => panic!("{group:?} is no person"),
            }
        })
    }
}

#[gpui_kit::test]
async fn a_task_becomes_a_template_and_a_template_a_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let templates = |app: &mut TestApp| app.data(|data| data.templates(PORTAL).count());
    let before = templates(&mut app);
    app.open_details(TaskId(214));
    app.step(|window, cx| {
        window.scroll(
            "task-details",
            ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            cx,
        );
    });
    app.settle();
    app.tap("save-template");
    app.type_name("Pencarian rak");
    assert_eq!(templates(&mut app), before + 1);
    app.tap("undo-save-template");
    assert_eq!(templates(&mut app), before);

    // From the switcher, the template fills the form.
    let count = app.count();
    app.press(cmd!("k"));
    app.settle();
    app.input("templat rencana");
    app.settle();
    app.press("enter");
    app.settle();
    assert!(app.is_shown("new-task-template"));
    // Without it, the form is empty again.
    app.choose("new-task-template", 1);
    app.tap("create-task");
    assert_eq!(app.count(), count);
    app.choose("new-task-template", 2);
    app.tap("create-task");
    // With its one part.
    assert_eq!(app.count(), count + 2);
    // Which goes with it.
    app.tap("undo-create");
    assert_eq!(app.count(), count);
}

#[gpui_kit::test]
async fn a_set_of_tasks_is_made_and_taken_back_at_once(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(Scope::Project(AUDIT));
    let count = app.count();
    app.tap("project-settings");
    app.tap("setup-templates");
    let id = app.data(|data| data.templates(AUDIT).next().expect("a template").id);
    app.tap(("setup-row", id.0));
    app.tap("use-template");
    assert!(!app.is_shown("project-setup"));
    assert!(app.count() > count + 1);
    app.tap("undo-template");
    assert_eq!(app.count(), count);
}

#[gpui_kit::test]
async fn finishing_a_task_that_repeats_makes_the_next(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(Scope::Project(AUDIT));
    assert!(app.is_shown(("task-repeats", MONTHLY.0)));
    let count = app.count();
    app.open_details(MONTHLY);
    app.change(|data| data.set_task_status(MONTHLY, TaskStatus::Done));
    assert_eq!(app.count(), count + 1);
    assert!(app.is_shown("go-to-next"));
    app.tap("undo-repeat");
    assert_eq!(app.count(), count);
    assert_eq!(app.status(MONTHLY), TaskStatus::InProgress);
    let repeat = app.data(|data| data.task(MONTHLY).expect("it exists").repeat());
    assert_eq!(repeat, Some(Repeat::Monthly(12)));

    // It stops with the last entry of the menu.
    app.press("shift-d");
    app.settle();
    app.press("up");
    app.press("enter");
    app.settle();
    let repeat = app.data(|data| data.task(MONTHLY).expect("it exists").repeat());
    assert_eq!(repeat, None);
    assert!(!app.is_shown("task-repeat"));
}

#[gpui_kit::test]
async fn days_of_the_week_are_chosen_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    app.press("shift-d");
    app.settle();
    // Daily, work days, weekly, fortnightly, monthly, chosen days.
    app.pick(6);
    assert!(app.is_shown("weekday-picker"));
    let days = |app: &mut TestApp| {
        app.data(|data| match data.task(PLAIN).expect("it exists").repeat() {
            Some(Repeat::On(days)) => days.iter().collect(),
            _ => Vec::new(),
        })
    };
    // It is due on a Thursday.
    assert_eq!(days(&mut app), [3]);
    app.press("right");
    app.press("space");
    app.settle();
    assert_eq!(days(&mut app), [3, 4]);
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("weekday-picker"));
    assert!(app.is_shown("task-details"));
}

#[gpui_kit::test]
async fn a_project_makes_a_status_of_its_own(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(PORTAL_PAGE);
    let before = app.stages(PORTAL);
    app.tap("project-settings");
    app.tap("setup-name");
    app.input("Uji lapangan");
    app.press("enter");
    app.settle();
    let stages = app.stages(PORTAL);
    assert_eq!(stages.len(), before.len() + 1);
    let new = *stages
        .iter()
        .find(|id| !before.contains(id))
        .expect("a new status");

    // Its row moves it, colours it, and deletes it.
    app.tap(("setup-row", new.0));
    let place = |app: &mut TestApp| {
        let stages = app.stages(PORTAL);
        stages.iter().position(|id| *id == new)
    };
    let was = place(&mut app).expect("it is there");
    app.press("alt-up");
    app.settle();
    assert_eq!(place(&mut app), Some(was - 1));
    app.tap(("stage-color", 3_u64));
    let color = |app: &mut TestApp| app.data(|data| data.stage(new).and_then(|it| it.color));
    assert_eq!(color(&mut app), Some(2));
    app.change(|data| data.set_task_stage(PLAIN, new));
    app.wait();
    app.choose("delete-stage", 1);
    assert_eq!(app.stages(PORTAL).len(), before.len());
    assert_eq!(app.status(PLAIN), TaskStatus::NotStarted);
    app.tap("undo-setup");
    assert_eq!(app.stages(PORTAL).len(), before.len() + 1);
    let stage = app.data(|data| data.task(PLAIN).expect("it exists").stage());
    assert_eq!(stage, new);

    // Escape folds the row, then closes the dialog.
    app.tap(("setup-row", new.0));
    app.press("escape");
    app.settle();
    assert!(app.is_shown("project-setup"));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("project-setup"));
}

#[gpui_kit::test]
async fn a_status_of_a_project_shows_wherever_the_task_does(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(Scope::Project(AUDIT));
    app.tap("layout-board");
    let stages = app.stages(AUDIT);
    let signing = app.data(|data| data.task(SIGNING).expect("it exists").stage());
    let column = stages.iter().position(|stage| *stage == signing);
    // From the keyboard to the column after it.
    app.select(SIGNING);
    app.press("shift-right");
    app.settle();
    let now = app.data(|data| data.task(SIGNING).expect("it exists").stage());
    assert_eq!(
        stages.iter().position(|stage| *stage == now),
        column.map(|column| column + 1)
    );
}

#[gpui_kit::test]
async fn fields_are_made_in_the_settings_and_filled_in_the_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let fields: Vec<_> = [
        ("Nomor surat", FieldKind::Text),
        ("Biaya", FieldKind::Number),
        ("Kirim", FieldKind::Date),
        ("Penilai", FieldKind::Person),
        ("Sudah dicek", FieldKind::Checkbox),
    ]
    .into_iter()
    .map(|(name, kind)| app.change(|data| data.add_field(PORTAL, name, kind).expect("a free name")))
    .collect();
    let value = |app: &mut TestApp, ix: usize| {
        let id = fields[ix];
        app.data(|data| {
            data.field_value(data.task(PLAIN).expect("it exists"), id)
                .cloned()
        })
    };
    app.open_details(PLAIN);
    app.step(|window, cx| {
        window.scroll(
            "task-details",
            ScrollDelta::Pixels(point(px(0.), px(-300.))),
            cx,
        );
    });
    app.settle();

    app.tap(("task-field", fields[0].0));
    app.input("SK-12");
    app.press("enter");
    app.settle();
    assert_eq!(value(&mut app, 0), Some(FieldValue::Text("SK-12".into())));
    // Escape keeps the old one, and the panel stays.
    app.tap(("task-field", fields[0].0));
    app.input("lain");
    app.press("escape");
    app.settle();
    assert_eq!(value(&mut app, 0), Some(FieldValue::Text("SK-12".into())));
    assert!(app.is_shown("task-details"));

    app.tap(("task-field", fields[1].0));
    app.input("banyak");
    app.press("enter");
    app.settle();
    assert_eq!(value(&mut app, 1), None);
    assert!(app.is_shown("field-editor"));
    app.type_name("12,5");
    assert!(value(&mut app, 1).is_some());

    app.tap(("task-field", fields[2].0));
    assert!(app.is_shown("calendar"));
    app.press("enter");
    app.settle();
    assert!(matches!(value(&mut app, 2), Some(FieldValue::Date(_))));
    app.tap(("task-field", fields[2].0));
    app.tap("clear-day");
    assert_eq!(value(&mut app, 2), None);

    app.choose(("task-field", fields[3].0), 2);
    assert!(matches!(value(&mut app, 3), Some(FieldValue::Person(_))));
    app.tap(("task-field", fields[4].0));
    assert_eq!(value(&mut app, 4), Some(FieldValue::Checked));
}

#[gpui_kit::test]
async fn a_choice_is_added_renamed_and_deleted(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(PORTAL_PAGE);
    app.tap("project-settings");
    app.tap("setup-fields");
    let field = app.data(|data| data.fields(PORTAL).next().expect("a field").id);
    let options = |app: &mut TestApp| -> Vec<(u64, String)> {
        app.data(|data| {
            let options = data.field(field).expect("it exists").options();
            options.map(|it| (it.id.0, it.name.to_string())).collect()
        })
    };
    app.tap(("setup-row", field.0));
    let before = options(&mut app);
    let (first, _) = before[0].clone();
    app.tap(("rename-option", first));
    app.type_name("Karawang");
    assert_eq!(options(&mut app)[0].1, "Karawang");
    app.wait();
    app.tap(("delete-option", first));
    assert_eq!(options(&mut app).len(), before.len() - 1);
    app.tap("undo-setup");
    assert_eq!(options(&mut app).len(), before.len());
    // The keyboard is on the line for another one.
    app.input("Medan");
    app.press("enter");
    app.settle();
    assert_eq!(options(&mut app).last().expect("one").1, "Medan");

    app.wait();
    app.tap("delete-field");
    let is_live = |app: &mut TestApp| app.data(|data| data.is_field_live(field));
    assert!(!is_live(&mut app));
    app.tap("undo-setup");
    assert!(is_live(&mut app));
}

#[gpui_kit::test]
async fn another_layout_changes_no_view(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(PORTAL_PAGE);
    app.tap("layout-board");
    let name = |app: &mut TestApp| {
        app.step(|window, _| window.find("task-views").label().map(ToOwned::to_owned))
    };
    assert!(!name(&mut app).expect("a name").contains("diubah"));
    app.choose_filter(1, 1);
    assert!(name(&mut app).expect("a name").contains("diubah"));
}

#[gpui_kit::test]
async fn the_layouts_fold_into_a_menu_beside_a_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(PORTAL_PAGE);
    assert!(app.is_shown("layout-board"));
    let id = app.rows()[0];
    app.open_details(id);
    app.wait();
    assert!(!app.is_shown("layout-board"));
    assert!(app.is_shown("task-layouts"));
}
