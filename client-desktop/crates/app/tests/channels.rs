//! Looking after channels and groups, and messages on their way, in the real
//! interface.

#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::TestAppContext;
use inupm_domain::{
    ChatLine, Connection, ConversationId, ConversationKind, Delivery, MemberId, MessageId, Posting,
    ProjectId, Workspace,
};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
/// Only its managers post, and the current member is none of them.
const NEWS: ConversationId = ConversationId(5);
const GROUP: ConversationId = ConversationId(120);
/// An entry of the menu of a message, counted from the top.
const UNREAD_FROM: usize = 8;
const RANI: MemberId = MemberId(2);
const TIO: MemberId = MemberId(10);

impl TestApp<'_> {
    fn open_details(&mut self, id: ConversationId) {
        self.visit(id);
        self.click("chat-details");
    }

    fn lines(&mut self, id: ConversationId) -> Vec<ChatLine> {
        self.chat(id, |chat| {
            let lines = chat.messages.iter().filter_map(|it| it.event.as_deref());
            lines.cloned().collect()
        })
    }

    fn connect(&mut self, connection: Connection) {
        let workspace = self.workspace.clone();
        self.step(|_, cx| {
            workspace.update(cx, |data, cx| {
                data.set_connection(connection);
                cx.notify();
            });
        });
        self.settle();
    }

    fn last_id(&mut self, id: ConversationId) -> MessageId {
        self.chat(id, |chat| chat.messages.last().expect("a message").id)
    }

    fn delivery(&mut self, message: MessageId) -> Option<Delivery> {
        self.chat(LAUNCH, |chat| {
            let mut messages = chat.messages.iter();
            Some(messages.find(|it| it.id == message)?.delivery)
        })
    }
}

#[gpui_kit::test]
async fn a_manager_changes_the_channel(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(LAUNCH);
    let before = app.lines(LAUNCH).len();
    app.click("edit-channel");
    app.press(cmd!("a"));
    app.input("Peluncuran baru");
    app.click("channel-posting");
    app.click("confirm-form");
    assert_eq!(
        app.chat(LAUNCH, |chat| chat.name.to_string()),
        "peluncuran-baru"
    );
    assert_eq!(app.chat(LAUNCH, |chat| chat.posting), Posting::Managers);
    let lines = app.lines(LAUNCH);
    assert_eq!(lines.len(), before + 2);
    assert!(matches!(lines[before], ChatLine::Renamed { .. }));
    // Managers still write there.
    assert!(app.is_shown("composer"));
    let line = app.last_id(LAUNCH);
    assert!(app.is_shown(("event", line.0)));
}

#[gpui_kit::test]
async fn a_name_that_is_taken_keeps_the_form_open(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let taken = app.chat(DESIGN, |chat| chat.name.to_string());
    app.open_details(LAUNCH);
    app.click("edit-channel");
    app.press(cmd!("a"));
    app.input(&taken);
    app.press("enter");
    app.settle();
    assert!(app.is_shown("confirm-form"));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("confirm-form"));
    assert_ne!(app.chat(LAUNCH, |chat| chat.name.to_string()), taken);
}

#[gpui_kit::test]
async fn only_managers_post_in_the_news(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(NEWS);
    assert!(!app.is_shown("composer") && app.is_shown("closed-bar"));
    assert!(!app.is_shown("edit-channel") && !app.is_shown("archive-channel"));
    // Reactions and threads stay open, but nothing lands in the channel.
    let count = app.chat(NEWS, |chat| chat.messages.len());
    app.send("Tidak boleh");
    assert_eq!(app.chat(NEWS, |chat| chat.messages.len()), count);
}

#[gpui_kit::test]
async fn a_person_is_removed_and_returns_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(LAUNCH);
    let before = app.lines(LAUNCH);
    let other = app.data(|data| {
        let chat = data.conversation(LAUNCH).expect("it exists");
        let mut members = chat.members.iter().copied();
        members
            .find(|id| !data.is_manager(chat, *id))
            .expect("someone")
    });
    // First come the managers, so the row may be further down.
    app.step(|window, cx| {
        use gpui_kit::{ScrollDelta, point, px, test::TestWindowExt};
        let down = ScrollDelta::Pixels(point(px(0.), px(-150.)));
        window.scroll("add-people", down, cx);
    });
    app.click(("member-menu", other.0));
    // The first entry makes a manager of them.
    app.pick(2);
    assert!(!app.chat(LAUNCH, |chat| chat.members.contains(&other)));
    assert_eq!(app.lines(LAUNCH).len(), before.len() + 1);
    app.click("undo-remove");
    assert!(app.chat(LAUNCH, |chat| chat.members.contains(&other)));
    assert_eq!(app.lines(LAUNCH), before);
}

#[gpui_kit::test]
async fn an_archived_channel_returns_with_undo(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(LAUNCH);
    app.click("archive-channel");
    assert!(app.chat(LAUNCH, |chat| chat.is_archived));
    app.click("undo-archive");
    assert!(!app.chat(LAUNCH, |chat| chat.is_archived));
    app.click("archive-channel");
    app.click("restore-channel");
    assert!(!app.chat(LAUNCH, |chat| chat.is_archived));
}

#[gpui_kit::test]
async fn adding_someone_to_a_chat_of_two_starts_a_group(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let direct = app.data(|data| data.direct_with(RANI).expect("a chat"));
    let count = app.chat(direct, |chat| chat.messages.len());
    app.open_details(direct);
    app.click("add-people");
    app.input("tio pranata");
    app.press("enter");
    app.press("enter");
    app.settle();
    let shell = app.shell.clone();
    let here = shell.read_with(app.cx, |shell, cx| shell.chat().read(cx).conversation());
    assert_ne!(here, direct);
    assert_eq!(app.chat(here, |chat| chat.kind), ConversationKind::Group);
    let members = app.chat(here, |chat| chat.members.clone());
    assert!(
        members.contains(&TIO) && members.contains(&RANI),
        "{members:?}"
    );
    // What the two wrote stays between them.
    assert_eq!(app.chat(direct, |chat| chat.messages.len()), count);
    app.send("Halo bertiga");
    assert_eq!(app.last_message(here), "Halo bertiga");
}

#[gpui_kit::test]
async fn someone_leaves_a_group_and_comes_back(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(GROUP);
    app.click("leave-channel");
    let me = app.data(Workspace::me);
    assert!(!app.chat(GROUP, |chat| chat.members.contains(&me)));
    app.click("undo-leave");
    assert!(app.chat(GROUP, |chat| chat.members.contains(&me)));
}

#[gpui_kit::test]
async fn a_channel_is_linked_to_a_project(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_details(DESIGN);
    let before = app.data(|data| data.channel_project(DESIGN));
    app.click("channel-project");
    // None comes first, then the projects that others see.
    let goal = app.data(|data| {
        let shared = data.projects().into_iter().filter(|it| !it.is_private());
        shared.map(|it| it.id).collect::<Vec<ProjectId>>()
    });
    let (ix, project) = goal
        .into_iter()
        .enumerate()
        .find(|(_, id)| Some(*id) != before)
        .expect("another project");
    app.pick(ix + 2);
    assert_eq!(app.data(|data| data.channel_project(DESIGN)), Some(project));
    assert_eq!(app.data(|data| data.recent_project(DESIGN)), Some(project));
    assert!(app.data(|data| data.channels_of(project).any(|chat| chat.id == DESIGN)));
}

#[gpui_kit::test]
async fn messages_wait_until_there_is_a_connection(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.connect(Connection::Offline);
    assert!(app.is_shown("connection-line"));
    app.send("Satu");
    let first = app.last_id(LAUNCH);
    app.send("Dua");
    let second = app.last_id(LAUNCH);
    app.settle();
    assert_eq!(app.delivery(first), Some(Delivery::Sending));
    app.connect(Connection::Online);
    app.settle();
    assert_eq!(app.delivery(first), Some(Delivery::Sent));
    assert_eq!(app.delivery(second), Some(Delivery::Sent));
    assert!(app.chat(LAUNCH, |chat| {
        let at = |id| chat.messages.iter().position(|it| it.id == id);
        at(first) < at(second)
    }));
    assert!(!app.is_shown("connection-line"));
}

#[gpui_kit::test]
async fn a_failed_message_is_sent_again_or_dropped(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.connect(Connection::Failing);
    app.send("Belum sampai");
    let failed = app.last_id(LAUNCH);
    app.settle();
    assert_eq!(app.delivery(failed), Some(Delivery::Failed));
    app.connect(Connection::Online);
    app.click(("resend", failed.0));
    app.settle();
    assert_eq!(app.delivery(failed), Some(Delivery::Sent));

    app.connect(Connection::Failing);
    app.send("Tidak jadi");
    let dropped = app.last_id(LAUNCH);
    app.settle();
    app.click(("drop-failed", dropped.0));
    assert_eq!(app.delivery(dropped), None);
}

#[gpui_kit::test]
async fn an_earlier_message_becomes_the_first_unread(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let message = app.chat(LAUNCH, |chat| {
        let said = chat.messages.iter().filter(|it| it.is_said());
        said.map(|it| it.id).rev().nth(2).expect("three messages")
    });
    app.open_menu(("message", message.0));
    app.pick(UNREAD_FROM);
    assert_eq!(app.chat(LAUNCH, |chat| chat.first_unread), Some(message));
    assert!(app.chat(LAUNCH, |chat| chat.mine.is_kept_unread));
    // The keyboard is back, and going away keeps it unread.
    app.visit(DESIGN);
    assert_eq!(app.chat(LAUNCH, |chat| chat.first_unread), Some(message));
}
