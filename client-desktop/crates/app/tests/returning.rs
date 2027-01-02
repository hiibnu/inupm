//! What pages and windows look like after a restart: their filters, where they
//! are scrolled to, and the windows that were open besides the main one.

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
    AnyWindowHandle, Bounds, Context, ElementId, Entity, ListOffset, Pixels, ScrollDelta,
    TestAppContext, VisualTestContext, Window, WindowBounds, point, px, size, test::TestWindowExt,
};
use inupm::{Shell, Subject};
use inupm_domain::{
    ConversationId, DocHome, DocId, DraftPlace, Filter, MemberId, MessageFilter, Priority,
    ProjectId, Quarter, TagId, TaskId, ViewSetup, WorkspaceId,
};
use inupm_inbox::Filter as InboxFilter;
use inupm_search::SearchKind;
use inupm_tasks::{Layout, Scope, TasksView};
use inupm_ui::{Returns, Sight, cmd};

const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
const DESIGN: ConversationId = ConversationId(3);
const TASK: TaskId = TaskId(214);
const PROJECT: Scope = Scope::Project(ProjectId(1));

/// A folder of this test alone, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("inupm-returning-{}-{number}", process::id());
        Self(env::temp_dir().join(name))
    }

    /// With a window so low that most pages scroll.
    fn low() -> Self {
        let folder = Self::new();
        fs::create_dir_all(&folder.0).expect("the folder");
        folder.write("window=windowed 0 0 1440 640\n");
        folder
    }

    fn session(&self) -> String {
        fs::read_to_string(self.0.join("session")).expect("a session")
    }

    fn write(&self, session: &str) {
        fs::write(self.0.join("session"), session).expect("write");
    }

    /// Every test screen has another name. This one takes the place of the
    /// screen that the windows were on.
    fn use_screen(&self, cx: &mut TestAppContext) {
        let screen = cx.update(|cx| {
            let display = cx.displays().into_iter().next().expect("a screen");
            display.uuid().expect("its name").to_string()
        });
        let session = self.session();
        let lines = session.lines().map(|line| match line.split_once('=') {
            Some((name @ ("display" | "apart-display"), _)) => format!("{name}={screen}"),
            _ => line.to_owned(),
        });
        self.write(&lines.collect::<Vec<_>>().join("\n"));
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
        let mut app = Self {
            window,
            shell,
            workspace,
            cx,
        };
        app.settle();
        app
    }

    /// As the computer opens it, with nobody there.
    async fn start_behind(cx: &'a mut TestAppContext, folder: &Folder) -> Self {
        cx.update(inupm::init);
        let opening = cx.update(|cx| inupm::launch(Some(&folder.0), true, cx));
        let (window, shell) = opening.await.expect("open the test window");
        let workspace = shell.read_with(cx, |shell, _| shell.workspace().clone());
        VisualTestContext::from_window(window, cx).deactivate_window();
        let mut app = Self {
            window,
            shell,
            workspace,
            cx,
        };
        app.act(Shell::wait_for_someone);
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

    fn others(&mut self) -> Vec<AnyWindowHandle> {
        let main = self.window;
        let windows = self.cx.update(|cx| cx.windows());
        windows.into_iter().filter(|it| *it != main).collect()
    }

    fn bounds_of(&mut self, window: AnyWindowHandle) -> Bounds<Pixels> {
        let bounds = window.update(self.cx, |_, window, _| window.window_bounds());
        bounds.expect("an open window").get_bounds()
    }

    fn page(&mut self) -> Entity<TasksView> {
        let shell = self.shell.clone();
        shell.read_with(self.cx, |shell, _| shell.tasks().expect("a page").clone())
    }

    fn setup(&mut self) -> ViewSetup {
        let page = self.page();
        page.read_with(self.cx, |page, _| page.setup().0.clone())
    }

    fn sights<T: Returns>(&mut self, page: &Entity<T>) -> Vec<Sight> {
        page.read_with(self.cx, T::sights)
    }

    fn chat_sight(&mut self, id: ConversationId) -> Option<Sight> {
        let shell = self.shell.clone();
        shell.read_with(self.cx, |shell, cx| shell.chat().read(cx).sight(id, cx))
    }

    /// Scrolls the messages on screen as a reader would.
    fn read_back(&mut self, message: usize, past: f32) {
        self.act(|shell, _, cx| {
            let scroller = shell.chat().read(cx).scroller().expect("messages").clone();
            let offset = ListOffset {
                item_ix: message,
                offset_in_item: px(past),
            };
            scroller.update(cx, |scroller, cx| scroller.scroll_to_offset(offset, cx));
        });
    }

    fn turn_wheel(&mut self, over: impl Into<ElementId>, down: f32) {
        let delta = ScrollDelta::Pixels(point(px(0.), px(-down)));
        self.step(|window, cx| window.scroll(over, delta, cx));
        self.settle();
    }

    fn first_item(&mut self) -> ElementId {
        let first = self.data(|data| data.inbox().next().expect("something new").id);
        ("inbox-item", first.0).into()
    }

    fn some_doc(&mut self) -> DocId {
        let docs = self.data(|data| {
            let docs = data.docs_in(DocHome::Channel(LAUNCH));
            docs.iter().map(|doc| doc.id).collect::<Vec<_>>()
        });
        *docs.first().expect("a document")
    }
}

fn a_filter() -> Filter {
    Filter {
        query: "a".into(),
        priority: Some(Priority::High),
        ..Filter::default()
    }
}

// Windows

#[gpui_kit::test]
async fn windows_return_behind_the_main_one(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    let doc = app.some_doc();
    app.act(|shell, window, cx| {
        shell.open_apart(Subject::Conversation(DESIGN), window, cx);
        shell.open_apart(Subject::Task(TASK), window, cx);
        shell.open_apart(Subject::Doc(doc), window, cx);
    });
    let others = app.others();
    assert_eq!(others.len(), 3);
    // One is closed by hand, and does not return.
    let task = others[1];
    task.update(app.cx, |_, window, cx| window.press(cmd!("w"), cx))
        .expect("it is open");
    app.settle();
    assert_eq!(app.others().len(), 2);
    app.cx.quit();
    let session = folder.session();
    assert!(session.contains("apart=conversation 3\n"), "{session}");
    assert!(session.contains(&format!("apart=doc {}\n", doc.0)));
    assert!(!session.contains("apart=task"));

    let session = session.replacen("apart-window=", "apart-window=windowed 210 90 700 500 ", 1);
    let session = session.replacen("500 windowed", "500\nnothing=", 1);
    folder.write(&session);
    folder.use_screen(later);
    let mut app = TestApp::start(later, &folder).await;
    let others = app.others();
    assert_eq!(others.len(), 2);
    let place = Bounds::new(point(px(210.), px(90.)), size(px(700.), px(500.)));
    assert_eq!(app.bounds_of(others[0]), place);
    // The keyboard is in the main window.
    let active = app.cx.update(|cx| cx.active_window());
    assert_eq!(active, Some(app.window));
    app.send("Di jendela utama");
    assert_eq!(app.last_message(LAUNCH), "Di jendela utama");

    // The main window takes the others along, which nobody closed.
    // What happened right before counts too.
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_conversation(OPERATIONS, window, cx);
        });
    });
    let mut window = VisualTestContext::from_window(app.window, app.cx);
    assert!(window.simulate_close());
    let main = app.window;
    main.update(app.cx, |_, window, _| window.remove_window())
        .expect("it is open");
    app.cx.run_until_parked();
    app.cx.quit();
    folder.use_screen(last);
    let mut app = TestApp::start(last, &folder).await;
    let others = app.others();
    assert_eq!(others.len(), 2);
    assert_eq!(app.bounds_of(others[0]), place);
    let shell = app.shell.clone();
    let here = shell.read_with(app.cx, |shell, cx| shell.chat().read(cx).conversation());
    assert_eq!(here, OPERATIONS);
}

#[gpui_kit::test]
async fn opened_by_the_computer_it_waits_for_someone(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    app.act(|shell, window, cx| {
        shell.open_apart(Subject::Conversation(DESIGN), window, cx);
    });
    app.cx.quit();

    fill_the_screen(&folder);

    // Nothing is forgotten if nobody comes.
    let mut app = TestApp::start_behind(later, &folder).await;
    assert_eq!(app.others().len(), 0);
    app.cx.quit();
    let session = folder.session();
    assert!(session.contains("apart=conversation 3\n"), "{session}");
    assert!(session.contains("window=fullscreen "), "{session}");

    let mut app = TestApp::start_behind(last, &folder).await;
    assert_eq!(app.others().len(), 0);
    assert!(!app.step(|window, _| window.is_fullscreen()));
    app.cx.update(inupm::show_main);
    app.settle();
    assert_eq!(app.others().len(), 1);
    assert!(app.step(|window, _| window.is_window_active() && window.is_fullscreen()));
}

/// The main window did so when the application ended.
fn fill_the_screen(folder: &Folder) {
    let session = folder.session();
    let lines = session
        .lines()
        .map(|line| match line.strip_prefix("window=") {
            Some(_) => "window=fullscreen 0 0 1440 900",
            None => line,
        });
    folder.write(&lines.collect::<Vec<_>>().join("\n"));
}

/// As when the workspace comes from the server a moment after the start.
#[gpui_kit::test]
async fn another_workspace_waits_for_someone_too(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    TestApp::start(cx, &folder).await.cx.quit();
    fill_the_screen(&folder);
    let mut app = TestApp::start_behind(later, &folder).await;
    app.act(|shell, window, cx| shell.switch_workspace(WorkspaceId(1), window, cx));
    assert!(!app.step(|window, _| window.is_fullscreen()));
    app.cx.update(inupm::show_main);
    app.settle();
    assert!(app.step(|window, _| window.is_fullscreen()));
}

#[gpui_kit::test]
async fn a_window_behind_reads_nothing_and_shares_the_draft(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    app.act(|shell, window, cx| {
        shell.open_apart(Subject::Conversation(DESIGN), window, cx);
        shell.open_apart(Subject::Conversation(LAUNCH), window, cx);
    });
    app.input("belum selesai");
    app.cx.quit();
    folder.use_screen(later);

    let mut app = TestApp::start(later, &folder).await;
    assert_eq!(app.others().len(), 2);
    let workspace = app.workspace.clone();
    workspace.update(app.cx, |data, cx| {
        assert!(data.mark_unread(DESIGN));
        cx.notify();
    });
    app.input(" juga ini");
    app.settle();
    app.cx.quit();
    folder.use_screen(last);

    let mut app = TestApp::start(last, &folder).await;
    assert!(app.chat(DESIGN, |chat| chat.is_unread() && chat.mine.is_kept_unread));
    let draft = app.data(|data| data.draft(DraftPlace::Chat(LAUNCH)).cloned());
    assert_eq!(&*draft.expect("the draft").text, "belum selesai juga ini");
    // Turning to it does what it always did.
    let main = app.window;
    app.window = app.others()[0];
    app.step(|window, _| window.activate_window());
    app.settle();
    app.step(|window, cx| window.press(cmd!("w"), cx));
    app.window = main;
    app.settle();
    assert!(!app.chat(DESIGN, inupm_domain::Conversation::is_unread));
}

#[gpui_kit::test]
async fn a_window_that_nobody_could_reach_is_moved(cx: &mut TestAppContext) {
    let folder = Folder::low();
    folder.write(
        "workspace=0\ndisplay=x\napart=conversation 3\napart-window=windowed 9000 90 700 500\n\
         apart-display=x\napart=task 214\napart-window=fullscreen 40 40 800 600\napart-display=x\n",
    );
    folder.use_screen(cx);
    let mut app = TestApp::start(cx, &folder).await;
    let others = app.others();
    assert_eq!(others.len(), 2);
    let bounds = app.bounds_of(others[0]);
    assert_eq!(bounds.size, size(px(700.), px(500.)));
    assert!(bounds.left() > px(0.) && bounds.right() < px(1920.));
    // One that filled the screen would hide the main window.
    let state = others[1].update(app.cx, |_, window, _| window.window_bounds());
    assert!(matches!(state, Ok(WindowBounds::Windowed(_))));
}

#[gpui_kit::test]
async fn windows_of_what_is_gone_stay_away(
    cx: &mut TestAppContext,
    other: &mut TestAppContext,
    out: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let apart = "apart=conversation 9999\napart=task 9999\napart=doc 9999\napart=call 1\n\
                 apart=conversation 3\napart=conversation 3\n";
    let folder = Folder::low();
    folder.write(&format!("workspace=0\n{apart}"));
    let mut app = TestApp::start(cx, &folder).await;
    assert_eq!(app.others().len(), 1);
    app.cx.quit();

    // They belong to one workspace.
    let elsewhere = Folder::low();
    elsewhere.write(&format!("workspace=1\n{apart}"));
    let mut app = TestApp::start(other, &elsewhere).await;
    assert_eq!(app.others().len(), 0);

    // Nothing shows behind the sign-in screen.
    app.act(|shell, window, cx| shell.open_apart(Subject::Conversation(DESIGN), window, cx));
    app.act(Shell::sign_out);
    app.cx.quit();
    assert!(!elsewhere.session().contains("apart"));
    elsewhere.write(&format!("workspace=0\n{apart}"));
    let mut app = TestApp::start(out, &elsewhere).await;
    assert_eq!(app.others().len(), 0);

    // Another workspace starts without what belonged to the first.
    let mut app = TestApp::start(last, &folder).await;
    app.act(|shell, window, cx| {
        shell.open_tasks(PROJECT, window, cx);
        shell.open_apart(Subject::Conversation(DESIGN), window, cx);
    });
    let page = app.page();
    page.update(app.cx, |page, cx| page.set_layout(Layout::Board, cx));
    app.act(|shell, window, cx| shell.switch_workspace(WorkspaceId(1), window, cx));
    app.cx.quit();
    let session = folder.session();
    assert!(session.contains("workspace=1"), "{session}");
    assert!(!session.contains("apart") && !session.contains("tasks="));
}

// Filters

#[gpui_kit::test]
async fn filters_return_without_what_is_gone(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    let tag = app.data(|data| data.used_tags().first().expect("a tag").id);
    let filter = Filter {
        tag: Some(tag),
        owner: Some(MemberId(3)),
        ..a_filter()
    };
    let setup = ViewSetup {
        layout: Layout::Board,
        filter: filter.clone(),
        ..ViewSetup::first(PROJECT)
    };
    app.act(|shell, window, cx| shell.open_tasks(PROJECT, window, cx));
    let page = app.page();
    app.step(|window, cx| {
        page.update(cx, |page, cx| page.resume(&setup, None, window, cx));
    });
    app.act(|shell, window, cx| shell.open_conversation(DESIGN, window, cx));
    app.cx.quit();

    // It waits for its page, and stays saved while nobody opens that.
    let mut app = TestApp::start(later, &folder).await;
    app.send("Tanpa membuka tugas");
    app.cx.quit();

    let mut app = TestApp::start(last, &folder).await;
    let workspace = app.workspace.clone();
    workspace.update(app.cx, |data, cx| {
        assert!(data.delete_tag(tag).is_some());
        cx.notify();
    });
    app.act(|shell, window, cx| shell.open_tasks(PROJECT, window, cx));
    let rest = Filter {
        tag: None::<TagId>,
        ..filter
    };
    let now = app.setup();
    assert_eq!((now.layout, now.filter), (Layout::Board, rest));
    // Someone sees that it is active, and can take it away.
    assert!(app.is_shown("clear-filters"));
}

#[gpui_kit::test]
async fn the_chosen_view_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    let setup = ViewSetup {
        filter: a_filter(),
        ..ViewSetup::first(PROJECT)
    };
    let workspace = app.workspace.clone();
    let view = workspace.update(app.cx, |data, cx| {
        cx.notify();
        data.save_view(PROJECT, "Penting", &setup)
    });
    let view = view.expect("a new name");
    app.act(|shell, window, cx| shell.open_tasks(PROJECT, window, cx));
    let page = app.page();
    page.update(app.cx, |page, cx| page.show_view(Some(view), cx));
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let page = app.page();
    let (setup, shown) = page.read_with(app.cx, |page, _| {
        let (setup, view) = page.setup();
        (setup.clone(), view)
    });
    assert_eq!(shown, Some(view));
    assert_eq!(setup.filter.priority, Some(Priority::High));
}

#[gpui_kit::test]
async fn the_search_and_the_inbox_return(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    let filter = MessageFilter {
        author: Some(MemberId(3)),
        ..MessageFilter::default()
    };
    app.act(|shell, window, cx| {
        shell.open_search(Some(("rak baru".into(), filter)), window, cx);
        let search = shell.search().expect("the page").clone();
        search.update(cx, |search, cx| search.show(SearchKind::Files, cx));
    });
    app.click("inbox");
    app.act(|shell, _, cx| {
        let inbox = shell.inbox().expect("the page").clone();
        inbox.update(cx, |inbox, cx| inbox.set_filter(InboxFilter::Tasks, cx));
    });
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    app.act(|shell, window, cx| {
        let inbox = shell.inbox().expect("it is on screen").read(cx);
        assert_eq!(inbox.filter(), InboxFilter::Tasks);
        assert!(shell.search().is_none());
        shell.open_search(None, window, cx);
        let search = shell.search().expect("the page").read(cx);
        assert_eq!(search.kind(), SearchKind::Files);
        assert_eq!(search.filter(), filter);
        assert_eq!(&*search.words(cx), "rak baru");
    });
}

// Scroll positions

#[gpui_kit::test]
async fn a_conversation_returns_to_its_message(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    app.visit(OPERATIONS);
    app.read_back(3, 5.);
    let sight = app.chat_sight(OPERATIONS).expect("it is scrolled up");
    let third = app.chat(OPERATIONS, |chat| chat.messages[3].id);
    assert_eq!((sight.id, sight.past), (third.0, 5.));
    app.visit(LAUNCH);
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    // This one was at its end, and follows what is new.
    assert_eq!(app.chat_sight(LAUNCH), None);
    // The other is not open yet. What comes in the meantime moves nothing.
    let workspace = app.workspace.clone();
    workspace.update(app.cx, |data, cx| {
        data.post(OPERATIONS, "Baru saja");
        cx.notify();
    });
    app.visit(OPERATIONS);
    app.settle();
    assert_eq!(app.chat_sight(OPERATIONS), Some(sight));
    workspace.update(app.cx, |data, cx| {
        data.post(OPERATIONS, "Satu lagi");
        cx.notify();
    });
    app.settle();
    assert_eq!(app.chat_sight(OPERATIONS), Some(sight));
    app.cx.quit();

    // Without its message it shows the end, as always.
    let lines = folder
        .session()
        .replace(&format!("0 {} ", third.0), "0 99999 ");
    folder.write(&lines);
    let mut app = TestApp::start(last, &folder).await;
    assert_eq!(
        app.shell
            .read_with(app.cx, |it, cx| it.chat().read(cx).conversation()),
        OPERATIONS
    );
    assert_eq!(app.chat_sight(OPERATIONS), None);
}

#[gpui_kit::test]
async fn tasks_return_to_their_row(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    app.act(|shell, window, cx| shell.open_tasks(PROJECT, window, cx));
    let list = app.page();
    list.update(app.cx, |page, cx| page.scroll_to_row(4, cx));
    app.settle();
    let in_list = app.sights(&list);
    assert_eq!(in_list.len(), 1);
    app.act(|shell, window, cx| shell.open_tasks(Scope::Mine, window, cx));
    let board = app.page();
    board.update(app.cx, |page, cx| {
        page.set_layout(Layout::Board, cx);
        page.scroll_to_row(1, cx);
    });
    app.settle();
    let on_board = app.sights(&board);
    assert_ne!(on_board, []);
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let board = app.page();
    assert_eq!(app.sights(&board), on_board);
    app.act(|shell, window, cx| shell.open_tasks(PROJECT, window, cx));
    let list = app.page();
    assert_eq!(app.sights(&list), in_list);
}

#[gpui_kit::test]
async fn documents_and_pages_return_to_their_place(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    let doc = app.data(|data| {
        let docs = data.all_docs().into_iter();
        let longest = docs.max_by_key(|doc| doc.body().len());
        longest.expect("a document").id
    });
    app.act(|shell, window, cx| shell.open_doc(doc, window, cx));
    app.turn_wheel("doc-lines", 90.);
    let read = |shell: &Shell| shell.doc().expect("the document").clone();
    let page = app.shell.read_with(app.cx, |shell, _| read(shell));
    let in_doc = app.sights(&page);
    assert_eq!(in_doc.len(), 1);
    app.act(Shell::open_goals);
    let goal = app.data(|data| {
        let quarter = Quarter::of(data.now());
        data.goals(quarter).next().expect("a goal").id
    });
    app.turn_wheel(("goal", goal.0), 70.);
    let goals = app
        .shell
        .read_with(app.cx, |shell, _| shell.goals().expect("the page").clone());
    let in_goals = app.sights(&goals);
    assert_eq!(in_goals.len(), 1);
    app.click("inbox");
    let item = app.first_item();
    app.turn_wheel(item, 160.);
    let inbox = app
        .shell
        .read_with(app.cx, |shell, _| shell.inbox().expect("the page").clone());
    let in_inbox = app.sights(&inbox);
    assert_eq!(in_inbox.len(), 1);
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let inbox = app.shell.read_with(app.cx, |shell, _| {
        shell.inbox().expect("it is on screen").clone()
    });
    assert_eq!(app.sights(&inbox), in_inbox);
    app.act(Shell::open_goals);
    let goals = app
        .shell
        .read_with(app.cx, |shell, _| shell.goals().expect("the page").clone());
    assert_eq!(app.sights(&goals), in_goals);
    app.act(|shell, window, cx| shell.open_doc(doc, window, cx));
    let page = app.shell.read_with(app.cx, |shell, _| read(shell));
    assert_eq!(app.sights(&page), in_doc);
}

// Saving

#[gpui_kit::test]
async fn scrolling_is_saved_a_moment_later_and_rest_writes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    app.visit(OPERATIONS);
    for _ in 0..8 {
        app.settle();
    }
    let before = folder.session();
    app.click("inbox");
    app.settle();
    app.settle();
    let there = folder.session();
    assert_ne!(there, before);
    let delta = ScrollDelta::Pixels(point(px(0.), px(-160.)));
    let item = app.first_item();
    app.step(|window, cx| window.scroll(item, delta, cx));
    // Not with the frame that it moved.
    assert_eq!(folder.session(), there);
    app.settle();
    app.settle();
    let scrolled = folder.session();
    assert_ne!(scrolled, there);

    let session = folder.0.join("session");
    fs::remove_file(&session).expect("remove it");
    app.cx.executor().advance_clock(Duration::from_secs(20));
    app.cx.run_until_parked();
    assert!(!session.exists());
}

#[gpui_kit::test]
async fn damaged_and_very_long_sessions_open(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::low();
    let gone = ViewSetup {
        layout: Layout::Board,
        ..ViewSetup::first(PROJECT)
    };
    let gone = gone.to_line();
    folder.write(&format!(
        "workspace=0\nplace=tasks mine\ntasks=- 00 mine\ntasks=- {gone} project 999\n\
         at=0 1 2 inf inbox\napart=\n=\n"
    ));
    let mut app = TestApp::start(cx, &folder).await;
    assert_eq!(app.setup(), ViewSetup::first(Scope::Mine));
    app.press(cmd!("\\"));
    app.cx.quit();
    assert!(!folder.session().contains("tasks="));

    let mut long = String::from("workspace=0\nplace=inbox\n");
    for ix in 0..20_000 {
        let ix = ix.to_string();
        long.extend(["at=0 ", &ix, " 0 0 conversation ", &ix, "\n"]);
        long += "apart=conversation 3\nlayout=board mine\n";
    }
    folder.write(&long);
    let mut app = TestApp::start(later, &folder).await;
    assert_eq!(app.others().len(), 1);
    app.cx.quit();
    assert!(folder.session().len() < 4_000);
}
