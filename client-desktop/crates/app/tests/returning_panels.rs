//! The right panel after a restart, and positions down to the pixel.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::{
    env, fs,
    path::PathBuf,
    process,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use common::TestApp;
use gpui_kit::{
    AnyWindowHandle, AppContext, Context, ElementId, Entity, Pixels, ScrollDelta, TestAppContext,
    Window, component::Root, point, px, test::TestWindowExt,
};
use inupm::{Shell, Subject};
use inupm_domain::{
    Access, ChannelDraft, ConversationId, DocHome, DocId, DraftPlace, FileScope, GoalId,
    MessageFilter, MessageId, MessagePath, NewFile, ProjectId, Quarter, Query, TaskId, WorkspaceId,
};
use inupm_tasks::Scope;
use inupm_ui::{Returns, Sight};

const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
const TASK: TaskId = TaskId(214);
const PROJECT: Scope = Scope::Project(ProjectId(1));

/// A folder of this test alone, which goes with it.
struct Folder(PathBuf);

impl Folder {
    /// With a window so low that every panel scrolls.
    fn new(session: &str) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("inupm-returning-panels-{}-{number}", process::id());
        let folder = Self(env::temp_dir().join(name));
        fs::create_dir_all(&folder.0).expect("the folder");
        let window = "window=windowed 0 0 1440 640\nworkspace=0\n";
        folder.write(&format!("{window}{session}"));
        folder
    }

    fn write(&self, session: &str) {
        fs::write(self.0.join("session"), session).expect("write");
    }

    fn session(&self) -> String {
        fs::read_to_string(self.0.join("session")).expect("a session")
    }

    /// What the file says about panels.
    fn panels(&self) -> Vec<String> {
        let session = self.session();
        let lines = session.lines().filter(|line| {
            let name = line.split('=').next().unwrap_or_default();
            name.contains("panel")
        });
        lines.map(ToOwned::to_owned).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means the test never wrote anything.
        _ = fs::remove_dir_all(&self.0);
    }
}

type Act<'f> = &'f dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>);

impl<'a> TestApp<'a> {
    /// Without any time to draw more than the first frame.
    async fn launch(cx: &'a mut TestAppContext, folder: &Folder) -> Self {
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

    async fn start(cx: &'a mut TestAppContext, folder: &Folder) -> Self {
        let mut app = Self::launch(cx, folder).await;
        app.settle();
        app
    }

    fn act<R>(
        &mut self,
        then: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let done = self.step(|window, cx| shell.update(cx, |shell, cx| then(shell, window, cx)));
        self.settle();
        done
    }

    fn other(&mut self) -> AnyWindowHandle {
        let main = self.window;
        let windows = self.cx.update(|cx| cx.windows());
        let mut others = windows.into_iter().filter(|it| *it != main);
        others.next().expect("another window")
    }

    /// Does something in another window.
    fn inside<R>(&mut self, window: AnyWindowHandle, then: impl FnOnce(&mut Self) -> R) -> R {
        let main = std::mem::replace(&mut self.window, window);
        let done = then(self);
        self.window = main;
        done
    }

    /// What the window of [`Self::inside`] shows.
    fn shell_here(&mut self) -> Entity<Shell> {
        let shell = self.cx.update_window(self.window, |root, _, cx| {
            let root = root.downcast::<Root>().expect("the root");
            root.read(cx).view().clone().downcast::<Shell>()
        });
        shell.expect("the window is open").expect("a shell")
    }

    fn turn_wheel(&mut self, over: impl Into<ElementId>, down: f32) {
        let delta = ScrollDelta::Pixels(point(px(0.), px(-down)));
        self.step(|window, cx| window.scroll(over, delta, cx));
        self.settle();
    }

    fn top_of(&mut self, id: impl Into<ElementId>) -> Pixels {
        self.step(|window, _| window.find(id).bounds().top())
    }

    fn has_news_on(&mut self, task: TaskId) -> bool {
        self.data(|data| {
            let mut news = data.inbox().filter(|item| item.is_unread());
            news.any(|item| item.source.task() == Some(task))
        })
    }

    fn first_task(&mut self) -> ElementId {
        let shell = self.shell.clone();
        let first = shell.read_with(self.cx, |shell, cx| {
            shell.tasks().expect("a page").read(cx).shown()[0]
        });
        ("task", first.0).into()
    }

    /// A thread with so many replies that it scrolls.
    fn long_thread(&mut self) -> MessageId {
        let parent = self.chat(LAUNCH, |chat| {
            let mut messages = chat.messages.iter().rev();
            messages.find(|it| it.is_said()).expect("a message").id
        });
        self.workspace.update(self.cx, |data, cx| {
            for ix in 0..30 {
                data.reply(
                    LAUNCH,
                    parent,
                    &format!("Balasan {ix}. {}", "Panjang sekali. ".repeat(ix % 9)),
                );
            }
            cx.notify();
        });
        self.settle();
        parent
    }
}

/// Opens a panel, scrolls it, and starts again.
async fn comes_back(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    inside: &'static str,
    open: Act<'_>,
) -> Vec<String> {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    app.act(open);
    app.turn_wheel(inside, 63.);
    app.cx.quit();
    let before = folder.panels();
    assert_eq!(before.len(), 2, "{before:?}");
    assert_eq!(before[1], "panel-at=63.0");

    let mut app = TestApp::start(later, &folder).await;
    assert!(app.is_shown(inside));
    // The keyboard is where it is without a panel.
    app.send("Tetap di sini");
    assert_eq!(app.last_message(LAUNCH), "Tetap di sini");
    app.cx.quit();
    assert_eq!(folder.panels(), before);
    before
}

#[gpui_kit::test]
async fn a_task_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let open: Act = &|shell, window, cx| shell.open_task(TASK, false, window, cx);
    let lines = comes_back(cx, later, "task-details", open).await;
    assert_eq!(lines[0], "panel=task 214");
}

#[gpui_kit::test]
async fn a_person_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    // Someone has no chat with themselves, so this opens their profile.
    let open: Act = &|shell, window, cx| {
        let me = shell.workspace().read(cx).me();
        shell.write_to(me, window, cx);
    };
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    app.act(open);
    app.cx.quit();
    let before = folder.panels();
    assert_eq!(before.len(), 1, "{before:?}");
    let mut app = TestApp::start(later, &folder).await;
    let me = app.data(inupm_domain::Workspace::me);
    let shell = app.shell.clone();
    let shown = shell.read_with(app.cx, |shell, _| shell.shown_person());
    assert_eq!(shown, Some(me));
}

/// A field that grows and text that wraps must not cut the distance short.
#[gpui_kit::test]
async fn the_end_of_a_long_panel_returns(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    person: &mut TestAppContext,
) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    app.act(|shell, window, cx| shell.open_task(TASK, false, window, cx));
    app.turn_wheel("task-details", 9000.);
    app.cx.quit();
    let before = folder.panels();
    assert_eq!(before.len(), 2);
    let app = TestApp::start(later, &folder).await;
    app.cx.quit();
    assert_eq!(folder.panels(), before);

    // A distance that is longer than the panel ends with it.
    let folder = Folder::new("place=conversation 1\npanel=person 3\npanel-at=9000\n");
    let mut app = TestApp::start(person, &folder).await;
    assert!(app.is_shown("person-panel"));
    app.cx.quit();
    assert_ne!(folder.panels()[1..], ["panel-at=9000.0"]);
}

#[gpui_kit::test]
async fn an_approval_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let open: Act = &|shell, window, cx| {
        let id = shell.workspace().read(cx).approvals_for_me()[0].id;
        shell.open_approval(id, false, window, cx);
    };
    let lines = comes_back(cx, later, "approval-details", open).await;
    assert!(lines[0].starts_with("panel=approval "));
}

#[gpui_kit::test]
async fn a_goal_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let open: Act = &|shell, window, cx| {
        let data = shell.workspace().read(cx);
        let id = data.goals(Quarter::of(data.now())).next();
        let id = id.expect("a goal").id;
        shell.open_goal(id, false, window, cx);
    };
    let lines = comes_back(cx, later, "goal-panel", open).await;
    assert!(lines[0].starts_with("panel=goal "));
}

#[gpui_kit::test]
async fn a_rule_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let open: Act = &|shell, window, cx| {
        let id = shell.workspace().read(cx).rules().next().expect("a rule");
        shell.open_rule(id.id, false, window, cx);
    };
    let lines = comes_back(cx, later, "rule-panel", open).await;
    assert!(lines[0].starts_with("panel=rule "));
}

#[gpui_kit::test]
async fn a_meeting_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let open: Act = &|shell, window, cx| {
        let id = shell.workspace().read(cx).meetings_ahead(LAUNCH)[0].id;
        shell.open_meeting(id, false, window, cx);
    };
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    app.act(open);
    app.cx.quit();
    let before = folder.panels();
    assert!(before[0].starts_with("panel=meeting "), "{before:?}");
    let mut app = TestApp::start(later, &folder).await;
    assert!(app.is_shown("meeting-panel"));
}

#[gpui_kit::test]
async fn the_details_return_only_next_to_their_conversation(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new("place=conversation 1\npanel=details 1\npanel-at=40\n");
    let mut app = TestApp::start(cx, &folder).await;
    assert!(app.is_shown("conversation-panel"));
    app.cx.quit();
    assert_eq!(folder.panels(), ["panel=details 1", "panel-at=40.0"]);

    let beside = Folder::new("place=conversation 1\nbeside=2\npanel=details 2\n");
    let app = TestApp::start(later, &beside).await;
    let shown = app.shell.read_with(app.cx, |it, _| it.shown_details());
    assert_eq!(shown, Some(OPERATIONS));

    let elsewhere = Folder::new("place=conversation 1\npanel=details 2\n");
    let mut app = TestApp::start(last, &elsewhere).await;
    assert!(!app.is_shown("conversation-panel"));
}

#[gpui_kit::test]
async fn a_thread_returns_with_its_draft(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    let parent = app.long_thread();
    app.act(|shell, window, cx| shell.open_thread(LAUNCH, parent, true, window, cx));
    app.turn_wheel("thread-messages", 210.);
    app.input("Belum selesai");
    let first = ("thread-message", parent.0);
    let top = app.top_of(first);
    app.cx.quit();
    assert_eq!(folder.panels()[1], "panel-at=210.0");

    let mut app = TestApp::start(later, &folder).await;
    assert_eq!(app.top_of(first), top);
    let draft = app.data(|data| data.draft(DraftPlace::Thread(LAUNCH, parent)).cloned());
    assert_eq!(&*draft.expect("the draft").text, "Belum selesai");
    let replies = app.data(|data| {
        let message = data.message(LAUNCH, parent).expect("it is there");
        message.replies.len()
    });
    assert!(replies >= 30);
}

#[gpui_kit::test]
async fn a_thread_at_its_end_stays_there(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    let parent = app.long_thread();
    app.act(|shell, window, cx| shell.open_thread(LAUNCH, parent, true, window, cx));
    app.turn_wheel("thread-messages", 9000.);
    app.cx.quit();
    assert_eq!(folder.panels()[1], "panel-at=end");
    // More room moves the end.
    let session = folder.session();
    let session = session.lines().filter(|line| !line.starts_with("window="));
    let session: Vec<_> = session.collect();
    folder.write(&format!(
        "window=windowed 0 0 1440 700\n{}",
        session.join("\n")
    ));

    let app = TestApp::start(later, &folder).await;
    app.cx.quit();
    assert_eq!(folder.panels()[1], "panel-at=end");
}

#[gpui_kit::test]
async fn a_panel_that_was_open_does_not_enter(cx: &mut TestAppContext) {
    let folder = Folder::new("place=conversation 1\npanel=task 214\npanel-at=50\n");
    let mut app = TestApp::launch(cx, &folder).await;
    let place = |app: &mut TestApp| app.step(|window, _| window.find("task-details").bounds());
    let first = place(&mut app);
    app.settle();
    assert_eq!(place(&mut app), first);
}

#[gpui_kit::test]
async fn a_closed_panel_stays_closed(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new("panel=task 214\nplace=conversation 1\n");
    let mut app = TestApp::start(cx, &folder).await;
    assert!(app.is_shown("task-details"));
    app.click("close-panel");
    app.cx.quit();
    assert_eq!(folder.panels(), [""; 0]);
    let mut app = TestApp::start(later, &folder).await;
    assert!(!app.is_shown("task-details"));
}

#[gpui_kit::test]
async fn a_panel_of_what_is_gone_stays_away(
    cx: &mut TestAppContext,
    call: &mut TestAppContext,
    other: &mut TestAppContext,
    out: &mut TestAppContext,
) {
    let folder = Folder::new("place=conversation 1\npanel=task 9999\npanel-at=12\n");
    let mut app = TestApp::start(cx, &folder).await;
    assert!(!app.is_shown("close-panel"));

    // The place did not return, so neither does what stood next to it.
    let folder = Folder::new("panel=task 214\n");
    let mut app = TestApp::start(call, &folder).await;
    assert!(!app.is_shown("close-panel"));

    let folder = Folder::new("place=conversation 1\npanel=task 214\n");
    folder.write(&folder.session().replace("workspace=0", "workspace=1"));
    let mut app = TestApp::start(other, &folder).await;
    assert!(!app.is_shown("close-panel"));

    let folder = Folder::new("place=conversation 1\npanel=task 214\n");
    let mut app = TestApp::start(out, &folder).await;
    app.act(|shell, window, cx| shell.switch_workspace(WorkspaceId(1), window, cx));
    app.cx.quit();
    assert_eq!(folder.panels(), [""; 0]);
}

#[gpui_kit::test]
async fn a_panel_counts_as_read_once_someone_sees_it(
    cx: &mut TestAppContext,
    main: &mut TestAppContext,
    behind: &mut TestAppContext,
) {
    let mut app = TestApp::open(cx).await;
    let task = app.data(|data| {
        let mut news = data.inbox().filter(|item| item.is_unread());
        news.find_map(|item| item.source.task()).expect("news")
    });
    // On screen, like the conversation next to it.
    let folder = Folder::new(&format!("place=conversation 1\npanel=task {}\n", task.0));
    let mut app = TestApp::start(main, &folder).await;
    assert!(!app.has_news_on(task));

    let folder = Folder::new(&format!(
        "apart=conversation 2\napart-panel=task {}\napart-panel-at=30\n",
        task.0
    ));
    let mut app = TestApp::start(behind, &folder).await;
    let other = app.other();
    assert!(app.inside(other, |app| app.is_shown("task-details")));
    assert!(app.has_news_on(task));
    app.inside(other, |app| {
        app.step(|window, _| window.activate_window());
        app.settle();
    });
    assert!(!app.has_news_on(task));
    app.cx.quit();
    let expected = [format!("apart-panel=task {}", task.0)];
    assert_eq!(folder.panels()[..1], expected);
    assert_eq!(folder.panels()[1], "apart-panel-at=30.0");
}

#[gpui_kit::test]
async fn a_task_in_its_own_window_returns_to_its_place(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    app.act(|shell, window, cx| shell.open_apart(Subject::Task(TASK), window, cx));
    let other = app.other();
    app.inside(other, |app| app.turn_wheel("task-details", 77.));
    app.settle();
    app.settle();
    // Scrolling alone is saved, without anything else that happens.
    let line = "apart-at=0 0 0 77.0";
    assert!(folder.session().contains(line), "{}", folder.session());
    app.cx.quit();
    let app = TestApp::start(later, &folder).await;
    app.cx.quit();
    assert!(folder.session().contains(line), "{}", folder.session());
}

#[gpui_kit::test]
async fn another_subject_starts_at_its_top(cx: &mut TestAppContext) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    let goals: Vec<GoalId> = app.data(|data| {
        let quarter = Quarter::of(data.now());
        data.goals(quarter).map(|goal| goal.id).collect()
    });
    app.act(|shell, window, cx| shell.open_goal(goals[0], false, window, cx));
    app.turn_wheel("goal-panel", 50.);
    app.act(|shell, window, cx| shell.open_goal(goals[1], false, window, cx));
    app.cx.quit();
    let line = format!("panel=goal {}", goals[1].0);
    assert_eq!(folder.panels(), [line]);
}

// The sides of a document

#[gpui_kit::test]
async fn the_side_of_a_document_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    let doc: DocId = app.data(|data| {
        let docs = data.all_docs().into_iter();
        let most = docs.max_by_key(|doc| doc.comments().count());
        most.expect("a document").id
    });
    app.workspace.update(app.cx, |data, cx| {
        for ix in 0..12 {
            data.comment_doc(doc, None, &format!("Komentar {ix}"));
        }
        cx.notify();
    });
    app.act(|shell, window, cx| shell.open_doc(doc, window, cx));
    app.click("doc-comments");
    app.turn_wheel("doc-comments-list", 88.);
    let page = |app: &mut TestApp| {
        let page = app.shell.read_with(app.cx, |it, _| it.doc().cloned());
        page.expect("the document")
    };
    let shown = page(&mut app);
    let before = shown.read_with(app.cx, Returns::sights);
    assert_eq!(before.last().map(|it| (it.part, it.past)), Some((1, 88.)));
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    assert!(app.is_shown("doc-comments-list"));
    let shown = page(&mut app);
    assert_eq!(shown.read_with(app.cx, Returns::sights), before);
    // The keyboard is in the text, not in the field for a comment.
    let shell = app.shell.clone();
    app.step(|window, cx| {
        use gpui_kit::Focusable;
        let doc = shell.read(cx).doc().expect("the document");
        assert!(doc.focus_handle(cx).is_focused(window));
    });
}

#[gpui_kit::test]
async fn the_history_of_a_document_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    let doc = app.data(|data| {
        let docs = data.all_docs().into_iter();
        docs.max_by_key(|doc| doc.versions().count())
            .expect("a document")
            .id
    });
    app.act(|shell, window, cx| shell.open_doc(doc, window, cx));
    app.click("doc-history");
    assert!(app.is_shown("doc-versions"));
    app.cx.quit();
    let mut app = TestApp::start(later, &folder).await;
    assert!(app.is_shown("doc-versions"));
    app.click("doc-history");
    app.cx.quit();
    let session = folder.session();
    assert!(
        !session.lines().any(|line| line.starts_with("at=2 ")),
        "{session}"
    );
}

// Pixels

#[gpui_kit::test]
async fn a_list_returns_to_the_pixel_in_its_first_frame(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    app.act(|shell, window, cx| shell.open_tasks(PROJECT, window, cx));
    let first = app.first_task();
    app.turn_wheel(first, 131.);
    let page = |app: &mut TestApp| {
        let page = app.shell.read_with(app.cx, |it, _| it.tasks().cloned());
        page.expect("a page")
    };
    let list = page(&mut app);
    let before = list.read_with(app.cx, Returns::sights);
    assert!(before[0].past > 1., "between two rows: {before:?}");
    let task = list.read_with(app.cx, |list, _| list.shown()[4]);
    let top = app.top_of(("task", task.0));
    app.act(|shell, window, cx| shell.open_conversation(OPERATIONS, window, cx));
    app.cx.quit();

    let app = TestApp::start(later, &folder).await;
    let shell = app.shell.clone();
    // Exactly one frame, without anything after it.
    let drawn = app.cx.update_window(app.window, |_, window, cx| {
        shell.update(cx, |shell, cx| shell.open_tasks(PROJECT, window, cx));
        window.render_frame(cx);
        window.find(("task", task.0)).bounds().top()
    });
    assert_eq!(drawn.expect("the window is open"), top);
}

#[gpui_kit::test]
async fn a_hidden_list_that_changed_tells_the_right_row(cx: &mut TestAppContext) {
    let folder = Folder::new("");
    let mut app = TestApp::start(cx, &folder).await;
    app.act(|shell, window, cx| shell.open_tasks(PROJECT, window, cx));
    let first = app.first_task();
    app.turn_wheel(first, 131.);
    let page = app.shell.read_with(app.cx, |it, _| it.tasks().cloned());
    let page = page.expect("a page");
    let sight = |app: &mut TestApp| page.read_with(app.cx, Returns::sights)[0];
    let before: Sight = sight(&mut app);
    app.visit(LAUNCH);
    // Rows below the one at the top.
    let last = page.read_with(app.cx, |page, _| *page.shown().last().expect("a task"));
    app.workspace.update(app.cx, |data, cx| {
        assert!(data.delete_task(last).is_some());
        cx.notify();
    });
    app.settle();
    let after = sight(&mut app);
    assert_eq!((after.id, after.row), (before.id, before.row));
    assert!(
        (after.past - before.past).abs() < 0.1,
        "{before:?} {after:?}"
    );
}

/// The first pages wait once without being opened.
#[gpui_kit::test]
async fn every_list_returns_to_the_pixel(cx: &mut TestAppContext) {
    let folder = Folder::new("layout=timeline project 1\nplace=tasks project 1\n");
    // A later start needs the executor of the first one.
    let mut runs: Vec<_> = (0..10).map(|_| cx.new_app()).collect();
    let mut runs = runs.iter_mut();
    let mut app = TestApp::start(runs.next().expect("a run"), &folder).await;
    let project = ProjectId(1);
    app.workspace.update(app.cx, |data, cx| {
        for ix in 0..24 {
            let draft = ChannelDraft {
                name: format!("saluran-{ix}"),
                ..ChannelDraft::default()
            };
            data.create_channel(&draft).expect("a channel");
            data.create_doc(DocHome::Project(project), &format!("Lampiran {ix}"), "Isi");
            let id = data.post(LAUNCH, &format!("Pesan {ix}")).expect("said");
            data.save(MessagePath {
                chat: LAUNCH,
                parent: None,
                id,
            });
            let file = NewFile::from_bytes(format!("Lampiran {ix}.txt"), *b"isi");
            data.attach_to_task(TASK, vec![file]);
        }
        cx.notify();
    });
    app.settle();
    let shell = app.shell.clone();
    let task = shell.read_with(app.cx, |shell, cx| {
        shell.tasks().expect("a page").read(cx).shown()[4]
    });
    let places = app.data(|data| {
        let all = Query::new("");
        let files = data.find_files(FileScope::Project(project), &all, None);
        let docs = data.find_docs(Some(DocHome::Project(project)), &all);
        let mut channels = data.conversations().iter();
        let channel = channels.find(|it| it.name.contains("saluran-3"));
        let news = data.inbox_rows(|_| true);
        [
            ("tasks project 1", task.0),
            ("files 1", files[4].file.id.0),
            ("docs 1", docs[4].id.0),
            ("saved", data.saved().nth(4).expect("saved").0.path.id.0),
            ("channels", channel.expect("a channel").id.0),
            ("inbox", news[4].lead.id.0),
            ("search", docs[4].id.0),
        ]
    });
    app.cx.quit();
    let lines = places.map(|(place, id)| format!("at=0 {id} 4 13.0 {place}"));
    let filter = MessageFilter::default().to_line();
    folder.write(&format!(
        "window=windowed 0 0 1440 640\nworkspace=0\nplace=conversation 1\n\
         layout=timeline project 1\nsearch=docs {filter} lampiran\n{}\n",
        lines.join("\n")
    ));
    let app = TestApp::start(runs.next().expect("a run"), &folder).await;
    app.cx.quit();
    let waiting = folder.session();
    for ((place, id), line) in places.iter().zip(&lines) {
        assert!(waiting.contains(line.as_str()), "{line} in {waiting}");
        folder.write(&waiting.replace("place=conversation 1", &format!("place={place}")));
        let app = TestApp::start(runs.next().expect("a run"), &folder).await;
        app.cx.quit();
        let after = folder.session();
        let of_place = |line: &&str| line.starts_with("at=") && line.ends_with(place);
        let found = after.lines().find(of_place).expect("a position");
        assert!(found.starts_with(&format!("at=0 {id} ")), "{found}");
        assert!(found.contains(" 13.0 "), "{found}");
    }
}

/// The window returns with what it was opened for, and a goal has nothing to do
/// with that.
#[gpui_kit::test]
async fn a_window_that_went_elsewhere_returns_without_the_panel(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new("apart=conversation 2\n");
    let mut app = TestApp::start(cx, &folder).await;
    let goal = app.data(|data| {
        let mut goals = data.goals(Quarter::of(data.now()));
        goals.next().expect("a goal").id
    });
    let other = app.other();
    app.inside(other, |app| {
        let shell = app.shell_here();
        app.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_goals(window, cx);
                shell.open_goal(goal, false, window, cx);
            });
        });
        app.settle();
        assert!(app.is_shown("goal-panel"));
    });
    app.cx.quit();
    let mut app = TestApp::start(later, &folder).await;
    let other = app.other();
    assert!(!app.inside(other, |app| app.is_shown("goal-panel")));
}

#[gpui_kit::test]
async fn panels_that_returned_write_nothing_at_rest(cx: &mut TestAppContext) {
    let folder = Folder::new(
        "place=conversation 1\npanel=task 214\npanel-at=50.3\n\
         apart=conversation 2\napart-panel=details 2\napart-panel-at=20\n",
    );
    let mut app = TestApp::start(cx, &folder).await;
    for _ in 0..8 {
        app.settle();
    }
    let expected = [
        "panel=task 214",
        "panel-at=50.3",
        "apart-panel=details 2",
        "apart-panel-at=20.0",
    ];
    assert_eq!(folder.panels(), expected);
    let session = folder.0.join("session");
    fs::remove_file(&session).expect("remove it");
    app.cx.executor().advance_clock(Duration::from_secs(20));
    app.cx.run_until_parked();
    assert!(!session.exists());
}

/// Where the panel lies over the page, and for someone who may see less now.
#[gpui_kit::test]
async fn a_floating_panel_returns_but_not_to_a_guest(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new("place=conversation 1\n");
    let narrow = folder.session().replace("1440", "1000");
    folder.write(&format!("{narrow}panel=goal 4\npanel-at=30\n"));
    let mut app = TestApp::start(cx, &folder).await;
    assert!(app.is_shown("goal-panel"));
    app.send("Tetap di sini");
    assert_eq!(app.last_message(LAUNCH), "Tetap di sini");
    app.cx.quit();
    let before = folder.session();
    assert_eq!(folder.panels(), ["panel=goal 4", "panel-at=30.0"]);

    let mut app = TestApp::start(later, &folder).await;
    app.workspace.update(app.cx, |data, cx| {
        assert!(data.set_access(data.me(), Access::Guest).is_some());
        cx.notify();
    });
    app.settle();
    app.cx.quit();
    folder.write(&before);
    let mut last = app.cx.new_app();
    let app = TestApp::start(&mut last, &folder).await;
    assert_eq!(app.shell.read_with(app.cx, |it, _| it.shown_goal()), None);
}
