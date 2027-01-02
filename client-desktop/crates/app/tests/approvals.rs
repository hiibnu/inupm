//! Asking for approval and answering, in the real interface.

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Entity, Point, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size, test::TestWindowExt,
};
use inupm::Shell;
use inupm_domain::{
    Amount, Approval, ApprovalId, ApprovalKind, ApprovalState, ConversationId, InboxSource,
    LeaveType, TaskId, Workspace, mock,
};

struct TestApp<'a> {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    workspace: Entity<Workspace>,
    cx: &'a mut TestAppContext,
}

impl<'a> TestApp<'a> {
    async fn open(cx: &'a mut TestAppContext) -> Self {
        cx.update(inupm::init);
        let workspace = cx.new(|_| mock::workspace());
        let shared = workspace.clone();
        let (window, shell) = cx
            .update(|cx| {
                let bounds = Bounds::new(Point::default(), size(px(1440.), px(900.)));
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| Shell::new(shared, window, cx))
                })
            })
            .await
            .expect("open the test window");
        Self {
            window,
            shell,
            workspace,
            cx,
        }
    }

    fn step<R>(&mut self, action: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self
            .cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                action(window, cx)
            })
            .expect("the window stays open");
        self.cx.run_until_parked();
        result
    }

    /// Lets entering elements reach their place.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.step(Window::simulate_next_frame);
            self.cx
                .executor()
                .advance_clock(std::time::Duration::from_millis(250));
            self.cx.run_until_parked();
        }
    }

    fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
        self.settle();
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.step(|window, cx| window.click(id, cx));
        self.settle();
    }

    fn is_shown(&mut self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        self.step(|window, _| window.try_find(id).is_some())
    }

    fn data<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.workspace.read_with(self.cx, |data, _| read(data))
    }

    fn shell<R>(
        &mut self,
        act: impl FnOnce(&mut Shell, &mut Window, &mut gpui_kit::Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let result = self.step(|window, cx| shell.update(cx, |shell, cx| act(shell, window, cx)));
        self.settle();
        result
    }

    fn input(&mut self, text: &str) {
        let text = text.to_owned();
        self.step(move |window, cx| window.input(&text, cx));
        self.settle();
    }

    fn approval(&mut self, id: ApprovalId) -> Approval {
        self.data(|data| data.approval(id).expect("it exists").clone())
    }

    fn state(&mut self, id: ApprovalId) -> ApprovalState {
        self.approval(id).state()
    }

    fn for_me(&mut self) -> Vec<ApprovalId> {
        self.data(|data| data.approvals_for_me().iter().map(|it| it.id).collect())
    }

    fn mine(&mut self) -> Vec<ApprovalId> {
        self.data(|data| data.my_approvals().iter().map(|it| it.id).collect())
    }

    fn shown(&mut self) -> Option<ApprovalId> {
        self.shell(|shell, _, cx| shell.shown_approval(cx))
    }

    fn has_answered(&mut self, id: ApprovalId) -> Option<bool> {
        self.data(|data| {
            let me = data.me();
            let mut people = data.approval(id).expect("it exists").approvers.iter();
            let mine = people.find(|it| it.member == me).expect("I was asked");
            mine.answer.as_ref().map(|answer| answer.is_yes)
        })
    }
}

#[gpui_kit::test]
async fn the_page_lists_what_waits_and_what_i_asked_for(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("approvals");
    let (for_me, mine) = (app.for_me(), app.mine());
    assert_eq!((for_me.len(), mine.len()), (3, 3));
    for id in for_me.iter().chain(&mine) {
        assert!(app.is_shown(("approval", id.0)));
    }
    app.click(("approval", mine[0].0));
    assert_eq!(app.shown(), Some(mine[0]));
    // Nobody approves their own request.
    assert!(!app.is_shown("approve-approval"));
}

#[gpui_kit::test]
async fn approving_with_the_pointer_can_be_undone(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("approvals");
    let id = app.for_me()[0];
    app.click(("approval", id.0));
    app.click("approve-approval");
    assert_eq!(app.has_answered(id), Some(true));
    assert!(!app.is_shown("approve-approval"));
    app.click("undo-setup");
    assert_eq!(app.has_answered(id), None);
    assert!(app.for_me().contains(&id));
}

#[gpui_kit::test]
async fn a_no_needs_a_reason(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.click("approvals");
    let id = app.for_me()[1];
    app.click(("approval", id.0));
    app.click("decline-approval");
    assert!(app.is_shown("approval-reason-missing"));
    assert_eq!(app.has_answered(id), None);
    // The keyboard is where the reason goes.
    app.input("Minggu itu ada stok opname.");
    assert!(!app.is_shown("approval-reason-missing"));
    app.click("decline-approval");
    assert_eq!(app.state(id), ApprovalState::Declined);
    app.click("undo-setup");
    assert_eq!(app.state(id), ApprovalState::Waiting);
}

#[gpui_kit::test]
async fn the_whole_page_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_approvals);
    let waiting = app.for_me();
    app.press("down");
    app.press("down");
    app.press("space");
    assert_eq!(app.shown(), Some(waiting[1]));
    // The panel follows, and the same key closes it.
    app.press("up");
    assert_eq!(app.shown(), Some(waiting[0]));
    app.press("space");
    assert_eq!(app.shown(), None);

    app.press("a");
    assert_eq!(app.has_answered(waiting[0]), Some(true));
    // The next one is selected in its place.
    app.press("d");
    assert_eq!(app.shown(), Some(waiting[1]));
    app.input("Belum sekarang");
    app.press("escape");
    assert_eq!(app.shown(), None);
    // What was typed is still there.
    app.press("d");
    app.click("decline-approval");
    assert_eq!(app.has_answered(waiting[1]), Some(false));
}

#[gpui_kit::test]
async fn an_open_request_is_answered_by_the_same_keys(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_approvals);
    let waiting = app.for_me();
    app.press("down");
    app.press("enter");
    app.press("d");
    // In the reason the letter is a letter.
    app.press("a");
    assert_eq!(app.has_answered(waiting[0]), None);
    app.press("escape");
    app.press("down");
    app.press("enter");
    let shown = app.shown().expect("a request is open");
    app.press("a");
    assert_eq!(app.has_answered(shown), Some(true));
}

#[gpui_kit::test]
async fn a_half_written_reason_survives_another_request(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_approvals);
    let waiting = app.for_me();
    app.press("down");
    app.press("d");
    app.input("Harganya naik");
    app.click(("approval", waiting[1].0));
    app.click(("approval", waiting[0].0));
    app.click("decline-approval");
    let approval = app.approval(waiting[0]);
    let mut answers = approval
        .approvers
        .iter()
        .filter_map(|it| it.answer.as_ref());
    assert!(answers.any(|answer| &*answer.reason == "Harganya naik"));
}

#[gpui_kit::test]
async fn a_purchase_asks_for_an_amount_and_a_person(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_approvals);
    let before = app.mine().len();
    app.press("c");
    app.click("ask-purchase");
    app.click("confirm-form");
    assert!(app.is_shown("approval-problem"));
    // The keyboard is on the title now, then on the amount.
    app.input("Laptop desain");
    app.click("confirm-form");
    assert!(app.is_shown("approval-problem"));
    app.input("24.500.000");
    app.click("confirm-form");
    assert_eq!(app.mine().len(), before);
    app.input("Hendra");
    app.press("enter");
    app.click("confirm-form");
    let mine = app.mine();
    assert_eq!(mine.len(), before + 1);
    let approval = app.approval(mine[0]);
    let amount = Amount::whole(24_500_000);
    assert_eq!(approval.kind, ApprovalKind::Purchase { amount });
    assert_eq!(approval.approvers.len(), 1);

    app.click("undo-setup");
    assert_eq!(app.mine().len(), before);
}

#[gpui_kit::test]
async fn files_go_with_a_request(cx: &mut TestAppContext) {
    let name = format!("inupm-request-{}.csv", std::process::id());
    let path = std::env::temp_dir().join(&name);
    std::fs::write(&path, "a,b").expect("write a file");
    let gone = path.with_extension("hilang");
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_approvals);
    app.press("c");
    app.click("ask-document");
    app.click("attach-approval-files");
    assert!(app.cx.did_prompt_for_paths());
    let paths = vec![path.clone(), path.clone(), gone];
    app.cx.simulate_path_prompt_response(|_| Some(paths));
    app.cx.run_until_parked();
    app.settle();
    assert!(app.is_shown("approval-file-problems"));
    app.click(("remove-approval-file", 1_usize));
    assert!(!app.is_shown("approval-file-problems"));
    app.click("confirm-form");
    // The keyboard is on the title now, then where people are found.
    app.input("Kontrak gudang");
    app.click("confirm-form");
    app.input("Hendra");
    app.press("enter");
    app.click("confirm-form");
    let id = app.mine()[0];
    let files = app.approval(id).files;
    let names: Vec<_> = files.iter().map(|it| &*it.name).collect();
    assert_eq!(names, [&*name]);
    app.shell(|shell, window, cx| shell.open_approval(id, false, window, cx));
    assert!(app.is_shown("approval-files"));
    std::fs::remove_file(&path).expect("remove the file");
}

#[gpui_kit::test]
async fn a_leave_has_a_type_and_free_days(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.shell(Shell::open_approvals);
    assert!(app.is_shown("away-soon"));
    let before = app.mine().len();
    app.press("c");
    assert!(app.is_shown("leave-facts"));
    app.click("leave-sick");
    app.click("confirm-form");
    // The keyboard is on the title now, then where people are found.
    app.input("Periksa ke dokter");
    app.click("confirm-form");
    app.input("Hendra");
    app.press("enter");
    app.click("confirm-form");
    let mine = app.mine();
    assert_eq!(mine.len(), before + 1);
    let kind = app.approval(mine[0]).kind;
    let sick = Some(LeaveType::Sick);
    assert!(matches!(kind, ApprovalKind::Leave { leave, .. } if leave == sick));

    // The form offers the same day again, which is taken now.
    app.press("c");
    app.click("confirm-form");
    app.input("Liburan");
    app.click("confirm-form");
    assert!(app.is_shown("approval-problem"));
    assert_eq!(app.mine().len(), before + 1);
}

#[gpui_kit::test]
async fn a_message_brings_its_request_into_the_chat(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let finance = ConversationId(4);
    app.shell(|shell, window, cx| shell.open_conversation(finance, window, cx));
    let id = app.data(|data| {
        let messages = data
            .conversation(finance)
            .expect("a channel")
            .messages
            .iter();
        let mut asked = messages.filter_map(|message| message.asked.as_ref());
        asked.next().expect("a request").id
    });
    app.click(("approval-slip", id.0));
    assert_eq!(app.shown(), Some(id));
}

#[gpui_kit::test]
async fn a_task_asks_for_approval_and_shows_it(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let task = TaskId(214);
    app.shell(|shell, window, cx| shell.open_task(task, true, window, cx));
    assert!(!app.is_shown("task-approvals"));
    app.press("y");
    // The title of the task is already there.
    app.click("confirm-form");
    app.input("Rani");
    app.press("enter");
    app.click("confirm-form");
    assert!(app.is_shown("task-approvals"));
    let id = app.data(|data| data.approvals_on(task)[0].id);
    let slip = ("approval-slip", id.0);
    let top = app.step(|window, _| window.find(slip).bounds().top());
    let down = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(400.) - top));
    app.step(|window, cx| window.scroll("task-title", down, cx));
    app.settle();
    app.click(("approval-slip", id.0));
    assert_eq!(app.shown(), Some(id));

    // The first offer to undo goes away, so the next one is alone.
    for _ in 0..12 {
        app.settle();
    }
    app.click("withdraw-approval");
    assert_eq!(app.state(id), ApprovalState::Withdrawn);
    app.click("undo-setup");
    assert_eq!(app.state(id), ApprovalState::Waiting);
}

#[gpui_kit::test]
async fn requests_reach_the_inbox(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let (item, id) = app.data(|data| {
        let mut items = data.inbox();
        items
            .find_map(|item| match item.source {
                InboxSource::Approval(id) if item.is_unread() => Some((item.id, id)),
                _ => None,
            })
            .expect("an unread request")
    });
    app.click("inbox");
    app.click(("inbox-item", item.0));
    assert_eq!(app.shown(), Some(id));
    let is_unread = app.data(|data| data.inbox_item(item).expect("it stays").is_unread());
    assert!(!is_unread);
}
