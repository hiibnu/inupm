//! Subtasks, tags, and the history of a task in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Focusable, Pixels, Point,
    ScrollDelta, TestAppContext, Window, WindowBounds, WindowOptions, point, px, size,
    test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{ProjectId, TagId, Task, TaskId, Workspace, mock};
use inupm_tasks::{Layout, Scope};

/// Has subtasks, two tags, steps, and a history.
const WHOLE: TaskId = TaskId(214);
/// Part of [`WHOLE`].
const PART: TaskId = TaskId(199);
/// Has no tags and no subtasks.
const PLAIN: TaskId = TaskId(218);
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

    fn assert_tools_fit(&mut self, width: f32, text: f32) {
        let edge = self.bounds("new-task-button").right();
        let last = self.bounds("task-sort").right();
        assert!(last <= edge + px(1.), "{last} > {edge} at {width}, {text}");
        assert!(self.bounds("task-search").size.width >= px(7. * text));
    }

    /// Puts tags on a task, making those that do not exist.
    fn tag(&mut self, id: TaskId, names: &[&str]) {
        let workspace = self.workspace.clone();
        self.step(|_, cx| {
            workspace.update(cx, |data, cx| {
                for name in names {
                    let tag = data.tag_named(name).expect("a good name");
                    assert!(data.set_tagged(id, tag, true));
                }
                cx.notify();
            });
        });
        self.settle();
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

#[gpui_kit::test]
async fn subtasks_are_added_one_after_another(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    app.scroll_to("new-subtask");
    app.click("new-subtask");
    for title in ["Satu", "Dua"] {
        app.input(title);
        app.press("enter");
    }
    app.press("enter");
    let parts = app.parts(PLAIN);
    assert_eq!(parts.len(), 2);
    assert_eq!(app.task(parts[1], |task| task.title.to_string()), "Dua");
    assert!(app.shown_rows().contains(&parts[0]));
    assert_eq!(app.shown_task(), Some(PLAIN));
}

#[gpui_kit::test]
async fn a_subtask_opens_and_leads_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(WHOLE);
    app.scroll_to(("subtask", PART.0));
    app.click(("subtask", PART.0));
    app.settle();
    assert_eq!(app.shown_task(), Some(PART));
    assert_eq!(app.selected(), Some(PART));
    assert!(!app.is_shown("task-subtasks"));

    app.scroll_to("go-to-parent");
    app.click("go-to-parent");
    app.settle();
    assert_eq!(app.shown_task(), Some(WHOLE));
    assert_eq!(app.selected(), Some(WHOLE));
}

#[gpui_kit::test]
async fn a_half_typed_subtask_waits_for_its_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    app.scroll_to("new-subtask");
    app.click("new-subtask");
    app.input("setengah");
    app.click(("task", 216_u64));
    app.settle();
    assert_ne!(app.shown_task(), Some(PLAIN));
    app.click(("task", PLAIN.0));
    app.settle();
    app.scroll_to("new-subtask");
    app.click("new-subtask");
    app.press("enter");
    let parts = app.parts(PLAIN);
    assert_eq!(
        app.task(parts[0], |task| task.title.to_string()),
        "setengah"
    );
}

#[gpui_kit::test]
async fn tags_are_made_and_taken_off_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    app.press("t");
    app.settle();
    assert!(app.is_shown("tag-picker"));
    app.input("Musim hujan");
    app.press("enter");
    app.input("lapang");
    app.press("enter");
    assert_eq!(app.tag_names(PLAIN), ["Musim hujan", "Lapangan"]);
    // The row is still active, so the same key takes the tag off again.
    app.press("enter");
    assert_eq!(app.tag_names(PLAIN), ["Musim hujan"]);

    app.press("escape");
    app.settle();
    assert!(!app.is_shown("tag-picker"));
    assert_eq!(app.shown_task(), Some(PLAIN));
    // The keyboard is back in the panel, where letters are shortcuts.
    app.press("t");
    app.settle();
    assert!(app.is_shown("tag-picker"));
}

#[gpui_kit::test]
async fn a_tag_that_is_too_long_is_not_made(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    app.press("t");
    app.input(&"panjang".repeat(4));
    app.press("enter");
    assert_eq!(app.tag_names(PLAIN), [""; 0]);
    assert!(app.is_shown("tag-picker"));
}

#[gpui_kit::test]
async fn tags_open_from_the_selected_row_and_its_card(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project();
    for layout in [Layout::List, Layout::Board] {
        let tasks = app
            .shell
            .read_with(app.cx, |shell, _| shell.tasks().cloned())
            .expect("a page of tasks");
        app.step(|_, cx| {
            tasks.update(cx, |tasks, cx| {
                tasks.set_layout(layout, cx);
                tasks.select(PLAIN, cx);
            });
        });
        app.step(|window, cx| tasks.focus_handle(cx).focus(window, cx));
        app.settle();
        app.press("t");
        app.settle();
        assert!(app.is_shown("tag-picker"));
        app.press("escape");
        app.settle();
        assert!(!app.is_shown("tag-picker"));
    }
}

#[gpui_kit::test]
async fn the_page_narrows_to_one_tag(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project();
    let before = app.shown_rows().len();
    app.click("task-tag-filter");
    app.settle();
    // "Semua tag", "Data", "Desain", then "Lapangan".
    app.step(|window, cx| window.hover("settings", cx));
    for _ in 0..4 {
        app.press("down");
    }
    app.press("enter");
    app.settle();
    let shown = app.shown_rows();
    assert!(!shown.is_empty() && shown.len() < before);
    for id in shown {
        assert!(app.data(|data| {
            let task = data.task(id).expect("it exists");
            data.tags_on(task).contains(&FIELD_TAG)
        }));
    }
}

#[gpui_kit::test]
async fn a_new_task_takes_tags(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project();
    app.press("c");
    app.input("Pesan rak");
    app.click("new-task-tags");
    app.settle();
    app.input("Rak");
    app.press("enter");
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("tag-picker"));
    // Escape closed the list, not the form.
    app.click("create-task");
    app.settle();
    let id = app.selected().expect("the new task");
    assert_eq!(app.tag_names(id), ["Rak"]);
}

#[gpui_kit::test]
async fn the_history_unfolds_in_two_steps(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |data, cx| {
            for step in 0..12 {
                assert!(data.add_step(PLAIN, &format!("Langkah {step}")));
            }
            cx.notify();
        });
    });
    app.scroll_to("toggle-history");
    assert!(!app.is_shown("all-history"));
    app.click("toggle-history");
    app.settle();
    app.scroll_to("all-history");
    app.click("all-history");
    app.settle();
    assert!(!app.is_shown("all-history"));
    app.scroll_to("toggle-history");
    app.click("toggle-history");
    app.settle();
    app.click("toggle-history");
    app.settle();
    assert!(app.is_shown("all-history"));
}

#[gpui_kit::test]
async fn a_name_typed_in_full_is_the_one_that_enter_takes(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.tag(PLAIN, &["Big data"]);
    app.open_details(PLAIN);
    app.press("t");
    app.input("data");
    app.press("enter");
    assert_eq!(app.tag_names(PLAIN), ["Big data", "Data"]);
}

#[gpui_kit::test]
async fn a_tag_without_letters_is_found_again(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    app.press("t");
    app.input("!!");
    app.press("enter");
    assert_eq!(app.tag_names(PLAIN), ["!!"]);
    app.input("!!");
    app.press("enter");
    assert_eq!(app.tag_names(PLAIN), [""; 0]);
}

#[gpui_kit::test]
async fn the_tag_button_closes_its_own_list(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    for is_open in [true, false, true, false] {
        app.click("task-tags");
        app.settle();
        assert_eq!(app.is_shown("tag-picker"), is_open);
    }
    app.press("c");
    app.settle();
    for is_open in [true, false, true, false] {
        app.click("new-task-tags");
        app.settle();
        assert_eq!(app.is_shown("tag-picker"), is_open);
    }
}

#[gpui_kit::test]
async fn long_tags_stay_inside_the_panel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let names = [
        "Perlengkapan gudang timu",
        "Koordinasi vendor cetak",
        "Lain",
    ];
    app.tag(PLAIN, &names);
    app.open_details(PLAIN);
    let (button, panel) = (app.bounds("task-tags"), app.bounds("task-details"));
    assert!(button.right() <= panel.right() - px(16.));
}

#[gpui_kit::test]
async fn the_tools_fit_at_every_width(cx: &mut TestAppContext) {
    for (width, text) in [1240., 1300., 1440., 1110., 1180., 1239., 960.]
        .into_iter()
        .flat_map(|width| [16., 18., 20.].map(|text| (width, text)))
    {
        for has_panel in [false, true] {
            // Below 1240 the panel lies over the page.
            if has_panel && width < 1240. {
                continue;
            }
            let mut app = TestApp::sized(width, cx).await;
            app.step(|_, cx| {
                gpui_kit::component::Theme::global_mut(cx).font_size = px(text);
                cx.refresh_windows();
            });
            app.tag(PLAIN, &["Aa perlengkapan gudang t"]);
            app.open_project();
            if has_panel {
                app.open_details(PLAIN);
            }
            // The choice of a tag, then of a person, narrows the search.
            app.settle();
            app.settle();
            let has_room = app.is_shown("task-tag-filter");
            assert_eq!(has_room, app.is_shown("task-owner-filter"));
            for filter in ["task-tag-filter", "task-owner-filter"] {
                app.settle();
                app.assert_tools_fit(width, text);
                if has_room {
                    app.click(filter);
                } else {
                    // One menu has them all. The person comes fourth, the tag
                    // last.
                    app.click("task-filter");
                    app.settle();
                    let is_tag = filter == "task-tag-filter";
                    for _ in 0..if is_tag { 5 } else { 4 } {
                        app.press("down");
                    }
                    app.press("right");
                }
                app.settle();
                app.step(|window, cx| window.hover("task-search", cx));
                for _ in 0..if has_room { 2 } else { 1 } {
                    app.press("down");
                }
                app.press("enter");
                app.settle();
            }
            app.settle();
            app.assert_tools_fit(width, text);
            assert_eq!(!has_room, app.is_shown("filter-chips"));
        }
    }
}

#[gpui_kit::test]
async fn new_capitals_replace_those_of_a_tag_that_was_taken_off(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(PLAIN);
    app.press("t");
    app.input("vip");
    app.press("enter");
    app.press("enter");
    app.input("VIP");
    app.press("enter");
    assert_eq!(app.tag_names(PLAIN), ["VIP"]);
}
