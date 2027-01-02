//! What people have open and half done when a project is put away, in the real
//! interface.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{
    Focusable, ScrollDelta, TestAppContext, component::WindowExt, point, px, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{DocHome, ProjectId, Relation, Repeat, Scope, TaskId, TaskStatus, Workspace};
use inupm_tasks::TaskAction;
use inupm_ui::cmd;

const PORTAL: ProjectId = ProjectId(1);
const SITE: ProjectId = ProjectId(2);
/// A task of the portal with steps and comments.
const SEARCH: TaskId = TaskId(214);
/// Stands alone in the portal.
const PLAIN: TaskId = TaskId(218);
/// Has a start and an end.
const DATED: TaskId = TaskId(212);

impl TestApp<'_> {
    fn shell(
        &mut self,
        act: impl FnOnce(&mut Shell, &mut gpui_kit::Window, &mut gpui_kit::Context<Shell>),
    ) {
        let shell = self.shell.clone();
        self.step(|window, cx| shell.update(cx, |shell, cx| act(shell, window, cx)));
        self.settle();
    }

    /// Changes the data as another window would.
    fn elsewhere<R>(&mut self, change: impl FnOnce(&mut Workspace) -> R) -> R {
        let result = self.workspace.update(self.cx, |data, cx| {
            cx.notify();
            change(data)
        });
        self.settle();
        result
    }

    fn archive(&mut self, id: ProjectId) {
        assert!(self.elsewhere(|data| data.set_project_archived(id, true)));
    }

    fn has_dialog(&mut self) -> bool {
        self.step(WindowExt::has_active_dialog)
    }

    fn titled(&mut self, title: &str) -> Option<(TaskId, ProjectId)> {
        self.data(|data| {
            let mut tasks = data.tasks();
            let task = tasks.find(|task| &*task.title == title)?;
            Some((task.id, task.project))
        })
    }

    fn notices(&mut self) -> usize {
        self.step(|window, cx| window.notifications(cx).len())
    }

    fn is_page_focused(&mut self) -> bool {
        let page = self
            .shell
            .read_with(self.cx, |shell, _| shell.tasks().cloned());
        let page = page.expect("the page of a project");
        self.step(|window, cx| page.focus_handle(cx).is_focused(window))
    }

    /// Brings the keyboard to a step of the task in the panel.
    fn focus_step(&mut self, id: u64) {
        for _ in 0..150 {
            let is_there = self.step(|window, _| {
                let step = window.try_find(("step", id));
                step.is_some_and(|step| step.focused() == Some(true))
            });
            if is_there {
                return;
            }
            self.press("tab");
        }
        panic!("the keyboard never gets to the step {id}");
    }

    /// Opens the page of the portal with a task selected.
    fn select(&mut self, task: TaskId) {
        self.shell(|shell, window, cx| {
            shell.open_tasks(Scope::Project(PORTAL), window, cx);
        });
        self.shell(|shell, window, cx| {
            let tasks = shell.tasks().expect("the page of the project").clone();
            tasks.update(cx, |tasks, cx| tasks.select(task, cx));
            tasks.focus_handle(cx).focus(window, cx);
        });
    }
}

#[gpui_kit::test]
async fn a_new_task_waits_for_another_project_when_its_own_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(|shell, window, cx| shell.new_task_in(Some(PORTAL), window, cx));
    app.input("Hitung ulang rak");
    app.archive(PORTAL);
    app.press("enter");
    app.settle();
    assert!(app.has_dialog(), "what was typed would be lost");
    assert!(app.is_shown("project-closed"));
    // The site is the first one that is still open.
    app.click("new-task-project");
    app.pick(1);
    assert!(!app.is_shown("project-closed"));
    app.click("create-task");
    assert!(!app.has_dialog());
    let made = app.titled("Hitung ulang rak").expect("a new task");
    assert_eq!(made.1, SITE);
}

#[gpui_kit::test]
async fn a_task_from_a_line_stays_whole_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let doc = app.elsewhere(|data| {
        let home = DocHome::Channel(inupm_domain::ConversationId(1));
        data.create_doc(home, "Catatan", "- [ ] Pesan label baru")
    });
    let doc = doc.expect("a title");
    app.shell(|shell, window, cx| shell.open_doc(doc, window, cx));
    app.press("down");
    app.press("t");
    app.settle();
    app.click("create-task");
    let (id, project) = app.titled("Pesan label baru").expect("a new task");
    let body =
        |app: &mut TestApp| app.data(|data| data.doc(doc).expect("it is there").body().to_string());
    let noted = body(&mut app);
    assert!(noted.contains('('), "{noted}");
    app.archive(project);
    app.click("undo-create");
    assert!(app.data(|data| data.task(id).is_some()));
    assert_eq!(body(&mut app), noted);
    assert_eq!(app.notices(), 1);
}

#[gpui_kit::test]
async fn taking_a_copy_back_says_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(PLAIN);
    app.shell(|shell, window, cx| shell.act_on_task(PLAIN, TaskAction::Duplicate, window, cx));
    let tasks = app
        .shell
        .read_with(app.cx, |shell, _| shell.tasks().cloned());
    let tasks = tasks.expect("the page");
    let copy = tasks.read_with(app.cx, |tasks, _| tasks.selected());
    assert_ne!(copy, Some(PLAIN));
    app.archive(PORTAL);
    app.click("undo-duplicate");
    assert_eq!(app.notices(), 1);
    let now = tasks.read_with(app.cx, |tasks, _| tasks.selected());
    assert_eq!(now, copy);
}

#[gpui_kit::test]
async fn what_is_open_for_a_task_closes_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    for key in ["s", "d", "t"] {
        app.select(SEARCH);
        app.press(key);
        app.settle();
        assert!(!app.is_page_focused(), "{key} opens something");
        app.archive(PORTAL);
        assert!(app.is_page_focused(), "{key}");
        assert!(app.elsewhere(|data| data.set_project_archived(PORTAL, false)));
    }
}

#[gpui_kit::test]
async fn a_link_to_a_task_that_was_put_away_offers_nothing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let other = app.data(|data| {
        let mut tasks = data.tasks();
        let other = tasks.find(|task| task.project == SITE && data.relations(task.id).is_empty());
        other.expect("one").id
    });
    let related = app.elsewhere(|data| data.set_relation(other, PLAIN, Some(Relation::Related)));
    assert!(related.is_ok());
    app.shell(|shell, window, cx| shell.open_task(other, true, window, cx));
    assert!(app.is_shown(("remove-relation", PLAIN.0)));
    app.archive(PORTAL);
    assert!(app.is_shown(("relation", PLAIN.0)));
    assert!(!app.is_shown(("remove-relation", PLAIN.0)));
}

#[gpui_kit::test]
async fn a_calendar_of_the_panel_closes_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(SEARCH);
    app.shell(|shell, window, cx| shell.open_task(SEARCH, true, window, cx));
    // The last entry but two of the dates leads to the calendar.
    app.click("task-due");
    app.press("up");
    app.press("up");
    app.press("up");
    app.press("enter");
    app.settle();
    let due = app.data(|data| data.task(SEARCH).expect("there").due);
    app.archive(PORTAL);
    // Nothing is in front of the panel any more.
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("task-details"));
    assert_eq!(app.data(|data| data.task(SEARCH).expect("there").due), due);
}

#[gpui_kit::test]
async fn a_dialog_says_when_the_project_of_its_task_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let key = app.data(|data| {
        let mut tasks = data.tasks();
        let other = tasks.find(|task| task.project == SITE);
        other.expect("one").key.to_string()
    });
    app.select(PLAIN);
    app.press("r");
    app.settle();
    app.input(&key);
    app.settle();
    app.archive(PORTAL);
    app.press("enter");
    app.settle();
    assert_eq!(app.notices(), 1);
    assert!(app.data(|data| data.relations(PLAIN).is_empty()));

    assert!(app.elsewhere(|data| data.set_project_archived(PORTAL, false)));
    app.press("h");
    app.settle();
    app.input("Rani");
    app.settle();
    app.press("enter");
    app.archive(PORTAL);
    app.press("enter");
    app.settle();
    assert!(!app.has_dialog());
    assert_eq!(app.notices(), 1);
    let helpers = app.data(|data| data.task(PLAIN).expect("there").helpers().count());
    assert_eq!(helpers, 0);
}

#[gpui_kit::test]
async fn taking_a_link_back_says_when_a_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let (other, key) = app.data(|data| {
        let mut tasks = data.tasks();
        let other = tasks.find(|task| task.project == SITE).expect("one");
        (other.id, other.key.to_string())
    });
    app.select(PLAIN);
    app.press("r");
    app.settle();
    app.input(&key);
    app.settle();
    app.press("enter");
    app.settle();
    let relation = app.data(|data| data.relation(PLAIN, other));
    assert!(relation.is_some());
    app.archive(SITE);
    app.click("undo-relation");
    assert_eq!(app.notices(), 1);
    assert_eq!(app.data(|data| data.relation(PLAIN, other)), relation);
}

/// Archives the project and takes the last change back, which says why it
/// cannot and leaves the task alone.
fn stays_with_a_reason(app: &mut TestApp, undo: &'static str, task: TaskId) {
    app.archive(PORTAL);
    let before = app.data(|data| format!("{:?}", data.task(task)));
    app.click(undo);
    app.settle();
    assert_eq!(app.notices(), 1, "{undo}");
    assert!(!app.is_shown(undo));
    assert_eq!(
        app.data(|data| format!("{:?}", data.task(task))),
        before,
        "{undo}"
    );
}

#[gpui_kit::test]
async fn taking_a_move_of_a_step_back_says_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(SEARCH);
    app.shell(|shell, window, cx| shell.open_task(SEARCH, true, window, cx));
    app.focus_step(21404);
    app.press("alt-up");
    app.settle();
    stays_with_a_reason(&mut app, "undo-move-step", SEARCH);
}

#[gpui_kit::test]
async fn taking_a_task_from_a_step_back_says_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(SEARCH);
    app.shell(|shell, window, cx| shell.open_task(SEARCH, true, window, cx));
    let row = ("step-row", 21403_u64);
    let is_inside = (0..40).any(|_| {
        let is_inside = app.step(|window, cx| {
            let panel = window.find("task-details").bounds();
            let row = window.find(row).bounds();
            let is_inside = row.top() >= panel.top() && row.bottom() <= panel.bottom();
            if !is_inside {
                let by = ScrollDelta::Pixels(point(px(0.), px(-60.)));
                window.scroll("task-details", by, cx);
            }
            is_inside
        });
        app.settle();
        is_inside
    });
    assert!(is_inside);
    app.step(|window, cx| window.right_click(row, cx));
    app.settle();
    // After the text, the places, the person, and the date.
    app.pick(5);
    assert!(app.data(|data| data.task(SEARCH).expect("there").steps.len() == 3));
    stays_with_a_reason(&mut app, "undo-step-task", SEARCH);
}

#[gpui_kit::test]
async fn taking_a_person_of_a_step_back_says_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(SEARCH);
    app.shell(|shell, window, cx| shell.open_task(SEARCH, true, window, cx));
    app.focus_step(21402);
    app.press("a");
    app.settle();
    app.pick(2);
    stays_with_a_reason(&mut app, "undo-step-detail", SEARCH);
}

#[gpui_kit::test]
async fn taking_a_drop_on_a_tag_back_says_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(SEARCH);
    app.click("layout-board");
    app.settle();
    app.click("task-grouping");
    app.settle();
    // Status, owner, priority, tag.
    app.pick(4);
    let tagged = app.data(|data| {
        let mut tasks = data.tasks().filter(|task| task.project == PORTAL);
        tasks
            .find(|task| !data.tags_on(task).is_empty())
            .map(|it| it.id)
    });
    let tagged = tagged.expect("a task with a tag");
    let others = (0..6_usize).find(|column| {
        app.step(|window, cx| {
            let is_there = window.try_find(("card", tagged.0)).is_some()
                && window.try_find(("board-column", *column)).is_some();
            if is_there {
                window.drag_to(("card", tagged.0), ("board-column", *column), cx);
            }
        });
        app.settle();
        app.is_shown("undo-untag")
    });
    assert!(others.is_some(), "a drop takes a tag off");
    stays_with_a_reason(&mut app, "undo-untag", tagged);
}

#[gpui_kit::test]
async fn taking_a_template_back_says_when_its_project_is_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(SEARCH);
    app.shell(|shell, window, cx| {
        shell.act_on_task(SEARCH, TaskAction::SaveAsTemplate, window, cx);
    });
    app.press(cmd!("a"));
    app.input("Pencarian rak");
    app.press("enter");
    app.settle();
    let templates = app.data(|data| data.templates(PORTAL).count());
    stays_with_a_reason(&mut app, "undo-save-template", SEARCH);
    assert_eq!(app.data(|data| data.templates(PORTAL).count()), templates);
}

#[gpui_kit::test]
async fn taking_a_template_back_gives_a_reason_without_its_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.select(SEARCH);
    app.shell(|shell, window, cx| {
        shell.act_on_task(SEARCH, TaskAction::SaveAsTemplate, window, cx);
    });
    app.press(cmd!("a"));
    app.input("Pencarian rak");
    app.press("enter");
    app.settle();
    let templates = app.data(|data| data.templates(PORTAL).count());
    assert!(app.elsewhere(|data| data.move_to_project(SEARCH, SITE).is_some()));
    app.archive(PORTAL);
    app.click("undo-save-template");
    app.settle();
    assert_eq!(app.notices(), 1);
    assert!(!app.is_shown("undo-save-template"));
    assert_eq!(app.data(|data| data.templates(PORTAL).count()), templates);
}

#[gpui_kit::test]
async fn opening_a_task_again_says_when_only_it_was_put_away(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.elsewhere(|data| data.set_task_repeat(PLAIN, Some(Repeat::Daily)));
    app.elsewhere(|data| data.set_task_status(PLAIN, TaskStatus::Done));
    assert!(app.is_shown("undo-repeat"));
    let next = app.data(|data| data.repeats().last().map(|made| made.next));
    let next = next.expect("the next one");
    app.elsewhere(|data| data.move_to_project(next, SITE));
    stays_with_a_reason(&mut app, "undo-repeat", PLAIN);
}

#[gpui_kit::test]
async fn a_menu_beside_a_row_closes_when_the_list_scrolls(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let list = ("layout-list", ("task", SEARCH.0));
    for (layout, area) in [list, ("layout-timeline", ("timeline-bar", DATED.0))] {
        for delta in [point(px(0.), px(-40.)), point(px(-40.), px(0.))] {
            app.select(SEARCH);
            app.click(layout);
            app.settle();
            app.press("s");
            app.settle();
            assert!(!app.is_page_focused(), "a menu is open");
            app.step(|window, cx| window.scroll(area, ScrollDelta::Pixels(delta), cx));
            app.settle();
            assert!(app.is_page_focused(), "{layout}, {delta:?}");
        }
    }
}
