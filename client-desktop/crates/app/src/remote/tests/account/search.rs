//! Looking for things that are not on this computer.

use inupm_domain::{FileScope, MessageFilter, MessageId};
use inupm_files::FilesView;
use inupm_search::SearchView;

use super::{
    super::server::{OLD, PAGE},
    *,
};
use crate::switcher::Choice;

const COUNT: u64 = 200;

fn messages() -> String {
    format!("POST /v1/workspaces/{RAKIT}/search/messages")
}

async fn sit_down<'a>(cx: &'a mut TestAppContext, folder: &Folder, server: &FakeServer) -> Run<'a> {
    {
        let mut world = server.world();
        (world.is_talking, world.has_files) = (true, true);
        offices(&mut world);
        world.talk(RAKIT, COUNT);
    }
    let mut run = Run::open(cx, folder, server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run
}

impl Run<'_> {
    fn search(&mut self, words: &str) -> Entity<SearchView> {
        let (shell, words) = (self.shell.clone(), words.to_owned());
        self.act(|window, cx| {
            shell.update(cx, |shell, cx| {
                let all = MessageFilter::default();
                shell.open_search(Some((words.into(), all)), window, cx);
                shell.search().expect("the page").clone()
            })
        })
    }

    fn found(&mut self, page: &Entity<SearchView>) -> Vec<u64> {
        page.read_with(self.cx, |page, _| {
            page.found().iter().map(|it| it.id.0 - OLD).collect()
        })
    }
}

#[gpui_kit::test]
async fn only_the_answer_to_the_last_words_is_shown(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("words"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.world().hold(&messages());
    let page = run.search("kata 111");
    run.until_later("it is asked", |_| server.world().count(&messages()) == 1);
    assert_eq!(
        run.found(&page),
        [] as [u64; 0],
        "none of them is on this computer"
    );
    // Every key in between costs nothing.
    run.search("kata 1");
    run.search("kata");
    let page = run.search("kata 142");
    run.until_later("it is asked again", |_| {
        server.world().count(&messages()) == 2
    });
    server.release();
    run.until("it is found", |run| run.found(&page) == [142]);
    run.linger();
    assert_eq!(run.found(&page), [142]);
    let asked: Vec<_> = server
        .world()
        .storage
        .searches
        .iter()
        .map(|it| it["words"].clone())
        .collect();
    assert_eq!(asked[0], "kata 111");
    assert!(asked.iter().all(|it| it == "kata 111" || it == "kata 142"));

    // It opens with what stands around it.
    let shell = run.shell.clone();
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            let path = page.read(cx).found()[0];
            shell.go_to_path(path, window, cx);
        });
    });
    run.until("the message is there", |run| {
        run.is_shown(("message", OLD + 142))
    });
}

#[gpui_kit::test]
async fn results_come_in_pages_and_leave_with_the_channel(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("pages"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    let page = run.search("kata 14");
    // 14, 114, and 140 to 149, from the newest on.
    run.until_later("the first page", |run| run.found(&page) == [149, 148]);
    assert!(run.label("search-summary").contains("12"));
    run.click("more-results");
    run.until_later("the second page", |run| {
        run.found(&page) == [149, 148, 147, 146]
    });
    server.world().close(RAKIT);
    run.until("nothing is left", |run| run.found(&page).is_empty());
    let known = run.data(|data| {
        let path = inupm_domain::MessagePath::in_chat(GENERAL, MessageId(OLD + 149));
        data.known_message(path).is_some()
    });
    assert!(!known);
}

#[gpui_kit::test]
async fn offline_it_says_that_only_loaded_messages_are_searched(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("loaded"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    server.set_down(true);
    run.until("it is offline", |run| {
        run.data(|data| data.connection() == Connection::Offline)
    });
    let page = run.search("kata 1");
    let here = run.found(&page);
    assert!(here.iter().all(|it| *it > COUNT - PAGE) && !here.is_empty());
    let shown = run.act(|window, cx| {
        page.update(cx, |page, _| page.reach())
            .eq(&inupm_domain::Reach::OnlyLoaded)
            && window.try_find("search-summary").is_some()
    });
    assert!(shown);
    assert_eq!(server.world().storage.searches.len(), 0);
    // It is asked by itself once somebody can answer.
    server.set_down(false);
    run.live();
    run.until_later("the server answers", |run| {
        page.read_with(run.cx, |page, _| page.reach()) == inupm_domain::Reach::Whole
    });
    assert_eq!(
        server.world().storage.searches.len(),
        2,
        "messages and files"
    );
}

#[gpui_kit::test]
async fn the_side_of_files_and_the_other_fields_ask_as_well(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("fields"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server).await;
    for number in 0..3 {
        let id = 50_000 + number * 10;
        server
            .world()
            .share(RAKIT, id, &format!("nota {number}.pdf"), b"%PDF");
    }
    run.linger();
    let workspace = run.workspace.clone();
    let files = run.act(|window, cx| {
        let scope = FileScope::Chat(GENERAL);
        cx.new(|cx| FilesView::new(workspace, scope, window, cx))
    });
    run.until_later("the files are asked for", |_| {
        !server.world().storage.searches.is_empty()
    });
    run.linger();
    // What is here as well, but older than the page, waits for its page.
    let rows = files.read_with(run.cx, |files, _| files.rows().len());
    assert_eq!(rows, 2);
    let asked = server.world().storage.searches[0].clone();
    assert_eq!(asked["place"], json!(GENERAL.0));
    run.linger();
    assert_eq!(server.world().storage.searches.len(), 1, "and only once");

    let shell = run.shell.clone();
    let chat = shell.read_with(run.cx, |shell, _| shell.active_chat().clone());
    run.act(|window, cx| chat.update(cx, |chat, cx| chat.open_find(window, cx)));
    run.act(|window, cx| window.input("kata 33", cx));
    run.until_later("an old message is found and shown", |run| {
        run.is_shown(("message", OLD + 133))
    });
    let asked = server.world().storage.searches.last().expect("one").clone();
    assert_eq!(asked["is_timeline_only"], json!(true));
    assert_eq!(asked["place"], json!(GENERAL.0));

    run.act(|window, cx| shell.update(cx, |shell, cx| shell.open_switcher(window, cx)));
    run.act(|window, cx| window.input("kata 34", cx));
    run.until_later("the field finds it as well", |run| {
        let switcher = shell.read_with(run.cx, |shell, _| shell.switcher());
        switcher.is_some_and(|it| {
            it.read_with(run.cx, |it, _| {
                it.choices()
                    .any(|it| matches!(it, Choice::Read(path) if path.id.0 == OLD + 34))
            })
        })
    });
}
