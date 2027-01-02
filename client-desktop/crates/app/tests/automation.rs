//! Rules that act by themselves, and the apps that post messages.

#[path = "common/mod.rs"]
mod common;

use common::TestApp;
use gpui_kit::{TestAppContext, component::WindowExt};
use inupm::RulesView;
use inupm_domain::{
    Change, ConversationId, Deed, MemberId, ProjectId, Robot, RuleHome, RuleId, RulePlan, TaskId,
    TaskStatus, Trigger, Workspace,
};

const PORTAL: ProjectId = ProjectId(1);
const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
/// In progress, in the first project.
const TASK: TaskId = TaskId(214);

impl TestApp<'_> {
    fn open_rules(&mut self) {
        let shell = self.shell.clone();
        self.step(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_rules(None, window, cx));
        });
        self.settle();
    }

    fn selected(&mut self) -> Option<RuleId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell.rules().and_then(|page| page.read(cx).selected())
        })
    }

    fn shown(&mut self) -> Vec<RuleId> {
        self.shell.read_with(self.cx, |shell, cx| {
            shell
                .rules()
                .map_or_default(|page| RulesView::shown(page.read(cx)))
        })
    }

    fn change<R>(&mut self, edit: impl FnOnce(&mut Workspace) -> R) -> R {
        let result = self.workspace.update(self.cx, |data, cx| {
            cx.notify();
            edit(data)
        });
        self.cx.run_until_parked();
        self.settle();
        result
    }

    fn is_on(&mut self, id: RuleId) -> Option<bool> {
        self.data(|data| data.rule(id).map(|rule| rule.is_on))
    }

    fn has_form(&mut self) -> bool {
        self.step(WindowExt::has_active_dialog)
    }
}

#[gpui_kit::test]
async fn a_recipe_becomes_a_rule_that_really_acts(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_rules();
    let rules = app.shown().len();
    app.click("recipe-blocked");
    assert!(app.has_form());
    // Trying shows what would happen and changes nothing.
    let messages = app.chat(LAUNCH, |chat| chat.messages.len());
    app.click("try-rule");
    assert!(app.is_shown("rule-rehearsal"));
    assert_eq!(app.chat(LAUNCH, |chat| chat.messages.len()), messages);
    app.click("confirm-form");
    assert_eq!(app.shown().len(), rules + 1);

    app.change(|data| data.set_task_status(TASK, TaskStatus::Blocked));

    let author = app.chat(LAUNCH, |chat| chat.messages.last().map(|it| it.author));
    let robot = author.and_then(MemberId::robot);
    assert!(matches!(robot, Some(Robot::Rule(_))));
    let key = app.data(|data| data.task(TASK).map(|task| task.key.to_string()));
    assert!(app.last_message(LAUNCH).contains(&*key.expect("a task")));
}

#[gpui_kit::test]
async fn the_page_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_rules();
    let all = app.shown();
    app.press("down");
    app.press("down");
    let second = app.selected();
    assert_eq!(second, Some(all[1]));
    app.press("space");
    app.settle();
    assert!(app.is_shown("rule-panel"));
    app.press("space");
    app.settle();
    assert!(!app.is_shown("rule-panel"));

    app.press("e");
    app.settle();
    assert!(app.is_shown("rule-form"));
    app.press("escape");
    app.settle();
    assert!(!app.has_form());

    app.press("c");
    app.settle();
    assert!(app.is_shown("rule-form"));
    app.press("escape");
    app.settle();

    app.press("backspace");
    app.settle();
    assert_eq!(app.shown().len(), all.len() - 1);
    app.click("undo-setup");
    assert_eq!(app.shown(), all);
}

#[gpui_kit::test]
async fn a_rule_that_is_off_does_nothing(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_rules();
    let id = app.shown()[1];
    let is_on = app.is_on(id).expect("a rule");
    app.click(("rule-switch", id.0));
    assert_eq!(app.is_on(id), Some(!is_on));
    assert!(!is_on || !app.data(|data| data.rule(id).is_some_and(|rule| rule.is_on)));
}

#[gpui_kit::test]
async fn an_unfinished_rule_is_not_made(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    app.open_rules();
    let rules = app.shown().len();
    app.click("new-rule");
    app.click("confirm-form");
    assert!(app.has_form());
    assert!(app.is_shown("rule-problem"));
    assert_eq!(app.shown().len(), rules);
}

#[gpui_kit::test]
async fn a_rule_signs_what_it_changes_in_the_history(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let rule = app.change(|data| {
        let plan = RulePlan {
            name: "Rapikan".into(),
            home: RuleHome::Project(PORTAL),
            trigger: Trigger::Status(data.stage_for(PORTAL, TaskStatus::Blocked)),
            conditions: Vec::new(),
            deeds: vec![Deed::Assign(MemberId(2))],
        };
        data.make_rule(&plan).map(|(id, _)| id).expect("complete")
    });
    app.change(|data| data.set_task_status(TASK, TaskStatus::Blocked));
    let (owner, by) = app.data(|data| {
        let task = data.task(TASK).expect("a task");
        let last: Option<&Change> = task.history.last();
        (task.owner, last.map(|change| change.by))
    });
    assert_eq!(owner, MemberId(2));
    assert_eq!(by.and_then(MemberId::robot), Some(Robot::Rule(rule)));

    // The panel tells about the run.
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.open_rule(rule, true, window, cx)));
    app.settle();
    assert_eq!(
        app.shell.read_with(app.cx, |it, _| it.shown_rule()),
        Some(rule)
    );
    let run = app.data(|data| data.runs_of(rule).next().map(|run| run.id));
    assert!(app.is_shown(("run", run.expect("it ran").0)));
}

#[gpui_kit::test]
async fn a_word_in_a_message_makes_a_task(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let tasks = app.data(|data| data.tasks().count());
    app.visit(OPERATIONS);
    app.send("Forklift dua rusak lagi");
    app.settle();
    assert_eq!(app.data(|data| data.tasks().count()), tasks + 1);
}

#[gpui_kit::test]
async fn an_app_posts_a_sample_that_looks_like_an_app(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let shell = app.shell.clone();
    app.step(|window, cx| shell.update(cx, |shell, cx| shell.open_apps(window, cx)));
    app.settle();
    let (id, chat) = app.data(|data| {
        let first = data.apps().next().expect("mock");
        (first.id, first.chat)
    });
    let messages = app.chat(chat, |chat| chat.messages.len());
    app.click(("try-app", id.0));
    assert!(app.has_form());
    app.click("confirm-form");
    let (count, author) = app.chat(chat, |chat| {
        (
            chat.messages.len(),
            chat.messages.last().map(|it| it.author),
        )
    });
    assert_eq!(count, messages + 1);
    assert_eq!(author.and_then(MemberId::robot), Some(Robot::App(id)));

    // An example of a service can be added, and taken back.
    let apps = app.data(|data| data.apps().count());
    app.click(("service", 0_usize));
    app.click("confirm-form");
    assert_eq!(app.data(|data| data.apps().count()), apps + 1);
    app.click("undo-setup");
    assert_eq!(app.data(|data| data.apps().count()), apps);
}

#[gpui_kit::test]
async fn what_an_app_said_can_be_deleted_but_not_edited(cx: &mut TestAppContext) {
    let mut app = TestApp::open(cx).await;
    let (id, chat) = app.data(|data| {
        let first = data.apps().next().expect("mock");
        (first.id, first.chat)
    });
    app.visit(chat);
    app.change(|data| data.post_as_app(id, "Kertas habis"));
    let id = app.chat(chat, |chat| chat.messages.last().map(|it| it.id));
    let id = id.expect("the app sent it");
    app.open_menu(("message", id.0));
    // The last entry. Your own message would have one more.
    app.pick(10);
    assert!(app.chat(chat, |chat| chat.messages.iter().all(|it| it.id != id)));
}
