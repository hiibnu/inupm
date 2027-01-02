//! What pages look like after a restart: what someone chose on them, and where
//! whole pages are scrolled to, in the main window and in the others.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::{
    cell::Cell,
    env, fs,
    path::PathBuf,
    process,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use common::TestApp;
use gpui_kit::{
    AnyWindowHandle, Context, ElementId, Entity, ScrollDelta, TestAppContext, Window,
    component::Root, point, px, test::TestWindowExt,
};
use inupm::{Mode, Shell, Side, Subject};
use inupm_domain::{
    Access, Attachment, ChatTab, ConversationId, DocHome, FileId, FileScope, Layout, ProjectId,
    Query, RuleHome, Scope, ViewSetup,
};
use inupm_tasks::TasksView;
use inupm_ui::{Chosen, Returns, Sight, id_of_words};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const PROJECT: ProjectId = ProjectId(1);
/// Friday, 8 January 2027.
const TODAY: u32 = 99;

/// A folder of this test alone, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("inupm-returning-pages-{}-{number}", process::id());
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

    fn act<R>(
        &mut self,
        then: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let done = self.step(|window, cx| shell.update(cx, |shell, cx| then(shell, window, cx)));
        self.settle();
        done
    }

    /// Goes on in the only extra window.
    fn turn_to_other(&mut self) {
        let main = self.window;
        let windows = self.cx.update(|cx| cx.windows());
        let mut others = windows.into_iter().filter(|it| *it != main);
        let other: AnyWindowHandle = others.next().expect("another window");
        assert_eq!(others.next(), None);
        let shell = other.update(self.cx, |root, _, cx| {
            let root = root.downcast::<Root>().expect("the root");
            root.read(cx).view().clone().downcast::<Shell>().ok()
        });
        self.shell = shell.expect("it is open").expect("a shell");
        self.window = other;
        self.settle();
    }

    fn page<T: 'static>(&mut self, get: impl FnOnce(&Shell) -> Option<&Entity<T>>) -> Entity<T> {
        let page = self
            .shell
            .read_with(self.cx, |shell, _| get(shell).cloned());
        page.expect("the page")
    }

    fn tasks(&mut self) -> Entity<TasksView> {
        self.page(Shell::tasks)
    }

    fn open_tasks(&mut self, layout: Layout) -> Entity<TasksView> {
        self.act(|shell, window, cx| shell.open_tasks(Scope::Project(PROJECT), window, cx));
        let page = self.tasks();
        page.update(self.cx, |page, cx| page.set_layout(layout, cx));
        self.settle();
        page
    }

    fn chosen<T: Returns>(&mut self, page: &Entity<T>) -> Chosen {
        page.read_with(self.cx, T::chosen)
    }

    fn sights<T: Returns>(&mut self, page: &Entity<T>) -> Vec<Sight> {
        page.read_with(self.cx, T::sights)
    }

    /// What both a page and its scroll position say.
    fn look<T: Returns>(&mut self, page: &Entity<T>) -> (Chosen, Vec<Sight>) {
        (self.chosen(page), self.sights(page))
    }

    fn turn_wheel(&mut self, over: impl Into<ElementId>, down: f32) {
        let delta = ScrollDelta::Pixels(point(px(0.), px(-down)));
        self.step(|window, cx| window.scroll(over, delta, cx));
        self.settle();
    }

    /// Which files of a scope have a row on screen.
    fn files_shown(&mut self, scope: FileScope) -> Vec<bool> {
        let files = self.data(|data| {
            let files = data.find_files(scope, &Query::default(), None);
            files.iter().map(|it| it.file.id.0).collect::<Vec<_>>()
        });
        let rows = files.into_iter();
        rows.map(|id| self.is_shown(("file-row-menu", id)))
            .collect()
    }

    fn first_doc(&mut self, home: DocHome) -> ElementId {
        let first = self.data(|data| data.docs_in(home).first().expect("a document").id);
        ("doc-row", first.0).into()
    }

    fn add_files(&mut self, chat: ConversationId) {
        let workspace = self.workspace.clone();
        workspace.update(self.cx, |data, cx| {
            let found = data.find_files(FileScope::Chat(chat), &Query::default(), None);
            let known = found.first().expect("a file").file.clone();
            let files = (0..30).map(|ix| Attachment {
                id: FileId(9_000 + ix),
                ..known.clone()
            });
            assert!(data.post_with(chat, "Arsip", files.collect()).is_some());
            cx.notify();
        });
    }

    fn add_docs(&mut self, home: DocHome) {
        let workspace = self.workspace.clone();
        workspace.update(self.cx, |data, cx| {
            for ix in 0..30 {
                assert!(
                    data.create_doc(home, &format!("Catatan {ix}"), "")
                        .is_some()
                );
            }
            cx.notify();
        });
    }
}

fn calendar() -> ViewSetup {
    ViewSetup {
        layout: Layout::Calendar,
        ..ViewSetup::first(Scope::Channel(LAUNCH))
    }
}

/// The value of a line of the session, in which a test changes a few words.
fn line_with(session: &str, start: &str) -> String {
    let line = session.lines().find(|line| line.starts_with(start));
    line.unwrap_or_else(|| panic!("{start} in {session}"))
        .to_owned()
}

// What someone chose

#[gpui_kit::test]
async fn lists_of_files_and_documents_return(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    let chat = FileScope::Chat(LAUNCH);
    app.click("tab-files");
    let all = app.files_shown(chat);
    app.input("a");
    app.settle();
    app.click("file-kind");
    app.pick(2);
    let some = app.files_shown(chat);
    assert_ne!(some, all);
    let files = app.page(|shell| shell.files(chat));
    let in_chat = app.chosen(&files);
    assert_eq!(in_chat.words(), "a");
    assert!(in_chat.get("kind").is_some());
    app.act(|shell, window, cx| shell.open_docs(DocHome::Project(PROJECT), window, cx));
    app.input("rak 100%");
    app.settle();
    app.act(|shell, window, cx| shell.show_tab(ChatTab::Files, window, cx));
    app.input("  dua kata");
    app.settle();
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let files = app.page(|shell| shell.files(FileScope::Project(PROJECT)));
    assert_eq!(app.chosen(&files).words(), "  dua kata");
    app.act(|shell, window, cx| shell.show_tab(ChatTab::Docs, window, cx));
    let docs = app.page(|shell| shell.docs(DocHome::Project(PROJECT)));
    assert_eq!(app.chosen(&docs).words(), "rak 100%");
    app.visit(LAUNCH);
    let files = app.page(|shell| shell.files(chat));
    assert_eq!(app.chosen(&files), in_chat);
    assert_eq!(app.files_shown(chat), some);
}

#[gpui_kit::test]
async fn channels_members_and_goals_return(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    app.act(Shell::open_channels);
    app.click("channels-archived");
    app.input("a");
    app.settle();
    let channels = app.page(Shell::channels);
    let in_channels = app.chosen(&channels);
    assert_eq!(
        (in_channels.get("part"), in_channels.words()),
        (Some("archived"), "a")
    );
    app.act(Shell::open_goals);
    app.click("next-quarter");
    let goals = app.page(Shell::goals);
    let in_goals = app.chosen(&goals);
    assert_eq!(in_goals.get("quarter"), Some("2027-2"));
    app.act(|shell, window, cx| shell.open_members(Side::People, window, cx));
    app.click("members-roles");
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let members = app.page(Shell::members);
    assert_eq!(app.chosen(&members).get("side"), Some("roles"));
    app.act(Shell::open_channels);
    let channels = app.page(Shell::channels);
    assert_eq!(app.chosen(&channels), in_channels);
    app.act(Shell::open_goals);
    let goals = app.page(Shell::goals);
    assert_eq!(app.chosen(&goals), in_goals);
}

#[gpui_kit::test]
async fn the_rules_of_a_place_return_while_it_is_there(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    let place = Some(RuleHome::Project(PROJECT));
    app.act(|shell, window, cx| shell.open_rules(place, window, cx));
    app.cx.quit();
    let mut app = TestApp::start(later, &folder).await;
    let rules = app.page(Shell::rules);
    assert_eq!(rules.read_with(app.cx, |page, _| page.place()), place);
    app.cx.quit();

    let session = folder.session();
    folder.write(&session.replace("page=project:1 ", "page=project:999 "));
    let mut app = TestApp::start(last, &folder).await;
    let rules = app.page(Shell::rules);
    assert_eq!(rules.read_with(app.cx, |page, _| page.place()), None);
}

#[gpui_kit::test]
async fn folded_groups_return(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    let page = app.open_tasks(Layout::List);
    let rows = |app: &mut TestApp| {
        let tasks = app.data(|data| {
            let of_project = data.tasks().filter(|task| task.project == PROJECT);
            of_project.map(|task| task.id.0).collect::<Vec<_>>()
        });
        let rows = tasks.into_iter();
        rows.map(|id| app.is_shown(("task", id)))
            .collect::<Vec<_>>()
    };
    let all = rows(&mut app);
    app.click(("task-group", 0u64));
    let some = rows(&mut app);
    assert_ne!(some, all);
    assert_eq!(app.chosen(&page).all("fold").count(), 1);
    // Another page has its own.
    app.act(|shell, window, cx| shell.open_tasks(Scope::Mine, window, cx));
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let mine = app.tasks();
    assert_eq!(app.chosen(&mine), Chosen::default());
    app.open_tasks(Layout::List);
    assert_eq!(rows(&mut app), some);
    app.cx.quit();

    let fold = line_with(&folder.session(), "page=fold:stage-");
    let session = folder.session();
    folder.write(&session.replace(&fold, "page=fold:stage-9999 tasks project 1"));
    let mut app = TestApp::start(last, &folder).await;
    let page = app.tasks();
    assert_eq!(app.chosen(&page), Chosen::default());
    assert_eq!(rows(&mut app), all);
}

// Extra windows

#[gpui_kit::test]
async fn an_extra_window_returns_with_its_sides(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    app.add_docs(DocHome::Channel(DESIGN));
    app.act(|shell, window, cx| shell.open_apart(Subject::Conversation(DESIGN), window, cx));
    let main = app.window;
    app.turn_to_other();
    app.click("tab-files");
    app.input("tak ada");
    app.click("tab-tasks");
    let tasks = app.tasks();
    tasks.update(app.cx, |page, cx| page.set_layout(Layout::Calendar, cx));
    app.settle();
    app.click("calendar-next");
    let in_tasks = app.chosen(&tasks);
    assert_eq!(in_tasks.get("month"), Some("123"));
    app.click("tab-docs");
    let row = app.first_doc(DocHome::Channel(DESIGN));
    app.turn_wheel(row, 200.);
    let docs = app.page(|shell| shell.docs(DocHome::Channel(DESIGN)));
    let in_docs = app.look(&docs);
    assert_eq!(in_docs.1.len(), 1);
    // Another window can leave the conversation at another side.
    let workspace = app.workspace.clone();
    workspace.update(app.cx, |data, cx| {
        assert!(data.set_chat_tab(DESIGN, ChatTab::Messages));
        assert!(data.mark_unread(DESIGN));
        cx.notify();
    });
    app.window = main;
    app.settle();
    app.cx.quit();
    folder.use_screen(later);

    let mut app = TestApp::start(later, &folder).await;
    // The main window does not take over what belongs to the other.
    assert!(
        !folder
            .session()
            .lines()
            .any(|line| line.starts_with("page="))
    );
    app.turn_to_other();
    let docs = app.page(|shell| shell.docs(DocHome::Channel(DESIGN)));
    assert_eq!(app.look(&docs), in_docs);
    app.step(|window, _| window.activate_window());
    app.settle();
    // Nobody saw a message there.
    assert!(app.chat(DESIGN, |chat| chat.is_unread() && chat.mine.is_kept_unread));
    app.click("tab-messages");
    assert!(app.is_shown("composer"));
    app.click("tab-tasks");
    let tasks = app.tasks();
    let layout = tasks.read_with(app.cx, |page, _| page.layout());
    assert_eq!((layout, app.chosen(&tasks)), (Layout::Calendar, in_tasks));
    app.click("tab-files");
    let files = app.page(|shell| shell.files(FileScope::Chat(DESIGN)));
    assert_eq!(app.chosen(&files).words(), "tak ada");
}

// Scroll positions

#[gpui_kit::test]
async fn the_sides_of_a_conversation_return_to_their_row(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    let home = DocHome::Channel(LAUNCH);
    app.add_docs(home);
    app.add_files(LAUNCH);
    app.click("tab-docs");
    let row = app.first_doc(home);
    app.turn_wheel(row, 300.);
    let docs = app.page(|shell| shell.docs(home));
    let in_docs = app.sights(&docs);
    assert_eq!(in_docs.len(), 1);
    app.click("tab-files");
    let scope = FileScope::Chat(LAUNCH);
    app.turn_wheel("file-list", 120.);
    let files = app.page(|shell| shell.files(scope));
    let in_files = app.sights(&files);
    assert_eq!(in_files.len(), 1);
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let files = app.page(|shell| shell.files(scope));
    assert_eq!(app.sights(&files), in_files);
    app.click("tab-docs");
    let docs = app.page(|shell| shell.docs(home));
    assert_eq!(app.sights(&docs), in_docs);
}

#[gpui_kit::test]
async fn an_overview_returns_to_its_place(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    let page = app.open_tasks(Layout::Overview);
    app.turn_wheel("overview-blocked", 150.);
    let before = app.sights(&page);
    assert_eq!(before.len(), 1);
    app.cx.quit();
    let mut app = TestApp::start(later, &folder).await;
    let page = app.tasks();
    assert_eq!(app.sights(&page), before);
    let top = app.step(|window, _| window.find("overview").bounds().top());
    app.turn_wheel("overview", -10_000.);
    let start = app.step(|window, _| window.find("overview").bounds().top());
    assert_eq!(start - top, px(150.));
}

/// With one column, which the page has only once it knows how narrow it is.
#[gpui_kit::test]
async fn a_narrow_overview_returns_to_its_place(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::low();
    folder.write("window=windowed 0 0 960 640\nsidebar=true\n");
    let mut app = TestApp::start(cx, &folder).await;
    let page = app.open_tasks(Layout::Overview);
    let end = |app: &mut TestApp| {
        app.step(|window, _| {
            let last = window.find("overview").bounds();
            (last.top(), last.bottom())
        })
    };
    app.turn_wheel("overview-blocked", 900.);
    let (before, place) = (app.sights(&page), end(&mut app));
    assert_eq!(before.len(), 1);
    assert_ne!(before[0].id, id_of_words("attention"));
    app.cx.quit();
    let mut app = TestApp::start(later, &folder).await;
    let page = app.tasks();
    assert_eq!((app.sights(&page), end(&mut app)), (before, place));
}

/// So small that the week of today is not in sight at first.
#[gpui_kit::test]
async fn a_small_calendar_shows_the_week_of_today(cx: &mut TestAppContext) {
    let folder = Folder::low();
    folder.write(
        "workspace=0\ndisplay=x\napart=conversation 1\napart-window=windowed 0 0 560 480\n\
         apart-display=x\napart-page=side:tasks conversation 1\n\
         apart-page=month:61 calendar-today:70 tasks channel 1\n",
    );
    folder.use_screen(cx);
    let lines = folder.session().replace(
        "apart-page=month",
        &format!(
            "apart-tasks=- {} channel 1\napart-page=month",
            calendar().to_line()
        ),
    );
    folder.write(&lines);
    let mut app = TestApp::start(cx, &folder).await;
    app.turn_to_other();
    let (area, today) = app.step(|window, _| {
        let today = window.find(("calendar-day", u64::from(TODAY)));
        (window.find("month").bounds(), today.bounds())
    });
    assert!(area.top() <= today.top() && today.top() < area.bottom());
    let first = app.step(|window, _| window.find(("calendar-day", 92u64)).bounds());
    assert!(first.top() < area.top(), "{first:?} in {area:?}");
}

#[gpui_kit::test]
async fn a_calendar_returns_to_its_days(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    let page = app.open_tasks(Layout::Calendar);
    app.click("calendar-next");
    app.click("calendar-next");
    app.turn_wheel("month", 90.);
    let before = app.look(&page);
    assert_eq!(before.0.get("month"), Some("151"));
    assert_eq!(before.0.get("calendar-today"), None);
    assert_eq!(before.1.len(), 1);
    let day = ("calendar-day", 172u64);
    let place = app.step(|window, _| window.find(day).bounds());
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let page = app.tasks();
    assert_eq!(app.look(&page), before);
    assert_eq!(app.step(|window, _| window.find(day).bounds()), place);
    // One that follows today says so, once it is not as it opens anyway.
    app.click("calendar-today");
    app.turn_wheel("month", -10_000.);
    assert_eq!(app.chosen(&page), Chosen::default());
    app.click("calendar-by-week");
    assert_eq!(app.chosen(&page).get("week"), Some("95"));
    app.cx.quit();
    let line = line_with(&folder.session(), "page=week:95 calendar-today:99 ");
    let week = line.replace("week:95 calendar-today:99", "week:95 calendar-today:98");
    let session = folder.session().replace(&line, &week);
    folder.write(&session);
    let mut app = TestApp::start(last, &folder).await;
    assert!(app.is_shown(("calendar-day", u64::from(TODAY))));
}

#[gpui_kit::test]
async fn a_calendar_with_today_moves_on_with_the_day(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::low();
    let first = |today: u32| {
        format!(
            "window=windowed 0 0 1440 640\nworkspace=0\nplace=tasks project 1\n\
             layout=calendar project 1\nat=0 67 1 10.0 tasks project 1\n\
             page=month:61 calendar-today:{today} tasks project 1\n"
        )
    };
    // Closed in December, with the today of that time on screen.
    folder.write(&first(70));
    let mut app = TestApp::start(cx, &folder).await;
    let page = app.tasks();
    let month = page.read_with(app.cx, |page, _| page.month());
    assert_eq!((month.year, month.number), (2027, 1));
    let (area, today) = app.step(|window, _| {
        let today = window.find(("calendar-day", u64::from(TODAY)));
        (window.find("month").bounds(), today.bounds())
    });
    assert!(area.top() <= today.top() && today.bottom() <= area.bottom());

    // Closed today while December was on screen.
    folder.write(&first(TODAY));
    let mut app = TestApp::start(later, &folder).await;
    let page = app.tasks();
    let (chosen, sights) = app.look(&page);
    assert_eq!((chosen.get("month"), sights[0].id), (Some("61"), 67));

    // Nothing that makes no sense turns the page.
    folder.write(&first(70).replace("month:61", "month:99999999999"));
    let mut app = TestApp::start(last, &folder).await;
    assert!(app.is_shown(("calendar-day", u64::from(TODAY))));
}

#[gpui_kit::test]
async fn a_timeline_returns_to_its_days(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    let page = app.open_tasks(Layout::Timeline);
    assert_eq!(app.chosen(&page), Chosen::default());
    app.click("timeline-by-day");
    app.click("timeline-next");
    let aside = ScrollDelta::Pixels(point(px(-23.), px(0.)));
    app.step(|window, cx| window.scroll("timeline", aside, cx));
    app.settle();
    app.turn_wheel("timeline", 120.);
    let before = app.look(&page);
    assert_eq!(before.0.get("zoom"), Some("day"));
    let days = before.0.get("days").expect("the days").to_owned();
    assert!(!days.ends_with("-0.000"), "{days}");
    assert_eq!(before.1.len(), 1);
    app.cx.quit();

    let mut app = TestApp::start(later, &folder).await;
    let page = app.tasks();
    assert_eq!(app.look(&page), before);
    app.cx.quit();

    // Later, with the today of that time on screen.
    let line = line_with(&folder.session(), "page=zoom:day ");
    let then = "page=zoom:month days:20-0.500 timeline-today:50 tasks project 1";
    folder.write(&folder.session().replace(&line, then));
    let mut app = TestApp::start(last, &folder).await;
    let page = app.tasks();
    let chosen = app.chosen(&page);
    assert_eq!(
        (chosen.get("zoom"), chosen.get("days")),
        (Some("month"), None)
    );
}

// The file

#[gpui_kit::test]
async fn sessions_with_nonsense_about_pages_open(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::low();
    folder.write(
        "workspace=0\nplace=chat-files 1\npage=\npage=kind:spam files 1\npage=words:x\n\
         page=kind:sheet nowhere\npage=quarter:9-9 goals\npage=side:perhaps conversation 1\n\
         page=days:NaN-NaN zoom:x tasks mine\napart-page=words:a files 1\napart=conversation 3\n\
         apart-page=side:docs conversation 3\napart-page=x\napart-side-at=0 1 2 3\n",
    );
    let mut app = TestApp::start(cx, &folder).await;
    assert!(app.is_shown("composer"));
    app.act(Shell::open_goals);
    app.act(|shell, window, cx| shell.open_tasks(Scope::Mine, window, cx));
    app.cx.quit();
    let session = folder.session();
    assert!(
        !session.contains("quarter") && !session.contains("days"),
        "{session}"
    );

    let mut long = String::from("workspace=0\napart=conversation 3\n");
    for ix in 0..20_000 {
        let ix = ix.to_string();
        long.extend([
            "page=words:",
            &ix,
            " files 1\npage=words:x files ",
            &ix,
            "\n",
        ]);
        long.extend([
            "apart-page=words:x files ",
            &ix,
            "\napart-side-at=0 1 0 0 files ",
            &ix,
        ]);
        long += "\n";
    }
    long.extend(["page=", &"fold:tag-1 ".repeat(20_000), "tasks mine\n"]);
    folder.write(&long);
    let app = TestApp::start(later, &folder).await;
    app.cx.quit();
    assert!(folder.session().len() < 6_000);
}

// What the checks after the first version found

fn page_lines(session: &str) -> Vec<String> {
    let lines = session.lines().filter(|line| line.starts_with("page="));
    lines.map(str::to_owned).collect()
}

/// The workspace knows the messages as the open side, because another window
/// turned to them last. This one shows another side, so nobody sees a message.
#[gpui_kit::test]
async fn a_side_that_returns_in_the_main_window_reads_nothing(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    app.click("tab-docs");
    let workspace = app.workspace.clone();
    workspace.update(app.cx, |data, cx| {
        assert!(data.set_chat_tab(LAUNCH, ChatTab::Messages));
        assert!(data.mark_unread(LAUNCH));
        cx.notify();
    });
    app.settle();
    // The office lies above the conversation, which stays as it is.
    app.act(|shell, window, cx| shell.set_mode(Mode::Office, false, window, cx));
    app.act(|shell, window, cx| shell.set_mode(Mode::Work, false, window, cx));
    assert!(app.chat(LAUNCH, |chat| chat.mine.is_kept_unread));
    app.act(|shell, window, cx| shell.set_mode(Mode::Office, false, window, cx));
    app.cx.quit();
    assert_eq!(
        page_lines(&folder.session()),
        ["page=side:docs conversation 1"]
    );

    let mut app = TestApp::start(later, &folder).await;
    assert!(app.is_shown("new-doc"));
    assert!(app.chat(LAUNCH, |chat| chat.is_unread() && chat.mine.is_kept_unread));
    app.click("tab-messages");
    assert!(app.is_shown("composer"));
    assert!(app.chat(LAUNCH, |chat| !chat.mine.is_kept_unread));
    app.cx.quit();
    let mut app = TestApp::start(last, &folder).await;
    assert!(app.is_shown("composer"));
}

/// The side belonged to a conversation that is not opened again. It must not
/// cover the messages when someone comes to see them much later.
#[gpui_kit::test]
async fn a_side_does_not_wait_for_a_later_visit(cx: &mut TestAppContext) {
    let folder = Folder::new();
    fs::create_dir_all(&folder.0).expect("the folder");
    folder.write(
        "workspace=0\nplace=conversation 999\nbeside=3\npage=side:docs conversation 3\n\
         page=words:a chat-docs 3\n",
    );
    let mut app = TestApp::start(cx, &folder).await;
    let message = app.chat(DESIGN, |chat| chat.messages[0].id);
    app.act(|shell, window, cx| shell.go_to_message(DESIGN, message, window, cx));
    assert!(app.is_shown("composer"));
    app.click("tab-docs");
    let docs = app.page(|shell| shell.docs(DocHome::Channel(DESIGN)));
    assert_eq!(app.chosen(&docs).words(), "a");
}

#[gpui_kit::test]
async fn both_sides_of_two_conversations_return(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    app.act(|shell, window, cx| shell.open_beside(DESIGN, window, cx));
    app.act(|shell, window, cx| shell.show_tab(ChatTab::Files, window, cx));
    app.input("b");
    app.settle();
    // Someone turned to the messages of both elsewhere.
    let workspace = app.workspace.clone();
    workspace.update(app.cx, |data, cx| {
        assert!(data.set_chat_tab(DESIGN, ChatTab::Messages));
        cx.notify();
    });
    app.settle();
    app.cx.quit();
    let mut app = TestApp::start(later, &folder).await;
    assert!(app.is_shown("composer"));
    let files = app.page(|shell| shell.files(FileScope::Chat(DESIGN)));
    assert_eq!(app.chosen(&files).words(), "b");
    assert!(app.is_shown("file-kind"));
}

/// Words and a place in what they found, on pages that nobody opened before the
/// application ended again. What was reset stays so.
#[gpui_kit::test]
async fn pages_wait_through_a_second_restart(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    third: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::low();
    let home = DocHome::Project(PROJECT);
    let mut app = TestApp::start(cx, &folder).await;
    app.add_docs(home);
    app.act(|shell, window, cx| shell.open_docs(home, window, cx));
    app.input("Catatan");
    app.settle();
    let row = app.first_doc(home);
    app.turn_wheel(row, 300.);
    let docs = app.page(|shell| shell.docs(home));
    let in_docs = app.look(&docs);
    assert_eq!((in_docs.0.words(), in_docs.1.len()), ("Catatan", 1));
    let page = app.open_tasks(Layout::Timeline);
    app.click("timeline-next");
    let in_tasks = app.look(&page);
    app.act(Shell::open_goals);
    app.click("next-quarter");
    app.visit(LAUNCH);
    app.cx.quit();
    let before = page_lines(&folder.session());
    assert_eq!(before.len(), 3, "{before:?}");

    let app = TestApp::start(later, &folder).await;
    app.cx.quit();
    let mut waiting = page_lines(&folder.session());
    waiting.sort();
    let mut before = before;
    before.sort();
    assert_eq!(waiting, before);

    let mut app = TestApp::start(third, &folder).await;
    app.act(|shell, window, cx| shell.open_docs(home, window, cx));
    let docs = app.page(|shell| shell.docs(home));
    assert_eq!(app.look(&docs), in_docs);
    let page = app.open_tasks(Layout::Timeline);
    assert_eq!(app.look(&page), in_tasks);
    app.click("timeline-today");
    app.act(Shell::open_goals);
    app.click("previous-quarter");
    app.act(|shell, window, cx| shell.open_docs(home, window, cx));
    app.press("escape");
    app.settle();
    app.cx.quit();
    assert_eq!(page_lines(&folder.session()), Vec::<String>::new());
    let mut app = TestApp::start(last, &folder).await;
    let docs = app.page(|shell| shell.docs(home));
    assert_eq!(app.chosen(&docs), Chosen::default());
}

#[gpui_kit::test]
async fn pages_that_returned_rest_and_write_nothing(cx: &mut TestAppContext) {
    let first = |layout: &str, page: &str| {
        format!(
            "window=windowed 0 0 1440 640\nworkspace=0\nplace=tasks project 1\n\
             layout={layout} project 1\n{page}\n"
        )
    };
    let folder = Folder::low();
    folder.write(&first(
        "calendar",
        "at=0 67 1 10.0 tasks project 1\npage=month:61 tasks project 1",
    ));
    let mut app = TestApp::start(cx, &folder).await;
    let page = app.tasks();
    for layout in [Layout::Calendar, Layout::Overview, Layout::Timeline] {
        page.update(app.cx, |page, cx| page.set_layout(layout, cx));
        for _ in 0..8 {
            app.settle();
        }
        let session = folder.0.join("session");
        fs::remove_file(&session).expect("remove it");
        app.cx.executor().advance_clock(Duration::from_secs(20));
        app.cx.run_until_parked();
        assert!(!session.exists(), "{layout:?}");
        let is_asked = Rc::new(Cell::new(false));
        let noted = is_asked.clone();
        let watching = app
            .cx
            .update(|cx| cx.observe(&page, move |_, _| noted.set(true)));
        for _ in 0..4 {
            app.step(Window::simulate_next_frame);
        }
        assert!(!is_asked.get(), "{layout:?}");
        drop(watching);
        // So that the next layout is a change to write.
        app.settle();
    }
}

/// A guest sees neither the list of channels nor the goals, the rules, and the
/// members.
#[gpui_kit::test]
async fn what_someone_may_not_open_is_dropped(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, &folder).await;
    let workspace = app.workspace.clone();
    workspace.update(app.cx, |data, cx| {
        let mut others = data.members().iter().map(|member| member.id);
        let other = others.find(|id| *id != data.me()).expect("a colleague");
        assert!(data.set_access(other, Access::Owner).is_some());
        assert!(data.set_access(data.me(), Access::Guest).is_some());
        cx.notify();
    });
    app.settle();
    app.cx.quit();
    folder.write(
        "workspace=0\nplace=members\npage=side:audit members\npage=quarter:2027-2 goals\n\
         page=part:new channels\npage=project:1 automation\npage=words:a chat-files 1\n",
    );
    let app = TestApp::start(later, &folder).await;
    assert!(
        app.shell
            .read_with(app.cx, |shell, _| shell.members().is_none())
    );
    app.cx.quit();
    let lines = page_lines(&folder.session());
    assert!(lines.len() <= 1, "{lines:?}");
}

#[gpui_kit::test]
async fn an_extra_window_keeps_its_sides_until_someone_turns_to_it(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    fs::create_dir_all(&folder.0).expect("the folder");
    folder.write(&format!(
        "workspace=0\nplace=inbox\npage=words:utama files 1\napart=conversation 3\n\
         apart-tasks=- {} channel 3\napart-page=side:docs conversation 3\n\
         apart-page=words:a chat-files 3\napart-page=month:61 fold:tag-none tasks channel 3\n\
         apart-side-at=0 67 1 10.0 tasks channel 3\n",
        calendar().to_line()
    ));
    let app = TestApp::start(cx, &folder).await;
    app.cx.quit();
    let session = folder.session();
    for line in [
        "page=words:utama files 1",
        "apart-page=side:docs conversation 3",
        "apart-page=words:a chat-files 3",
        "apart-page=month:61 fold:tag-none tasks channel 3",
        "apart-side-at=0 67 1 10.0 tasks channel 3",
    ] {
        assert!(session.lines().any(|it| it == line), "{line} in {session}");
    }
    // Nothing of it is left for whoever signs in next.
    let mut app = TestApp::start(later, &folder).await;
    app.act(Shell::sign_out);
    app.settle();
    app.cx.quit();
    let session = folder.session();
    assert!(!session.contains("page="), "{session}");
}

#[gpui_kit::test]
async fn days_at_the_ends_of_time_open(cx: &mut TestAppContext) {
    let folder = Folder::low();
    let mut app = TestApp::start(cx, &folder).await;
    let page = app.open_tasks(Layout::Calendar);
    for day in ["0", "1", "99999", "100000", "4294967295", "-1", "x"] {
        for kind in ["month", "week"] {
            let words = [
                format!("{kind}:{day}"),
                format!("days:{day}-1.000"),
                "zoom:month".to_owned(),
            ];
            let words: Vec<_> = words.iter().map(String::as_str).collect();
            let chosen = Chosen::from_words(&words);
            page.update(app.cx, |page, cx| page.set_layout(Layout::Calendar, cx));
            app.step(|window, cx| {
                page.update(cx, |page, cx| page.choose_again(&chosen, window, cx));
            });
            app.click("calendar-next");
            app.click("calendar-previous");
            app.chosen(&page);
            page.update(app.cx, |page, cx| page.set_layout(Layout::Timeline, cx));
            app.settle();
            app.click("timeline-next");
            app.click("timeline-previous");
            app.chosen(&page);
        }
    }
}
