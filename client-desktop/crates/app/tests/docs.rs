//! Documents and the sides of a channel in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_docs::{DocView, Side};
use inupm_domain::{
    ChatTab, ConversationId, DocHome, DocId, MemberId, Scope, TaskId, Workspace, mock,
};
use inupm_search::SearchKind;
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const HOME: DocHome = DocHome::Channel(LAUNCH);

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

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn visit(&mut self, id: ConversationId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_conversation(id, window, cx));
        });
    }

    fn list(&mut self, home: DocHome) -> Vec<DocId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.docs(home).expect("the list").read(cx).rows().to_vec()
        })
    }

    fn page<R>(&mut self, read: impl FnOnce(&DocView) -> R) -> R {
        self.shell.read_with(self.cx, |shell, cx| {
            read(shell.doc().expect("a document is open").read(cx))
        })
    }

    fn is_reading(&mut self) -> bool {
        self.shell
            .read_with(self.cx, |shell, _| shell.doc().is_some())
    }

    fn body(&mut self, id: DocId) -> String {
        self.data(|data| data.doc(id).expect("it exists").body().to_string())
    }

    /// The plan of the launch, open on its first line.
    fn open_plan(&mut self) -> DocId {
        self.visit(LAUNCH);
        self.press(cmd!("3"));
        self.settle();
        self.press("enter");
        self.settle();
        self.page(DocView::id)
    }

    /// Goes down until a line that starts like this is selected.
    fn select_line(&mut self, id: DocId, start: &str) -> usize {
        let body = self.body(id);
        let parts = inupm_domain::page::parts(&body);
        let at = parts.iter().position(|part| part.text.starts_with(start));
        let at = at.expect("the line");
        for _ in 0..=parts.len() {
            if self.page(DocView::selected) == Some(at) {
                return at;
            }
            self.press("down");
        }
        panic!("the line cannot be reached");
    }
}

#[gpui_kit::test]
async fn a_document_is_written_and_kept_by_itself(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.press(cmd!("3"));
    app.settle();
    let before = app.list(HOME).len();
    app.press(cmd!("enter"));
    app.settle();
    assert!(app.page(DocView::is_editing));
    let id = app.page(DocView::id);
    app.input("Jadwal pelatihan");
    app.press("enter");
    app.input("- [ ] Siapkan ruang");
    // Nothing has to be pressed to keep it.
    app.settle();
    assert_eq!(app.body(id), "- [ ] Siapkan ruang");
    app.press("enter");
    app.input("Undang tim");
    app.press("escape");
    app.settle();
    assert!(!app.page(DocView::is_editing));
    assert_eq!(app.body(id), "- [ ] Siapkan ruang\n- [ ] Undang tim");

    // One sitting is one version.
    assert_eq!(
        app.data(|data| data.doc(id).expect("it").versions().count()),
        1
    );
    app.press("down");
    app.press("space");
    app.settle();
    assert!(app.body(id).starts_with("- [x] Siapkan ruang"));
    app.click("leave-doc");
    app.settle();
    assert_eq!(app.list(HOME).len(), before + 1);
    assert_eq!(app.list(HOME)[0], id);
}

#[gpui_kit::test]
async fn a_blank_document_does_not_stay(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.press(cmd!("3"));
    app.settle();
    let before = app.list(HOME);
    app.click("new-doc");
    app.settle();
    app.click("leave-doc");
    app.settle();
    assert_eq!(app.list(HOME), before);
}

#[gpui_kit::test]
async fn an_older_version_is_read_and_brought_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.open_plan();
    let now = app.body(id);
    app.press("h");
    app.settle();
    assert_eq!(app.page(DocView::side), Some(Side::History));
    let oldest = app.data(|data| {
        let versions = data.doc(id).expect("it exists").versions();
        versions
            .min_by_key(|version| version.from)
            .expect("one")
            .clone()
    });
    app.click(("doc-version", oldest.id.0));
    app.settle();
    // Looking changes nothing.
    assert!(app.is_shown("doc-viewing"));
    assert_eq!(app.body(id), now);
    app.click("restore-version");
    app.settle();
    assert_eq!(app.body(id), *oldest.body);
    app.click("undo-restore-doc");
    app.settle();
    assert_eq!(app.body(id), now);
}

#[gpui_kit::test]
async fn a_line_is_discussed_until_it_is_settled(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.open_plan();
    let open =
        |app: &mut TestApp| app.data(|data| data.doc(id).expect("it").open_comments().count());
    let before = open(&mut app);
    app.select_line(id, "Setiap koordinator");
    app.press("c");
    app.settle();
    assert_eq!(app.page(DocView::side), Some(Side::Comments));
    app.input("Sampai kapan?");
    app.press("enter");
    app.settle();
    assert_eq!(open(&mut app), before + 1);
    let comment = app.data(|data| {
        let last = data.doc(id).expect("it").comments().max_by_key(|it| it.id);
        last.expect("the comment").id
    });
    app.click(("resolve-doc-comment", comment.0));
    app.settle();
    assert_eq!(open(&mut app), before);
    app.click("show-resolved");
    app.settle();
    app.click(("resolve-doc-comment", comment.0));
    app.settle();
    assert_eq!(open(&mut app), before + 1);

    app.click(("delete-doc-comment", comment.0));
    app.settle();
    assert_eq!(open(&mut app), before);
    app.click("undo-doc-comment");
    app.settle();
    assert_eq!(open(&mut app), before + 1);
    // Escape closes the side first, and the page stays.
    app.press("escape");
    app.settle();
    assert_eq!(app.page(DocView::side), None);
}

#[gpui_kit::test]
async fn a_line_becomes_a_task_and_undo_takes_both_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.open_plan();
    let before = app.body(id);
    let tasks = app.data(|data| data.tasks().count());
    app.select_line(id, "Setiap koordinator");
    app.press("t");
    app.settle();
    app.press("enter");
    app.settle();
    assert_eq!(app.data(|data| data.tasks().count()), tasks + 1);
    let after = app.body(id);
    assert_ne!(after, before);
    // The line names its task, and the key opens it.
    app.click("undo-create");
    app.settle();
    assert_eq!(app.data(|data| data.tasks().count()), tasks);
    assert_eq!(app.body(id), before);
}

#[gpui_kit::test]
async fn a_key_in_a_line_opens_its_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.open_plan();
    app.select_line(id, "Uji coba pencarian");
    app.press("o");
    app.settle();
    let shown = app.shell.read_with(app.cx, Shell::shown_task);
    assert_eq!(shown, Some(TaskId(214)));
    assert!(app.is_reading());
}

#[gpui_kit::test]
async fn a_shared_document_opens_from_its_card(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.open_plan();
    app.press("s");
    app.settle();
    assert!(app.is_shown("confirm-form"));
    app.input("desain");
    app.settle();
    app.press("enter");
    app.settle();
    app.press("enter");
    app.settle();
    let sent = app.data(|data| {
        let chat = data.conversation(DESIGN).expect("it exists");
        let last = chat.messages.last().expect("a message");
        (last.id, last.doc.as_ref().map(|doc| doc.id))
    });
    assert_eq!(sent.1, Some(id));
    app.visit(DESIGN);
    app.settle();
    app.click(("doc-slip", id.0));
    app.settle();
    assert_eq!(app.page(DocView::id), id);
}

#[gpui_kit::test]
async fn a_deleted_document_comes_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let id = app.open_plan();
    app.click("doc-menu");
    app.settle();
    // The last entry of the menu.
    app.press("up");
    app.press("enter");
    app.settle();
    assert!(!app.is_reading());
    assert!(!app.list(HOME).contains(&id));
    app.click("undo-delete-doc");
    app.settle();
    assert!(app.list(HOME).contains(&id));
}

#[gpui_kit::test]
async fn a_channel_remembers_its_side(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    let side = |app: &mut TestApp, chat| app.data(|data| data.chat_tab(chat));
    for (key, tab) in [
        (cmd!("2"), ChatTab::Files),
        (cmd!("3"), ChatTab::Docs),
        (cmd!("4"), ChatTab::Tasks),
    ] {
        app.press(key);
        app.settle();
        assert_eq!(side(&mut app, LAUNCH), tab);
    }
    // The tasks of the project that the channel belongs to.
    let count = app.shell.read_with(app.cx, |shell, cx| {
        shell.tasks().expect("the page").read(cx).shown().len()
    });
    assert!(count > 0);

    app.visit(DESIGN);
    app.settle();
    assert_eq!(side(&mut app, DESIGN), ChatTab::Messages);
    app.visit(LAUNCH);
    app.settle();
    assert_eq!(side(&mut app, LAUNCH), ChatTab::Tasks);
    app.press(cmd!("1"));
    app.settle();
    app.input("Halo");
    assert!(app.is_shown("attach-files"));

    // Two people have no documents and no tasks of their own.
    let direct = app.data(|data| {
        let other = |person| data.direct_with(MemberId(person));
        other(6).expect("a conversation")
    });
    app.visit(direct);
    app.press(cmd!("3"));
    app.settle();
    assert_eq!(side(&mut app, direct), ChatTab::Messages);
}

#[gpui_kit::test]
async fn a_project_has_the_same_sides(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let project = app.data(|data| data.channel_project(LAUNCH).expect("the mock links it"));
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_tasks(Scope::Project(project), window, cx);
        });
    });
    app.settle();
    app.click("tab-docs");
    app.settle();
    let home = DocHome::Project(project);
    assert_eq!(app.list(home).len(), 1);
    app.press("enter");
    app.settle();
    assert!(app.is_reading());
    app.click("leave-doc");
    app.settle();
    assert_eq!(app.list(home).len(), 1);
    app.press(cmd!("2"));
    app.settle();
    assert!(app.is_shown("file-list"));
    app.press(cmd!("4"));
    app.settle();
    assert!(!app.is_shown("file-list"));
}

#[gpui_kit::test]
async fn the_search_finds_files_and_documents(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.press(cmd!("shift-f"));
    app.settle();
    app.input("gudang");
    let look = |app: &mut TestApp| {
        app.shell.read_with(app.cx, |shell, cx| {
            let page = shell.search().expect("the page").read(cx);
            (page.kind(), page.rows().len())
        })
    };
    app.press(cmd!("2"));
    app.settle();
    assert_eq!(look(&mut app), (SearchKind::Files, 2));
    app.press(cmd!("3"));
    app.settle();
    assert_eq!(look(&mut app), (SearchKind::Docs, 3));
    app.press("enter");
    app.settle();
    assert!(app.is_reading());

    // And so does the switcher.
    app.press(cmd!("k"));
    app.input("scanner bermasalah");
    app.settle();
    app.press("enter");
    app.settle();
    let title = app.page(DocView::id);
    let title = app.data(|data| data.doc(title).expect("it").title().to_string());
    assert_eq!(title, "Kalau scanner bermasalah");
}
