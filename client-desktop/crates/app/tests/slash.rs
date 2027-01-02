//! Commands that start with a `/` in the composer.

#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{TestAppContext, component::WindowExt};
use inupm_domain::{
    Access, CallState, Conversation, ConversationId, DraftPlace, Due, MemberId, MessageId,
    ProjectId, Scope, Workspace, WorkspaceId,
};
use inupm_ui::cmd;

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);

impl TestApp<'_> {
    fn draft(&mut self) -> String {
        self.data(|data| {
            let draft = data.draft(DraftPlace::Chat(LAUNCH));
            draft.map_or_default(|draft| draft.text.to_string())
        })
    }

    fn messages(&mut self) -> usize {
        self.chat(LAUNCH, |chat| chat.messages.len())
    }

    fn has_form(&mut self) -> bool {
        self.step(WindowExt::has_active_dialog)
    }

    async fn at_launch(cx: &mut TestAppContext) -> TestApp<'_> {
        let mut app = TestApp::open(cx).await;
        app.visit(LAUNCH);
        app
    }
}

#[gpui_kit::test]
async fn a_slash_opens_a_list_that_the_keyboard_uses(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    app.input("/");
    assert!(app.is_shown(("suggested-command", 0_u64)));
    app.press("escape");
    assert!(!app.is_shown(("suggested-command", 0_u64)));

    app.press("backspace");
    app.input("/ra");
    app.press("enter");
    assert_eq!(app.draft(), "/rapat ");

    // The words after the command are no command.
    app.input("/");
    assert!(!app.is_shown(("suggested-command", 0_u64)));
}

#[gpui_kit::test]
async fn a_task_takes_the_words_and_loses_nothing_when_it_is_left(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    let (tasks, messages) = (app.data(|data| data.tasks().count()), app.messages());

    app.send("/tugas Pesan lakban");
    app.settle();
    assert!(app.is_shown("create-task"));
    app.press("escape");
    app.settle();
    assert!(!app.is_shown("create-task"));
    assert_eq!(app.draft(), "/tugas Pesan lakban");

    app.visit(LAUNCH);
    app.press("enter");
    app.settle();
    app.click("create-task");
    assert_eq!(app.data(|data| data.tasks().count()), tasks + 1);
    assert!(app.data(|data| data.tasks().any(|task| &*task.title == "Pesan lakban")));
    assert_eq!(app.draft(), "");
    assert_eq!(app.messages(), messages);
}

#[gpui_kit::test]
async fn another_form_does_not_take_the_words_of_a_command(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    app.send("/task Pesan lakban");
    app.settle();
    app.press("escape");
    app.settle();

    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_tasks(Scope::Mine, window, cx));
    });
    app.settle();
    app.press("c");
    app.settle();
    app.input("Lain");
    app.click("create-task");

    assert!(app.data(|data| data.tasks().any(|task| &*task.title == "Lain")));
    assert_eq!(app.draft(), "/task Pesan lakban");
}

#[gpui_kit::test]
async fn a_reminder_is_my_task_for_tomorrow_morning(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    app.send("/ingatkan Telepon vendor");
    app.settle();
    app.click("create-task");
    let (due, owner, me, tomorrow) = app.data(|data| {
        let mut tasks = data.tasks();
        let task = tasks.find(|task| &*task.title == "Telepon vendor");
        let task = task.expect("made");
        let tomorrow = data.now().next_mornings().0;
        (task.due, task.owner, data.me(), Due::at(tomorrow))
    });
    assert_eq!((due, owner), (Some(tomorrow), me));
}

#[gpui_kit::test]
async fn forms_open_with_the_words(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    app.send("/persetujuan Sewa truk");
    app.settle();
    assert!(app.is_shown("approval-form"));
    // Someone has to be asked, and the keyboard goes there.
    app.click("confirm-form");
    assert_eq!(app.draft(), "/persetujuan Sewa truk");
    app.input("Rani");
    app.press("enter");
    app.click("confirm-form");
    assert!(app.data(|data| {
        data.my_approvals()
            .iter()
            .any(|it| &*it.title == "Sewa truk")
    }));
    assert_eq!(app.draft(), "");

    app.visit(LAUNCH);
    app.send("/meeting Evaluasi");
    app.settle();
    assert!(app.is_shown("meeting-form"));
    app.click("confirm-form");
    let planned = |app: &mut TestApp| {
        app.data(|data| {
            let all = data.meetings_ahead(LAUNCH);
            all.iter().any(|it| &*it.title == "Evaluasi")
        })
    };
    assert!(planned(&mut app));
    assert_eq!(app.draft(), "");
}

#[gpui_kit::test]
async fn an_unknown_command_is_explained_and_can_be_a_message(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    let messages = app.messages();
    app.send("/tugasku apa");
    assert!(app.is_shown("unknown-command"));
    assert_eq!((app.messages(), &*app.draft()), (messages, "/tugasku apa"));

    app.input("!");
    assert!(!app.is_shown("unknown-command"));
    app.press("enter");
    app.press("enter");
    app.settle();
    assert_eq!(app.messages(), messages + 1);
    assert_eq!(app.last_message(LAUNCH), "/tugasku apa!");

    // A path is a message at once.
    app.send("/usr/bin");
    assert_eq!(app.last_message(LAUNCH), "/usr/bin");
}

#[gpui_kit::test]
async fn a_status_and_a_muted_chat_can_be_undone(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    let status = |app: &mut TestApp| {
        app.data(|data| data.status(data.me()).map(|status| status.text.to_string()))
    };
    let before = status(&mut app);
    app.send("/status Di gudang");
    app.settle();
    assert_eq!(status(&mut app).as_deref(), Some("Di gudang"));
    assert_eq!(app.draft(), "");
    app.click("undo-status");
    assert_eq!(status(&mut app), before);

    app.visit(LAUNCH);
    app.send("/bisukan");
    app.settle();
    assert!(app.chat(LAUNCH, Conversation::is_muted));
    app.click("undo-mute");
    assert!(!app.chat(LAUNCH, Conversation::is_muted));
}

#[gpui_kit::test]
async fn a_call_needs_one_person(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    app.send("/panggil siapa saja");
    app.settle();
    assert!(app.data(|data| data.my_call().is_none()));
    assert_eq!(app.draft(), "/panggil siapa saja");

    app.press(cmd!("a"));
    app.send("/call rani");
    let call = app.data(|data| data.my_call().map(|call| (call.state, call.chat)));
    let rani = app.data(|data| data.direct_with(MemberId(2)));
    assert_eq!(call, Some((CallState::Ringing, rani)));
    assert_eq!(app.draft(), "");
}

#[gpui_kit::test]
async fn invites_and_later_messages_take_their_words(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    let invites = app.data(|data| data.invites().count());
    app.send("/undang sari@contoh.example");
    app.settle();
    assert!(app.has_form());
    app.click("confirm-form");
    assert_eq!(app.data(|data| data.invites().count()), invites + 1);
    assert_eq!(app.draft(), "");

    app.visit(LAUNCH);
    app.send("/kirimnanti Selamat pagi");
    app.settle();
    // The words wait in the field until a time is chosen.
    assert_eq!(app.draft(), "Selamat pagi");
}

#[gpui_kit::test]
async fn a_thread_and_a_guest_have_their_own_commands(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    let parent = app.chat(LAUNCH, |chat| {
        let mut said = chat.messages.iter().filter(|it| it.is_said());
        said.next().map_or(MessageId(0), |it| it.id)
    });
    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_thread(LAUNCH, parent, true, window, cx);
        });
    });
    app.settle();
    app.send("/tugas Dari utas");
    app.settle();
    assert!(app.is_shown("create-task"));
    app.press("escape");
    app.settle();
    let kept = app.data(|data| {
        let draft = data.draft(DraftPlace::Thread(LAUNCH, parent));
        draft.map(|draft| draft.text.to_string())
    });
    assert_eq!(kept.as_deref(), Some("/tugas Dari utas"));

    let shell = app.shell.clone();
    app.step(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.switch_workspace(WorkspaceId(1), window, cx);
        });
    });
    app.settle();
    assert_eq!(app.data(Workspace::access), Access::Guest);
    let projects = app.data(|data| data.projects().len());
    app.input("/und");
    assert!(!app.is_shown(("suggested-command", 0_u64)));
    assert_eq!(projects, app.data(|data| data.projects().len()));
    assert_ne!(ProjectId(1), app.data(|data| data.projects()[0].id));
}

#[gpui_kit::test]
async fn a_command_belongs_to_the_side_where_it_was_typed(cx: &mut TestAppContext) {
    let mut app = TestApp::at_launch(cx).await;
    app.open_menu(("conversation", DESIGN.0));
    // Beside the open conversation, where the keyboard goes too.
    app.pick(5);
    app.send("/mute");
    app.settle();
    assert!(app.chat(DESIGN, Conversation::is_muted));
    assert!(!app.chat(LAUNCH, Conversation::is_muted));
}
