//! What a task is made of and when it happens: steps, comments, tags, dates,
//! and private tasks in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Pixels, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{
    CommentId, Dates, Due, Moment, ProjectId, StepId, TagId, Task, TaskId, Workspace, mock,
};
use inupm_tasks::{Layout, Scope, TasksView};
use inupm_ui::cmd;

const TODAY: u32 = mock::TODAY;
/// Has four steps and three comments.
const TASK: TaskId = TaskId(214);
const STEPS: [u64; 4] = [21401, 21402, 21403, 21404];
/// Someone else's comment, which [`REPLY`] answers.
const COMMENT: u64 = 21401;
const REPLY: u64 = 21402;
/// Part of [`TASK`].
const PART: TaskId = TaskId(199);
/// Has a start date.
const SPAN: TaskId = TaskId(212);
const PRIVATE: ProjectId = ProjectId(4);
const FIELD_TAG: TagId = TagId(1);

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

    fn tag_names(&mut self, id: TaskId) -> Vec<String> {
        self.data(|data| {
            let tags = data.tags_on(data.task(id).expect("it exists"));
            let names = tags.iter().filter_map(|tag| data.tag(*tag));
            names.map(|tag| tag.name.to_string()).collect()
        })
    }

    fn steps(&mut self, id: TaskId) -> Vec<u64> {
        self.task(id, |task| task.steps.iter().map(|step| step.id.0).collect())
    }

    fn has_keyboard(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| {
            let element = window.try_find(id);
            element.is_some_and(|element| element.focused() == Some(true))
        })
    }

    fn tab_to(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        for _ in 0..150 {
            if self.has_keyboard(id.clone()) {
                return;
            }
            self.press("tab");
        }
        panic!("the keyboard never gets to {id:?}");
    }

    /// Opens the menu of an entry and takes one from the top.
    fn choose(&mut self, target: impl Into<ElementId>, place: usize) {
        let target = target.into();
        self.scroll_to(target.clone());
        self.step(|window, cx| window.right_click(target, cx));
        self.step(|window, cx| window.hover("settings", cx));
        self.go_down(place);
    }

    fn go_down(&mut self, places: usize) {
        for _ in 0..places {
            self.press("down");
        }
        self.press("enter");
        self.settle();
    }

    fn change(&mut self, change: impl FnOnce(&mut Workspace)) {
        let workspace = self.workspace.clone();
        self.step(|_, cx| {
            workspace.update(cx, |data, cx| {
                change(data);
                cx.notify();
            });
        });
        self.settle();
    }

    fn drag(&mut self, from: impl Into<ElementId>, to: impl Into<ElementId>) {
        let (from, to) = (from.into(), to.into());
        self.step(|window, cx| window.drag_to(from, to, cx));
        self.settle();
    }

    fn open_tag_settings(&mut self) {
        self.press(cmd!(","));
        self.settle();
        self.click("settings-tags");
        self.settle();
    }

    fn shown_task(&mut self) -> Option<TaskId> {
        self.shell.read_with(self.cx, Shell::shown_task)
    }

    fn selected(&mut self) -> Option<TaskId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.tasks().and_then(|tasks| tasks.read(cx).selected())
        })
    }

    fn bounds(&mut self, id: impl Into<ElementId>) -> Bounds<Pixels> {
        let id = id.into();
        self.step(|window, _| window.find(id).bounds())
    }

    fn open_scope(&mut self, scope: Scope) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_tasks(scope, window, cx));
        });
        self.settle();
    }

    fn tasks<R>(&mut self, read: impl FnOnce(&TasksView) -> R) -> R {
        self.shell.read_with(self.cx, |shell, cx| {
            read(shell.tasks().expect("a page of tasks").read(cx))
        })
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
}

/// Places in the menu of a step.
const STEP_OWNER: usize = 3;
const STEP_TO_TASK: usize = 5;
const STEP_TO_SUBTASK: usize = 6;

#[gpui_kit::test]
async fn steps_change_places_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    app.tab_to(("step", STEPS[3]));
    app.press("alt-up");
    app.press("alt-up");
    app.settle();
    assert_eq!(app.steps(TASK), [21401, 21404, 21402, 21403]);
    // A run of moves goes back at once.
    app.click("undo-move-step");
    app.settle();
    assert_eq!(app.steps(TASK), STEPS);

    // The first one stays the first.
    app.tab_to(("step", STEPS[0]));
    app.press("alt-up");
    assert_eq!(app.steps(TASK), STEPS);
    app.press("alt-down");
    assert_eq!(app.steps(TASK), [21402, 21401, 21403, 21404]);
}

#[gpui_kit::test]
async fn a_dragged_step_lands_where_it_is_dropped(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    app.scroll_to(("step-row", STEPS[3]));
    app.drag(("step-row", STEPS[3]), ("step-row", STEPS[0]));
    assert_eq!(app.steps(TASK), [21401, 21404, 21402, 21403]);
    app.click("undo-move-step");
    app.settle();
    assert_eq!(app.steps(TASK), STEPS);
}

#[gpui_kit::test]
async fn a_step_gets_an_owner_and_a_date(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    let step = StepId(STEPS[1]);
    let details = move |task: &Task| {
        let step = task.step(step).expect("it exists");
        (step.owner, step.due)
    };
    app.tab_to(("step", step.0));
    app.press("a");
    app.settle();
    app.go_down(2);
    let (owner, _) = app.task(TASK, details);
    assert!(owner.is_some());
    app.tab_to(("step", step.0));
    app.press("d");
    app.settle();
    app.go_down(1);
    let (_, due) = app.task(TASK, details);
    assert!(due.is_some());
    // The notice speaks of the date only.
    app.click("undo-step-detail");
    app.settle();
    assert_eq!(app.task(TASK, details), (owner, None));

    // A menu does the same.
    app.choose(("step-row", step.0), STEP_OWNER);
    assert!(app.task(TASK, |task| task.steps.len() == 4));
}

#[gpui_kit::test]
async fn a_step_becomes_a_task_or_a_subtask(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    let count = |app: &mut TestApp| app.data(|data| data.tasks().count());
    let parts = |app: &mut TestApp| app.data(|data| data.subtasks(TASK).count());
    let before = (count(&mut app), parts(&mut app));

    app.choose(("step-row", STEPS[2]), STEP_TO_TASK);
    assert_eq!(app.steps(TASK), [21401, 21402, 21404]);
    assert_eq!((count(&mut app), parts(&mut app)), (before.0 + 1, before.1));
    app.click("undo-step-task");
    app.settle();
    assert_eq!(app.steps(TASK), STEPS);
    assert_eq!((count(&mut app), parts(&mut app)), before);

    app.choose(("step-row", STEPS[2]), STEP_TO_SUBTASK);
    assert_eq!(parts(&mut app), before.1 + 1);
    app.click("undo-step-task");
    app.settle();
    assert_eq!((count(&mut app), parts(&mut app)), before);
}

#[gpui_kit::test]
async fn a_step_of_a_subtask_does_not_become_one(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.change(|data| assert!(data.add_step(PART, "Ukur layar")));
    let step = StepId(app.steps(PART)[0]);
    app.open_details(PART);
    // The entry after "turn into a task" deletes the step.
    app.choose(("step-row", step.0), STEP_TO_SUBTASK);
    assert_eq!(app.steps(PART), [0; 0]);
    assert!(app.is_shown("undo-delete-step"));
}

#[gpui_kit::test]
async fn a_comment_takes_reactions(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    let mine = |app: &mut TestApp, id| {
        app.data(|data| {
            let comment = data.task(TASK).and_then(|task| task.comment(CommentId(id)));
            let reactions = &comment.expect("it exists").reactions;
            reactions
                .iter()
                .filter(|it| it.by.contains(&data.me()))
                .count()
        })
    };
    let chip = "comment-reaction-21402-Agree";
    app.scroll_to(chip);
    app.click(chip);
    assert_eq!(mine(&mut app, REPLY), 1);
    app.click(chip);
    assert_eq!(mine(&mut app, REPLY), 0);

    app.tab_to("add-reaction-comment-21401");
    app.press("enter");
    app.settle();
    app.tab_to("react-Agree");
    app.press("enter");
    app.settle();
    assert_eq!(mine(&mut app, COMMENT), 1);
}

#[gpui_kit::test]
async fn a_reply_quotes_and_leads_to_its_comment(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    let last = |app: &mut TestApp| {
        app.task(TASK, |task| {
            task.comments.last().map(|it| (it.id, it.answers))
        })
        .expect("a comment")
    };
    app.tab_to(("answer-comment", COMMENT));
    app.press("r");
    app.settle();
    assert!(app.is_shown("answering"));
    // Escape answers nobody, and keeps what was typed.
    app.input("Setuju");
    app.press("escape");
    assert!(!app.is_shown("answering"));
    assert_eq!(app.shown_task(), Some(TASK));
    app.press("enter");
    app.settle();
    assert_eq!(last(&mut app).1, None);

    app.tab_to(("answer-comment", COMMENT));
    app.press("enter");
    app.settle();
    app.input("Sudah saya coba");
    app.press("enter");
    app.settle();
    let (id, answers) = last(&mut app);
    assert_eq!(answers, Some(CommentId(COMMENT)));
    assert!(!app.is_shown("answering"));

    app.scroll_to(("answered-by", id.0));
    app.click(("answered-by", id.0));
    app.settle();
    assert!(app.has_keyboard(("comment", COMMENT)));
}

#[gpui_kit::test]
async fn a_reply_outlives_its_comment(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    let mine = app.task(TASK, |task| task.comments[2].id);
    app.tab_to(("answer-comment", mine.0));
    app.press("enter");
    app.input("Terima kasih");
    app.press("enter");
    app.settle();
    app.tab_to(("answer-comment", mine.0));
    app.press("enter");
    app.settle();
    assert!(app.is_shown("answering"));
    app.change(|data| {
        data.delete_comment(TASK, mine).expect("one's own");
    });
    // Nobody answers what is gone, and the old reply stays.
    assert!(!app.is_shown("answering"));
    let reply = app.task(TASK, |task| task.comments.last().map(|it| it.id));
    app.scroll_to(("answered-by", reply.expect("the reply").0));
}

#[gpui_kit::test]
async fn a_tag_is_renamed_and_recoloured_in_the_settings(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_tag_settings();
    let tag = |app: &mut TestApp| {
        app.data(|data| {
            let tag = data.tag(FIELD_TAG).expect("it exists");
            (tag.name.to_string(), tag.color)
        })
    };
    let (name, color) = tag(&mut app);
    // The row above it has the keyboard first.
    app.click(("tag-row", FIELD_TAG.0));
    app.press("enter");
    assert!(!app.is_shown("delete-tag"));
    app.press("enter");
    app.press("tab");
    app.press(cmd!("a"));
    app.input("Gudang");
    app.press("enter");
    app.settle();
    assert_eq!(tag(&mut app).0, "Gudang");
    app.click("undo-tag");
    app.settle();
    assert_eq!(tag(&mut app).0, name);

    // Colours that were only tried go back together.
    app.click(("tag-color", 4_u64));
    app.click(("tag-color", 5_u64));
    app.settle();
    assert_eq!(tag(&mut app).1, 5);
    app.click("undo-tag");
    assert_eq!(tag(&mut app), (name, color));
}

#[gpui_kit::test]
async fn a_name_belongs_to_one_tag(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_tag_settings();
    let (first, other) = app.data(|data| {
        let used = data.used_tags();
        (used[0].clone(), used[1].name.to_string())
    });
    app.click(("tag-row", first.id.0));
    app.press("tab");
    app.press(cmd!("a"));
    app.input(&other);
    app.press("enter");
    let name = |app: &mut TestApp| app.data(|data| data.tag(first.id).map(|it| it.name.clone()));
    assert_eq!(name(&mut app), Some(first.name.clone()));
    // Escape closes the row, not the page, and drops what was typed.
    app.press("escape");
    assert!(app.has_keyboard(("tag-row", first.id.0)));
    assert!(!app.is_shown("delete-tag"));
    assert_eq!(name(&mut app), Some(first.name.clone()));
}

#[gpui_kit::test]
async fn tags_merge_and_go_and_come_back_in_any_order(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let before = app.tag_names(TASK);
    app.open_tag_settings();
    let uses = |app: &mut TestApp| {
        app.data(|data| {
            let uses = data.tag_uses().into_iter();
            uses.map(|(tag, count)| (tag.id, count)).collect::<Vec<_>>()
        })
    };
    let all = uses(&mut app);
    app.click(("tag-row", FIELD_TAG.0));
    app.click("merge-tag");
    app.settle();
    app.go_down(1);
    assert_eq!(uses(&mut app).len(), all.len() - 1);
    let into = uses(&mut app)[0].0;
    assert!(app.has_keyboard(("tag-row", into.0)));
    app.click("undo-tag");
    app.settle();
    assert_eq!(uses(&mut app), all);

    app.click(("tag-row", FIELD_TAG.0));
    app.click("delete-tag");
    app.settle();
    assert!(!app.is_shown(("tag-row", FIELD_TAG.0)));
    assert!(app.tag_names(TASK).len() < before.len());
    app.click("undo-tag");
    app.settle();
    assert_eq!(uses(&mut app), all);
    assert_eq!(app.tag_names(TASK), before);
}

#[gpui_kit::test]
async fn the_tag_list_leads_to_the_manager(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    app.press("t");
    app.settle();
    // The last row, which Enter also takes.
    app.go_down(20);
    app.settle();
    assert!(app.is_shown("tag-manager"));
    app.click(("tag-row", FIELD_TAG.0));
    assert!(app.is_shown("delete-tag"));
    app.press("escape");
    assert!(app.is_shown("tag-manager"));
    assert!(!app.is_shown("delete-tag"));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("tag-manager"));
    assert_eq!(app.shown_task(), Some(TASK));
}

#[gpui_kit::test]
async fn the_page_follows_a_tag_that_is_gone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project();
    let all = app.tasks(TasksView::shown).len();
    app.click("task-tag-filter");
    app.settle();
    app.go_down(2);
    assert!(app.tasks(TasksView::shown).len() < all);
    app.change(|data| {
        let used: Vec<_> = data.used_tags().iter().map(|tag| tag.id).collect();
        for tag in used {
            data.delete_tag(tag);
        }
    });
    assert_eq!(app.tasks(TasksView::shown).len(), all);
}

#[gpui_kit::test]
async fn a_due_date_gets_a_time_of_day(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(TASK);
    let due = |app: &mut TestApp| app.task(TASK, |task| task.due);
    let before = due(&mut app).expect("a date");
    assert_eq!(before.time(), None);
    let open = |app: &mut TestApp| {
        app.press("d");
        app.settle();
        // Up from the last entry: no date, the rhythm, the start, another date or
        // time.
        for _ in 0..4 {
            app.press("up");
        }
        app.press("enter");
        app.settle();
    };
    open(&mut app);
    app.click("due-time");
    app.input("25.00");
    app.press("enter");
    app.settle();
    assert_eq!(due(&mut app), Some(before));
    app.press(cmd!("a"));
    app.input("14.30");
    app.press("enter");
    app.settle();
    let after = due(&mut app).expect("a date");
    assert_eq!((after.day(), after.time()), (before.day(), Some((14, 30))));

    // Another day keeps the time.
    app.change(|data| {
        data.move_task_to_day(TASK, TODAY + 6);
    });
    let moved = due(&mut app).expect("a date");
    assert_eq!((moved.day(), moved.time()), (TODAY + 6, Some((14, 30))));
}

fn dates(app: &mut TestApp, id: TaskId) -> Dates {
    app.task(id, Task::dates)
}

#[gpui_kit::test]
async fn a_task_with_a_start_moves_as_a_whole(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project();
    app.click("layout-calendar");
    app.settle();
    let before = dates(&mut app, SPAN);
    let (start, due) = (before.start.expect("a start"), before.due.expect("a date"));
    let shifted = |days: u32| (Some(start.day() + days), Some(due.day() + days));
    let days = |app: &mut TestApp| {
        let dates = dates(app, SPAN);
        (dates.start.map(Moment::day), dates.due.map(Due::day))
    };
    let shell = app.shell.clone();
    app.step(|_, cx| {
        let tasks = shell.read(cx).tasks().expect("the page").clone();
        tasks.update(cx, |tasks, cx| tasks.select(SPAN, cx));
    });
    app.press("shift-right");
    assert_eq!(days(&mut app), shifted(1));
    app.press("shift-down");
    assert_eq!(days(&mut app), shifted(8));
    app.press("shift-up");
    app.press("shift-left");
    assert_eq!(days(&mut app), shifted(0));

    // By the week it works alike.
    app.press("w");
    app.settle();
    assert!(app.is_shown(("calendar-task", SPAN.0)));
    app.press("shift-right");
    assert_eq!(days(&mut app), shifted(1));
    app.press("shift-left");
    let bar = app.bounds(("calendar-task", SPAN.0));
    let day = app.bounds(("calendar-day", u64::from(due.day())));
    assert!(bar.size.width > day.size.width);
}

#[gpui_kit::test]
async fn a_bar_is_dragged_by_the_day_under_the_pointer(cx: &mut TestAppContext) {
    const LONG: TaskId = TaskId(219);
    let mut app = TestApp::open(cx).await;
    // Three days of one week, with a day in the middle to hold it by.
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |data, cx| {
            let dates = Dates {
                start: Some(Moment::new(TODAY + 10, 12, 0)),
                due: Some(Due::on(TODAY + 12)),
            };
            assert!(data.set_task_dates(LONG, dates));
            cx.notify();
        });
    });
    app.open_project();
    app.click("layout-calendar");
    app.settle();
    let days = |app: &mut TestApp| {
        let dates = dates(app, LONG);
        let (start, due) = (dates.start.expect("a start"), dates.due.expect("a date"));
        (start.day(), due.day())
    };
    let before = days(&mut app);
    let to = before.1 + 7;
    app.drag(("calendar-task", LONG.0), ("calendar-day", u64::from(to)));
    let after = days(&mut app);
    assert_eq!(after.1 - after.0, before.1 - before.0);
    // The pointer held the middle, which is where it was dropped.
    assert!(after.0 < to && to < after.1, "{before:?} {after:?} {to}");
}

#[gpui_kit::test]
async fn weeks_turn_and_today_leads_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project();
    app.click("layout-calendar");
    app.settle();
    let far = ("calendar-day", u64::from(TODAY + 10));
    assert!(app.is_shown(far));
    app.click("calendar-by-week");
    app.settle();
    assert!(!app.is_shown(far));
    assert!(app.is_shown(("calendar-day", u64::from(TODAY))));
    app.press("pagedown");
    app.settle();
    assert!(!app.is_shown(("calendar-day", u64::from(TODAY))));
    app.click("calendar-today");
    app.settle();
    assert!(app.is_shown(("calendar-day", u64::from(TODAY))));
    app.click("calendar-by-month");
    app.settle();
    assert!(app.is_shown(far));
}

#[gpui_kit::test]
async fn a_private_task_stays_with_its_owner(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(Scope::Project(PRIVATE));
    app.press("c");
    app.settle();
    app.input("Beli kado ibu");
    app.press("enter");
    app.settle();
    let made = app.data(|data| {
        let task = data.tasks().find(|task| &*task.title == "Beli kado ibu");
        let task = task.expect("it was made");
        assert_eq!((task.project, task.owner), (PRIVATE, data.me()));
        task.id
    });
    let count = app.tasks(TasksView::shown).len();
    app.open_scope(Scope::Mine);
    assert!(app.tasks(TasksView::shown).contains(&made));

    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_task(made, true, window, cx));
    });
    app.settle();
    // Neither helpers, nor sharing, nor someone to mention.
    assert!(!app.is_shown("task-helpers"));
    assert!(!app.is_shown("mention"));
    app.press("a");
    app.press("f");
    app.press("h");
    app.settle();
    assert_eq!(app.task(made, |task| task.helpers().count()), 0);
    assert!(count > 1);
}

#[gpui_kit::test]
async fn my_tasks_have_a_board_and_an_order(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_scope(Scope::Mine);
    assert!(app.is_shown("task-sort"));
    let listed = app.tasks(TasksView::shown).len();
    app.click("layout-board");
    app.settle();
    assert_eq!(app.tasks(TasksView::layout), Layout::Board);
    assert!(listed > 0);
    let first = app.tasks(TasksView::shown)[0];
    let before = app.task(first, |task| task.status);
    app.press("down");
    app.press("shift-right");
    let moved = app.selected().expect("a selection");
    assert_ne!(app.task(moved, |task| task.status), before);
}

#[gpui_kit::test]
async fn a_menu_closes_when_the_panel_under_it_scrolls(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let by = |y: f32| ScrollDelta::Pixels(point(px(0.), px(y)));
    // Without a key the button opens its menu.
    for key in ["s", "d", "t", ""] {
        // Escape closes what is in front: the menu, or the panel without one.
        for (moves, is_open) in [(0., true), (-30., false)] {
            app.open_details(TASK);
            app.scroll_to("task-status");
            let before = app.bounds("task-status");
            if key.is_empty() {
                app.click("task-status");
            } else {
                app.press(key);
            }
            app.settle();
            app.step(|window, cx| window.scroll("task-status", by(moves), cx));
            app.settle();
            assert_eq!(app.bounds("task-status") == before, is_open, "{key}");
            app.press("escape");
            app.settle();
            assert_eq!(app.is_shown("task-details"), is_open, "{key}, {moves}");
        }
    }
}
