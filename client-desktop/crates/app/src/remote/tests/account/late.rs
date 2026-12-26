//! Answers that come once somebody is elsewhere, and what is tried again.

use inupm_domain::{Attachment, DraftPlace, FileId, FileSource, MessageFilter, NewFile};
use inupm_search::SearchView;

use super::*;

const PLACE: DraftPlace = DraftPlace::Chat(GENERAL);
/// One point.
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
    \0\0\0\rIDATx\xdacd\xf8\xcfP\x0f\0\x03\x86\x01\x80Z4}k\0\0\0\0IEND\xaeB`\x82";

async fn sit_down<'a>(cx: &'a mut TestAppContext, folder: &Folder, server: &FakeServer) -> Run<'a> {
    {
        let mut world = server.world();
        (world.is_talking, world.has_files) = (true, true);
        offices(&mut world);
        world.talk(RAKIT, 200);
        world.talk(TOKO, 120);
    }
    let mut run = Run::open(cx, folder, server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run
}

fn messages(workspace: u64) -> String {
    format!("POST /v1/workspaces/{workspace}/search/messages")
}

impl Run<'_> {
    fn search_for(&mut self, words: &'static str) -> Entity<SearchView> {
        let shell = self.shell.clone();
        self.act(|window, cx| {
            shell.update(cx, |shell, cx| {
                let all = MessageFilter::default();
                shell.open_search(Some((words.into(), all)), window, cx);
                shell.search().expect("the page").clone()
            })
        })
    }

    fn rows(&mut self, page: &Entity<SearchView>) -> usize {
        page.read_with(self.cx, |page, _| page.found().len())
    }
}

#[gpui_kit::test]
async fn an_answer_stays_out_of_the_workspace_that_did_not_ask(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("elsewhere"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    for workspace in [RAKIT, TOKO] {
        server.world().hold(&messages(workspace));
    }
    // Both have a question without an answer.
    run.switch(TOKO);
    run.arrive(TOKO);
    run.live();
    run.search_for("kata 114");
    run.until_later("the second is asked", |_| {
        server.world().count(&messages(TOKO)) == 1
    });
    run.switch(RAKIT);
    run.arrive(RAKIT);
    run.live();
    // Only this workspace has one like that.
    run.search_for("kata 142");
    run.until_later("the first is asked", |_| {
        server.world().count(&messages(RAKIT)) == 1
    });
    run.switch(TOKO);
    run.arrive(TOKO);
    run.live();
    let page = run.search_for("kata 114");
    run.until_later("the second is asked again", |_| {
        server.world().count(&messages(TOKO)) == 2
    });
    server.release();
    run.until_later("it answers", |run| run.rows(&page) == 1);
    run.linger();
    assert_eq!(run.rows(&page), 1);

    // Nothing of it is left for whoever comes back.
    run.switch(RAKIT);
    run.arrive(RAKIT);
    let left = run.data(|data| data.questions().len());
    assert_eq!(left, 0);
}

#[gpui_kit::test]
async fn an_upload_that_keeps_breaking_is_tried_less_and_less(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("pauses"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().storage.cut_from = Some(0);
    run.workspace.update(run.cx, |data, cx| {
        data.attach(PLACE, vec![NewFile::from_bytes("tempelan.png", PNG)]);
        let files = data.take_draft(PLACE);
        data.post_with(GENERAL, "", files).expect("a message");
        cx.notify();
    });
    let asked = format!("POST /v1/workspaces/{RAKIT}/files");
    run.until_later("it is tried", |_| server.world().count(&asked) == 1);
    // A minute.
    for _ in 0..120 {
        run.pass(Duration::from_millis(500));
        thread::sleep(Duration::from_millis(8));
    }
    let tries = server.world().count(&asked);
    assert!((4..=12).contains(&tries), "{tries} times in a minute");
}

#[gpui_kit::test]
async fn a_picture_that_was_taken_back_leaves_this_computer(cx: &mut TestAppContext) {
    const FILE: u64 = 40_000;
    let (folder, server) = (Folder::new("unshared"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().share(RAKIT, FILE, "foto.png", PNG);
    let kept = |folder: &Folder| {
        let accounts = fs::read_dir(folder.0.join("cache")).into_iter().flatten();
        let files = accounts.flatten().map(|it| fs::read_dir(it.path()));
        files.flatten().flatten().count()
    };
    run.until_later("the picture is kept", |_| kept(&folder) == 1);
    server.world().unshare(RAKIT, FILE + 1);
    run.until_later("it is gone", |_| kept(&folder) == 0);
}

#[gpui_kit::test]
async fn a_download_touches_no_other_file(cx: &mut TestAppContext) {
    const FILE: u64 = 40_000;
    let (folder, server) = (Folder::new("beside"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().share(RAKIT, FILE, "nota.pdf", b"%PDF isi");
    run.linger();
    let away = Folder::new("beside-files");
    fs::create_dir_all(&away.0).expect("a folder");
    let mine = away.0.join("nota.pdf.inupm-part");
    fs::write(&mine, "milik orang ini").expect("written");
    let file = Attachment {
        id: FileId(FILE),
        name: "nota.pdf".into(),
        size: 8,
        source: FileSource::Server { picture: None },
    };
    run.act(|window, cx| inupm_ui::files::download_file(&file, window, cx));
    let to = away.0.join("nota.pdf");
    let chosen = to.clone();
    run.cx.simulate_new_path_selection(move |_| Some(chosen));
    run.until_later("it is there", |_| to.exists());
    run.linger();
    assert_eq!(fs::read(&to).expect("a file"), b"%PDF isi");
    let left = fs::read_to_string(&mine).expect("still there");
    assert_eq!(left, "milik orang ini");
    assert_eq!(fs::read_dir(&away.0).expect("a folder").count(), 2);
}
