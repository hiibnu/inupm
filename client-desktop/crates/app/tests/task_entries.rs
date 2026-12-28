//! Changing the steps and comments of a task in its panel.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Pixels, Point, ScrollDelta,
    TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, point, px, size,
    test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{Task, TaskId, Workspace, mock};
use inupm_tasks::Scope;
use inupm_ui::cmd;

/// Has four steps, and three comments of which the last is one's own.
const TASK: TaskId = TaskId(214);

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

    fn bounds(&mut self, id: impl Into<ElementId>) -> Bounds<Pixels> {
        let id = id.into();
        self.step(|window, _| window.find(id).bounds())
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

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn task<R>(&mut self, read: impl FnOnce(&Task) -> R) -> R {
        self.data(|data| read(data.task(TASK).expect("it exists")))
    }

    fn steps(&mut self) -> Vec<String> {
        self.task(|task| {
            task.steps
                .iter()
                .map(|step| step.text.to_string())
                .collect()
        })
    }

    fn comments(&mut self) -> Vec<String> {
        let read = |task: &Task| task.comments.iter().map(|it| it.body.to_string()).collect();
        self.task(read)
    }

    fn show(&mut self, id: TaskId) {
        let shell = self.shell.clone();
        // A page without a field for messages.
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_tasks(Scope::Mine, window, cx));
        });
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_task(id, true, window, cx));
        });
        self.settle();
    }

    /// Opens the menu of a step or comment, and chooses the item at `place`,
    /// counted from one.
    fn choose(&mut self, target: impl Into<ElementId>, place: usize) {
        let target = target.into();
        self.scroll_to(target.clone());
        self.step(|window, cx| window.right_click(target, cx));
        // The pointer would choose an item of its own.
        self.step(|window, cx| window.hover("settings", cx));
        for _ in 0..place {
            self.press("down");
        }
        self.press("enter");
        self.settle();
    }

    fn has_keyboard(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| {
            let element = window.try_find(id);
            element.is_some_and(|element| element.focused() == Some(true))
        })
    }

    fn assert_field_in_view(&mut self) {
        let (view, field) = (self.bounds("task-details"), self.bounds("step-editor"));
        assert!(field.top() >= view.top() && field.bottom() <= view.bottom());
    }

    /// Leaves the keyboard on a step, after its text was changed.
    fn rest_on(&mut self, id: u64) {
        self.choose(("step-row", id), EDIT_STEP);
        self.press("enter");
        self.settle();
    }

    /// Clicks into the text of the comment field, above its buttons.
    fn click_comment(&mut self) {
        let at = point(px(40.), px(20.));
        self.step(|window, cx| window.click_at("composer", at, cx));
    }
}

/// Places in the menus.
const EDIT_STEP: usize = 1;
const DELETE_COMMENT: usize = 4;

const SECOND: u64 = 21402;
const LAST: u64 = 21404;
const MINE: u64 = 21403;

#[gpui_kit::test]
async fn a_step_is_changed_from_its_menu(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    app.choose(("step-row", SECOND), EDIT_STEP);
    app.input(" saja");
    app.press("enter");
    app.settle();
    assert_eq!(app.steps()[1], "Hasil muncul setelah dua huruf saja");
    assert!(!app.is_shown("step-editor"));

    // The keyboard is back on the step.
    app.press("space");
    assert!(!app.task(|task| task.steps[1].is_done));
    app.press("e");
    app.input("x");
    app.press("escape");
    app.settle();
    assert_eq!(app.steps()[1], "Hasil muncul setelah dua huruf saja");
}

#[gpui_kit::test]
async fn the_box_of_a_step_toggles_once(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    app.scroll_to(("step", LAST));
    app.click(("step", LAST));
    assert!(app.task(|task| task.steps[3].is_done));
    app.rest_on(LAST);
    app.press("tab");
    app.press("space");
    assert!(!app.task(|task| task.steps[3].is_done));
}

#[gpui_kit::test]
async fn a_blank_step_keeps_its_text(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    let before = app.steps();
    app.choose(("step-row", SECOND), EDIT_STEP);
    app.press(cmd!("a"));
    app.press("backspace");
    app.press("enter");
    assert_eq!(app.steps(), before);
}

#[gpui_kit::test]
async fn a_changed_step_is_kept_when_the_panel_shows_another_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    app.choose(("step-row", SECOND), EDIT_STEP);
    app.input(" saja");
    app.show(TaskId(209));
    assert!(app.steps()[1].ends_with(" saja"));
}

#[gpui_kit::test]
async fn leaving_the_field_of_a_step_saves_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.step(|window, _| window.activate_window());
    app.show(TASK);
    app.choose(("step-row", SECOND), EDIT_STEP);
    app.input(" saja");
    app.click_comment();
    app.settle();
    assert!(app.steps()[1].ends_with(" saja"));
    assert!(!app.is_shown("step-editor"));
}

#[gpui_kit::test]
async fn deleted_steps_come_back_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    let before = app.steps();
    app.rest_on(SECOND);
    app.press("backspace");
    app.settle();
    assert_eq!(app.steps().len(), 3);
    assert!(app.data(|data| data.task(TASK).is_some()));
    app.click("undo-delete-step");
    app.settle();
    assert_eq!(app.steps(), before);

    // The next step has the keyboard, so the key deletes that one and never
    // the whole task.
    app.rest_on(LAST);
    for left in [3, 2, 1, 0, 0] {
        app.press("backspace");
        app.settle();
        assert_eq!(app.steps().len(), left);
        assert!(app.data(|data| data.task(TASK).is_some()));
    }
}

#[gpui_kit::test]
async fn ones_own_comment_is_changed(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    app.click_comment();
    app.press("up");
    app.settle();
    assert!(app.is_shown("message-editor"));
    app.input(" Ambil saja.");
    // It waits while another task is open.
    app.show(TaskId(209));
    app.show(TASK);
    app.click_comment();
    app.press("up");
    app.press(cmd!("enter"));
    app.settle();
    let last = app.task(|task| task.comments[2].clone());
    assert!(last.body.ends_with("gudang. Ambil saja."), "{}", last.body);
    assert!(last.is_edited);
    assert!(!app.is_shown("message-editor"));
}

#[gpui_kit::test]
async fn the_field_of_a_comment_is_in_view(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    app.click_comment();
    app.press("up");
    app.settle();
    let view = app.bounds("task-details");
    let save = app.bounds("save-edit");
    assert!(save.top() >= view.top() && save.bottom() <= view.bottom());
}

#[gpui_kit::test]
async fn a_deleted_comment_comes_back_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    let before = app.comments();
    app.choose(("comment", MINE), DELETE_COMMENT);
    assert_eq!(app.comments(), before[..2]);
    app.click("undo-delete-comment");
    app.settle();
    assert_eq!(app.comments(), before);
}

#[gpui_kit::test]
async fn keys_on_someone_elses_comment_change_nothing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    let before = app.comments();
    app.click_comment();
    while !app.has_keyboard(("comment-more", 21401_u64)) {
        app.press("shift-tab");
    }
    app.press("enter");
    app.settle();
    // It offers only replying and copying, so the place of deleting is not there.
    app.step(|window, cx| window.hover("settings", cx));
    for _ in 0..DELETE_COMMENT {
        app.press("down");
    }
    app.press("enter");
    app.settle();
    let copied = app.step(|_, cx| cx.read_from_clipboard().and_then(|it| it.text()));
    assert_eq!(copied.as_ref(), Some(&before[0]));
    app.press("backspace");
    app.press("e");
    app.settle();
    assert_eq!(app.comments(), before);
    assert!(app.data(|data| data.task(TASK).is_some()));
    assert!(!app.is_shown("message-editor"));
}

#[gpui_kit::test]
async fn escape_keeps_the_old_step_after_a_look_at_another_application(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.step(|window, _| window.activate_window());
    app.show(TASK);
    let before = app.steps();
    app.choose(("step-row", SECOND), EDIT_STEP);
    app.input(" salah");
    VisualTestContext::from_window(app.window, app.cx).deactivate_window();
    app.settle();
    assert_eq!(app.steps(), before);
    app.step(|window, _| window.activate_window());
    app.settle();
    app.press("escape");
    app.settle();
    assert_eq!(app.steps(), before);
    assert!(!app.is_shown("step-editor"));
}

#[gpui_kit::test]
async fn keys_act_on_the_entry_that_was_clicked(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    let before = app.steps();
    app.rest_on(SECOND);
    app.scroll_to(("step", LAST));
    app.click(("step", LAST));
    app.press("backspace");
    app.settle();
    assert_eq!(app.steps(), before[..3]);

    // Its menu gives the keyboard back to it as well.
    app.scroll_to(("step-more", SECOND));
    app.click(("step-more", SECOND));
    app.settle();
    app.press("escape");
    app.settle();
    app.press("backspace");
    app.settle();
    assert_eq!(app.steps(), [&*before[0], &*before[2]]);

    app.scroll_to(("comment", MINE));
    app.click(("comment-more", MINE));
    app.settle();
    app.press("escape");
    app.settle();
    app.press("backspace");
    app.settle();
    assert_eq!(app.comments().len(), 2);
    assert!(app.data(|data| data.task(TASK).is_some()));
}

#[gpui_kit::test]
async fn the_field_of_a_step_scrolls_into_view(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show(TASK);
    let workspace = app.workspace.clone();
    app.step(|_, cx| {
        workspace.update(cx, |data, cx| {
            for ix in 0..30 {
                assert!(data.add_step(TASK, &format!("Langkah {ix}")));
            }
            cx.notify();
        });
    });
    app.rest_on(SECOND);
    for _ in 0..50 {
        app.press("tab");
    }
    app.press("e");
    app.settle();
    app.assert_field_in_view();

    // Also above the step that had the keyboard.
    app.press("enter");
    for _ in 0..50 {
        app.press("shift-tab");
    }
    app.press("e");
    app.settle();
    app.assert_field_in_view();
}

#[gpui_kit::test]
async fn returning_with_a_click_elsewhere_saves_the_step(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.step(|window, _| window.activate_window());
    app.show(TASK);
    app.choose(("step-row", SECOND), EDIT_STEP);
    app.input(" saja");
    VisualTestContext::from_window(app.window, app.cx).deactivate_window();
    app.settle();
    // No frame is drawn between the two.
    let at = point(px(40.), px(20.));
    app.step(|window, cx| {
        window.activate_window();
        window.click_at("composer", at, cx);
    });
    app.settle();
    assert!(app.steps()[1].ends_with(" saja"));
    assert!(!app.is_shown("step-editor"));
}
