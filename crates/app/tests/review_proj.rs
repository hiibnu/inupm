//! What people have open and half done when a project is put away, in the real
//! interface.

#[expect(dead_code, reason = "this file needs only a part of it")]
mod common;

use common::TestApp;
use gpui_kit::{Focusable, TestAppContext, component::WindowExt};
use inupm::Shell;
use inupm_domain::{DocHome, ProjectId, Relation, Scope, TaskId, Workspace};
use inupm_tasks::TaskAction;

const PORTAL: ProjectId = ProjectId(1);
const SITE: ProjectId = ProjectId(2);
/// A task of the portal with steps and comments.
const SEARCH: TaskId = TaskId(214);
/// Stands alone in the portal.
const PLAIN: TaskId = TaskId(218);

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
