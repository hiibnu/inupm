//! What comes too late, stops halfway, or belongs to someone else.

use inupm_domain::DraftPlace;
use inupm_protocol::InvitationKey;

use super::*;
use crate::remote::{Failure, Stop};

const FINISH: &str = "POST /v1/sign-in/google/finish";
const SNAPSHOT: &str = "GET /v1/workspaces/2147483655/snapshot";
const INVITES: &str = "GET /v1/workspaces/2147483655/invitations";

impl Run<'_> {
    fn type_a_name(&mut self, name: &str) {
        let shell = self.shell.clone();
        self.act(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_settings(Some(inupm_settings::Section::Profile), window, cx);
            });
        });
        self.settle();
        self.click("settings-name");
        self.write(name);
    }

    fn notices(&mut self) -> usize {
        self.act(|window, cx| window.notifications(cx).len())
    }

    fn has_session(&mut self) -> bool {
        self.remote(|remote, _| remote.session.is_some())
    }
}

/// Rani in the first workspace, with a session that the server ended.
fn end(run: &mut Run, server: &FakeServer) {
    server.world().end_sessions_of(RANI);
    run.until("it is told", |run| run.is_shown("sign-in-again"));
}

#[gpui_kit::test]
async fn what_stands_in_a_field_counts_before_anyone_leaves(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("field"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.type_a_name("Rani Putri");
    server.set_down(true);
    run.sign_out();
    assert!(
        run.act(WindowExt::has_active_dialog),
        "the name is not sent"
    );
    run.click("stay");
    server.set_down(false);
    run.until_later("the name arrives", |_| server.world().batches.len() == 1);

    // The same before another account takes the place of this one.
    run.live();
    end(&mut run, &server);
    run.type_a_name("Rani Lestari");
    run.click("sign-in-again");
    run.prove(DEWI);
    run.until("the question", |run| run.is_shown("replace-question"));
}

#[gpui_kit::test]
async fn a_late_answer_takes_nothing_from_whoever_proved_it_since(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("late-proof"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    end(&mut run, &server);
    run.post("belum terkirim");
    run.click("sign-in-again");
    run.until("Google is offered", |run| run.is_shown("ask-google"));
    server.world().hold(FINISH);
    run.click("ask-google");
    run.until("the server is asked", |_| {
        server.world().count("POST /v1/sign-in/google") == 1
    });
    run.linger();
    let (port, path) = server.world().google_brings();
    come_back(port, &path).expect("a page");
    run.until("it is asked for", |_| server.world().count(FINISH) == 1);
    run.click("leave-google");

    run.prove(DEWI);
    run.until("the question", |run| run.is_shown("replace-question"));
    server.release();
    run.until("the late session ends", |_| {
        server.world().sessions.len() == 1
    });
    run.linger();
    run.click("replace-account");
    run.arrive(RAKIT);
    assert_eq!(run.data(Workspace::me), MemberId(2));
    run.live();
}

#[gpui_kit::test]
async fn nothing_opens_after_signing_out(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (folder, server) = (Folder::new("late-open"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    // Both runs share one clock, so nothing of the first may still wait.
    run.pass(Duration::from_secs(2));
    run.cx.quit();
    fs::remove_dir_all(folder.0.join("sync")).expect("copies");

    server.world().hold(SNAPSHOT);
    let mut run = Run::open(later, &folder, &server).await;
    run.until("it is asked for", |_| server.world().count(SNAPSHOT) == 2);
    assert!(run.is_shown("server-waiting"));
    // With the keyboard alone.
    run.press("tab");
    run.press("enter");
    run.until("nobody is in", Run::is_out);
    server.release();
    run.linger();
    assert!(run.is_out(), "a late snapshot opened the workspace again");
    assert!(run.remote(|remote, _| remote.replica.is_none()));
    assert_eq!(folder.holding(&["Rakit", RANI]), [] as [PathBuf; 0]);
}

#[gpui_kit::test]
async fn a_late_answer_belongs_to_the_session_that_asked(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("late-join"), FakeServer::start());
    offices(&mut server.world());
    let link = server.world().renew(TOKO);
    let mut run = Run::open(cx, &folder, &server).await;
    run.prove(DEWI);
    run.arrive(RAKIT);
    run.live();
    server.world().hold(JOIN);
    server.world().hold(INVITES);
    let refused = json!({ "error": "signed_out" });
    server.world().plan(INVITES, 401, refused);
    let token = link.try_into().expect("a token");
    let joining = run.remote(|remote, cx| {
        remote.ask_invites(cx).detach();
        remote.join(InvitationKey::Token { token }, "Dewi".into(), cx)
    });
    run.until("both are asked for", |_| {
        server.world().count(JOIN) == 1 && server.world().count(INVITES) == 1
    });
    run.sign_out();
    run.until("nobody is in", Run::is_out);

    run.choose(RANI, RAKIT);
    run.live();
    let before = run.remote(|remote, _| remote.memberships.clone());
    server.release();
    let joined = joining.await;
    run.linger();
    assert_eq!(joined, Err(Failure::SignedOut));
    assert_eq!(run.remote(|remote, _| remote.stopped()), None);
    assert_eq!(run.remote(|remote, _| remote.memberships.clone()), before);
    assert!(run.is_in(RAKIT));
}

#[gpui_kit::test]
async fn a_session_of_someone_else_opens_nothing(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let (folder, server) = (Folder::new("mixed"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.cx.quit();
    // As after a crash between the two files that signing in writes.
    let account = folder.0.join("account.json");
    let kept = fs::read_to_string(&account).expect("an account");
    fs::write(&account, kept.replace(RANI, DEWI)).expect("a file");
    fs::remove_dir_all(folder.0.join("sync")).expect("copies");

    let mut run = Run::open(later, &folder, &server).await;
    run.until("the session ends", |_| server.world().sessions.is_empty());
    run.linger();
    assert!(run.is_shown("send-code") && run.is_vacant());
    assert!(!run.has_session());
    assert_eq!(
        run.remote(|remote, _| remote.stopped()),
        Some(Stop::SignedOut)
    );
}

#[gpui_kit::test]
async fn a_session_that_is_not_kept_is_told_where_someone_sees_it(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("unkept"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    // Nothing can take the place of a folder that holds something.
    fs::create_dir_all(folder.0.join("keys.json/isi")).expect("a folder");
    run.prove(DEWI);
    run.arrive(RAKIT);
    assert_eq!(run.notices(), 1, "opening the workspace took it away");
    run.live();
    run.act(WindowExt::clear_notifications);
    run.sign_out();
    run.until("nobody is in", Run::is_out);
    assert_eq!(run.notices(), 1, "leaving took it away");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn work_of_another_workspace_survives_a_disk_that_fails(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let (folder, server) = (Folder::new("disk"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.switch(TOKO);
    run.arrive(TOKO);
    run.live();
    run.switch(RAKIT);
    run.arrive(RAKIT);
    server.set_down(true);
    run.post("dari rakit");
    run.switch(TOKO);
    run.arrive(TOKO);

    let sync = folder.0.join("sync");
    let allow = |mode| fs::set_permissions(&sync, fs::Permissions::from_mode(mode));
    allow(0o500).expect("a folder");
    run.post("dari toko");
    run.switch(RAKIT);
    run.settle();
    assert!(run.is_in(TOKO), "what is not on the disk stays open");
    allow(0o700).expect("a folder");
    server.set_down(false);
    run.until_later("both arrive", |_| {
        let world = server.world();
        world.said(TOKO) == ["dari toko"] && world.said(RAKIT) == ["dari rakit"]
    });
}

#[gpui_kit::test]
async fn going_back_from_the_choice_ends_the_session(cx: &mut TestAppContext) {
    let (folder, server) = (Folder::new("back"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.prove(RANI);
    run.until("a choice", |run| run.is_shown("sign-in-choices"));
    run.click("back-to-code");
    run.until("nobody is in", Run::is_out);
    run.until("the session ends", |_| server.world().sessions.is_empty());
    run.until("nothing is kept", |_| {
        folder.holding(&[RANI, "Rakit"]).is_empty()
    });
}

#[gpui_kit::test]
async fn nothing_that_was_typed_stays_behind(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (folder, server) = (Folder::new("typed"), FakeServer::start());
    offices(&mut server.world());
    let mut run = Run::open(cx, &folder, &server).await;
    run.choose(RANI, RAKIT);
    run.live();
    run.workspace.update(run.cx, |data, cx| {
        data.set_draft(DraftPlace::Chat(GENERAL), "rahasia besar");
        cx.notify();
    });
    run.pass(Duration::from_secs(2));
    run.cx.quit();
    // A workspace file that cannot be read.
    let main = folder.0.join("workspace.inupm");
    let mut bytes = fs::read(&main).expect("a workspace");
    bytes.extend_from_slice(b"rahasia besar");
    fs::write(&main, bytes).expect("a file");

    let mut run = Run::open(later, &folder, &server).await;
    assert!(run.is_in(RAKIT));
    assert_eq!(
        folder.holding(&["rahasia besar"]).len(),
        1,
        "it is set aside"
    );
    // As after a search.
    let session = folder.0.join("session");
    fs::write(&session, "search=messages - rahasia besar").expect("a file");
    run.sign_out();
    if run.act(WindowExt::has_active_dialog) {
        run.act(|window, cx| window.click("go-on", cx));
    }
    let begin = Instant::now();
    while run.remote(|remote, _| remote.account.is_some()) {
        assert!(begin.elapsed() < Duration::from_secs(20), "it never ends");
        thread::sleep(Duration::from_millis(2));
    }
    // At this moment, and not only after the next save.
    assert_eq!(folder.holding(&["rahasia besar"]), [] as [PathBuf; 0]);
}
