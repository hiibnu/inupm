//! Roles, invitations, several workspaces, and signing in.

#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{TestAppContext, component::WindowExt};
use inupm::{Shell, Side};
use inupm_domain::{Access, ConversationId, DraftPlace, MemberId, Workspace, WorkspaceId};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const RANI: MemberId = MemberId(2);
const FORMER: MemberId = MemberId(17);
const HOME: WorkspaceId = WorkspaceId(0);
const FARM: WorkspaceId = WorkspaceId(1);

impl TestApp<'_> {
    fn members(&mut self, side: Side) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_members(side, window, cx));
        });
        self.settle();
    }

    fn switch(&mut self, id: WorkspaceId) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.switch_workspace(id, window, cx));
        });
        self.settle();
    }

    fn shell<R>(&mut self, read: impl FnOnce(&Shell) -> R) -> R {
        self.shell.read_with(self.cx, |shell, _| read(shell))
    }

    fn access_of(&mut self, id: MemberId) -> Option<Access> {
        self.data(|data| data.member(id).map(|it| it.access))
    }

    fn is_former(&mut self, id: MemberId) -> bool {
        self.data(|data| data.former_members().iter().any(|it| it.id == id))
    }
}

#[gpui_kit::test]
async fn a_role_changes_and_comes_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.members(Side::People);
    app.click(("member-role", RANI.0));
    // Owner, then admin.
    app.pick(2);
    assert_eq!(app.access_of(RANI), Some(Access::Admin));
    app.click("undo-staff");
    assert_eq!(app.access_of(RANI), Some(Access::Member));
}

#[gpui_kit::test]
async fn deactivating_and_restoring_can_be_undone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.members(Side::People);
    app.input("rani");
    app.settle();
    assert!(app.is_shown(("member", RANI.0)));
    assert!(!app.is_shown(("member", 3_u64)));

    app.click(("member-menu", RANI.0));
    app.pick(2);
    assert!(app.is_former(RANI));
    app.click("undo-staff");
    assert!(!app.is_former(RANI));

    app.press("escape");
    app.press(cmd!("a"));
    app.press("backspace");
    app.input("wulan");
    app.settle();
    app.click(("restore-member", FORMER.0));
    assert!(!app.is_former(FORMER));
}

#[gpui_kit::test]
async fn invitations_wait_and_are_withdrawn_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.members(Side::Invites);
    let first = app.data(|data| data.invites().next().expect("mock").id);
    let waiting = app.data(|data| data.invites().count());
    app.click("invite-people");
    app.input("bukan alamat");
    app.click("confirm-form");
    assert!(app.is_shown("invite-problem"));
    app.press(cmd!("a"));
    app.input("sari@contoh.example, budi@contoh.example");
    app.click("confirm-form");
    assert_eq!(app.data(|data| data.invites().count()), waiting + 2);
    app.click("undo-invite");
    assert_eq!(app.data(|data| data.invites().count()), waiting);

    app.click(("invite-withdraw", first.0));
    assert_eq!(app.data(|data| data.invites().count()), waiting - 1);
    app.click("undo-withdraw");
    assert_eq!(app.data(|data| data.invites().count()), waiting);
}

#[gpui_kit::test]
async fn another_workspace_replaces_everything_and_keeps_the_draft(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.visit(LAUNCH);
    app.input("Belum selesai");
    app.members(Side::People);

    app.switch(FARM);

    assert_eq!(app.data(Workspace::id), FARM);
    assert!(!app.shell(Shell::is_panel_open));
    app.press(cmd!("["));
    app.settle();
    assert!(app.data(|data| data.conversation(LAUNCH).is_none()));
    app.send("Halo semua");
    app.settle();
    let first = app.data(|data| data.first_conversation().expect("a channel"));
    assert_eq!(app.last_message(first), "Halo semua");

    app.switch(HOME);
    let draft = app.data(|data| {
        let draft = data.draft(DraftPlace::Chat(LAUNCH));
        draft.map(|draft| draft.text.to_string())
    });
    assert_eq!(draft.as_deref(), Some("Belum selesai"));
    assert!(app.data(|data| data.conversation(LAUNCH).is_some()));
    app.switch(FARM);
    assert_eq!(app.last_message(first), "Halo semua");
}

#[gpui_kit::test]
async fn a_guest_is_offered_only_what_a_guest_may_do(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.switch(FARM);
    let first = app.data(|data| data.first_conversation().expect("a channel"));
    app.open_menu(("conversation", first.0));
    app.pick(1);
    assert!(app.chat(first, |chat| chat.mine.is_starred));
    // Neither a new channel nor the list of open ones, only a section.
    app.click("channels-menu");
    app.pick(1);
    assert!(app.step(WindowExt::has_active_dialog));
    app.press("escape");
    app.settle();

    app.click("workspace-menu");
    app.settle();
    // Two workspaces, a new one, and signing out are left.
    app.press("down");
    app.press("down");
    app.press("down");
    app.press("down");
    app.press("enter");
    app.settle();
    assert!(app.shell(Shell::is_covered));
    assert!(app.is_shown("sign-in"));
}

#[gpui_kit::test]
async fn signing_out_covers_everything_until_a_code_is_typed(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.sign_out(window, cx)));
    app.settle();
    assert!(app.is_shown("sign-in"));
    assert!(!app.is_shown("workspace-menu"));
    // No shortcut reaches what is covered.
    app.press(cmd!("k"));
    app.settle();
    assert!(!app.step(WindowExt::has_active_dialog));

    app.press("enter");
    app.settle();
    app.input("12");
    app.click("confirm-code");
    assert!(app.is_shown("welcome-problem"));
    app.input("3456");
    app.settle();
    // Two workspaces, and the one that was open comes first.
    app.press("enter");
    app.settle();
    assert!(!app.shell(Shell::is_covered));
    assert!(app.data(Workspace::is_signed_in));
    // The keyboard is in the composer again.
    let first = app.data(|data| data.first_conversation().expect("a channel"));
    app.send("Kembali");
    app.settle();
    assert_eq!(app.last_message(first), "Kembali");
}

#[gpui_kit::test]
async fn three_steps_make_a_workspace(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    let open = |app: &mut TestApp| {
        let shell = shell.clone();
        app.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_new_workspace(window, cx));
        });
        app.settle();
    };
    open(&mut app);
    app.press("enter");
    assert!(app.is_shown("welcome-problem"));
    app.input("Toko Melati");
    app.press("enter");
    app.settle();
    // Back keeps the name, and leaving makes nothing.
    app.press("escape");
    app.settle();
    app.press("escape");
    app.settle();
    assert!(!app.shell(Shell::is_covered));
    assert_eq!(app.data(Workspace::id), HOME);

    open(&mut app);
    app.input("Toko Melati");
    app.press("enter");
    app.settle();
    app.input("sari@contoh.example");
    app.click("step-on");
    app.press("tab");
    app.input("Pembukaan toko");
    app.click("step-on");
    assert!(!app.shell(Shell::is_covered));
    let (name, access, invites, projects) = app.data(|data| {
        let project = data.projects()[0].name.to_string();
        let open = data.workspaces().into_iter().find(|it| it.is_open);
        let name = open.map(|it| it.name.to_string());
        (name, data.access(), data.invites().count(), project)
    });
    assert_eq!(name.as_deref(), Some("Toko Melati"));
    assert_eq!((access, invites), (Access::Owner, 1));
    assert_eq!(projects, "Pembukaan toko");
    assert_eq!(app.data(|data| data.workspaces().len()), 3);
}

#[gpui_kit::test]
async fn an_owner_who_becomes_a_guest_can_take_it_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let me = app.data(Workspace::me);
    app.members(Side::People);
    app.click(("member-role", me.0));
    app.pick(4);
    assert_eq!(app.data(Workspace::access), Access::Guest);
    // What a guest may not do is gone at once.
    assert!(!app.is_shown("invite-people"));
    app.click("undo-staff");
    assert_eq!(app.data(Workspace::access), Access::Owner);
    assert!(app.is_shown("invite-people"));
}
