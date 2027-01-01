//! Repositories at GitHub that managers connect to a channel.

use inupm_protocol::limits;
use inupm_ui::text_with;

use super::{super::server::ADDRESS, *};
use crate::{
    remote::Failure,
    switcher::{Choice, Command},
};

const HOOKS: &str = "/v1/workspaces/2147483655/hooks";
const REPOSITORY: &str = "studioalva-dev/gudang";

fn asked(server: &FakeServer) -> usize {
    server.world().count(&format!("GET {HOOKS}"))
}

async fn sit_down<'a>(
    cx: &'a mut TestAppContext,
    folder: &Folder,
    server: &FakeServer,
    who: &str,
) -> Run<'a> {
    offices(&mut server.world());
    server.world().has_apps = true;
    let mut run = Run::open(cx, folder, server).await;
    if who == RANI {
        run.choose(RANI, RAKIT);
    } else {
        run.prove(who);
        if run.is_shown(("open-workspace", RAKIT)) {
            run.enter(RAKIT);
        }
        run.arrive(RAKIT);
    }
    run.live();
    run
}

impl Run<'_> {
    fn open_apps(&mut self) {
        let shell = self.shell.clone();
        self.act(|window, cx| shell.update(cx, |shell, cx| shell.open_apps(window, cx)));
        self.settle();
    }

    fn has_page(&mut self) -> bool {
        self.is_shown("server-apps")
    }

    fn has_dialog(&mut self) -> bool {
        self.act(WindowExt::has_active_dialog)
    }

    /// Whether the quick switcher has the page among its commands.
    fn offers_page(&mut self) -> bool {
        let shell = self.shell.clone();
        self.act(|window, cx| shell.update(cx, |shell, cx| shell.open_switcher(window, cx)));
        self.act(|window, cx| window.input(&text("app.page"), cx));
        self.settle();
        let switcher = shell.read_with(self.cx, |shell, _| shell.switcher());
        let has = switcher.expect("it is open").read_with(self.cx, |it, _| {
            it.choices()
                .any(|it| matches!(it, Choice::Run(Command::Apps)))
        });
        // The first one empties the field.
        self.press("escape");
        self.press("escape");
        assert!(!self.has_dialog());
        has
    }

    fn knows_hooks(&mut self, of: u64) -> bool {
        self.remote(|remote, _| remote.hooks(company(of)).is_some())
    }

    /// Opens the menu of a row and takes the item at this position.
    fn take(&mut self, hook: u64, position: usize) {
        self.click(("hook-menu", hook));
        for _ in 0..position {
            self.press("down");
        }
        self.press("enter");
    }

    /// Every time the page asks by itself.
    fn look_later(&mut self) {
        self.pass(Duration::from_secs(31));
    }

    fn clipped(&mut self) -> Option<String> {
        self.cx.read_from_clipboard().and_then(|it| it.text())
    }
}

#[gpui_kit::test]
async fn a_repository_is_connected_and_heard(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("hooks"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_apps();
    run.until("the empty list", |run| run.knows_hooks(RAKIT));
    // No example and no sample of this computer.
    assert!(!run.is_shown(("service", 0_usize)) && !run.is_shown(("try-app", 1_u64)));

    run.click("connect-github");
    run.click("confirm-form");
    run.until("the guide", |run| run.is_shown("hook-guide"));
    let secret = server.world().hook(1).secret.clone();
    assert_eq!(run.label("hook-state"), *text("app.waits_for_github"));
    assert!(run.label("hook-url").starts_with(ADDRESS));
    assert_eq!(run.label("hook-secret"), *text("app.secret_hidden"));
    run.click("show-secret");
    assert_eq!(run.label("hook-secret"), secret);
    run.click("show-secret");
    assert_eq!(run.label("hook-secret"), *text("app.secret_hidden"));
    run.click("copy-secret");
    assert_eq!(run.clipped(), Some(secret.clone()));
    run.click("copy-url");
    let url = run.clipped().expect("an address");
    assert!(url.starts_with(ADDRESS));

    // It says hello without a name, and then something is pushed.
    server.world().hear_github(1, None);
    run.look_later();
    run.until("a greeting", |run| {
        run.label("hook-state") == *text("app.is_heard")
    });
    server.world().hear_github(1, Some(REPOSITORY));
    run.look_later();
    let heard = text_with("app.is_heard_of", "repository", REPOSITORY);
    run.until("its name", |run| run.label("hook-state") == *heard);
    run.click("close-guide");
    assert!(!run.has_dialog());
    assert!(run.label(("hook", 1_u64)).starts_with(REPOSITORY));

    // Nobody asks for what is not on screen.
    let shell = run.shell.clone();
    run.act(|window, cx| shell.update(cx, |shell, cx| shell.open_settings(None, window, cx)));
    let before = asked(&server);
    run.pass(Duration::from_mins(2));
    run.linger();
    assert_eq!(asked(&server), before);

    // What opens the channel to anyone is nowhere on the disk.
    assert!(!folder.holding(&["Rakit"]).is_empty(), "there are files");
    assert_eq!(folder.holding(&[&secret, ADDRESS]), [] as [PathBuf; 0]);
    let hooks = run.remote(|remote, _| format!("{:?}", remote.hooks(company(RAKIT))));
    assert!(hooks.contains(REPOSITORY) && !hooks.contains(&secret) && !hooks.contains(ADDRESS));
    run.sign_out();
    run.until("nobody is in", Run::is_out);
    assert!(!run.knows_hooks(RAKIT));
}

#[gpui_kit::test]
async fn a_secret_is_changed_and_a_connection_removed(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("hook-changes"), FakeServer::start());
    for hook in 1..=3 {
        server.world().add_hook(RAKIT);
        server.world().hear_github(hook, Some(REPOSITORY));
    }
    server.world().hook(2).is_hidden = true;
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_apps();
    run.until("the rows", |run| run.is_shown(("hook", 1_u64)));
    let unseen = text("rule.channel_unseen");
    let label = run.label(("hook", 2_u64));
    assert!(label.contains(&*unseen) && !label.contains(REPOSITORY));

    // The first item is the guide.
    run.take(1, 1);
    assert!(run.is_shown("hook-guide") && !run.is_shown("warning"));
    run.press("escape");
    assert!(!run.has_dialog());

    let old = server.world().hook(1).secret.clone();
    for button in ["stay", "go-on"] {
        assert_eq!(server.world().hook(1).secret, old);
        run.take(1, 2);
        assert!(run.is_shown("warning"));
        run.click(button);
    }
    run.until("the guide with the new one", |run| {
        run.is_shown("hook-guide")
    });
    let new = server.world().hook(1).secret.clone();
    assert_ne!(new, old);
    run.click("show-secret");
    assert_eq!(run.label("hook-secret"), new);
    assert_eq!(run.label("hook-state"), *text("app.waits_for_github"));
    run.press("escape");

    for button in ["stay", "go-on"] {
        assert!(run.is_shown(("hook", 1_u64)));
        run.take(1, 3);
        assert!(run.is_shown("warning"));
        run.click(button);
    }
    run.until("the row goes", |run| !run.is_shown(("hook", 1_u64)));
    assert!(!run.has_dialog());
    // The keyboard is still somewhere, so shortcuts go on working.
    run.press(cmd!("k"));
    assert!(run.has_dialog());
    run.press("escape");

    // One whose channel is out of sight can only be removed.
    run.take(2, 1);
    let words = text_with("app.disconnect_words", "place", &unseen);
    assert_eq!(run.label("warning"), *words);
    run.click("go-on");
    run.until("the other row goes", |run| !run.is_shown(("hook", 2_u64)));
    assert!(run.is_shown(("hook", 3_u64)));
}

#[gpui_kit::test]
async fn whatever_does_not_work_says_why(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("hook-failures"), FakeServer::start());
    server.world().add_hook(RAKIT);
    let (list, connect) = (format!("GET {HOOKS}"), format!("POST {HOOKS}"));
    let failed = json!({ "error": "failed" });
    server.world().plan(&list, 500, failed.clone());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_apps();
    let says = |run: &mut Run, id: &'static str, words: &str| {
        run.until(words, |run| run.label(id) == words);
    };
    says(&mut run, "hooks-problem", &text("app.list_failing"));
    assert!(!run.is_shown(("hook", 1_u64)));
    run.click("hooks-again");
    run.until("the list", |run| run.is_shown(("hook", 1_u64)));
    assert!(!run.is_shown("hooks-problem"));

    run.click("connect-github");
    let planned = [
        (
            200,
            json!({ "result": "no_channel" }),
            text("app.no_channel"),
        ),
        (
            200,
            json!({ "result": "full" }),
            text_with("app.full", "count", &limits::HOOKS.to_string()),
        ),
        (200, json!({ "result": "later" }), text("server.outdated")),
        (500, failed, text("member.ask_failing")),
        (
            404,
            json!({ "error": "unavailable" }),
            text("member.ask_gone"),
        ),
    ];
    for (status, answer, words) in planned {
        server.world().plan(&connect, status, answer);
        run.click("confirm-form");
        says(&mut run, "app-problem", &words);
    }
    server.set_down(true);
    run.click("confirm-form");
    says(&mut run, "app-problem", &text("member.ask_offline"));
    assert!(run.has_dialog(), "the form stays");
    run.press("escape");
    run.look_later();
    says(&mut run, "hooks-problem", &text("app.list_offline"));
    assert!(run.is_shown(("hook", 1_u64)), "what is known stays");
    server.set_down(false);
    run.live();
    run.click("hooks-again");
    run.until("it is there again", |run| !run.is_shown("hooks-problem"));

    // Someone else was faster.
    let renew = format!("POST {HOOKS}/1/renew");
    let gone = json!({ "error": "unavailable" });
    server.world().plan(&renew, 404, gone);
    run.take(1, 2);
    run.act(|window, cx| window.click("go-on", cx));
    says(&mut run, "notice", &text("app.hook_gone"));
    assert!(!run.is_shown("hook-guide"));
}

#[gpui_kit::test]
async fn only_managers_find_the_page(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (folder, server) = (Folder::new("hook-member"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, DEWI).await;
    run.open_apps();
    assert!(!run.has_page() && !run.offers_page());
    let admin = json!({ "command": "set_access", "member": 2, "to": "admin" });
    _ = server.world().obey(RAKIT, 1, &admin);
    run.until("she is an admin", |run| {
        run.data(|data| data.access() == Access::Admin)
    });
    assert!(run.offers_page());
    run.open_apps();
    run.until("the list", |run| run.knows_hooks(RAKIT));
    assert!(run.has_page());
    run.click("connect-github");
    run.click("confirm-form");
    run.until("the guide", |run| run.is_shown("hook-url"));

    // It closes under her, and takes the secrets along.
    let member = json!({ "command": "set_access", "member": 2, "to": "member" });
    _ = server.world().obey(RAKIT, 1, &member);
    run.until("the page goes", |run| !run.has_page());
    assert!(!run.is_shown("hook-url") && !run.is_shown("hook-secret"));
    assert!(!run.knows_hooks(RAKIT));
    run.press("escape");
    assert!(!run.offers_page());
    run.pass(Duration::from_secs(2));
    run.cx.quit();

    // Also not where the last run ended.
    let session = folder.0.join("session");
    let kept = fs::read_to_string(&session).expect("a session");
    let lines = kept.lines().map(|line| {
        if line.starts_with("place=") {
            "place=apps"
        } else {
            line
        }
    });
    let changed = lines.collect::<Vec<_>>().join("\n");
    assert!(changed.contains("place=apps"));
    fs::write(&session, changed).expect("a file");
    let mut run = Run::open(later, &folder, &server).await;
    assert!(run.is_in(RAKIT) && !run.has_page());
    run.live();
    assert!(!run.has_page());
}

#[gpui_kit::test]
async fn a_manager_comes_back_to_the_page(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (folder, server) = (Folder::new("hook-return"), FakeServer::start());
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_apps();
    assert!(run.has_page());
    run.pass(Duration::from_secs(2));
    run.cx.quit();
    let mut run = Run::open(later, &folder, &server).await;
    assert!(run.is_in(RAKIT) && run.has_page());
    run.until_later("the list", |run| run.knows_hooks(RAKIT));
}

#[gpui_kit::test]
async fn a_server_without_apps_has_no_page(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("hook-none"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.open_apps();
    assert!(!run.has_page() && !run.is_shown(("service", 0_usize)) && !run.offers_page());
    assert_eq!(asked(&server), 0);
}

#[gpui_kit::test]
async fn a_late_list_changes_nothing(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("hook-late"), FakeServer::start());
    server.world().add_hook(RAKIT);
    let list = format!("GET {HOOKS}");
    server.world().hold(&list);
    let mut run = sit_down(cx, &folder, &server, RANI).await;
    run.open_apps();
    run.until("it is asked", |_| asked(&server) == 1);

    // A change that was answered meanwhile counts more than the question.
    let hook = inupm_protocol::HookId::new(1).expect("an ID");
    let removed = run.remote(|remote, cx| remote.remove_hook(hook, cx)).await;
    assert_eq!(removed, Ok(()));
    let count =
        |run: &mut Run| run.remote(|remote, _| remote.hooks(company(RAKIT)).map(<[_]>::len));
    assert_eq!(count(&mut run), Some(0));
    server.release();
    run.linger();
    assert_eq!(count(&mut run), Some(0));

    // The answer of the one workspace never shows in the other.
    server.world().add_hook(RAKIT);
    server.world().hold(&list);
    run.look_later();
    run.until("it is asked again", |_| asked(&server) == 2);
    run.switch(TOKO);
    run.arrive(TOKO);
    assert!(!run.knows_hooks(RAKIT), "it is gone with its workspace");
    run.live();
    run.open_apps();
    run.until("the other list", |run| run.knows_hooks(TOKO));
    server.release();
    run.linger();
    assert!(run.knows_hooks(TOKO) && !run.knows_hooks(RAKIT));
    assert!(!run.is_shown(("hook", 1_u64)));

    // Nor for whoever signs in next.
    server
        .world()
        .hold(&format!("GET /v1/workspaces/{TOKO}/hooks"));
    let late = run.remote(Remote::ask_hooks);
    run.sign_out();
    run.until("nobody is in", Run::is_out);
    server.release();
    assert_eq!(late.await, Err(Failure::SignedOut));
    assert!(!run.knows_hooks(TOKO));
}
