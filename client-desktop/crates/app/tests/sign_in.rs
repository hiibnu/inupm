//! The one way in: an address, a code, and what the address leads to.

#[expect(dead_code, reason = "this file needs only a part of it")]
#[path = "common/mod.rs"]
mod common;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicUsize, Ordering},
};

use common::TestApp;
use gpui_kit::{
    ClipboardItem, Role, TestAppContext, VisualTestContext, component::WindowExt, px, size,
    test::TestWindowExt,
};
use inupm::Subject;
use inupm_domain::{
    Access, Connection, Conversation, ConversationId, DraftPlace, InviteDraft, Workspace,
    WorkspaceId, mock,
};
use inupm_ui::cmd;

const INVITED: &str = "sekar@studiokemasan.example";
const DESIGN: ConversationId = ConversationId(3);

/// A folder of this test alone, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        Self(env::temp_dir().join(format!("inupm-sign-in-{}-{number}", process::id())))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // An error means the test never wrote anything.
        _ = fs::remove_dir_all(&self.0);
    }
}

impl<'a> TestApp<'a> {
    /// The application as someone opens it.
    async fn launch(cx: &'a mut TestAppContext, folder: &Path) -> Self {
        cx.update(inupm::init);
        let opening = cx.update(|cx| inupm::launch(Some(folder), false, cx));
        let (window, shell) = opening.await.expect("open the test window");
        let workspace = shell.read_with(cx, |shell, _| shell.workspace().clone());
        Self {
            window,
            shell,
            workspace,
            cx,
        }
    }

    /// Ends the application, which saves the last change.
    fn quit(self) {
        self.cx.quit();
    }

    async fn signed_out(cx: &'a mut TestAppContext) -> Self {
        let mut app = Self::open(cx).await;
        app.sign_out();
        app
    }

    fn sign_out(&mut self) {
        let shell = self.shell.clone();
        self.step(|window, cx| shell.update(cx, |shell, cx| shell.sign_out(window, cx)));
        self.settle();
    }

    fn write(&mut self, words: &str) {
        self.press(cmd!("a"));
        self.input(words);
        self.settle();
    }

    /// Asks for a code, and stops there.
    fn ask(&mut self, email: &str) {
        self.write(email);
        self.press("enter");
        self.settle();
        assert!(self.is_shown("code"));
    }

    fn code(&mut self, digits: &str) {
        self.input(digits);
        self.settle();
    }

    fn is_in(&mut self) -> bool {
        let is_covered = self.shell.read_with(self.cx, |it, _| it.is_covered());
        let is_in = self.data(Workspace::is_signed_in);
        assert_ne!(is_covered, is_in);
        is_in
    }

    fn account(&mut self) -> String {
        self.data(|data| data.account_email().to_string())
    }

    fn my_name(&mut self) -> String {
        self.data(|data| data.member(data.me()).expect("me").name.to_string())
    }

    fn names(&mut self) -> Vec<String> {
        self.data(|data| {
            let all = data.workspaces().into_iter();
            all.map(|it| it.name.to_string()).collect()
        })
    }

    fn invitation(&mut self, email: &str) -> u64 {
        self.data(|data| {
            let mut all = data.invites();
            all.find(|it| *it.email == *email).expect("it waits").id.0
        })
    }

    fn connect(&mut self, connection: Connection) {
        self.workspace.update(self.cx, |data, cx| {
            data.set_connection(connection);
            cx.notify();
        });
        self.settle();
    }

    fn here(&mut self) -> ConversationId {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.active_chat().read(cx).conversation()
        })
    }
}

#[gpui_kit::test]
async fn a_first_start_asks_who_you_are(cx: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::launch(cx, &folder.0).await;
    app.settle();
    assert!(!app.is_in());
    assert_eq!(app.account(), "");
    // The keyboard is in the empty field.
    app.press("enter");
    assert!(app.is_shown("welcome-problem"));
    app.click("try-registered");
    app.code("123456");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(app.account(), mock::ACCOUNT);
    app.quit();
}

#[gpui_kit::test]
async fn half_a_way_in_leaves_nothing(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::launch(cx, &folder.0).await;
    app.settle();
    app.click("try-invited");
    app.code("123456");
    app.write("Sekar Ayu");
    app.quit();

    let mut app = TestApp::launch(later, &folder.0).await;
    app.settle();
    assert!(!app.is_in());
    assert_eq!(app.account(), "");
    app.invitation(INVITED);
    app.click("try-invited");
    app.code("123456");
    app.press("enter");
    // The name is gone too.
    assert!(app.is_shown("welcome-problem"));
}

#[gpui_kit::test]
async fn whoever_is_in_stays_in_after_a_restart(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let folder = Folder::new();
    let mut app = TestApp::launch(cx, &folder.0).await;
    app.settle();
    app.click("try-invited");
    app.code("123456");
    app.input("Sekar Ayu");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    app.quit();

    let mut app = TestApp::launch(later, &folder.0).await;
    app.settle();
    assert!(app.is_in());
    assert_eq!(
        (app.account(), app.my_name()),
        (INVITED.into(), "Sekar Ayu".into())
    );
    assert_eq!(app.names(), ["Arunika Logistik"]);
}

#[gpui_kit::test]
async fn signed_out_stays_signed_out(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folder = Folder::new();
    let mut app = TestApp::launch(cx, &folder.0).await;
    app.settle();
    app.click("try-registered");
    app.code("123456");
    app.press("enter");
    app.settle();
    app.visit(DESIGN);
    app.sign_out();
    app.quit();

    let mut app = TestApp::launch(later, &folder.0).await;
    app.settle();
    assert!(!app.is_in());
    // The address is there, and so is the place.
    app.press("enter");
    app.settle();
    app.code("123456");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(app.here(), DESIGN);
}

#[gpui_kit::test]
async fn a_wrong_code_empties_the_field_and_says_why(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.ask(mock::ACCOUNT);
    app.input("12");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("welcome-problem"));
    app.press("backspace");
    app.press("backspace");
    app.code("111111");
    assert!(app.is_shown("welcome-problem"));
    // The field is empty and still has the keyboard, so six more digits fit.
    for _ in 0..5 {
        app.code("000000");
        assert!(app.is_shown("welcome-problem"));
    }
    // By now even a right one is too late.
    app.code("123456");
    assert!(app.is_shown("code") && app.is_shown("welcome-problem"));
    for _ in 0..30 {
        app.settle();
    }
    app.click("send-again");
    assert!(app.is_shown("welcome-news") && !app.is_shown("welcome-problem"));
    app.code("123456");
    assert!(app.is_shown("sign-in-choices"));
}

#[gpui_kit::test]
async fn another_code_has_to_wait(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.ask(mock::ACCOUNT);
    app.click("send-again");
    assert!(!app.is_shown("welcome-news"));
    // Going back and forth is no way around that.
    app.click("other-email");
    app.press("enter");
    app.settle();
    app.click("send-again");
    assert!(!app.is_shown("welcome-news"));
    for _ in 0..30 {
        app.settle();
    }
    app.input("12");
    app.click("send-again");
    assert!(app.is_shown("welcome-news"));
    // It waits again, and the field is empty and ready.
    app.code("123456");
    assert!(app.is_shown("sign-in-choices"));
}

#[gpui_kit::test]
async fn nothing_works_without_a_connection(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.connect(Connection::Offline);
    app.press("enter");
    app.settle();
    assert!(app.is_shown("welcome-problem") && !app.is_shown("code"));
    app.connect(Connection::Online);
    app.press("enter");
    app.settle();
    app.connect(Connection::Failing);
    app.code("123456");
    assert!(app.is_shown("welcome-problem") && app.is_shown("code"));
    app.click("connect-again");
    assert!(!app.is_shown("welcome-problem"));
    // The digits are still there.
    app.press("enter");
    app.settle();
    assert!(app.is_shown("sign-in-choices"));
}

#[gpui_kit::test]
async fn the_keyboard_chooses_a_workspace(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.ask(mock::ACCOUNT);
    app.code("123456");
    assert!(!app.is_in());
    app.press("down");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(app.data(Workspace::id), WorkspaceId(1));

    // It was open last, so now it comes first.
    app.sign_out();
    app.ask(mock::ACCOUNT);
    app.code("123456");
    app.press("enter");
    app.settle();
    assert_eq!(app.data(Workspace::id), WorkspaceId(1));
}

#[gpui_kit::test]
async fn signing_in_again_opens_where_someone_was(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.sign_out();
    app.ask(mock::ACCOUNT);
    app.code("123456");
    app.press("enter");
    app.settle();
    assert_eq!(app.here(), DESIGN);
}

#[gpui_kit::test]
async fn an_invitation_needs_a_name_first(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.click("try-invited");
    app.code("123456");
    assert!(app.is_shown("your-profile"));
    app.press("enter");
    assert!(app.is_shown("welcome-problem"));
    app.input("Sekar Ayu");
    app.click("shuffle-look");
    app.click("finish-profile");
    assert!(app.is_in());
    assert_eq!(
        (app.account(), app.my_name()),
        (INVITED.into(), "Sekar Ayu".into())
    );
    assert_eq!(app.data(Workspace::access), Access::Guest);
    assert_eq!(app.names(), ["Arunika Logistik"]);
    // The keyboard is in the composer of the one channel.
    let here = app.here();
    app.send("Halo");
    app.settle();
    assert_eq!(app.last_message(here), "Halo");

    // One workspace and no invitation leave nothing to choose.
    app.sign_out();
    app.ask(INVITED);
    app.code("123456");
    assert!(app.is_in());
    assert_eq!(app.last_message(here), "Halo");
}

#[gpui_kit::test]
async fn an_invitation_can_be_declined_and_that_undone(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    let id = app.invitation(INVITED);
    app.ask(INVITED);
    app.code("123456");
    // Its name stays for coming back to it.
    app.input("Sekar");
    app.click("leave-profile");
    assert!(app.is_shown("sign-in-choices"));
    app.click(("decline", id));
    assert!(app.is_shown(("undo-decline", id)) && !app.is_shown(("join", id)));
    app.click(("undo-decline", id));
    // Enter on a button presses that button, not the row.
    app.press("tab");
    app.press("tab");
    app.press("enter");
    app.settle();
    assert!(app.is_shown(("undo-decline", id)));
    app.press("enter");
    app.settle();
    assert!(app.is_shown(("join", id)));
    app.press("backspace");
    app.settle();
    assert!(app.is_shown(("undo-decline", id)));
    // It counts only at the end.
    assert_eq!(app.invitation(INVITED), id);

    app.press("down");
    app.press("enter");
    app.settle();
    app.press("enter");
    app.settle();
    app.input("Studio Kemasan");
    app.press("enter");
    app.settle();
    app.click("step-on");
    app.press("tab");
    app.input("Katalog");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(
        (app.my_name(), app.names()),
        ("Sekar".into(), vec!["Studio Kemasan".into()])
    );
    app.sign_out();
    app.ask(mock::ACCOUNT);
    app.code("123456");
    app.press("enter");
    app.settle();
    let waits = |data: &Workspace| data.invites().any(|it| &*it.email == INVITED);
    assert!(!app.data(waits));
}

#[gpui_kit::test]
async fn a_new_address_begins_with_a_workspace_of_its_own(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.click("try-new");
    app.code("123456");
    app.input("Sari Dewi");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("new-workspace"));
    app.input("Toko Melati");
    // All the way back, and forward again with everything still there.
    for shown in ["your-profile", "code", "sign-in"] {
        app.press("escape");
        app.settle();
        assert!(app.is_shown(shown), "{shown}");
    }
    assert!(!app.is_shown("code"));
    for _ in 0..4 {
        app.press("enter");
        app.settle();
    }
    // Whoever is new cannot invite themselves.
    app.input("baru@contoh.example");
    app.click("step-on");
    assert!(app.is_shown("welcome-problem"));
    app.press(cmd!("a"));
    app.press("backspace");
    app.click("step-on");
    app.press("tab");
    app.input("Pembukaan toko");
    assert!(!app.is_in());
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(
        (app.my_name(), app.names()),
        ("Sari Dewi".into(), vec!["Toko Melati".into()])
    );
    assert_eq!(app.data(Workspace::access), Access::Owner);
}

#[gpui_kit::test]
async fn an_invitation_from_the_application_lets_someone_in(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let draft = InviteDraft {
        emails: "coba@contoh.example".into(),
        access: Access::Member,
        chat: None,
    };
    let sent = app.workspace.update(app.cx, |data, _| data.invite(&draft));
    assert!(sent.is_ok());
    app.sign_out();
    app.ask("coba@contoh.example");
    app.code("123456");
    app.input("Coba");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(app.names(), ["Arunika Logistik"]);
    assert!(app.data(|data| data.projects().is_empty()));
    // A workspace without a project holds up everywhere.
    for keys in [
        cmd!("1"),
        cmd!("2"),
        cmd!("3"),
        cmd!("4"),
        cmd!("shift-o"),
        cmd!("shift-o"),
        cmd!(","),
        cmd!("k"),
    ] {
        app.press(keys);
        app.settle();
        app.press("c");
        app.settle();
        if app.step(WindowExt::has_active_dialog) {
            app.press("escape");
            app.settle();
        }
    }
}

#[gpui_kit::test]
async fn another_address_starts_over(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.click("try-invited");
    app.code("123456");
    app.input("Sekar");
    app.press("escape");
    app.settle();
    app.press("escape");
    app.settle();
    app.click("other-email");
    app.ask("baru@contoh.example");
    // The digits belonged to the other address.
    app.code("123456");
    assert!(app.is_shown("your-profile"));
    app.press("enter");
    assert!(app.is_shown("welcome-problem"));
    assert!(!app.is_in());
}

#[gpui_kit::test]
async fn nothing_counts_as_read_behind_the_screen(cx: &mut TestAppContext) {
    let unread = |data: &Workspace| {
        let chats = data.conversations().iter().filter(|it| it.is_unread());
        chats.map(|it| it.id).collect::<Vec<_>>()
    };
    let mut app = TestApp::open(cx).await;
    app.visit(ConversationId(1));
    let before = app.data(unread);
    let first = app.workspace.update(app.cx, |data, _| {
        // Whoever left the others begins with one that has news.
        while let Some(chat) = data.first_conversation() {
            if data.conversation(chat).is_some_and(Conversation::is_unread) {
                return chat;
            }
            data.leave_chat(chat).expect("a channel");
        }
        panic!("nothing is unread");
    });
    app.sign_out();
    assert!(app.data(unread).contains(&first));
    app.click("try-invited");
    app.code("123456");
    app.input("Sekar");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    app.sign_out();
    app.workspace
        .update(app.cx, |data, _| mock::sign_in(data, mock::ACCOUNT));
    assert_eq!(app.data(unread), before);
}

#[gpui_kit::test]
async fn the_name_of_the_window_tells_nobody_what_waits(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.settle();
    let title = |app: &mut TestApp<'_>| {
        let mut window = VisualTestContext::from_window(app.window, app.cx);
        window.window_title().expect("a name")
    };
    assert!(title(&mut app).starts_with('('), "from the start");
    app.connect(Connection::Failing);
    assert!(title(&mut app).starts_with('('));
    app.sign_out();
    assert_eq!(title(&mut app), "inupm");
    app.connect(Connection::Online);
    assert_eq!(title(&mut app), "inupm");
}

#[gpui_kit::test]
async fn data_that_cannot_be_read_lets_nobody_in(cx: &mut TestAppContext) {
    let folder = Folder::new();
    fs::create_dir_all(&folder.0).expect("a folder");
    fs::write(folder.0.join("workspace.inupm"), "rusak").expect("a file");
    let mut app = TestApp::launch(cx, &folder.0).await;
    app.settle();
    // Nobody can tell who was in, so the way in is the usual one.
    assert!(!app.is_in());
    let notices = app.step(|window, cx| window.notifications(cx).len());
    assert_eq!(notices, 1);
    app.press("enter");
    assert!(app.is_shown("welcome-problem"));
    app.click("try-registered");
    app.code("123456");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    app.quit();
}

#[gpui_kit::test]
async fn two_accounts_take_turns_without_meeting(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(DESIGN);
    app.input("Setengah jadi");
    let shell = app.shell.clone();
    app.step(|window, cx| {
        let other = Subject::Conversation(ConversationId(1));
        shell.update(cx, |shell, cx| shell.open_apart(other, window, cx));
    });
    app.settle();
    assert_eq!(app.cx.update(|cx| cx.windows().len()), 2);
    app.sign_out();
    assert_eq!(app.cx.update(|cx| cx.windows().len()), 1);

    app.click("try-invited");
    app.code("123456");
    app.input("Sekar");
    app.press("enter");
    app.settle();
    assert_eq!(app.names(), ["Arunika Logistik"]);
    let hers = app.here();
    app.input("Punya Sekar");
    app.sign_out();

    app.ask(mock::ACCOUNT);
    app.code("123456");
    app.press("enter");
    app.settle();
    assert_eq!((app.here(), app.names().len()), (DESIGN, 2));
    let draft = |data: &Workspace, chat| {
        let draft = data.draft(DraftPlace::Chat(chat));
        draft.map(|it| it.text.to_string())
    };
    let known = app.data(|data| draft(data, DESIGN));
    assert_eq!(known.as_deref(), Some("Setengah jadi"));
    assert_eq!(app.data(|data| draft(data, hers)), None);

    app.sign_out();
    app.ask(&INVITED.to_uppercase());
    app.code("123456");
    assert!(app.is_in());
    let known = app.data(|data| draft(data, hers));
    assert_eq!(known.as_deref(), Some("Punya Sekar"));
}

#[gpui_kit::test]
async fn a_copied_code_can_be_pasted(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.ask(mock::ACCOUNT);
    let paste = |app: &mut TestApp<'_>, words: &str| {
        let item = ClipboardItem::new_string(words.into());
        app.step(|_, cx| cx.write_to_clipboard(item));
        app.press(cmd!("v"));
        app.settle();
    };
    paste(&mut app, "inupm 2026");
    assert!(app.is_shown("code") && app.is_shown("welcome-problem"));
    paste(&mut app, "000000");
    assert!(app.is_shown("code") && app.is_shown("welcome-problem"));
    paste(&mut app, "Kode Anda: 123 456.");
    assert!(app.is_shown("sign-in-choices"));
}

#[gpui_kit::test]
async fn tab_finds_the_way_back_to_the_code(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.ask(mock::ACCOUNT);
    // The only thing behind it is the last button, which cannot take digits.
    for keys in ["tab", "shift-tab"] {
        app.press(keys);
        app.code("1");
        let typed = app.step(|window, _| window.find("code").value().map(str::to_owned));
        assert_eq!(
            typed.unwrap_or_default(),
            if keys == "tab" { "" } else { "1" }
        );
    }
    app.press("shift-tab");
    app.code("2");
    app.press("tab");
    app.code("23456");
    assert!(app.is_shown("sign-in-choices"));
}

#[gpui_kit::test]
async fn a_screen_reader_knows_the_field_of_the_code(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.ask(mock::ACCOUNT);
    app.code("12");
    let field = app.step(|window, _| {
        let field = window.find("code");
        assert_eq!(field.role(), Some(Role::TextInput));
        (
            field.label().map(str::to_owned),
            field.value().map(str::to_owned),
        )
    });
    assert!(field.0.is_some_and(|it| !it.is_empty()));
    assert_eq!(field.1.as_deref(), Some("12"));
}

#[gpui_kit::test]
async fn tab_finds_the_way_back_to_the_choices(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.ask(mock::ACCOUNT);
    app.code("123456");
    app.press("tab");
    app.press("shift-tab");
    app.press("down");
    app.press("enter");
    app.settle();
    assert_eq!(app.data(Workspace::id), WorkspaceId(1));
}

#[gpui_kit::test]
async fn tab_scrolls_to_what_a_low_window_hides(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    let window = VisualTestContext::from_window(app.window, app.cx);
    window.simulate_resize(size(px(960.), px(420.)));
    app.settle();
    let bottom =
        |app: &mut TestApp<'_>| app.step(|window, _| window.find("try-new").bounds().bottom());
    assert!(bottom(&mut app) > px(420.));
    for _ in 0..5 {
        app.press("tab");
    }
    app.settle();
    assert!(bottom(&mut app) <= px(420.));
}

#[gpui_kit::test]
async fn google_and_a_code_lead_to_the_same_place(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.click("ask-google");
    assert!(app.is_shown("google") && !app.is_shown("ask-google"));
    app.click("google-registered");
    assert!(app.is_shown("sign-in-choices") && !app.is_in());
    // There is no code to go back to.
    app.click("back-to-code");
    assert!(app.is_shown("ask-google"));
    app.ask(mock::ACCOUNT);
    app.code("123456");
    app.press("escape");
    app.settle();
    assert!(app.is_shown("code"));
    app.press("escape");
    app.settle();
    app.click("ask-google");
    app.click("google-registered");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(
        (app.account(), app.my_name()),
        (mock::ACCOUNT.into(), "Bima Saputra".into())
    );
}

#[gpui_kit::test]
async fn google_fills_in_a_name_that_typing_replaces(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.click("ask-google");
    app.click("google-invited");
    assert!(app.is_shown("your-profile"));
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(
        (app.account(), app.my_name()),
        (INVITED.into(), "Sekar Ayu".into())
    );
    app.sign_out();

    app.click("ask-google");
    app.click("google-new");
    app.input("Raka");
    // Going back and asking again does not undo what was typed.
    app.press("escape");
    app.settle();
    assert!(app.is_shown("ask-google"));
    app.click("ask-google");
    app.click("google-new");
    app.press("enter");
    app.settle();
    app.input("Toko Melati");
    app.press("enter");
    app.settle();
    app.click("step-on");
    app.press("tab");
    app.input("Pembukaan toko");
    app.press("enter");
    app.settle();
    assert!(app.is_in());
    assert_eq!(app.my_name(), "Raka");
}

#[gpui_kit::test]
async fn going_back_from_google_keeps_the_address(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.write("ani@contoh.example");
    app.click("ask-google");
    app.press("escape");
    app.settle();
    assert!(app.is_shown("ask-google") && !app.is_shown("welcome-news"));
    // Tab finds the button without a pointer.
    app.press("tab");
    app.press("tab");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("google"));
    app.press("tab");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("ask-google"));

    app.click("ask-google");
    app.click("google-cancelled");
    assert!(app.is_shown("welcome-news") && !app.is_shown("welcome-problem"));
    // The keyboard is back in the field, with the address still there.
    app.press("enter");
    app.settle();
    assert!(app.is_shown("code"));
    app.code("123456");
    app.input("Ani");
    app.press("enter");
    app.settle();
    assert!(app.is_shown("new-workspace"));
}

#[gpui_kit::test]
async fn google_needs_a_connection(cx: &mut TestAppContext) {
    let mut app = TestApp::signed_out(cx).await;
    app.connect(Connection::Offline);
    app.click("ask-google");
    assert!(app.is_shown("welcome-problem") && !app.is_shown("google"));
    app.click("connect-again");
    assert!(!app.is_shown("welcome-problem"));
    app.click("ask-google");
    app.connect(Connection::Failing);
    app.click("google-registered");
    assert!(app.is_shown("welcome-problem") && app.is_shown("ask-google"));
    assert!(!app.is_in());
    // Writing an address leaves that behind.
    app.write("ani@contoh.example");
    assert!(!app.is_shown("welcome-problem"));
}
