//! Goals on a server: what others change while a form is open, what goes away,
//! and what comes back.

use gpui_kit::{ClipboardItem, component::WindowExt, test::TestWindowExt};
use inupm_domain::{Amount, GoalId, GoalStatus, MessageFilter, Query};
use inupm_protocol::{Batch, Capability, Command, limits};
use inupm_search::SearchKind;
use inupm_ui::{cmd, text};

use super::{
    own::{answer, click, next, offers, press, refuse, shows, told},
    screen::Seen,
    *,
};
use crate::Shell;

const AT: u64 = 1_798_260_612_846;
const GOAL: u64 = 80;
const SHOPS: u64 = 81;
const SAID: u64 = 85;
const ID: GoalId = GoalId(GOAL);

fn result(id: u64, title: &str, to: u64) -> Value {
    json!({ "id": id, "title": title, "measure": "number", "from": 0, "to": to * 1_000,
        "unit": "toko" })
}

fn goal() -> Value {
    json!({
        "record": "goal", "id": GOAL, "title": "Semua toko tersambung", "owner": 2,
        "quarter": { "year": 2026, "number": 4 }, "results": [result(SHOPS, "Toko", 12)],
    })
}

fn said(id: u64, status: &str, value: u64) -> Value {
    json!({
        "record": "check_in", "id": id, "goal": GOAL, "by": 2, "at": AT + id, "status": status,
        "note": "Pelan", "values": [{ "result": SHOPS, "value": value * 1_000 }],
    })
}

fn bring(seen: &Seen, from: u64, records: &[Value], cx: &mut TestAppContext) {
    let frame = delivery(from, from + 1, &json!(records));
    seen.heard.hear(News::Frame(LINE, frame), cx);
    Seen::draw(cx);
}

fn lose(seen: &Seen, from: u64, change: &Value, cx: &mut TestAppContext) {
    let mut frame = json!({ "frame": "delivery", "from": from, "to": from + 1 });
    for (key, value) in change.as_object().expect("fields") {
        frame[key] = value.clone();
    }
    let frame = News::Frame(LINE, from_value(frame).expect("a delivery"));
    seen.heard.hear(frame, cx);
    Seen::draw(cx);
}

/// A server that has goals, with one of them.
async fn open(cx: &mut TestAppContext) -> Seen {
    let seen = super::own::open(cx).await;
    seen.heard
        .remote
        .update(cx, |remote, _| remote.phase = Phase::Joining(LINE));
    let ServerFrame::Hello(mut hello) = hello(6) else {
        panic!("a hello");
    };
    hello.capabilities = [offers(), Capability::STEP_9.to_vec()].concat();
    seen.heard
        .hear(News::Frame(LINE, ServerFrame::Hello(hello)), cx);
    bring(&seen, 6, &[goal(), said(SAID, "at_risk", 5)], cx);
    seen
}

fn visit(seen: &Seen, cx: &mut TestAppContext) {
    seen.act(cx, |shell, window, cx| shell.visit_goal(ID, window, cx));
    settle(seen, cx);
}

/// Everything that waits was taken.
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

fn write(seen: &Seen, words: &str, cx: &mut TestAppContext) {
    press(seen, cx, |window, cx| window.input(words, cx));
}

fn rewrite(seen: &Seen, words: &str, cx: &mut TestAppContext) {
    press(seen, cx, |window, cx| window.press(cmd!("a"), cx));
    write(seen, words, cx);
}

/// What the field with the keyboard says.
fn typed(seen: &Seen, cx: &mut TestAppContext) -> String {
    press(seen, cx, |window, cx| {
        window.press(cmd!("a"), cx);
        window.press(cmd!("c"), cx);
    });
    let copied = cx.read_from_clipboard().and_then(|it| it.text());
    copied.expect("words in a field")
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

fn only(batch: &Batch) -> &Command {
    let [command] = &batch.commands[..] else {
        panic!("{batch:?}");
    };
    command
}

#[gpui_kit::test]
async fn a_goal_is_everywhere_that_goals_are(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    let item = json!({
        "record": "inbox_item", "id": 5_001, "reason": "check_in",
        "source": { "about": "check_in", "goal": GOAL, "check_in": SAID },
        "from": 2, "at": AT, "shown_at": AT, "raised": 8,
    });
    let some = json!({ "rows": 1, "unread": 1 });
    let none = json!({ "rows": 0, "unread": 0 });
    let counts = json!({ "record": "inbox_counts", "all": some, "mentions": none, "tasks": none,
        "later": none });
    bring(&seen, 7, &[item, counts], cx);
    let notices = cx
        .update_window(seen.main, |_, window, cx| window.notifications(cx).len())
        .expect("the window stays open");
    assert_eq!(notices, 1);

    // The quarter that is on the page first depends on the day.
    click(&seen, "goals", cx);
    seen.act(cx, |shell, window, cx| shell.visit_goal(ID, window, cx));
    assert!(is_there(&seen, ("goal", GOAL), cx));
    assert_eq!(
        seen.shell.read_with(cx, |shell, _| shell.shown_goal()),
        Some(ID)
    );
    assert!(is_there(&seen, ("check-in", SAID), cx));
    let batch = next(&seen.heard, cx);
    assert!(
        matches!(only(&batch), Command::ReadInbox { .. }),
        "{batch:?}"
    );
    // Nobody takes back what somebody else said.
    assert!(!is_there(&seen, ("delete-check-in", SAID), cx));

    seen.act(cx, |shell, window, cx| shell.open_search(None, window, cx));
    // Typed words would ask a server, which a test without one cannot.
    assert!(shows(&seen, "find-goals", cx));
    seen.heard.workspace.read_with(cx, |data, _| {
        let found = data.find_goals(&Query::new("tersambung"), MessageFilter::default());
        assert_eq!(found, [ID]);
    });
}

#[gpui_kit::test]
async fn saving_says_only_what_this_person_changed(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "edit-goal", cx);
    rewrite(&seen, "Toko di Bali", cx);

    // Dewi hands it over, wants more, and adds a result.
    let mut theirs = goal();
    theirs["owner"] = json!(1);
    theirs["quarter"] = json!({ "year": 2027, "number": 1 });
    theirs["results"] = json!([result(SHOPS, "Toko", 20), result(82, "Gudang", 3)]);
    theirs["projects"] = json!([1]);
    bring(&seen, 7, &[theirs.clone()], cx);
    assert_eq!(typed(&seen, cx), "Toko di Bali");
    click(&seen, "confirm-form", cx);
    assert!(!has_dialog(&seen, cx));
    let batch = next(&seen.heard, cx);
    let Command::ChangeGoal { change, .. } = only(&batch) else {
        panic!("{batch:?}");
    };
    let only_title = inupm_protocol::GoalChange {
        title: Some("Toko di Bali".into()),
        ..Default::default()
    };
    assert_eq!(*change, only_title);
    seen.heard.workspace.read_with(cx, |data, _| {
        let plan = &data.goal(ID).expect("a goal").plan;
        assert_eq!((plan.owner.0, plan.results.len()), (1, 2));
    });
}

#[gpui_kit::test]
async fn each_field_of_a_result_follows_by_itself(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "edit-goal", cx);
    press(&seen, cx, |window, cx| window.press("tab", cx));
    // Past the owner and the quarter, to the name of the result.
    for _ in 0..3 {
        press(&seen, cx, |window, cx| window.press("tab", cx));
    }
    assert_eq!(typed(&seen, cx), "Toko");
    write(&seen, "Toko besar", cx);
    let mut theirs = goal();
    theirs["results"] = json!([result(SHOPS, "Toko", 20)]);
    bring(&seen, 7, &[theirs], cx);
    click(&seen, "confirm-form", cx);
    let batch = next(&seen.heard, cx);
    let Command::ChangeGoal { change, .. } = only(&batch) else {
        panic!("{batch:?}");
    };
    let expected: inupm_protocol::KeyResult =
        from_value(result(SHOPS, "Toko besar", 20)).expect("a result");
    assert_eq!(change.results, [expected]);

    // One that somebody takes out goes, unless this person wrote in it.
    answer(&seen.heard, Outcome::Accepted, 8, cx);
    let mut two = goal();
    two["results"] = json!([result(SHOPS, "Toko besar", 20), result(82, "Gudang", 3)]);
    bring(&seen, 8, &[two.clone()], cx);
    click(&seen, "edit-goal", cx);
    assert!(is_there(&seen, ("remove-result", 1), cx));
    two["results"] = json!([result(82, "Gudang", 3)]);
    bring(&seen, 9, &[two], cx);
    assert!(!is_there(&seen, ("remove-result", 1), cx));
}

#[gpui_kit::test]
async fn words_about_a_deleted_goal_can_still_be_copied(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "edit-goal", cx);
    rewrite(&seen, "Toko di Bali", cx);
    assert!(!shows(&seen, "goal-problem", cx));
    let gone = json!({ "removed": [
        { "record": "goal", "id": GOAL }, { "record": "check_in", "id": SAID },
    ] });
    lose(&seen, 7, &gone, cx);
    assert_eq!(
        seen.shell.read_with(cx, |shell, _| shell.shown_goal()),
        None
    );
    assert!(shows(&seen, "goal-problem", cx));
    click(&seen, "confirm-form", cx);
    assert!(has_dialog(&seen, cx), "it stays open");
    assert!(!waits(&seen, cx));
    assert_eq!(typed(&seen, cx), "Toko di Bali");

    // Somebody undoes the deletion.
    bring(&seen, 8, &[goal(), said(SAID, "at_risk", 5)], cx);
    assert!(!shows(&seen, "goal-problem", cx));
    click(&seen, "confirm-form", cx);
    assert!(!has_dialog(&seen, cx));
    assert!(matches!(
        only(&next(&seen.heard, cx)),
        Command::ChangeGoal { .. }
    ));
}

#[gpui_kit::test]
async fn a_check_in_does_not_put_back_what_others_said(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "goal-check-in", cx);
    press(&seen, cx, |window, cx| window.press("tab", cx));
    write(&seen, "Dua toko lagi", cx);
    bring(&seen, 7, &[said(86, "behind", 7)], cx);
    assert_eq!(typed(&seen, cx), "Dua toko lagi");
    click(&seen, "confirm-form", cx);
    let batch = next(&seen.heard, cx);
    let Command::CheckInGoal {
        status,
        note,
        values,
        ..
    } = only(&batch)
    else {
        panic!("{batch:?}");
    };
    assert_eq!(*status, inupm_protocol::GoalStatus::Behind);
    assert_eq!(note, "Dua toko lagi");
    assert_eq!(values[..], []);
    seen.heard.workspace.read_with(cx, |data, _| {
        let goal = data.goal(ID).expect("a goal");
        assert_eq!(goal.status(), Some(GoalStatus::Behind));
        let result = &goal.plan.results[0];
        assert_eq!(goal.value(result), Some(Amount::whole(7)));
    });

    refuse(&seen.heard, RefusalReason::Full, cx);
    assert_eq!(told(&seen, cx), ["Dua toko lagi"]);
    let titles = seen.shell.read_with(cx, Shell::untaken_titles);
    let most = limits::CHECK_INS.to_string();
    assert!(titles[0].contains(&most), "{titles:?}");
}

#[gpui_kit::test]
async fn a_guest_loses_the_goals_and_keeps_the_words(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    seen.act(cx, |shell, window, cx| shell.open_search(None, window, cx));
    click(&seen, "find-goals", cx);
    visit(&seen, cx);
    click(&seen, "goal-check-in", cx);
    press(&seen, cx, |window, cx| window.press("tab", cx));
    write(&seen, "Dua toko", cx);
    let guest = json!({
        "lost": [{ "scope": "goals" }],
        "records": [{ "record": "member", "id": 1, "name": "Rani", "job": "",
            "access": "guest", "is_active": true }],
    });
    lose(&seen, 7, &guest, cx);
    assert!(shows(&seen, "goal-problem", cx));
    write(&seen, " lagi", cx);
    assert_eq!(typed(&seen, cx), "Dua toko lagi");
    click(&seen, "confirm-form", cx);
    assert!(has_dialog(&seen, cx));
    click(&seen, "cancel-form", cx);

    assert_eq!(seen.here(cx), GENERAL);
    assert!(!shows(&seen, "goals", cx));
    assert!(!shows(&seen, "goal-list", cx));
    assert_eq!(
        seen.shell.read_with(cx, |shell, _| shell.shown_goal()),
        None
    );
    let has_goals = |cx: &mut TestAppContext| {
        let workspace = seen.heard.workspace.clone();
        workspace.read_with(cx, |data, _| data.can_set_goals())
    };
    assert!(!has_goals(cx));
    seen.act(cx, Shell::new_goal_here);
    assert!(!has_dialog(&seen, cx));
    seen.act(cx, |shell, window, cx| shell.open_search(None, window, cx));
    assert!(shows(&seen, "find-messages", cx));
    assert!(!shows(&seen, "find-goals", cx));
    let kind = seen.shell.read_with(cx, |shell, cx| {
        shell.search().expect("the page").read(cx).kind()
    });
    assert_eq!(kind, SearchKind::Messages);
}

#[gpui_kit::test]
async fn words_end_at_their_limits_and_come_back_when_refused(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    seen.act(cx, Shell::new_goal_here);
    write(&seen, &"a".repeat(limits::GOAL_TITLE - 1), cx);
    assert!(!shows(&seen, "goal-full", cx));
    write(&seen, "bcd", cx);
    let title = format!("{}b", "a".repeat(limits::GOAL_TITLE - 1));
    assert_eq!(typed(&seen, cx), title);
    assert!(shows(&seen, "goal-full", cx));
    click(&seen, "confirm-form", cx);
    write(&seen, "Toko", cx);
    click(&seen, "confirm-form", cx);
    write(&seen, "9", cx);
    press(&seen, cx, |window, cx| window.press("tab", cx));
    write(&seen, &"u".repeat(limits::GOAL_UNIT + 5), cx);
    assert_eq!(typed(&seen, cx).len(), limits::GOAL_UNIT);
    click(&seen, "confirm-form", cx);
    assert!(!has_dialog(&seen, cx));
    let batch = next(&seen.heard, cx);
    assert!(
        matches!(only(&batch), Command::CreateGoal { .. }),
        "{batch:?}"
    );
    refuse(&seen.heard, RefusalReason::Full, cx);
    assert_eq!(told(&seen, cx), [title]);
    let titles = seen.shell.read_with(cx, Shell::untaken_titles);
    assert!(titles[0].contains(&limits::GOALS.to_string()), "{titles:?}");
    assert_ne!(titles[0], text("server.refused_change"));
}

#[gpui_kit::test]
async fn a_note_ends_at_its_limit_in_the_middle_too(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "goal-check-in", cx);
    press(&seen, cx, |window, cx| window.press("tab", cx));
    write(&seen, &"a".repeat(limits::CHECK_IN_NOTE - 1), cx);
    press(&seen, cx, |window, cx| window.press("left", cx));
    write(&seen, "bcd", cx);
    let note = typed(&seen, cx);
    assert_eq!(note.len(), limits::CHECK_IN_NOTE);
    assert!(note.ends_with("aba"), "{}", &note[note.len() - 9..]);
}

/// A colleague's result takes the place of the line that has the keyboard.
#[gpui_kit::test]
async fn the_keyboard_stays_with_its_own_line(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "edit-goal", cx);
    click(&seen, "add-result", cx);
    write(&seen, "Milik saya", cx);
    for _ in 0..5 {
        press(&seen, cx, |window, cx| window.press("tab", cx));
    }
    let mut theirs = goal();
    theirs["results"] = json!([result(SHOPS, "Toko", 12), result(82, "Gudang", 3)]);
    bring(&seen, 7, &[theirs], cx);
    press(&seen, cx, |window, cx| window.press("space", cx));
    click(&seen, "confirm-form", cx);
    let batch = next(&seen.heard, cx);
    let Command::ChangeGoal { change, .. } = only(&batch) else {
        panic!("{batch:?}");
    };
    let [own] = &change.results[..] else {
        panic!("{change:?}");
    };
    assert_eq!(own.title, "Milik saya");
    assert_eq!(own.measure, inupm_protocol::Measure::Tasks);
}

#[gpui_kit::test]
async fn what_was_cut_at_a_limit_can_be_undone(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "goal-check-in", cx);
    press(&seen, cx, |window, cx| window.press("tab", cx));
    note_goes_back(&seen, limits::CHECK_IN_NOTE, cx);
    click(&seen, "cancel-form", cx);
    click(&seen, "edit-goal", cx);
    note_goes_back(&seen, limits::GOAL_TITLE, cx);
}

fn note_goes_back(seen: &Seen, most: usize, cx: &mut TestAppContext) {
    rewrite(seen, "Awal", cx);
    for _ in 0..2 {
        cx.write_to_clipboard(ClipboardItem::new_string("b".repeat(most)));
        press(seen, cx, |window, cx| {
            window.press("end", cx);
            window.press(cmd!("v"), cx);
        });
        assert_eq!(typed(seen, cx), format!("Awal{}", "b".repeat(most - 4)));
        // Letters that find no room are nothing to take back.
        press(seen, cx, |window, cx| window.press("end", cx));
        write(seen, "c", cx);
        write(seen, "d", cx);
        press(seen, cx, |window, cx| window.press(cmd!("z"), cx));
        assert_eq!(typed(seen, cx), "Awal");
    }
}

#[gpui_kit::test]
async fn what_was_typed_stays_when_others_agree_for_a_while(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    visit(&seen, cx);
    click(&seen, "goal-check-in", cx);
    rewrite(&seen, "8", cx);
    click(&seen, "say-behind", cx);
    bring(&seen, 7, &[said(86, "behind", 8)], cx);
    let gone = json!({ "removed": [{ "record": "check_in", "id": 86 }] });
    lose(&seen, 8, &gone, cx);
    click(&seen, "confirm-form", cx);
    let batch = next(&seen.heard, cx);
    let Command::CheckInGoal { status, values, .. } = only(&batch) else {
        panic!("{batch:?}");
    };
    assert_eq!(*status, inupm_protocol::GoalStatus::Behind);
    assert_eq!(
        values.iter().map(|it| it.value).collect::<Vec<_>>(),
        [8_000]
    );
    answer(&seen.heard, Outcome::Accepted, 9, cx);

    // The same in the form of a goal.
    click(&seen, "edit-goal", cx);
    rewrite(&seen, "Toko di Bali", cx);
    let mut theirs = goal();
    for (from, title) in [(9, "Toko di Bali"), (10, "Toko di Jawa")] {
        theirs["title"] = json!(title);
        bring(&seen, from, &[theirs.clone()], cx);
    }
    assert_eq!(typed(&seen, cx), "Toko di Bali");
}

#[gpui_kit::test]
async fn a_complaint_goes_once_somebody_types(cx: &mut TestAppContext) {
    let seen = open(cx).await;
    seen.act(cx, Shell::new_goal_here);
    click(&seen, "confirm-form", cx);
    assert!(shows(&seen, "goal-problem", cx));
    write(&seen, "Toko baru", cx);
    assert!(!shows(&seen, "goal-problem", cx));
    click(&seen, "confirm-form", cx);
    write(&seen, "Toko dibuka", cx);
    click(&seen, "confirm-form", cx);
    assert!(shows(&seen, "goal-problem", cx), "it has no number yet");
    write(&seen, "9", cx);
    assert!(!shows(&seen, "goal-problem", cx));
}
