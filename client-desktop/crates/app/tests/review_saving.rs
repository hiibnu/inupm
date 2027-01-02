//! Faults in keeping data that were found by review, and stay fixed.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime},
};

use common::TestApp;
use gpui_kit::{
    TestAppContext,
    component::WindowExt,
    px,
    test::{ClickOptions, TestWindowExt},
};
use inupm_domain::{ConversationId, DocHome, DraftPlace, Due, TaskId, Workspace, mock};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const TASK: TaskId = TaskId(214);

/// A folder of this test alone, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = env::temp_dir().join(format!("inupm-review-{}-{number}", process::id()));
        fs::create_dir_all(&folder).expect("the folder");
        Self(folder)
    }

    /// As if the application had ended some hours ago.
    fn left(&self, data: &Workspace, hours: u64) {
        let then = SystemTime::now() - Duration::from_hours(hours);
        let file = data.snapshot(&self.0.join("files")).to_bytes(then, &[]);
        fs::write(self.0.join("workspace.inupm"), file).expect("write");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means the test never wrote anything.
        _ = fs::remove_dir_all(&self.0);
    }
}

async fn start<'a>(cx: &'a mut TestAppContext, folder: &Path) -> TestApp<'a> {
    cx.update(inupm::init);
    let opening = cx.update(|cx| inupm::start(Some(folder), cx));
    let (window, shell) = opening.await.expect("open the test window");
    let workspace = shell.read_with(cx, |shell, _| shell.workspace().clone());
    let mut app = TestApp {
        window,
        shell,
        workspace,
        cx,
    };
    app.settle();
    app
}

fn open_task(app: &mut TestApp<'_>) {
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_task(TASK, true, window, cx));
    });
    app.settle();
}

#[gpui_kit::test]
async fn news_from_the_time_away_do_not_keep_the_window_from_opening(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let mut data = mock::workspace();
    let tomorrow = data.now().day() + 1;
    data.set_task_owner(TASK, data.me());
    data.set_task_due(TASK, Some(Due::on(tomorrow)));
    folder.left(&data, 24);
    let mut app = start(cx, &folder.0).await;
    let notices = app.step(|window, cx| window.notifications(cx).len());
    assert!((1..=3).contains(&notices), "{notices} notices");
    app.send("Selamat pagi");
    assert_eq!(app.last_message(LAUNCH), "Selamat pagi");
}

#[gpui_kit::test]
async fn weeks_away_end_in_a_few_notices(cx: &mut TestAppContext) {
    let folder = Folder::new();
    folder.left(&mock::workspace(), 40 * 24);
    let mut app = start(cx, &folder.0).await;
    let notices = app.step(|window, cx| window.notifications(cx).len());
    assert!(notices <= 3, "{notices} notices");
}

#[gpui_kit::test]
async fn a_draft_is_saved_while_someone_still_writes(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = start(cx, &folder.0).await;
    app.settle();
    for word in ["Rapat ", "besok ", "pagi"] {
        app.input(word);
        // Longer than it takes until a change is saved.
        app.settle();
        app.settle();
    }
    for _ in 0..3 {
        app.settle();
    }
    // As if the power went off now.
    let file = fs::read(folder.0.join("workspace.inupm")).expect("the file");
    let file = inupm_domain::SavedFile::read(&file, &folder.0.join("files")).expect("a file");
    let (data, _) = file.resume(SystemTime::now());
    let draft = data.draft(DraftPlace::Chat(LAUNCH)).expect("a draft");
    assert_eq!(&*draft.text, "Rapat besok pagi");
}

#[gpui_kit::test]
async fn a_description_that_was_being_written_stays(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = start(cx, &folder.0).await;
    open_task(&mut app);
    app.click("edit-description");
    app.input("Tambahan dari rapat");
    app.cx.quit();

    let mut app = start(later, &folder.0).await;
    let words = app.data(|data| data.task(TASK).expect("it").description.clone());
    assert!(words.contains("Tambahan dari rapat"), "{words}");
}

/// Starts, lets someone act, ends without a pause, and starts again.
async fn after_quitting<'a>(
    cx: &mut TestAppContext,
    later: &'a mut TestAppContext,
    folder: &Folder,
    act: impl FnOnce(&mut TestApp<'_>),
) -> TestApp<'a> {
    let mut app = start(cx, &folder.0).await;
    act(&mut app);
    app.cx.quit();
    start(later, &folder.0).await
}

#[gpui_kit::test]
async fn a_title_that_was_being_written_stays(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = after_quitting(cx, later, &folder, |app| {
        open_task(app);
        app.click("task-title");
        app.press("end");
        app.input(" lagi");
    })
    .await;
    let title = app.data(|data| data.task(TASK).expect("it").title.clone());
    assert!(title.ends_with(" lagi"), "{title}");
}

#[gpui_kit::test]
async fn a_comment_and_a_reply_that_were_being_written_stay(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut parent = None;
    let mut app = after_quitting(cx, later, &folder, |app| {
        let thread = app.chat(LAUNCH, |chat| chat.messages[0].id);
        parent = Some(thread);
        let shell = app.shell.clone();
        app.step(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_thread(LAUNCH, thread, true, window, cx);
            });
        });
        app.settle();
        app.input("Balasan");
        open_task(app);
        let text = ClickOptions::new().with_offset(gpui_kit::point(px(40.), px(20.)));
        app.step(|window, cx| {
            window
                .within("task-panel")
                .click_with_options("composer", text, cx);
        });
        app.input("Komentar");
    })
    .await;
    let thread = DraftPlace::Thread(LAUNCH, parent.expect("a message"));
    for (place, words) in [(thread, "Balasan"), (DraftPlace::Task(TASK), "Komentar")] {
        let draft = app.data(|data| data.draft(place).map(|it| it.text.to_string()));
        assert_eq!(draft.as_deref(), Some(words));
    }
}

#[gpui_kit::test]
async fn a_document_that_was_being_written_stays(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = after_quitting(cx, later, &folder, |app| {
        app.visit(LAUNCH);
        app.press(cmd!("3"));
        app.settle();
        app.press(cmd!("enter"));
        app.settle();
        app.input("Jadwal pelatihan");
        app.press("enter");
        app.input("Siapkan ruang");
    })
    .await;
    let is_there = app.data(|data| {
        let mut docs = data.docs_in(DocHome::Channel(LAUNCH)).into_iter();
        docs.any(|doc| &**doc.title() == "Jadwal pelatihan" && &**doc.body() == "Siapkan ruang")
    });
    assert!(is_there);
}

/// Every session says something, and leaves the other workspace on screen.
#[gpui_kit::test]
async fn restarts_in_either_workspace_lose_nothing(
    one: &mut TestAppContext,
    two: &mut TestAppContext,
    three: &mut TestAppContext,
    four: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut said = Vec::new();
    let mut open = None;
    for (round, cx) in [one, two, three, four].into_iter().enumerate() {
        let app = start(cx, &folder.0).await;
        app.workspace.clone().update(app.cx, |data, cx| {
            assert!(open.is_none_or(|id| id == data.id()));
            let chat = data.conversations()[0].id;
            let words = format!("Mulai {round}");
            data.post(chat, &words).expect("a message");
            said.push((data.id(), chat, words));
            let mut others = data.workspaces().into_iter().map(|it| it.id);
            let other = others.find(|id| *id != data.id());
            assert!(data.switch_workspace(other.expect("the other one")));
            open = Some(data.id());
            for (place, chat, words) in &said {
                if *place == data.id() {
                    let messages = &data.conversation(*chat).expect("it").messages;
                    let found = messages.iter().filter(|it| *it.body == **words).count();
                    assert_eq!(found, 1, "{words}");
                }
            }
            cx.notify();
        });
        app.cx.quit();
    }
}

// It takes an old file, and only macOS moves the day a file was made back.
#[cfg(target_os = "macos")]
#[gpui_kit::test]
async fn a_start_removes_what_was_pasted_and_is_unused(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
    last: &mut TestAppContext,
) {
    let folder = Folder::new();
    // The second start has two versions, and the third finds the old file.
    drop(after_quitting(cx, later, &folder, |app| app.send("satu")).await);
    later.quit();
    let files = folder.0.join("files");
    let count = || fs::read_dir(&files).expect("the files").count();
    let used = count();
    assert!(used > 0);
    let unused = files.join("0123456789abcdef-4.png");
    fs::write(&unused, b"lama").expect("write");
    let file = fs::File::options().write(true).open(&unused).expect("it");
    file.set_modified(SystemTime::UNIX_EPOCH).expect("a time");
    let app = start(last, &folder.0).await;
    app.cx.run_until_parked();
    assert!(!unused.exists());
    assert_eq!(count(), used);
}
