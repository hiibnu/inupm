//! Rules on a server: as whom they run, what they did, and what others change
//! while a form is open.

use gpui_kit::{
    component::WindowExt,
    test::{TestQueryExt, TestWindowExt},
};
use inupm_domain::{ProjectId, RuleHome, RuleId};
use inupm_protocol::{Capability, Command, Load, RuleDeed, RuleTrigger, limits};
use inupm_ui::{cmd, text};
use serde_json::to_value;

use super::{
    own::{answer, change, click, connect, next, offers, press, refuse, shows, told},
    screen::{PROJECT, Seen, TASK, gained},
    *,
};
use crate::Shell;

const AT: u64 = 1_798_260_612_846;
const RULE: u64 = 90;
const ID: RuleId = RuleId(RULE);

fn rule() -> Value {
    json!({
        "record": "rule", "id": RULE, "name": "Kabar stok",
        "home": { "in": "project", "project": PROJECT }, "trigger": { "when": "late" },
        "deeds": [
            { "do": "tell", "member": 1, "text": "Cek gudang" },
            { "do": "assign", "member": 2 },
        ],
        "by": 2, "at": AT, "runs_as": 2, "is_on": true,
    })
}

fn person(id: u64, name: &str, access: &str) -> Value {
    json!({ "record": "member", "id": id, "name": name, "job": "", "access": access,
        "is_active": true })
}

fn bring(seen: &Seen, from: u64, records: &[Value], cx: &mut TestAppContext) {
    let frame = delivery(from, from + 1, &json!(records));
    seen.heard.hear(News::Frame(LINE, frame), cx);
    Seen::draw(cx);
}

/// A server that has rules, with one that Dewi saved last.
async fn open(cx: &mut TestAppContext) -> Seen {
    let seen = super::own::open(cx).await;
    seen.heard
        .remote
        .update(cx, |remote, _| remote.phase = Phase::Joining(LINE));
    let ServerFrame::Hello(mut hello) = hello(6) else {
        panic!("a hello");
    };
    let all = [Capability::STEP_9.to_vec(), Capability::STEP_10.to_vec()].concat();
    hello.capabilities = [offers(), all].concat();
    seen.heard
        .hear(News::Frame(LINE, ServerFrame::Hello(hello)), cx);
    // The project comes with its rule.
    let mut frame = to_value(gained(6)).expect("JSON");
    let records = frame["gained"][1]["records"].as_array_mut();
    records.expect("the records of a project").push(rule());
    let frame = News::Frame(LINE, from_value(frame).expect("a delivery"));
    seen.heard.hear(frame, cx);
    Seen::draw(cx);
    seen
}

fn visit(seen: &Seen, cx: &mut TestAppContext) {
    seen.act(cx, |shell, window, cx| {
        shell.open_rules(Some(RuleHome::Project(ProjectId(PROJECT))), window, cx);
        shell.open_rule(ID, false, window, cx);
    });
    settle(seen, cx);
}

fn settle(seen: &Seen, cx: &mut TestAppContext) {
    while waits(seen, cx) {
        answer(&seen.heard, Outcome::Accepted, 7, cx);
    }
}

fn waits(seen: &Seen, cx: &mut TestAppContext) -> bool {
    seen.heard.remote.read_with(cx, |remote, _| {
        let replica = remote.replica.as_ref().expect("a copy");
        replica.next_batch().is_some()
    })
}

fn is_there(seen: &Seen, id: (&'static str, u64), cx: &mut TestAppContext) -> bool {
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .expect("the window stays open")
}

fn has_dialog(seen: &Seen, cx: &mut TestAppContext) -> bool {
    cx.update_window(seen.main, |_, window, cx| window.has_active_dialog(cx))
        .expect("the window stays open")
}

fn rewrite(seen: &Seen, words: &str, cx: &mut TestAppContext) {
    press(seen, cx, |window, cx| {
        window.press(cmd!("a"), cx);
        window.input(words, cx);
    });
}

fn typed(seen: &Seen, cx: &mut TestAppContext) -> String {
    press(seen, cx, |window, cx| {
        window.press(cmd!("a"), cx);
        window.press(cmd!("c"), cx);
    });
    let copied = cx.read_from_clipboard().and_then(|it| it.text());
    copied.expect("words in a field")
}

/// The plan that goes to the server next.
fn sent(seen: &Seen, cx: &mut TestAppContext) -> inupm_protocol::RulePlan {
    let batch = next(&seen.heard, cx);
    let [Command::ChangeRule { rule, plan }] = &batch.commands[..] else {
        panic!("{batch:?}");
    };
    assert_eq!(rule.get(), RULE);
    plan.clone()
}

/// What is asked for about the runs of rules.
fn asked(seen: &Seen, cx: &mut TestAppContext) -> Vec<u32> {
    seen.heard.remote.update(cx, |remote, _| {
        let replica = remote.replica.as_mut().expect("a copy");
        let all = std::iter::from_fn(|| replica.next_load());
        let all = all.filter(|it| matches!(it.1, Load::RuleRuns { rule } if rule.get() == RULE));
        all.map(|it| it.0).collect()
    })
}

fn give(seen: &Seen, at: u64, request: u32, runs: &[Value], cx: &mut TestAppContext) {
    let page = json!({ "frame": "page", "request": request, "at": at, "runs": runs });
    let page = News::Frame(LINE, from_value(page).expect("a page"));
    seen.heard.hear(page, cx);
    Seen::draw(cx);
}

fn run(id: u64) -> Value {
    json!({
        "id": id, "rule": RULE, "at": AT, "subject": { "about": "task", "task": TASK.0 },
        "outcome": { "outcome": "did", "steps": [
            { "did": "posted", "conversation": 77, "text": "Stok habis", "message": 78 },
            { "did": "failed", "why": "other" },
        ] },
    })
}

#[gpui_kit::test]
async fn the_panel_loads_what_a_rule_did(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    assert!(is_there(&seen, ("rule", RULE), cx));
    assert!(shows(&seen, "rule-panel", cx));
    assert!(!shows(&seen, "rest-to-come", cx), "it never ran");
    assert_eq!(asked(&seen, cx), [] as [u32; 0]);

    let mut ran = rule();
    ran["last_run"] = json!(501);
    bring(&seen, 7, &[ran.clone()], cx);
    assert!(shows(&seen, "rest-to-come", cx));
    let first = asked(&seen, cx);
    let [request] = first[..] else {
        panic!("{first:?}");
    };
    give(&seen, 8, request, &[run(501)], cx);
    assert!(!shows(&seen, "rest-to-come", cx));
    assert!(is_there(&seen, ("run", 501), cx));
    assert_eq!(asked(&seen, cx), [] as [u32; 0], "once is enough");

    ran["last_run"] = json!(502);
    bring(&seen, 8, &[ran], cx);
    let again = asked(&seen, cx);
    let [request] = again[..] else {
        panic!("{again:?}");
    };
    assert!(is_there(&seen, ("run", 501), cx), "it stays meanwhile");
    give(&seen, 9, request, &[run(502), run(501)], cx);
    assert!(is_there(&seen, ("run", 502), cx));

    // To the task that set it off.
    cx.update_window(seen.main, |_, window, cx| {
        window.render_frame(cx);
        window.click(("run-subject", 502_u64), cx);
    })
    .expect("the window stays open");
    Seen::draw(cx);
    let task = seen.shell.read_with(cx, Shell::shown_task);
    assert_eq!(task, Some(TASK));
}

#[gpui_kit::test]
async fn saving_a_rule_takes_it_over(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "edit-rule", cx);
    assert!(shows(&seen, "rule-rights", cx));
    click(&seen, "confirm-form", cx);
    assert!(!has_dialog(&seen, cx));
    let plan = sent(&seen, cx);
    assert_eq!(plan.name, "Kabar stok");
    answer(&seen.heard, Outcome::Accepted, 7, cx);
    let mut mine = rule();
    mine["runs_as"] = json!(1);
    bring(&seen, 7, &[mine], cx);
    click(&seen, "edit-rule", cx);
    assert!(!shows(&seen, "rule-rights", cx));
    click(&seen, "confirm-form", cx);
    assert!(!waits(&seen, cx), "nothing is new");
}

#[gpui_kit::test]
async fn a_rule_that_rests_says_why_and_can_be_woken(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    assert!(!shows(&seen, "rule-rest", cx));
    bring(&seen, 7, &[person(2, "Dewi", "guest")], cx);
    assert!(shows(&seen, "rule-rest", cx));
    click(&seen, "run-as-me", cx);
    assert!(!shows(&seen, "rule-rest", cx));
    sent(&seen, cx);
}

/// Nobody hears that it runs while it does not.
#[gpui_kit::test]
async fn switching_on_a_rule_that_rests_does_not_say_that_it_runs(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    let says = |words: &str, cx: &mut TestAppContext| {
        cx.update_window(seen.main, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(&text(words)).is_some()
        })
        .expect("the window stays open")
    };
    for rests in [false, true] {
        if rests {
            bring(&seen, 7, &[person(2, "Dewi", "guest")], cx);
        }
        for is_on in [false, true] {
            seen.act(cx, |shell, window, cx| {
                shell.switch_rule(ID, is_on, window, cx);
            });
        }
        assert_eq!(says("rule.switched_on", cx), !rests);
        assert_eq!(says("rule.switched_on_rests", cx), rests);
        cx.update_window(seen.main, |_, window, cx| window.clear_notifications(cx))
            .expect("the window stays open");
        Seen::draw(cx);
    }
}

/// A whole plan would take back what came meanwhile.
#[gpui_kit::test]
async fn a_plan_waits_for_what_others_did_meanwhile(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    let _news = connect(&seen.heard, cx);
    seen.heard
        .remote
        .update(cx, |remote, _| remote.phase = Phase::Joining(LINE));
    change(&seen.heard, cx, |data| {
        let mut plan = data.rule(ID).expect("it").plan.clone();
        plan.name = "Nama Rani".into();
        data.edit_rule(ID, &plan).expect("a fine plan")
    });
    let is_sending = |cx: &mut TestAppContext| {
        seen.heard
            .remote
            .read_with(cx, |remote, _| matches!(remote.sending, Sending::Batch(_)))
    };
    let ServerFrame::Hello(mut hello) = hello(8) else {
        panic!("a hello");
    };
    let all = [Capability::STEP_9.to_vec(), Capability::STEP_10.to_vec()].concat();
    hello.capabilities = [offers(), all].concat();
    let hello = News::Frame(LINE, ServerFrame::Hello(hello));
    seen.heard.hear(hello, cx);
    assert!(!is_sending(cx), "the server is further");
    let mut theirs = rule();
    theirs["deeds"][0]["text"] = json!("Cek rak");
    bring(&seen, 7, &[theirs], cx);
    assert!(is_sending(cx));
    let plan = sent(&seen, cx);
    assert_eq!(plan.name, "Nama Rani");
    assert!(
        matches!(&plan.deeds[0], RuleDeed::Tell { text, .. } if text == "Cek rak"),
        "{plan:?}"
    );
}

#[gpui_kit::test]
async fn the_page_forgets_a_place_that_is_out_of_reach(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    let place = |cx: &mut TestAppContext| {
        seen.shell
            .read_with(cx, |it, cx| it.rules().and_then(|it| it.read(cx).place()))
    };
    assert!(place(cx).is_some());
    let gone = json!({ "frame": "delivery", "from": 7, "to": 8,
        "lost": [{ "scope": "project", "id": PROJECT }] });
    let gone = News::Frame(LINE, from_value(gone).expect("a delivery"));
    seen.heard.hear(gone, cx);
    Seen::draw(cx);
    assert_eq!(place(cx), None);
}

#[gpui_kit::test]
async fn a_form_follows_what_this_person_left_alone(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "edit-rule", cx);
    rewrite(&seen, "Kabar gudang", cx);
    let mut theirs = rule();
    theirs["trigger"] = json!({ "when": "stage", "stage": 10 });
    theirs["deeds"][0]["text"] = json!("Cek rak");
    bring(&seen, 7, &[theirs.clone()], cx);
    assert_eq!(typed(&seen, cx), "Kabar gudang");
    assert!(!shows(&seen, "rule-clash", cx));

    // Now both changed the name.
    theirs["name"] = json!("Kabar rak");
    bring(&seen, 8, &[theirs], cx);
    assert!(shows(&seen, "rule-clash", cx));
    assert_eq!(typed(&seen, cx), "Kabar gudang");
    click(&seen, "confirm-form", cx);
    let plan = sent(&seen, cx);
    assert_eq!(plan.name, "Kabar gudang");
    assert!(matches!(plan.trigger, RuleTrigger::Stage { .. }));
    assert!(
        matches!(&plan.deeds[0], RuleDeed::Tell { text, .. } if text == "Cek rak"),
        "{plan:?}"
    );
}

#[gpui_kit::test]
async fn words_about_a_deleted_rule_can_still_be_copied(cx: &mut TestAppContext) {
    let gone = json!({ "removed": [{ "record": "rule", "id": RULE }] });
    words_stay_without_the_rule(gone, cx).await;
}

#[gpui_kit::test]
async fn words_about_a_rule_of_a_closed_place_can_still_be_copied(cx: &mut TestAppContext) {
    let gone = json!({ "lost": [{ "scope": "project", "id": PROJECT }] });
    words_stay_without_the_rule(gone, cx).await;
}

async fn words_stay_without_the_rule(mut gone: Value, cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "edit-rule", cx);
    rewrite(&seen, "Kabar gudang", cx);
    assert!(!shows(&seen, "rule-problem", cx));
    gone["frame"] = json!("delivery");
    (gone["from"], gone["to"]) = (json!(7), json!(8));
    let gone = News::Frame(LINE, from_value(gone).expect("a delivery"));
    seen.heard.hear(gone, cx);
    Seen::draw(cx);
    assert_eq!(seen.shell.read_with(cx, |it, _| it.shown_rule()), None);
    assert!(shows(&seen, "rule-problem", cx));
    click(&seen, "confirm-form", cx);
    assert!(has_dialog(&seen, cx), "it stays open");
    assert!(!waits(&seen, cx));
    assert_eq!(typed(&seen, cx), "Kabar gudang");
}

#[gpui_kit::test]
async fn a_guest_only_reads_the_rules_of_their_channels(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let mut here = rule();
    here["home"] = json!({ "in": "channel", "conversation": GENERAL.0 });
    here["trigger"] = json!({ "when": "words", "words": ["stok"] });
    here["deeds"] = json!([{ "do": "tell", "member": 1, "text": "Cek gudang" }]);
    bring(&seen, 7, &[here], cx);
    visit(&seen, cx);
    click(&seen, "edit-rule", cx);
    rewrite(&seen, "Kabar gudang", cx);
    bring(&seen, 8, &[person(1, "Rani", "guest")], cx);
    assert!(shows(&seen, "rule-problem", cx));
    click(&seen, "confirm-form", cx);
    assert!(has_dialog(&seen, cx));
    assert_eq!(typed(&seen, cx), "Kabar gudang");
    click(&seen, "cancel-form", cx);

    assert_eq!(seen.here(cx), GENERAL);
    seen.act(cx, |shell, window, cx| {
        shell.new_rule(None, window, cx);
    });
    assert!(!has_dialog(&seen, cx));
    seen.act(cx, |shell, window, cx| {
        shell.open_rule(ID, false, window, cx);
    });
    assert!(shows(&seen, "rule-panel", cx));
    for id in ["edit-rule", "delete-rule", "run-as-me"] {
        assert!(!shows(&seen, id, cx), "{id}");
    }
}

#[gpui_kit::test]
async fn words_end_at_their_limits_and_come_back_when_refused(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "new-rule", cx);
    click(&seen, "confirm-form", cx);
    assert!(shows(&seen, "rule-problem", cx));
    let name = "a".repeat(limits::RULE_NAME);
    rewrite(&seen, &format!("{name}bcd"), cx);
    assert!(!shows(&seen, "rule-problem", cx));
    assert_eq!(typed(&seen, cx), name);
    click(&seen, "confirm-form", cx);
    // The words of the deed are missing, and the keyboard is there.
    rewrite(&seen, "Stok habis", cx);
    click(&seen, "confirm-form", cx);
    assert!(!has_dialog(&seen, cx));
    let batch = next(&seen.heard, cx);
    assert!(
        matches!(&batch.commands[..], [Command::CreateRule { .. }]),
        "{batch:?}"
    );
    refuse(&seen.heard, RefusalReason::Full, cx);
    let words = told(&seen, cx);
    assert!(words[0].contains("Stok habis"), "{words:?}");
    let titles = seen.shell.read_with(cx, Shell::untaken_titles);
    assert!(titles[0].contains(&limits::RULES.to_string()), "{titles:?}");
}

#[gpui_kit::test]
async fn news_of_a_rule_leads_to_what_it_is_about(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let item = |id: u64, rule: u64, subject: &Value| {
        json!({
            "record": "inbox_item", "id": id, "reason": "rule", "from": 2,
            "rule": { "id": rule, "name": "Kabar stok" }, "text": "Cek gudang",
            "source": { "about": "rule", "rule": rule, "run": id, "subject": subject },
            "at": AT, "shown_at": AT, "raised": id,
        })
    };
    let some = json!({ "rows": 2, "unread": 2 });
    let none = json!({ "rows": 0, "unread": 0 });
    let counts = json!({ "record": "inbox_counts", "all": some, "mentions": none, "tasks": none,
        "later": none });
    let task = json!({ "about": "task", "task": TASK.0 });
    let clock = json!({ "about": "clock", "at": AT });
    bring(
        &seen,
        7,
        &[item(5_001, RULE, &task), item(5_002, 99, &clock), counts],
        cx,
    );
    seen.heard.workspace.read_with(cx, |data, _| {
        let words: Vec<_> = data
            .inbox()
            .filter_map(|it| match it.source {
                inupm_domain::InboxSource::Run(_, run) => data.told_by_rule(run),
                _ => None,
            })
            .collect();
        assert!(words.iter().all(|it| &*it.text == "Cek gudang"));
        assert_eq!(words.len(), 2);
    });
    let visit = |run: u64, rule: u64, cx: &mut TestAppContext| {
        let source = inupm_domain::InboxSource::Run(RuleId(rule), inupm_domain::RunId(run));
        seen.act(cx, |shell, window, cx| {
            shell.visit_source(source, window, cx);
        });
    };
    visit(5_001, RULE, cx);
    let task = seen.shell.read_with(cx, Shell::shown_task);
    assert_eq!(task, Some(TASK));
    // Nobody here sees that rule, and a notice says so.
    visit(5_002, 99, cx);
    assert_eq!(seen.shell.read_with(cx, |it, _| it.shown_rule()), None);
    let notices = cx
        .update_window(seen.main, |_, window, cx| window.notifications(cx).len())
        .expect("the window stays open");
    assert!(notices > 0);
}
