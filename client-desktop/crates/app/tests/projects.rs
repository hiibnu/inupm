//! Making projects, giving them another name, and putting them away, in the
//! real interface.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{
    TestAppContext,
    component::WindowExt,
    point, px,
    test::{ClickOptions, TestWindowExt},
};
use inupm::Shell;
use inupm_domain::{Access, GoalStatus, ProjectId, Scope, TaskId, TaskStatus, WorkspaceId};
use inupm_ui::cmd;

const PORTAL: ProjectId = ProjectId(1);
const SITE: ProjectId = ProjectId(2);
const AUDIT: ProjectId = ProjectId(3);
const PERSONAL: ProjectId = ProjectId(4);
/// A task of the portal with steps and comments.
const SEARCH: TaskId = TaskId(214);

/// The field for a comment on a task.
const COMMENT: &str = "composer";

/// Entries of the menu of a project that can be used, counted from the top.
const RENAME: usize = 1;
const SETTINGS: usize = 2;
const DETAILS: usize = 3;
const MEMBERS: usize = 4;
const ARCHIVE: usize = 5;

impl TestApp<'_> {
    fn shell(
        &mut self,
        act: impl FnOnce(&mut Shell, &mut gpui_kit::Window, &mut gpui_kit::Context<Shell>),
    ) {
        let shell = self.shell.clone();
        self.step(|window, cx| shell.update(cx, |shell, cx| act(shell, window, cx)));
        self.settle();
    }

    fn open_project(&mut self, id: ProjectId) {
        self.shell(|shell, window, cx| shell.open_tasks(Scope::Project(id), window, cx));
    }

    fn choose(&mut self, id: ProjectId, entry: usize) {
        self.open_menu(("project", id.0));
        self.pick(entry);
    }

    fn has_dialog(&mut self) -> bool {
        self.step(WindowExt::has_active_dialog)
    }

    /// The project with a name, if it is there.
    fn named(&mut self, name: &str) -> Option<(ProjectId, String)> {
        self.data(|data| {
            let mut projects = data.projects().into_iter();
            let project = projects.find(|project| &*project.name == name)?;
            Some((project.id, project.prefix.to_string()))
        })
    }

    fn is_open(&mut self, id: ProjectId) -> bool {
        self.data(|data| data.is_project_open(id))
    }

    fn look_up(&mut self, words: &str) {
        self.press(cmd!("k"));
        self.input(words);
        self.settle();
    }
}

#[gpui_kit::test]
async fn a_project_is_made_from_the_quick_switcher(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.look_up("proyek baru");
    app.press("enter");
    app.settle();
    app.input("Gudang Bekasi");
    app.press("enter");
    app.settle();
    assert!(!app.has_dialog());
    let (id, prefix) = app.named("Gudang Bekasi").expect("a new project");
    assert_eq!(prefix, "GB");
    assert!(app.is_shown(("project", id.0)));

    // It opens empty, and the first task belongs to it.
    app.click("first-task");
    app.input("Ukur rak");
    app.press("enter");
    app.settle();
    let keys = app.data(|data| {
        let tasks = data.tasks().filter(|task| task.project == id);
        tasks.map(|task| task.key.to_string()).collect::<Vec<_>>()
    });
    assert_eq!(keys, ["GB-1"]);
    assert!(!app.is_shown("first-task"));
}

#[gpui_kit::test]
async fn the_switcher_finds_a_new_channel_by_its_other_name(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    for words in ["kanal baru", "buat kanal"] {
        app.look_up(words);
        app.press("enter");
        app.settle();
        assert!(app.is_shown("channel-private"), "{words}");
        app.press("escape");
        app.settle();
    }
}

#[gpui_kit::test]
async fn the_sidebar_makes_a_project_with_a_prefix_of_its_own(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("projects-menu");
    app.pick(1);
    // Without a name nothing happens, and the keyboard is back in the field.
    app.press("enter");
    app.settle();
    assert!(app.has_dialog());
    app.input("Portal gerai");
    app.press("tab");
    app.press(cmd!("a"));
    app.input("pg");
    app.press("enter");
    app.settle();
    // The portal of the warehouse has it already.
    assert!(app.has_dialog() && app.named("Portal gerai").is_none());
    app.press(cmd!("a"));
    app.input("tk1");
    app.press("enter");
    app.settle();
    // It would read like the first task of TK.
    assert!(app.has_dialog() && app.named("Portal gerai").is_none());
    app.press(cmd!("a"));
    app.input("tko");
    app.press("enter");
    app.settle();
    assert!(!app.has_dialog());
    let made = app.named("Portal gerai").expect("a new project");
    assert_eq!(made.1, "TKO");
}

#[gpui_kit::test]
async fn a_prefix_someone_wrote_stays_when_the_name_goes_on(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_new_project);
    app.input("Toko");
    app.press("tab");
    app.press(cmd!("a"));
    app.input("TKO");
    app.press("shift-tab");
    app.press("end");
    app.input(" daring");
    app.press("enter");
    app.settle();
    let made = app.named("Toko daring").expect("a new project");
    assert_eq!(made.1, "TKO");
}

#[gpui_kit::test]
async fn a_project_gets_another_name(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.choose(SITE, RENAME);
    app.input("Situs publik");
    app.press("enter");
    app.settle();
    let renamed = Some((SITE, "SP".to_owned()));
    assert_eq!(app.named("Situs publik"), renamed);

    // Also from its settings, which stay open and refuse a name that is taken.
    app.choose(SITE, SETTINGS);
    app.click("rename-project");
    app.input("Portal gudang");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("confirm-name"));
    app.press(cmd!("a"));
    app.input("Situs lama");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("project-setup") && !app.is_shown("confirm-name"));
    assert!(app.named("Situs lama").is_some());
}

#[gpui_kit::test]
async fn an_archived_project_returns_with_undo_and_from_the_sidebar(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.choose(AUDIT, ARCHIVE);
    assert!(!app.is_open(AUDIT));
    assert!(!app.is_shown(("project", AUDIT.0)));
    app.click("undo-archive-project");
    assert!(app.is_open(AUDIT) && app.is_shown(("project", AUDIT.0)));

    app.choose(AUDIT, SETTINGS);
    app.click("archive-project");
    assert!(!app.is_open(AUDIT) && !app.has_dialog());

    // The second entry of the menu lists it, and its page opens it again.
    app.click("projects-menu");
    app.press("down");
    app.press("down");
    app.press("right");
    app.settle();
    app.press("enter");
    app.settle();
    assert!(app.is_shown("archived-bar") && app.is_shown(("project", AUDIT.0)));
    app.click("reopen-project");
    assert!(app.is_open(AUDIT) && !app.is_shown("archived-bar"));
}

#[gpui_kit::test]
async fn nothing_changes_in_an_archived_project(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project(PORTAL);
    let before = app.data(|data| data.tasks().count());
    app.choose(PORTAL, ARCHIVE);
    // What is on screen stays there.
    assert!(app.is_shown("archived-bar") && app.is_shown(("project", PORTAL.0)));
    assert!(!app.is_shown("new-task-button") && !app.is_shown("project-settings"));
    app.shell(|shell, window, cx| {
        let tasks = shell.tasks().expect("the page of the project").clone();
        tasks.update(cx, |tasks, cx| tasks.select(SEARCH, cx));
        gpui_kit::Focusable::focus_handle(&tasks, cx).focus(window, cx);
    });
    let status = app.data(|data| data.task(SEARCH).expect("it exists").status);
    assert_ne!(status, TaskStatus::Done);
    for key in ["c", "s", "backspace"] {
        app.press(key);
        app.settle();
        assert!(!app.has_dialog(), "{key}");
    }
    let after = app.data(|data| data.task(SEARCH).expect("still there").status);
    assert_eq!(after, status);

    // The task can be read, but not written on.
    app.shell(|shell, window, cx| shell.open_task(SEARCH, true, window, cx));
    assert!(app.is_shown("task-details"));
    for gone in ["task-status", "new-subtask", "relate-task", "delete-task"] {
        assert!(!app.is_shown(gone), "{gone}");
    }
    app.input("Halo");
    app.press("enter");
    app.settle();
    let tasks = app.data(|data| data.tasks().count());
    assert_eq!(tasks, before);

    // A task made from anywhere goes to a project that is open.
    app.shell(|shell, window, cx| shell.new_task_in(Some(PORTAL), window, cx));
    app.input("Di tempat lain");
    app.press("enter");
    app.settle();
    let home = app.data(|data| {
        let mut tasks = data.tasks();
        let made = tasks.find(|task| &*task.title == "Di tempat lain");
        made.expect("a new task").project
    });
    assert_ne!(home, PORTAL);
}

#[gpui_kit::test]
async fn a_project_says_who_it_is_for(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.choose(SITE, DETAILS);
    assert!(app.is_shown("project-form"));
    app.input("PT Sumber Rejeki");
    // Someone else says something meanwhile, which saving leaves alone.
    app.workspace.update(app.cx, |data, cx| {
        let mut facts = data.project(SITE).expect("it exists").facts.clone();
        facts.deadline = Some(200);
        assert!(data.set_project_facts(SITE, facts));
        cx.notify();
    });
    // What another project says already is there to choose.
    app.click("category-Keuangan");
    app.click("health-behind");
    app.click("confirm-form");
    assert!(!app.has_dialog());
    let facts = app.data(|data| data.project(SITE).expect("it exists").facts.clone());
    assert_eq!(&*facts.client, "PT Sumber Rejeki");
    assert_eq!(&*facts.category, "Keuangan");
    assert_eq!(
        (facts.deadline, facts.health),
        (Some(200), Some(GoalStatus::Behind))
    );
}

#[gpui_kit::test]
async fn a_project_is_for_its_members_only(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project(PORTAL);
    app.choose(PORTAL, MEMBERS);
    assert!(app.is_shown("project-members-form"));
    // Whoever has tasks there is chosen already, so nobody loses them.
    let at_work = app.data(|data| data.people_at_work(PORTAL));
    assert!(at_work.len() > 1);
    app.click("project-restricted");
    assert!(!app.is_shown("project-members-problem"));
    let managers = |data: &inupm_domain::Workspace, id| {
        let member = data.member(id).expect("it exists");
        member.access == Access::Owner || member.access == Access::Admin
    };
    let me = app.data(inupm_domain::Workspace::me);
    let plain = app.data(|data| {
        let mut people = at_work.iter();
        let plain = people.find(|id| **id != me && !managers(data, **id));
        *plain.expect("someone without rights has a task")
    });
    app.click(("remove-person", plain.0));
    assert!(app.is_shown("project-members-problem"));
    app.click("confirm-form");
    assert!(!app.has_dialog());
    app.data(|data| {
        let project = data.project(PORTAL).expect("it exists");
        assert!(project.is_restricted && !project.members.contains(&plain));
        assert!(!data.sees_project(plain, PORTAL));
    });
    // It opens with what was saved.
    app.choose(PORTAL, MEMBERS);
    app.click("project-restricted");
    app.click("confirm-form");
    assert!(app.data(|data| data.sees_project(plain, PORTAL)));
}

#[gpui_kit::test]
async fn a_guest_comments_and_changes_nothing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.workspace.update(app.cx, |data, cx| {
        let me = data.me();
        assert!(data.set_project_members(PORTAL, false, &[me]));
        data.set_access(me, Access::Guest).expect("another owner");
        cx.notify();
    });
    app.open_project(PORTAL);
    assert!(!app.is_shown("new-task-button") && !app.is_shown("archived-bar"));
    app.shell(|shell, window, cx| shell.open_task(SEARCH, true, window, cx));
    for gone in ["task-status", "new-subtask", "relate-task", "delete-task"] {
        assert!(!app.is_shown(gone), "{gone}");
    }
    let count = |data: &inupm_domain::Workspace| data.task(SEARCH).expect("it").comments.len();
    let before = app.data(count);
    let words = ClickOptions::new().with_offset(point(px(40.), px(20.)));
    app.step(|window, cx| window.click_with_options(COMMENT, words, cx));
    app.input("Bagus");
    app.press("enter");
    app.settle();
    assert_eq!(app.data(count), before + 1);
    // A task made from anywhere is for this person only.
    app.shell(|shell, window, cx| shell.new_task_in(Some(PORTAL), window, cx));
    app.input("Di tempat sendiri");
    app.press("enter");
    app.settle();
    let home = app.data(|data| {
        let mut tasks = data.tasks();
        let made = tasks.find(|task| &*task.title == "Di tempat sendiri");
        made.expect("a new task").project
    });
    assert_eq!(home, PERSONAL);
}

#[gpui_kit::test]
async fn the_page_finds_a_project_by_its_client(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("all-projects");
    let rows = |app: &mut TestApp<'_>| {
        let shell = app.shell.clone();
        shell.read_with(app.cx, |shell, cx| {
            let page = shell.projects().expect("the page");
            page.read(cx).rows()
        })
    };
    // The private one is nobody else's business.
    assert_eq!(rows(&mut app), [PORTAL, SITE, AUDIT]);
    app.click("projects-overdue");
    assert_eq!(rows(&mut app), [AUDIT]);
    app.click("projects-open");
    app.input("lintas");
    app.settle();
    assert_eq!(rows(&mut app), [PORTAL]);
    app.press("escape");
    app.settle();
    assert_eq!(rows(&mut app).len(), 3);

    // The keyboard chooses, says how it goes, and opens it.
    app.press("down");
    app.press(cmd!("enter"));
    app.settle();
    assert!(app.is_shown("project-form"));
    app.press("escape");
    app.settle();
    assert!(!app.has_dialog());
    app.press("enter");
    app.settle();
    let shell = app.shell.clone();
    let shown = shell.read_with(app.cx, |shell, cx| {
        let tasks = shell.tasks().expect("the page of the project");
        tasks.read(cx).shown()
    });
    assert_ne!(shown.len(), 0);
    for id in shown {
        let home = app.data(|data| data.task(id).expect("it exists").project);
        assert_eq!(home, SITE);
    }
}

#[gpui_kit::test]
async fn the_page_shows_one_kind_of_work(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("all-projects");
    let rows = |app: &mut TestApp<'_>| {
        let shell = app.shell.clone();
        shell.read_with(app.cx, |shell, cx| {
            let page = shell.projects().expect("the page");
            page.read(cx).rows()
        })
    };
    // Every kind, then "Keuangan", then "Produk digital".
    app.click("projects-category");
    app.pick(3);
    assert_eq!(rows(&mut app), [PORTAL, SITE]);
    app.click("projects-overdue");
    assert_eq!(rows(&mut app).len(), 0);
    app.click("projects-open");

    // Once no project has it any more, nothing is left out.
    app.workspace.update(app.cx, |data, cx| {
        for id in [PORTAL, SITE] {
            let mut facts = data.project(id).expect("it exists").facts.clone();
            facts.category = "".into();
            assert!(data.set_project_facts(id, facts));
        }
        cx.notify();
    });
    app.settle();
    assert_eq!(rows(&mut app), [PORTAL, SITE, AUDIT]);
}

#[gpui_kit::test]
async fn one_shared_project_stays_open(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.choose(PORTAL, ARCHIVE);
    app.choose(SITE, ARCHIVE);
    app.choose(AUDIT, ARCHIVE);
    assert!(!app.is_open(PORTAL) && !app.is_open(SITE) && app.is_open(AUDIT));
    // The private one has no menu at all.
    app.open_menu(("project", PERSONAL.0));
    app.press("enter");
    app.settle();
    assert!(app.is_open(PERSONAL));
}

#[gpui_kit::test]
async fn a_guest_is_offered_none_of_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_project(SITE);
    app.workspace.update(app.cx, |data, cx| {
        let me = data.me();
        data.set_access(me, Access::Guest).expect("another owner");
        cx.notify();
    });
    app.settle();
    assert!(!app.is_shown("projects-menu") && !app.is_shown("project-settings"));
    app.shell(Shell::open_new_project);
    assert!(!app.has_dialog());
    assert!(!app.is_shown("all-projects"));
    app.shell(Shell::open_projects);
    assert!(!app.is_shown("projects-open"));
    app.look_up("proyek baru");
    let shell = app.shell.clone();
    let offers = shell.read_with(app.cx, |shell, cx| {
        let switcher = shell.switcher().expect("it is open");
        let choices: Vec<_> = switcher.read(cx).choices().collect();
        format!("{choices:?}")
    });
    assert!(!offers.contains("NewProject"), "{offers}");
}

#[gpui_kit::test]
async fn the_way_back_does_nothing_in_another_workspace(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.choose(AUDIT, ARCHIVE);
    app.shell(|shell, window, cx| shell.switch_workspace(WorkspaceId(1), window, cx));
    if app.step(|window, _| window.try_find("undo-archive-project").is_some()) {
        app.click("undo-archive-project");
    }
    app.shell(|shell, window, cx| shell.switch_workspace(WorkspaceId(0), window, cx));
    assert!(!app.is_open(AUDIT));
    assert!(app.is_shown(("project", SITE.0)));
}

#[gpui_kit::test]
async fn the_name_of_a_place_comes_before_a_channel_that_contains_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.look_up("kantor");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("office-map"));
}
