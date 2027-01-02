//! What a restart must not do: count things as read that nobody saw, open
//! windows for someone who signed out, or lose everything to one bad byte.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::{
    env, fs,
    path::PathBuf,
    process,
    sync::atomic::{AtomicUsize, Ordering},
};

use common::TestApp;
use gpui_kit::{AnyWindowHandle, TestAppContext};
use inupm::{Shell, Side, Subject};
use inupm_domain::{ConversationId, GoalId, ProjectId, Quarter, RuleHome, ViewSetup};
use inupm_tasks::{Layout, Scope};
use inupm_ui::{Returns, Sight, cmd};

const DESIGN: ConversationId = ConversationId(3);
const PROJECT: Scope = Scope::Project(ProjectId(1));

/// A folder of this test alone, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new(session: impl AsRef<[u8]>) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("inupm-returning-edges-{}-{number}", process::id());
        let folder = Self(env::temp_dir().join(name));
        fs::create_dir_all(&folder.0).expect("the folder");
        fs::write(folder.0.join("session"), session).expect("write");
        folder
    }

    fn session(&self) -> String {
        fs::read_to_string(self.0.join("session")).expect("a session")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means the test never wrote anything.
        _ = fs::remove_dir_all(&self.0);
    }
}

impl<'a> TestApp<'a> {
    async fn start(cx: &'a mut TestAppContext, folder: &Folder) -> Self {
        cx.update(inupm::init);
        let opening = cx.update(|cx| inupm::start(Some(&folder.0), cx));
        let (window, shell) = opening.await.expect("open the test window");
        let workspace = shell.read_with(cx, |shell, _| shell.workspace().clone());
        Self {
            window,
            shell,
            workspace,
            cx,
        }
    }

    fn others(&mut self) -> Vec<AnyWindowHandle> {
        let main = self.window;
        let windows = self.cx.update(|cx| cx.windows());
        windows.into_iter().filter(|it| *it != main).collect()
    }

    fn turn_to(&mut self, window: AnyWindowHandle) {
        let main = std::mem::replace(&mut self.window, window);
        self.step(|window, _| window.activate_window());
        self.settle();
        self.window = main;
    }
}

#[gpui_kit::test]
async fn a_task_behind_stays_unread_until_someone_looks(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let mut app = TestApp::open(cx).await;
    let task = app.data(|data| {
        let mut news = data.inbox().filter(|item| item.is_unread());
        news.find_map(|item| item.source.task()).expect("news")
    });
    let folder = Folder::new(format!("workspace=0\napart=task {}\n", task.0));
    let mut app = TestApp::start(later, &folder).await;
    app.settle();
    let has_news = |app: &mut TestApp| {
        app.data(|data| {
            let mut news = data.inbox().filter(|item| item.is_unread());
            news.any(|item| item.source.task() == Some(task))
        })
    };
    let other = app.others()[0];
    assert!(has_news(&mut app));
    app.turn_to(other);
    assert!(!has_news(&mut app));
}

#[gpui_kit::test]
async fn the_sidebar_announces_what_waits_behind(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let mut app = TestApp::open(cx).await;
    let chat = app.data(|data| {
        let mut chats = data.conversations().iter();
        let chat = chats.find(|chat| {
            chat.id != ConversationId(1) && chat.has_news() && !chat.mine.is_kept_unread
        });
        chat.expect("something new").id
    });
    let folder = Folder::new(format!("workspace=0\napart=conversation {}\n", chat.0));
    let mut app = TestApp::start(later, &folder).await;
    app.settle();
    app.press(cmd!("shift-u"));
    app.settle();
    let row = ("conversation", chat.0);
    assert!(app.is_shown(row));
    let other = app.others()[0];
    app.turn_to(other);
    app.settle();
    assert!(!app.is_shown(row));
}

#[gpui_kit::test]
async fn the_sidebar_announces_what_a_window_hides_behind_files(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let mut app = TestApp::open(cx).await;
    let chat = app.data(|data| {
        let mut chats = data.conversations().iter();
        let chat = chats.find(|chat| {
            chat.id != ConversationId(1) && chat.has_news() && !chat.mine.is_kept_unread
        });
        chat.expect("something new").id
    });
    let id = chat.0;
    let session =
        format!("workspace=0\napart=conversation {id}\napart-page=side:files conversation {id}\n");
    let folder = Folder::new(session);
    let mut app = TestApp::start(later, &folder).await;
    app.settle();
    app.press(cmd!("shift-u"));
    let row = ("conversation", id);
    let other = app.others()[0];
    app.turn_to(other);
    app.settle();
    assert!(app.is_shown(row));

    let main = std::mem::replace(&mut app.window, other);
    app.click("tab-messages");
    app.window = main;
    app.settle();
    assert!(!app.is_shown(row));
}

#[gpui_kit::test]
async fn signing_out_also_stops_windows_that_still_open(cx: &mut TestAppContext) {
    let folder = Folder::new("workspace=0\n");
    let mut app = TestApp::start(cx, &folder).await;
    app.settle();
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_apart(Subject::Conversation(DESIGN), window, cx);
            shell.sign_out(window, cx);
        });
    });
    app.settle();
    assert_eq!(app.others().len(), 0);
}

#[gpui_kit::test]
async fn quitting_while_windows_open_keeps_their_place(cx: &mut TestAppContext) {
    let folder = Folder::new("workspace=0\n");
    let apart = "apart=conversation 3\napart-window=windowed 210 90 700 500\n\
                 apart-display=x\napart-at=0 7 3 5.0";
    fs::write(folder.0.join("session"), format!("workspace=0\n{apart}")).expect("write");
    let app = TestApp::start(cx, &folder).await;
    app.cx.quit();
    let session = folder.session();
    assert!(session.contains("apart=conversation 3"), "{session}");
    assert!(session.contains("windowed 210 90 700 500"), "{session}");
}

#[gpui_kit::test]
async fn one_bad_byte_takes_nothing_else_along(cx: &mut TestAppContext) {
    let folder = Folder::new(b"workspace=0\nsearch=messages \xff\xc3\nplace=inbox\n");
    let mut app = TestApp::start(cx, &folder).await;
    app.settle();
    app.shell
        .read_with(app.cx, |shell, _| assert!(shell.inbox().is_some()));
}

#[gpui_kit::test]
async fn a_page_named_twice_can_still_be_reset(cx: &mut TestAppContext) {
    let board = ViewSetup {
        layout: Layout::Board,
        ..ViewSetup::first(PROJECT)
    };
    let line = format!("tasks=- {} project 1\n", board.to_line());
    let folder = Folder::new(format!("workspace=0\n{line}{line}"));
    let mut app = TestApp::start(cx, &folder).await;
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_tasks(PROJECT, window, cx));
    });
    let page = shell.read_with(app.cx, |shell, _| shell.tasks().expect("a page").clone());
    page.update(app.cx, |page, cx| page.set_layout(Layout::List, cx));
    app.settle();
    app.cx.quit();
    assert!(!folder.session().contains("tasks="));
}

#[gpui_kit::test]
async fn a_goal_someone_comes_to_see_ends_the_way_back(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let mut app = TestApp::open(cx).await;
    let (here, elsewhere) = app.data(|data| {
        let now = Quarter::of(data.now());
        let last = data.goals(now).last().expect("a goal").id;
        let mut all = (1..200).map(GoalId).filter_map(|id| data.goal(id));
        let other = all.find(|goal| goal.plan.quarter != now);
        (last, other.expect("another quarter").id)
    });
    let folder = Folder::new(format!("workspace=0\nat=0 {} 1 5.0 goals\n", here.0));
    let app = TestApp::start(later, &folder).await;
    let shell = app.shell.clone();
    let window = app.window;
    let sights = window.update(app.cx, |_, window, cx| {
        shell.update(cx, |shell, cx| {
            shell.visit_goal(elsewhere, window, cx);
            shell.goals().expect("the page").read(cx).sights(cx)
        })
    });
    assert_eq!(sights.expect("it is open"), []);
}

#[gpui_kit::test]
async fn a_damaged_distance_leaves_no_gap(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let first = app.chat(DESIGN, |chat| chat.messages[1].id);
    app.visit(DESIGN);
    let shell = app.shell.clone();
    shell.update(app.cx, |shell: &mut Shell, cx| {
        let mut sight = Sight::new(first.0, 1, gpui_kit::px(0.));
        sight.past = -400.;
        let view = shell.chat().clone();
        view.update(cx, |view, cx| view.return_to(sight, cx));
        let kept = view.read(cx).sight(DESIGN, cx).expect("scrolled up");
        assert!(kept.past >= 0., "{kept:?}");
    });
}

#[gpui_kit::test]
async fn a_damaged_distance_leaves_no_gap_on_the_board(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_tasks(PROJECT, window, cx));
    });
    let page = shell.read_with(app.cx, |shell, _| shell.tasks().expect("a page").clone());
    page.update(app.cx, |page, cx| page.set_layout(Layout::Board, cx));
    app.settle();
    let tasks: Vec<_> = app.data(|data| data.tasks().map(|task| task.id.0).collect());
    page.update(app.cx, |page, cx| {
        for id in tasks {
            let sight = Sight {
                part: 1,
                id,
                row: 0,
                past: -400.,
            };
            page.return_to(&[sight], cx);
        }
        assert!(page.sights(cx).iter().all(|sight| sight.past >= 0.));
    });
}

#[gpui_kit::test]
async fn members_and_rules_return_unless_another_part_opens(cx: &mut TestAppContext) {
    let folder = Folder::new("workspace=0\nat=0 3 2 5.0 members\nat=0 1 0 5.0 automation\n");
    let app = TestApp::start(cx, &folder).await;
    let (window, shell) = (app.window, app.shell.clone());
    let done = window.update(app.cx, |_, window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_members(Side::People, window, cx);
            let page = shell.members().expect("the page").clone();
            assert_eq!(page.read(cx).sights(cx).len(), 1);
            shell.open_members(Side::Roles, window, cx);
            shell.open_members(Side::People, window, cx);
            assert_eq!(page.read(cx).sights(cx), []);

            shell.open_rules(None, window, cx);
            let page = shell.rules().expect("the page").clone();
            assert_eq!(page.read(cx).sights(cx).len(), 1);
            let home = RuleHome::Project(ProjectId(1));
            shell.open_rules(Some(home), window, cx);
            assert_eq!(page.read(cx).sights(cx), []);
        });
    });
    done.expect("it is open");
}
