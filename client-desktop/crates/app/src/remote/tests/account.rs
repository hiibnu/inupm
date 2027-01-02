//! The whole way in and out of an account, against a small server of this test.

mod apps;
mod attacks;
mod attendance;
mod audit;
mod calls;
mod devices;
mod files;
mod late;
mod leave;
mod live;
mod sales;
mod search;
mod updates;

use std::{
    env, fs,
    io::{Read, Write},
    net::TcpStream,
    path::PathBuf,
    process, thread,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, ElementId, Entity, TestAppContext, Window,
    component::WindowExt, test::TestWindowExt,
};
use inupm_domain::{Access, Connection, ConversationId, MemberId, Workspace, WorkspaceId, mock};
use inupm_ui::{cmd, text, text_with};
use serde_json::json;

use super::server::{CODE, FakeServer, World};
use crate::{
    Shell, launch_at,
    remote::{self, Remote, Reply, address::Address},
};

const RANI: &str = "rani@kantor.example";
const DEWI: &str = "dewi@kantor.example";
const NEW: &str = "baru@kantor.example";
const RAKIT: u64 = (1 << 31) + 7;
const TOKO: u64 = (1 << 31) + 9;
const GENERAL: ConversationId = ConversationId(1);
const SEND: &str = "POST /v1/sign-in/code";
const CHECK: &str = "POST /v1/sign-in/code/check";
const SIGN_OUT: &str = "POST /v1/sign-out";
const JOIN: &str = "POST /v1/invitations/join";

/// A folder of this test alone, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        Self(env::temp_dir().join(format!("inupm-account-{}-{name}", process::id())))
    }

    /// Every file with one of these words in it.
    fn holding(&self, words: &[&str]) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut folders = vec![self.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).expect("a folder").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    // A draft of a file may be gone again by now.
                    let bytes = fs::read(&path).unwrap_or_default();
                    let content = String::from_utf8_lossy(&bytes);
                    if words.iter().any(|it| content.contains(it)) {
                        found.push(path);
                    }
                }
            }
        }
        found
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means the test never wrote anything.
        _ = fs::remove_dir_all(&self.0);
    }
}

struct Run<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
}

fn company(id: u64) -> WorkspaceId {
    WorkspaceId(id)
}

/// Rani owns both, and Dewi is in the first.
fn offices(world: &mut World) {
    world.found(RAKIT, "Rakit", RANI, "Rani");
    // The sample, which stays on the disk unseen, has a Dewi as well.
    world.add_member(RAKIT, DEWI, "Dewantari", "member");
    world.found(TOKO, "Toko", RANI, "Rani");
}

impl<'a> Run<'a> {
    async fn open(cx: &'a mut TestAppContext, folder: &Folder, server: &FakeServer) -> Self {
        // The answers come from threads of their own.
        cx.executor().allow_parking();
        cx.update(crate::init);
        let address: Address = server.address.clone();
        let opening = cx.update(|cx| launch_at(Some(&folder.0), Some(address), false, cx));
        let (window, shell) = opening.await.expect("a window");
        let workspace = shell.read_with(cx, |shell, _| shell.workspace().clone());
        let mut run = Self {
            cx,
            window,
            shell,
            workspace,
        };
        run.settle();
        run
    }

    fn act<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let done = self.cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx)
        });
        self.cx.run_until_parked();
        done.expect("the window stays open")
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.act(Window::simulate_next_frame);
            self.pass(Duration::from_millis(250));
        }
    }

    fn pass(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }

    /// The clock of the test stands still, so nothing is tried again here.
    fn until(&mut self, what: &str, mut is_so: impl FnMut(&mut Self) -> bool) {
        let begin = Instant::now();
        while !is_so(self) {
            assert!(begin.elapsed() < Duration::from_secs(20), "never: {what}");
            thread::sleep(Duration::from_millis(3));
            self.act(Window::simulate_next_frame);
        }
        self.settle();
    }

    /// The same with the clock going on, for whatever is tried again.
    fn until_later(&mut self, what: &str, mut is_so: impl FnMut(&mut Self) -> bool) {
        self.until(what, |run| {
            run.pass(Duration::from_millis(500));
            is_so(run)
        });
    }

    /// Long enough for an answer that must not do anything.
    fn linger(&mut self) {
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(5));
            self.act(Window::simulate_next_frame);
        }
        self.settle();
    }

    fn is_shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.act(|window, _| window.try_find(id).is_some())
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.act(|window, cx| window.click(id, cx));
        self.settle();
    }

    fn click_twice(&mut self, id: &'static str) {
        self.act(|window, cx| window.click(id, cx));
        self.act(|window, cx| {
            if window.try_find(id).is_some() {
                window.click(id, cx);
            }
        });
    }

    fn write(&mut self, words: &str) {
        self.act(|window, cx| window.press(cmd!("a"), cx));
        self.act(|window, cx| window.input(words, cx));
        self.settle();
    }

    fn press(&mut self, key: &str) {
        self.act(|window, cx| window.press(key, cx));
        self.settle();
    }

    fn label(&mut self, id: impl Into<ElementId>) -> String {
        let id = id.into();
        self.act(|window, _| {
            let found = window.try_find(id);
            let label = found.and_then(|it| it.label().map(ToOwned::to_owned));
            label.unwrap_or_default()
        })
    }

    fn complains(&mut self, key: &str) {
        let words = text(key);
        self.until(key, |run| run.label("welcome-problem") == *words);
    }

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn remote<R>(
        &mut self,
        act: impl FnOnce(&mut Remote, &mut gpui_kit::Context<Remote>) -> R,
    ) -> R {
        let remote = self.cx.update(|cx| remote::current(cx));
        let done = remote.expect("a server").update(self.cx, act);
        self.cx.run_until_parked();
        done
    }

    fn is_in(&mut self, id: u64) -> bool {
        self.data(|data| data.id() == company(id)) && !self.is_shown("sign-in")
    }

    fn arrive(&mut self, id: u64) {
        self.until("the workspace opens", |run| run.is_in(id));
    }

    fn live(&mut self) {
        self.until_later("a connection", |run| {
            run.remote(|remote, _| matches!(remote.phase, remote::Phase::Live(_)))
                && run.data(|data| data.connection() == Connection::Online)
        });
    }

    fn ask(&mut self, email: &str) {
        self.write(email);
        self.click("send-code");
        self.until("the code is asked for", |run| run.is_shown("code"));
    }

    fn prove(&mut self, email: &str) {
        self.ask(email);
        self.write(CODE);
        // The last digit sends it already.
        self.until("a way on", |run| !run.is_shown("code"));
    }

    /// Someone with more than one place to go to.
    fn choose(&mut self, email: &str, id: u64) {
        self.prove(email);
        self.until("a choice", |run| run.is_shown("sign-in-choices"));
        self.enter(id);
        self.arrive(id);
    }

    fn enter(&mut self, id: u64) {
        self.act(|window, cx| window.click(("open-workspace", id), cx));
    }

    fn post(&mut self, words: &str) {
        self.workspace.update(self.cx, |data, cx| {
            data.post(GENERAL, words).expect("a message");
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn switch(&mut self, id: u64) {
        let shell = self.shell.clone();
        self.act(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.switch_workspace(company(id), window, cx);
            });
        });
    }

    fn sign_out(&mut self) {
        let shell = self.shell.clone();
        self.act(|window, cx| shell.update(cx, |shell, cx| shell.sign_out(window, cx)));
        self.settle();
    }

    fn is_vacant(&mut self) -> bool {
        self.data(|data| data.members().is_empty())
    }

    fn is_out(&mut self) -> bool {
        self.is_shown("send-code") && self.is_vacant()
    }
}

#[gpui_kit::test]
async fn a_code_that_nobody_waits_for_lets_nobody_in(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("late"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    // Nothing is made up where a server answers.
    assert!(run.is_shown("sign-in") && !run.is_shown("demo-note"));
    assert!(run.is_vacant());

    // Twice is once, and the way back drops what comes too late.
    server.world().hold(SEND);
    run.write(RANI);
    run.click_twice("send-code");
    run.until("one question", |_| server.world().count(SEND) == 1);
    run.linger();
    assert_eq!(server.world().count(SEND), 1);
    run.press("escape");
    server.release();
    run.linger();
    assert!(!run.is_shown("code"));

    run.ask(RANI);
    server.world().hold(CHECK);
    run.write(CODE);
    run.until("one check", |_| server.world().count(CHECK) == 1);
    run.act(|window, cx| window.click("confirm-code", cx));
    run.linger();
    assert_eq!(server.world().count(CHECK), 1);
    run.press("escape");
    assert!(!run.is_shown("code"));
    server.release();
    // The server let someone in, and nobody goes in with that.
    run.until("the session ends", |_| server.world().sessions.is_empty());
    assert!(run.is_shown("send-code"));
    assert_eq!(server.world().ended.len(), 1);
    assert!(run.remote(|remote, _| remote.session.is_none() && remote.account.is_none()));
    run.until("nothing is kept", |_| {
        folder.holding(&[RANI, &"0".repeat(15)]).is_empty()
    });
}

#[gpui_kit::test]
async fn every_failure_has_its_own_sentence(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("failures"), FakeServer::start());
    let mut run = Run::open(cx, &folder, &server).await;
    run.write(RANI);
    let planned = [
        (500, "failed", "welcome.send_failing"),
        (426, "outdated", "server.outdated"),
        (400, "malformed", "welcome.email_wrong"),
    ];
    for (status, error, words) in planned {
        server.world().plan(SEND, status, json!({ "error": error }));
        run.click("send-code");
        run.complains(words);
    }
    let body = json!({ "error": "too_many", "wait": 90 });
    server.world().plan(SEND, 429, body);
    run.click("send-code");
    run.until("the time to wait", |run| {
        run.label("welcome-problem").contains('2')
    });
    server.set_down(true);
    run.click("send-code");
    run.complains("welcome.send_offline");
    server.set_down(false);

    run.click("send-code");
    run.until("the code is asked for", |run| run.is_shown("code"));
    run.write("111111");
    run.until("a wrong code", |run| {
        run.label("welcome-problem").contains('4')
    });
    server.set_down(true);
    run.write(CODE);
    run.until("no network", |run| !run.label("welcome-problem").is_empty());
    let offline = run.label("welcome-problem");
    server.set_down(false);
    let mut told = vec![offline];
    for result in ["expired", "void"] {
        server.world().plan(CHECK, 200, json!({ "result": result }));
        let before = server.world().count(CHECK);
        run.write(CODE);
        if server.world().count(CHECK) == before {
            // The digits stayed, because they were not wrong.
            run.click("confirm-code");
        }
        let known = told.clone();
        run.until(result, |run| {
            let words = run.label("welcome-problem");
            !words.is_empty() && !known.contains(&words)
        });
        told.push(run.label("welcome-problem"));
    }
}

/// Plays the browser, which comes back to this computer.
fn come_back(port: u16, path: &str) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\n\r\n"
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}

#[gpui_kit::test]
async fn the_browser_brings_one_answer_back(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("google"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.until("Google is offered", |run| run.is_shown("ask-google"));
    run.click("ask-google");
    run.until("the browser opens", |run| run.cx.opened_url().is_some());
    let url = run.cx.opened_url();
    assert_eq!(
        url.as_deref(),
        Some("https://accounts.example/auth?state=1")
    );
    let (port, path) = server.world().google_brings();

    // Leaving closes the port, so what comes back finds nobody.
    run.click("leave-google");
    run.linger();
    assert!(come_back(port, &path).is_err());
    assert!(run.is_shown("send-code"));

    run.click("ask-google");
    run.until("another try", |_| {
        server.world().count("POST /v1/sign-in/google") == 2
    });
    run.linger();
    let (port, path) = server.world().google_brings();
    let wrong = path.replace("/google/", "/google/0");
    // An error is as good as an answer without a page.
    _ = come_back(port, &wrong);
    assert_eq!(server.world().count("POST /v1/sign-in/google/finish"), 0);
    let page = come_back(port, &path).expect("a page");
    assert!(page.starts_with("HTTP/1.1 200") && page.contains(&*text("welcome.google_done")));
    run.until("a choice", |run| run.is_shown("sign-in-choices"));
    assert_eq!(server.world().sessions.len(), 1);
}

#[gpui_kit::test]
async fn an_invitation_leads_in_once_and_only_who_it_is_for(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("invited"), FakeServer::start());
    offices(&mut server.world());
    let (token, id) = {
        let mut world = server.world();
        let foreign = world.invite(TOKO, DEWI, "member");
        world.invite(RAKIT, NEW, "guest");
        (foreign, world.offers[1].id)
    };
    let link = |token: &str| format!("{}/i/{token}", server.address.server());
    let mut run = Run::open(cx, &folder, &server).await;
    run.prove(NEW);
    // Only one invitation needs no list first.
    run.until("a name", |run| run.is_shown("your-profile"));
    run.click("leave-profile");
    // A guest sees before joining which channel it is about.
    assert!(run.label(("invitation", id)).contains("umum"));

    // A link of someone else, of another server, and none at all.
    run.click(("paste-link", 0_u64));
    for (pasted, words) in [
        (link(&token), "welcome.enter_gone"),
        (
            format!("https://lain.example/i/{token}"),
            "welcome.link_elsewhere",
        ),
        ("halo".into(), "welcome.link_wrong"),
    ] {
        run.write(&pasted);
        run.click("follow-link");
        run.complains(words);
    }
    run.click("leave-link");

    // It was withdrawn while they read it.
    server.world().offers[1].is_open = false;
    run.act(|window, cx| window.click(("join", id), cx));
    run.until("a name", |run| run.is_shown("your-profile"));
    run.write("Baru");
    run.click("finish-profile");
    run.complains("welcome.enter_gone");
    assert!(run.is_vacant());

    server.world().offers[1].is_open = true;
    server.world().hold(JOIN);
    run.click_twice("finish-profile");
    run.linger();
    server.release();
    run.arrive(RAKIT);
    assert_eq!(
        server.world().count(JOIN),
        2,
        "one that failed, and one that did not"
    );
    let (access, people) = run.data(|data| (data.access(), data.members().len()));
    assert_eq!((access, people), (Access::Guest, 3));
    // Nothing that this server cannot do is offered to them.
    assert!(!run.data(Workspace::can_rename));

    // The link of a workspace, from the menu.
    server.world().offers[0].is_open = false;
    let renewed = server.world().renew(TOKO);
    let shell = run.shell.clone();
    run.act(|window, cx| shell.update(cx, |shell, cx| shell.open_paste_link(window, cx)));
    run.settle();
    run.write(&link(&token));
    run.click("follow-link");
    run.complains("welcome.enter_gone");
    run.write(&link(&renewed));
    run.click("follow-link");
    run.until("what the link is", |run| run.is_shown("found-invitation"));
    run.click("follow-link");
    run.arrive(TOKO);
    let all = run.cx.read_entity(&run.workspace, remote::workspaces);
    assert_eq!(all.len(), 2);
}

#[gpui_kit::test]
async fn a_new_workspace_is_made_once(cx: &mut TestAppContext) {
    const MAKE: &str = "POST /v1/workspaces";
    let (folder, server) = (Folder::new("new"), FakeServer::start());
    let mut run = Run::open(cx, &folder, &server).await;
    run.prove(NEW);
    run.until("a choice", |run| run.is_shown("sign-in-choices"));
    // Nobody finds a workspace, and that is told the same for everyone.
    let draft = || inupm_domain::WorkspaceDraft {
        name: "Kios".into(),
        emails: DEWI.into(),
        channel: "umum".into(),
        project: "Umum".into(),
    };
    let key = remote::new_key().expect("random numbers");
    let names = draft();
    let new = inupm_protocol::NewWorkspace {
        key,
        name: names.name,
        channel: names.channel,
        project: names.project,
        person: "Baru".into(),
    };
    // The answer is lost, so the same question goes out again.
    server.world().hold(MAKE);
    let first = run.remote(|remote, cx| remote.create(&new, vec![DEWI.into()], cx));
    run.until("the server made it", |_| server.world().count(MAKE) == 1);
    server.set_down(true);
    drop(first);
    server.set_down(false);
    server.release();
    let again = run.remote(|remote, cx| remote.create(&new, vec![DEWI.into()], cx));
    again.detach();
    run.until("it opens", |run| run.data(Workspace::is_on_server));
    run.until("Dewi is asked", |_| server.world().offers.len() == 1);
    run.linger();
    let world = server.world();
    assert_eq!((world.count(MAKE), world.offers.len()), (2, 1));
    drop(world);
    assert_eq!(run.data(|data| data.workspaces().len()), 1);
    assert_eq!(run.data(|data| data.name().to_string()), "Kios");
}

#[gpui_kit::test]
async fn two_workspaces_send_what_waits_while_someone_switches(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let (folder, server) = (Folder::new("switch"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.switch(TOKO);
    run.arrive(TOKO);
    run.live();

    server.set_down(true);
    run.post("dari toko");
    run.switch(RAKIT);
    run.arrive(RAKIT);
    run.post("dari rakit");
    run.switch(TOKO);
    run.arrive(TOKO);
    run.linger();
    assert_eq!(server.world().batches.len(), 0);
    server.set_down(false);
    run.live();
    run.until_later("both arrive", |_| {
        let world = server.world();
        world.said(TOKO) == ["dari toko"] && world.said(RAKIT) == ["dari rakit"]
    });
    run.switch(RAKIT);
    run.arrive(RAKIT);
    run.live();
    let said = |run: &mut Run| {
        run.data(|data| {
            let all = &data.conversation(GENERAL).expect("a channel").messages;
            all.iter().map(|it| it.body.to_string()).collect::<Vec<_>>()
        })
    };
    assert_eq!(said(&mut run), ["dari rakit"]);
    assert_eq!(server.world().batches.len(), 2);
    run.cx.quit();

    // The next start opens the last one without a network.
    server.set_down(true);
    let mut run = Run::open(later, &folder, &server).await;
    assert!(run.is_in(RAKIT));
    assert_eq!(said(&mut run), ["dari rakit"]);
    run.switch(TOKO);
    run.arrive(TOKO);
    assert_eq!(said(&mut run), ["dari toko"]);
    server.set_down(false);
    run.live();
    assert!(server.world().ended.is_empty(), "it is the same session");
}

#[gpui_kit::test]
async fn signing_out_asks_about_what_would_be_lost(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let (folder, server) = (Folder::new("out"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    let token = server.world().sessions.keys().next().expect("one").clone();
    server.set_down(true);
    run.post("rahasia rani");
    run.switch(TOKO);
    run.linger();
    // Nothing of that one is here, and so this one stays.
    assert!(run.is_in(RAKIT));

    run.sign_out();
    assert!(run.act(WindowExt::has_active_dialog));
    assert!(run.label("warning").contains("Rakit"));
    run.click("stay");
    assert!(run.is_in(RAKIT));
    run.sign_out();
    run.click("go-on");
    run.until("nobody is in", Run::is_out);
    run.linger();
    let session = folder.0.join("keys.json");
    let kept = |path: &PathBuf| fs::read_to_string(path).unwrap_or_default();
    assert!(
        kept(&session).contains(&token),
        "the server does not know yet"
    );
    let left = folder.holding(&["rahasia rani", RANI, "Rakit", "Dewantari"]);
    assert_eq!(left, [] as [PathBuf; 0]);
    run.cx.quit();

    // The next start tells the server, and nobody else can use it.
    server.set_down(false);
    let mut run = Run::open(later, &folder, &server).await;
    assert!(run.is_out());
    let mut names = fs::read_dir(&folder.0).expect("a folder").flatten();
    let is_damaged = names.any(|it| it.file_name().to_string_lossy().contains("damaged"));
    assert!(!is_damaged, "a file without anyone in it opens again");
    run.until_later("the session ends", |_| {
        server.world().ended.contains(&token)
    });
    run.until("it is forgotten", |_| !kept(&session).contains(&token));
    assert_eq!(server.world().said(RAKIT), [] as [String; 0]);

    // Someone else at the same computer.
    run.prove(DEWI);
    run.arrive(RAKIT);
    let seen = run.data(|data| {
        let all = data
            .conversation(GENERAL)
            .expect("a channel")
            .messages
            .len();
        (data.me(), all, data.workspaces().len())
    });
    assert_eq!(seen, (MemberId(2), 0, 1));
    run.live();
    // Nothing waits, so nothing is asked.
    run.sign_out();
    run.until("nobody is in", Run::is_out);
    assert_eq!(folder.holding(&["Dewantari", DEWI]), [] as [PathBuf; 0]);
    run.until("both ended", |_| server.world().count(SIGN_OUT) >= 2);
}

#[gpui_kit::test]
async fn an_ended_session_keeps_the_work_and_asks_before_another_account(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("ended"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    server.world().end_sessions_of(RANI);
    run.until("it is told", |run| run.is_shown("sign-in-again"));
    assert!(run.is_in(RAKIT));
    run.post("belum terkirim");
    run.linger();
    assert_eq!(server.world().batches.len(), 0);

    // Another account would throw that away, so it asks first.
    run.click("sign-in-again");
    run.prove(DEWI);
    run.until("the question", |run| run.is_shown("replace-question"));
    assert!(run.label("replace-question").contains("Rakit"));
    run.click("keep-account");
    run.until("the proof is dropped", |_| {
        server.world().sessions.is_empty()
    });
    assert_eq!(run.data(Workspace::me), MemberId(1));

    // The same account goes on where it was.
    run.prove(RANI);
    run.arrive(RAKIT);
    run.live();
    run.until_later("it arrives", |_| {
        server.world().said(RAKIT) == ["belum terkirim"]
    });

    server.world().end_sessions_of(RANI);
    run.until("it is told", |run| run.is_shown("sign-in-again"));
    run.post("hilang");
    run.click("sign-in-again");
    run.prove(DEWI);
    run.until("the question", |run| run.is_shown("replace-question"));
    run.click("replace-account");
    run.until("Dewi is in", |run| {
        run.is_in(RAKIT) && run.data(Workspace::me) == MemberId(2)
    });
    run.live();
    let bodies = run.data(|data| {
        let all = &data.conversation(GENERAL).expect("a channel").messages;
        all.iter().map(|it| it.body.to_string()).collect::<Vec<_>>()
    });
    assert_eq!(bodies, ["belum terkirim"]);
    assert_eq!(folder.holding(&["hilang"]), [] as [PathBuf; 0]);
    assert_eq!(folder.holding(&[RANI]), [] as [PathBuf; 0]);
}

#[gpui_kit::test]
async fn whoever_is_deactivated_is_out_at_once(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("removed"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.prove(DEWI);
    run.arrive(RAKIT);
    run.live();
    server.world().remove(RAKIT, 2);
    run.until("the connection is over", |run| {
        run.remote(|remote, _| remote.stopped()) == Some(remote::Stop::Unavailable)
    });
    run.post("masih di sini");
    run.linger();
    let world = server.world();
    assert!(world.batches.is_empty() && world.said(RAKIT).is_empty());
    drop(world);
    // Signing in again leads nowhere either, and says what can be done.
    let entered = run.remote(|remote, cx| remote.enter(company(TOKO), cx));
    assert!(matches!(
        entered,
        Reply::Now(Err(remote::Failure::Unavailable))
    ));
}

#[gpui_kit::test]
async fn people_and_invitations_are_what_the_server_says(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("people"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    let shell = run.shell.clone();
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_members(crate::members::Side::Invites, window, cx);
        });
    });
    run.until("the list", |run| run.is_shown("invite-link"));
    run.click("invite-link");
    run.until("the link", |run| run.is_shown("copy-link"));
    let first = run.remote(|remote, _| remote.invites(company(RAKIT)).cloned());
    run.click("renew-link");
    run.until("another link", |run| {
        run.remote(|remote, _| remote.invites(company(RAKIT)).cloned()) != first
    });

    let draft = |emails: &str| inupm_domain::InviteDraft {
        emails: emails.into(),
        access: Access::Member,
        chat: None,
    };
    let invite = |run: &mut Run, emails: &str| {
        let draft = draft(emails);
        run.remote(|remote, cx| remote.invite(&draft, vec![emails.into()], cx))
    };
    let sent = invite(&mut run, NEW);
    sent.detach();
    run.until("it waits", |_| server.world().offers.len() == 1);
    let id = server.world().offers[0].id;
    run.until("the row", |run| run.label(("invite", id)).contains(NEW));
    let again = invite(&mut run, NEW).await;
    assert!(matches!(again, Ok(inupm_protocol::Invited::Waiting { .. })));
    let member = invite(&mut run, DEWI).await;
    assert!(matches!(member, Ok(inupm_protocol::Invited::Member { .. })));
    run.click(("invite-withdraw", id));
    run.until("it is gone", |run| !run.is_shown(("invite", id)));
    assert!(!server.world().offers[0].is_open);

    // Nobody is out before the server says so.
    server.set_down(true);
    let asked = run.workspace.update(run.cx, |data, cx| {
        cx.notify();
        data.deactivate(MemberId(2)).expect("an owner may")
    });
    run.cx.run_until_parked();
    assert!(asked.is_asked() && !asked.can_undo());
    assert!(run.data(|data| data.is_active(MemberId(2)) && data.waits_for(MemberId(2))));
    server.set_down(false);
    run.until_later("Dewi is out", |run| {
        run.data(|data| !data.is_active(MemberId(2)) && !data.waits_for(MemberId(2)))
    });
    let last = server
        .world()
        .batches
        .last()
        .expect("a batch")
        .1
        .to_string();
    assert!(last.contains("deactivate_member"));

    run.workspace.update(run.cx, |data, cx| {
        data.rename("Rakit Jaya").expect("a name");
        cx.notify();
    });
    run.until("the new name", |run| {
        run.data(|data| &**data.name() == "Rakit Jaya")
    });
}

#[gpui_kit::test]
async fn forms_wait_for_the_server_and_say_why_not(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("forms"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    let shell = run.shell.clone();
    let has_dialog = |run: &mut Run| run.act(WindowExt::has_active_dialog);

    // Inviting: what does not work leaves the form as it is.
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_members(crate::members::Side::People, window, cx);
        });
    });
    run.settle();
    run.click("invite-people");
    run.write(DEWI);
    run.click("confirm-form");
    run.until("she is in already", |run| run.is_shown("invite-problem"));
    server.set_down(true);
    run.write(NEW);
    run.click("confirm-form");
    let offline = text("member.ask_offline");
    run.until("no network", |run| run.label("invite-problem") == *offline);
    server.set_down(false);
    assert!(has_dialog(&mut run));
    run.click("confirm-form");
    run.until("it is sent", |run| !has_dialog(run));
    assert_eq!(server.world().offers.len(), 1);
    run.live();

    // Nobody is out by one slip of the hand.
    for button in ["stay", "go-on"] {
        assert!(run.data(|data| data.is_active(MemberId(2))));
        run.click(("member-menu", 2_u64));
        run.press("down");
        run.press("down");
        run.press("enter");
        assert!(run.is_shown("warning"));
        run.click(button);
    }
    run.until("she is out", |run| {
        run.data(|data| !data.is_active(MemberId(2)))
    });

    // A name goes out as a whole, not letter by letter.
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(Some(inupm_settings::Section::Profile), window, cx);
        });
    });
    run.settle();
    let before = server.world().batches.len();
    // Only the window in front tells a field that the keyboard left it.
    run.act(|window, _| window.activate_window());
    run.settle();
    run.click("settings-name");
    run.write("Rani Putri");
    run.linger();
    assert_eq!(server.world().batches.len(), before);
    run.press("tab");
    run.until("the name", |run| {
        run.data(|data| {
            data.member(data.me())
                .is_some_and(|it| &*it.name == "Rani Putri")
        })
    });
    assert_eq!(server.world().batches.len(), before + 1);

    // Another workspace, from the menu.
    run.act(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_new_workspace(window, cx));
    });
    run.settle();
    run.write("Kios");
    run.click("step-on");
    run.click("step-on");
    run.press("tab");
    run.write("Umum");
    server
        .world()
        .plan("POST /v1/workspaces", 500, json!({ "error": "failed" }));
    run.click("step-on");
    run.complains("welcome.enter_failing");
    run.click("step-on");
    run.until("the new one", |run| {
        run.data(|data| **data.name() == *"Kios")
    });
}

#[gpui_kit::test]
async fn without_a_server_nothing_asks_for_one(cx: &mut TestAppContext) {
    let folder = Folder::new("alone");
    cx.update(crate::init);
    let opening = cx.update(|cx| launch_at(Some(&folder.0), None, false, cx));
    let (window, shell) = opening.await.expect("a window");
    let workspace = shell.read_with(cx, |shell, _| shell.workspace().clone());
    let mut run = Run {
        cx,
        window,
        shell,
        workspace,
    };
    run.settle();
    assert!(run.is_shown("demo-note") && !run.is_shown("server-waiting"));
    assert!(run.cx.update(|cx| remote::current(cx)).is_none());
    run.workspace
        .update(run.cx, |data, _| *data = mock::workspace());
    run.cx.quit();
    assert!(!folder.0.join("keys.json").exists() && !folder.0.join("account.json").exists());
}
