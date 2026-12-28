//! Files of this computer in the real interface: attached, looked at, found,
//! and taken away.

use std::{fs, path::PathBuf};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClipboardEntry, ClipboardItem, ElementId, Entity,
    ExternalPaths, FileDropEvent, Image, ImageFormat, PlatformInput, Point, ScrollDelta,
    TestAppContext, Window, WindowBounds, WindowOptions, point, px, size,
    test::{ElementSnapshot, TestWindowExt},
};
use inupm::Shell;
use inupm_domain::{
    ChatTab, ConversationId, DraftPlace, FileId, FilePlace, FileScope, MemberId, MessagePath,
    TaskId, Workspace, mock,
};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const FINANCE: ConversationId = ConversationId(4);
const DESIGN: ConversationId = ConversationId(3);
const SHELVES: TaskId = TaskId(214);

/// Files on the disk that go away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("inupm-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).expect("make a folder");
        Self(path)
    }

    fn file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).expect("write a file");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means it is gone already.
        _ = fs::remove_dir_all(&self.0);
    }
}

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

    fn answer_with(&mut self, paths: Vec<PathBuf>) {
        assert!(self.cx.did_prompt_for_paths());
        self.cx.simulate_path_prompt_response(|_| Some(paths));
        self.cx.run_until_parked();
        self.settle();
    }

    fn names(&mut self, place: FilePlace) -> Vec<String> {
        self.data(|data| {
            let files = data.files_at(place).into_iter();
            files.map(|file| file.name.to_string()).collect()
        })
    }

    fn show_task(&mut self) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_task(SHELVES, true, window, cx));
        });
        self.settle();
    }

    /// Scrolls the panel until an element is well inside it.
    fn scroll_to(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        for _ in 0..20 {
            let id = id.clone();
            let is_seen = self.step(|window, _| {
                let center = window.find(id).bounds().center();
                let below = center + point(px(0.), px(120.));
                window.find("task-details").bounds().contains(&below)
            });
            if is_seen {
                return;
            }
            self.step(|window, cx| {
                let down = ScrollDelta::Pixels(point(px(0.), px(-120.)));
                window.scroll("task-details", down, cx);
            });
        }
        panic!("it cannot be reached");
    }

    /// Whether a surface says that what is held above it can be dropped there.
    fn is_drop_offered(&mut self) -> bool {
        self.step(|window, _| {
            window
                .find_all("drop-hint")
                .iter()
                .any(ElementSnapshot::visible)
        })
    }

    /// Holds a file above an element and lets it go there.
    fn drop_on(&mut self, id: impl Into<ElementId>, path: PathBuf) {
        // Whoever used the keyboard last has not moved the pointer since.
        self.press("shift-tab");
        let id = id.into();
        self.step(|window, cx| {
            let position = window.find(id.clone()).bounds().center();
            let paths = ExternalPaths([path].into_iter().collect());
            window.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Pending { position }),
                cx,
            );
        });
        assert!(self.is_drop_offered());
        self.step(|window, cx| {
            let position = window.find(id).bounds().center();
            window.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Submit { position }),
                cx,
            );
        });
        assert!(!self.is_drop_offered());
        self.settle();
    }

    fn last_message(&mut self, chat: ConversationId) -> MessagePath {
        self.data(|data| {
            let chat = data.conversation(chat).expect("it exists");
            MessagePath::in_chat(chat.id, chat.messages.last().expect("a message").id)
        })
    }
}

#[gpui_kit::test]
async fn chosen_files_wait_in_the_draft_and_go_with_the_message(cx: &mut TestAppContext) {
    let folder = Folder::new("choose");
    let (list, empty) = (
        folder.file("daftar.csv", "a,b"),
        folder.file("kosong.txt", ""),
    );
    let mut app = TestApp::open(cx).await;
    app.visit(FINANCE);
    app.settle();
    let draft = FilePlace::Draft(DraftPlace::Chat(FINANCE));
    app.press(cmd!("shift-a"));
    app.answer_with(vec![list, empty, folder.0.join("hilang.pdf")]);
    // What cannot be sent is said, and does not stand in the way of the rest.
    assert_eq!(app.names(draft), ["daftar.csv"]);
    assert!(app.is_shown("file-problems"));

    // The draft keeps them while someone is elsewhere.
    app.visit(LAUNCH);
    app.settle();
    assert!(!app.is_shown("draft-files"));
    app.visit(FINANCE);
    app.settle();
    assert!(app.is_shown("draft-files"));

    app.press("enter");
    app.settle();
    let sent = app.last_message(FINANCE);
    assert_eq!(app.names(FilePlace::Message(sent)), ["daftar.csv"]);
    assert_eq!(app.names(draft), Vec::<String>::new());
    assert!(!app.is_shown("draft-files"));
}

#[gpui_kit::test]
async fn a_file_leaves_the_draft_by_its_button(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let chat = app.data(|data| data.direct_with(MemberId(5)).expect("a conversation"));
    app.visit(chat);
    app.settle();
    let draft = DraftPlace::Chat(chat);
    let ids: Vec<FileId> = app.data(|data| {
        let files = &data.draft(draft).expect("the draft of the mock").files;
        files.iter().map(|file| file.id).collect()
    });
    for id in ids {
        app.click(("detach-file", id.0));
        app.settle();
    }
    assert!(!app.is_shown("draft-files"));
    // The words stay, and the keyboard is after them.
    app.input(" Tolong dicek.");
    let words = app.data(|data| data.draft(draft).expect("the words").text.to_string());
    assert!(words.ends_with("kemasannya. Tolong dicek."));
}

#[gpui_kit::test]
async fn files_are_dropped_on_a_conversation_and_on_a_task(cx: &mut TestAppContext) {
    let folder = Folder::new("drop");
    let path = folder.file("catatan.txt", "isi");
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.settle();
    app.drop_on("attach-files", path.clone());
    let chat = FilePlace::Draft(DraftPlace::Chat(LAUNCH));
    assert_eq!(app.names(chat), ["catatan.txt"]);

    app.show_task();
    app.drop_on("task-details", path);
    let comment = FilePlace::Draft(DraftPlace::Task(SHELVES));
    assert_eq!(app.names(comment), ["catatan.txt"]);
    app.press("enter");
    app.settle();
    let (id, files) = app.data(|data| {
        let last = data.task(SHELVES).expect("it exists").comments.last();
        let last = last.expect("the comment");
        (last.id, last.files.len())
    });
    assert_eq!(files, 1);
    assert_eq!(app.names(FilePlace::Comment(SHELVES, id)), ["catatan.txt"]);
}

#[gpui_kit::test]
async fn a_copied_picture_and_copied_files_are_pasted(cx: &mut TestAppContext) {
    let folder = Folder::new("paste");
    let path = folder.file("laporan.txt", "isi");
    let mut app = TestApp::open(cx).await;
    app.visit(FINANCE);
    app.settle();
    let place = FilePlace::Draft(DraftPlace::Chat(FINANCE));
    let drawing = include_bytes!("../../domain/assets/mock/ban-berjalan.gif");
    let image = Image::from_bytes(ImageFormat::Gif, drawing.to_vec());
    app.cx.write_to_clipboard(ClipboardItem::new_image(&image));
    app.press(cmd!("v"));
    app.settle();
    assert_eq!(app.names(place).len(), 1);

    let paths = ExternalPaths([path].into_iter().collect());
    let entries = vec![ClipboardEntry::ExternalPaths(paths)];
    app.cx.write_to_clipboard(ClipboardItem { entries });
    app.press(cmd!("v"));
    app.settle();
    assert_eq!(app.names(place).len(), 2);
    assert_eq!(app.names(place)[1], "laporan.txt");

    // Words are pasted as words.
    let words = ClipboardItem::new_string("Ini laporannya".to_owned());
    app.cx.write_to_clipboard(words);
    app.press(cmd!("v"));
    app.settle();
    assert_eq!(app.names(place).len(), 2);
    let draft = app.data(|data| data.draft(DraftPlace::Chat(FINANCE)).cloned());
    assert_eq!(&*draft.expect("the draft").text, "Ini laporannya");
}

#[gpui_kit::test]
async fn files_stand_on_the_task_itself(cx: &mut TestAppContext) {
    let folder = Folder::new("task");
    let path = folder.file("ukuran.csv", "1,2");
    let mut app = TestApp::open(cx).await;
    app.show_task();
    app.scroll_to("add-task-files");
    app.click("add-task-files");
    app.answer_with(vec![path]);
    let place = FilePlace::Task(SHELVES);
    assert_eq!(app.names(place), ["denah-rak.svg", "ukuran.csv"]);

    // Another program opens what is not a picture.
    let id = app.data(|data| data.files_at(place)[1].id);
    app.scroll_to(("file", id.0));
    app.click(("file", id.0));
    app.settle();
    let opened = app.cx.opened_path().expect("a path");
    assert!(opened.ends_with("ukuran.csv"));
}

#[gpui_kit::test]
async fn files_that_are_not_sent_are_in_no_list(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let (chat, waiting) = app.data(|data| {
        let chat = data.direct_with(MemberId(5)).expect("a conversation");
        let draft = data
            .draft(DraftPlace::Chat(chat))
            .expect("the mock has one");
        (
            chat,
            draft.files.iter().map(|file| file.id).collect::<Vec<_>>(),
        )
    });
    assert_eq!(waiting.len(), 2);
    app.visit(chat);
    app.press(cmd!("2"));
    app.settle();
    for id in waiting {
        assert!(!app.is_shown(("file-row", id.0)));
    }
}

#[gpui_kit::test]
async fn a_picture_is_seen_large_with_the_keys(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.settle();
    let picture = app.data(|data| {
        let found = data.files(FileScope::Chat(DESIGN));
        let found = found.iter().find(|it| &*it.file.name == "kemasan.svg");
        found.expect("the picture").file.id
    });
    app.click(("picture", picture.0));
    app.settle();
    assert!(app.is_shown("file-viewer"));
    let title = |app: &mut TestApp| {
        app.step(|window, _| window.find("file-viewer").label().map(ToString::to_string))
    };
    let first = title(&mut app);
    app.press("right");
    assert_ne!(title(&mut app), first);
    app.press("left");
    assert_eq!(title(&mut app), first);
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("file-viewer"));
}

#[gpui_kit::test]
async fn the_files_of_a_channel_are_found_and_lead_to_their_message(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.press(cmd!("2"));
    app.settle();
    let scope = FileScope::Chat(DESIGN);
    let rows = |app: &mut TestApp| {
        app.shell.read_with(app.cx, |shell, cx| {
            shell
                .files(scope)
                .expect("the list")
                .read(cx)
                .rows()
                .to_vec()
        })
    };
    assert_eq!(rows(&mut app).len(), 2);
    app.input("denah");
    app.settle();
    assert_eq!(rows(&mut app).len(), 1);
    app.press(cmd!("enter"));
    app.settle();
    assert_eq!(app.data(|data| data.chat_tab(DESIGN)), ChatTab::Messages);
    assert!(app.is_shown("attach-files"));

    app.press(cmd!("2"));
    app.settle();
    app.press("escape");
    app.input("tidak ada yang begini");
    app.settle();
    assert_eq!(rows(&mut app), []);
}

#[gpui_kit::test]
async fn a_removed_file_comes_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.show_task();
    let place = FilePlace::Task(SHELVES);
    let folder = Folder::new("remove");
    let path = folder.file("sementara.txt", "isi");
    app.scroll_to("add-task-files");
    app.click("add-task-files");
    app.answer_with(vec![path]);
    let mine = app.data(|data| data.files_at(place)[1].id);
    app.scroll_to(("file-menu", mine.0));
    app.click(("file-menu", mine.0));
    app.settle();
    // The last entry of the menu.
    app.press("up");
    app.press("enter");
    app.settle();
    assert_eq!(app.names(place), ["denah-rak.svg"]);
    app.click("undo-remove-file");
    app.settle();
    assert_eq!(app.names(place), ["denah-rak.svg", "sementara.txt"]);
}
