//! What stays after the application ended: the data, and what was on screen.

#[path = "common/mod.rs"]
mod common;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant, SystemTime},
};

use common::TestApp;
use gpui_kit::{TestAppContext, component::WindowExt};
use inupm::Shell;
use inupm_domain::{
    ChatTab, ConversationId, DraftPlace, ProjectId, SendPlace, Shelf, WorkspaceId, mock,
};
use inupm_settings::Section;
use inupm_tasks::{Layout, Scope};
use inupm_ui::{Preferences, TextSize, cmd};

const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
/// The entry of the menu of a conversation, counted from the top.
const STAR: usize = 1;
const DESIGN: ConversationId = ConversationId(3);
const PROJECT: Scope = Scope::Project(ProjectId(1));

/// A folder of this test alone, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        Self(env::temp_dir().join(format!("inupm-saving-{}-{number}", process::id())))
    }

    /// With a window that is high enough for the whole settings page.
    fn roomy() -> Self {
        let folder = Self::new();
        fs::create_dir_all(&folder.0).expect("the folder");
        let window = "window=windowed 0 0 1440 1400\n";
        fs::write(folder.0.join("session"), window).expect("write");
        folder
    }

    fn data(&self) -> PathBuf {
        self.0.join("workspace.inupm")
    }

    fn names(&self, part: &str) -> usize {
        let entries = fs::read_dir(&self.0).expect("the folder");
        let names = entries.map(|it| it.expect("an entry").file_name());
        names
            .filter(|it| it.to_string_lossy().contains(part))
            .count()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means the test never wrote anything.
        _ = fs::remove_dir_all(&self.0);
    }
}

impl<'a> TestApp<'a> {
    /// The whole application, with what it left in a folder.
    pub async fn start(cx: &'a mut TestAppContext, folder: Option<&Path>) -> Self {
        cx.update(inupm::init);
        let opening = cx.update(|cx| inupm::start(folder, cx));
        let (window, shell) = opening.await.expect("open the test window");
        let workspace = shell.read_with(cx, |shell, _| shell.workspace().clone());
        Self {
            window,
            shell,
            workspace,
            cx,
        }
    }

    fn notices(&mut self) -> usize {
        self.step(|window, cx| window.notifications(cx).len())
    }

    fn has_dialog(&mut self) -> bool {
        self.step(WindowExt::has_active_dialog)
    }

    fn shell<R>(&mut self, read: impl FnOnce(&Shell) -> R) -> R {
        self.shell.read_with(self.cx, |shell, _| read(shell))
    }

    fn here(&mut self) -> ConversationId {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.active_chat().read(cx).conversation()
        })
    }

    fn open_data(&mut self) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_settings(Some(Section::System), window, cx);
            });
        });
        self.settle();
    }
}

#[gpui_kit::test]
async fn words_and_drafts_are_there_after_a_restart(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    app.send("Ini harus tetap ada");
    app.visit(DESIGN);
    app.input("belum selesai");
    app.step(|_, cx| {
        Preferences::change(cx, |preferences| preferences.text_size = TextSize::Large);
    });
    // Right before anything had the time to be saved.
    app.cx.quit();

    let mut app = TestApp::start(later, Some(&folder.0)).await;
    app.settle();
    assert_eq!(app.last_message(LAUNCH), "Ini harus tetap ada");
    let draft = app.data(|data| data.draft(DraftPlace::Chat(DESIGN)).cloned());
    assert_eq!(&*draft.expect("the draft").text, "belum selesai");
    assert_eq!(app.here(), DESIGN);
    // The keyboard is in the composer again, behind the draft.
    app.send(" sekarang selesai");
    assert_eq!(app.last_message(DESIGN), "belum selesai sekarang selesai");
    let size = app.step(|_, cx| Preferences::get(cx).text_size);
    assert_eq!(size, TextSize::Large);
    assert_eq!(app.notices(), 0);
}

#[gpui_kit::test]
async fn a_change_is_saved_a_moment_later_and_rest_writes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    app.settle();
    let first = fs::read(folder.data()).expect("the first file");
    app.send("Sebuah perubahan");
    app.settle();
    app.settle();
    assert_ne!(fs::read(folder.data()).expect("the file"), first);

    // Until colleagues and notices have come to rest.
    for _ in 0..8 {
        app.settle();
    }
    fs::remove_file(folder.data()).expect("remove it");
    app.cx.executor().advance_clock(Duration::from_secs(20));
    app.cx.run_until_parked();
    assert!(!folder.data().exists());
}

#[gpui_kit::test]
async fn what_was_on_screen_returns(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    app.open_menu(("conversation", OPERATIONS.0));
    app.pick(STAR);
    let was_open = app.is_shown("workspace-menu");
    app.press(cmd!("\\"));
    app.workspace.clone().update(app.cx, |data, cx| {
        data.set_folded(Shelf::Channels, true);
        data.set_chat_tab(LAUNCH, ChatTab::Files);
        cx.notify();
    });
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_tasks(PROJECT, window, cx);
            let tasks = shell.tasks().expect("the page").clone();
            tasks.update(cx, |tasks, cx| tasks.set_layout(Layout::Board, cx));
            shell.open_conversation(LAUNCH, window, cx);
            shell.open_beside(DESIGN, window, cx);
        });
    });
    app.settle();
    let is_open = app.is_shown("workspace-menu");
    assert_ne!(is_open, was_open);
    app.cx.quit();

    let mut app = TestApp::start(later, Some(&folder.0)).await;
    app.settle();
    assert_eq!(app.shell(Shell::beside), Some(DESIGN));
    assert_eq!(app.is_shown("workspace-menu"), is_open);
    assert!(app.data(|data| data.is_folded(Shelf::Channels)));
    let is_starred = app.data(|data| {
        let chat = data.conversation(OPERATIONS).expect("the channel");
        chat.mine.is_starred
    });
    assert!(is_starred);
    assert_eq!(app.data(|data| data.chat_tab(LAUNCH)), ChatTab::Files);
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.open_tasks(PROJECT, window, cx)));
    let layout = app.shell.read_with(app.cx, |shell, cx| {
        shell.tasks().map(|tasks| tasks.read(cx).layout())
    });
    assert_eq!(layout, Some(Layout::Board));
}

#[gpui_kit::test]
async fn a_page_returns_and_a_deleted_one_does_not(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    app.open_data();
    app.cx.quit();

    let mut app = TestApp::start(later, Some(&folder.0)).await;
    app.settle();
    let section = app.shell.read_with(app.cx, |shell, cx| {
        shell.settings().map(|page| page.read(cx).section())
    });
    assert_eq!(section, Some(Section::System));
    app.cx.quit();

    let session = folder.0.join("session");
    fs::write(&session, "workspace=0\nplace=files 999\nbeside=998\n").expect("write");
    let mut app = TestApp::start(last, Some(&folder.0)).await;
    app.settle();
    assert_eq!(app.shell(Shell::beside), None);
    app.send("Tetap bisa menulis");
    assert_eq!(app.last_message(LAUNCH), "Tetap bisa menulis");
}

#[gpui_kit::test]
async fn both_workspaces_and_signing_out_stay(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    app.send("Dari ruang pertama");
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.switch_workspace(WorkspaceId(1), window, cx);
        });
    });
    app.settle();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.sign_out(window, cx)));
    app.settle();
    app.cx.quit();

    let mut app = TestApp::start(later, Some(&folder.0)).await;
    app.settle();
    assert!(app.shell(Shell::is_covered));
    assert_eq!(app.data(inupm_domain::Workspace::id), WorkspaceId(1));
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.switch_workspace(WorkspaceId(0), window, cx);
        });
    });
    app.settle();
    assert_eq!(app.last_message(LAUNCH), "Dari ruang pertama");
}

#[gpui_kit::test]
async fn damaged_data_opens_the_copy_and_says_so_once(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    app.settle();
    app.send("Terakhir");
    app.cx.quit();
    fs::write(folder.data(), b"inupm\0 rusak").expect("write");

    let mut app = TestApp::start(later, Some(&folder.0)).await;
    app.settle();
    assert_eq!(app.notices(), 1);
    assert_eq!(folder.names("damaged"), 1);
    app.send("Masih jalan");
    app.cx.quit();

    let mut app = TestApp::start(last, Some(&folder.0)).await;
    app.settle();
    assert_eq!(app.notices(), 0);
    assert_eq!(app.last_message(LAUNCH), "Masih jalan");
}

#[gpui_kit::test]
async fn a_message_that_was_due_goes_out_at_the_start(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let mut data = mock::workspace();
    let place = SendPlace {
        chat: LAUNCH,
        parent: None,
        is_also_in_chat: false,
    };
    let at = data.now().plus_minutes(30);
    data.schedule(place, "Dikirim nanti", at).expect("it");
    let hour_ago = SystemTime::now() - Duration::from_hours(1);
    let file = data
        .snapshot(&folder.0.join("files"))
        .to_bytes(hour_ago, &[]);
    fs::create_dir_all(&folder.0).expect("the folder");
    fs::write(folder.data(), file).expect("write");

    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    assert_eq!(app.last_message(LAUNCH), "Dikirim nanti");
    assert_eq!(app.notices(), 1);
}

#[gpui_kit::test]
async fn data_leaves_and_returns_as_one_file(cx: &mut TestAppContext) {
    let folder = Folder::roomy();
    let export = folder.0.join("ekspor.inupm");
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    app.send("Sebelum ekspor");
    app.open_data();
    app.click("export-data");
    let chosen = export.clone();
    app.cx.simulate_new_path_selection(move |_| Some(chosen));
    app.cx.run_until_parked();
    assert!(export.exists());
    assert_eq!(app.notices(), 1);

    app.visit(LAUNCH);
    app.send("Sesudah ekspor");
    app.open_data();
    app.click("import-data");
    let chosen = export.clone();
    app.cx
        .simulate_path_prompt_response(move |_| Some(vec![chosen]));
    app.settle();
    assert!(app.has_dialog());
    app.press("escape");
    app.settle();
    assert!(!app.has_dialog());
    assert_eq!(app.last_message(LAUNCH), "Sesudah ekspor");
    assert_eq!(folder.names("replaced"), 0);

    app.click("import-data");
    let chosen = export.clone();
    app.cx
        .simulate_path_prompt_response(move |_| Some(vec![chosen]));
    app.settle();
    app.press("enter");
    app.settle();
    assert_eq!(app.last_message(LAUNCH), "Sebelum ekspor");
    assert_eq!(folder.names("replaced"), 1);
    assert_eq!(app.notices(), 1);
    // The keyboard is somewhere useful.
    app.send("Lanjut");
    assert_eq!(app.last_message(LAUNCH), "Lanjut");
}

#[gpui_kit::test]
async fn a_file_that_is_no_export_changes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::roomy();
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    app.send("Tetap di sini");
    let wrong = folder.0.join("catatan.txt");
    fs::write(&wrong, "bukan ekspor").expect("write");
    app.open_data();
    app.click("import-data");
    app.cx
        .simulate_path_prompt_response(move |_| Some(vec![wrong]));
    app.settle();
    assert!(!app.has_dialog());
    assert_eq!(app.notices(), 1);
    assert_eq!(app.last_message(LAUNCH), "Tetap di sini");
    // Giving up in the dialog of the system leaves everything as it was.
    app.click("import-data");
    app.cx.simulate_path_prompt_response(|_| None);
    app.click("export-data");
    app.cx.simulate_new_path_selection(|_| None);
    app.settle();
    assert!(app.is_shown("restore-sample"));
}

#[gpui_kit::test]
async fn the_sample_returns_after_a_question(cx: &mut TestAppContext) {
    let folder = Folder::roomy();
    let mut app = TestApp::start(cx, Some(&folder.0)).await;
    app.settle();
    let before = app.last_message(LAUNCH);
    app.send("Akan diganti");
    app.open_data();
    app.click("restore-sample");
    app.press("escape");
    app.settle();
    assert_eq!(app.last_message(LAUNCH), "Akan diganti");
    app.click("restore-sample");
    app.click("confirm-form");
    app.settle();
    assert_eq!(app.last_message(LAUNCH), before);
    assert_eq!(folder.names("replaced"), 1);
}

#[gpui_kit::test]
async fn without_a_folder_nothing_is_kept(cx: &mut TestAppContext, bare: &mut TestAppContext) {
    for mut app in [TestApp::start(cx, None).await, TestApp::open(bare).await] {
        app.settle();
        app.open_data();
        assert!(!app.is_shown("export-data"));
        assert!(!app.is_shown("restore-sample"));
    }
}

/// Run it in a release build: `cargo test --release -p inupm --test app --
/// --ignored --nocapture`.
#[gpui_kit::test]
#[ignore = "measures"]
async fn how_long_a_start_takes(
    cx: &mut TestAppContext,
    first: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    // Fonts and themes load once for the process.
    TestApp::start(cx, None).await.settle();
    for (name, cx) in [("sample", first), ("saved", later)] {
        let start = Instant::now();
        let app = TestApp::start(cx, Some(&folder.0)).await;
        println!("{name}: {:?}", start.elapsed());
        app.cx.quit();
    }
}
