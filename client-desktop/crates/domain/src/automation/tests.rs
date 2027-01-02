use super::*;
use crate::{
    Access, Due, InboxItem, InboxSource, Robot, SetupChange, Task, TaskDraft, TaskStatus,
    WorkClock, Workspace, mock,
};

const PORTAL: ProjectId = ProjectId(1);
const LAUNCH: ConversationId = ConversationId(1);
const OPERATIONS: ConversationId = ConversationId(2);
const RANI: MemberId = MemberId(2);
/// In progress.
const TASK: TaskId = TaskId(214);

fn plan(home: RuleHome, trigger: Trigger, deeds: Vec<Deed>) -> RulePlan {
    RulePlan {
        name: "Aturan uji".into(),
        home,
        trigger,
        conditions: Vec::new(),
        deeds,
    }
}

fn post(text: &str) -> Deed {
    Deed::Post {
        chat: LAUNCH,
        text: text.into(),
    }
}

/// Without the rules that the mock has.
fn workspace() -> Workspace {
    let mut data = mock::workspace();
    data.robots = crate::robots::Robots::default();
    data
}

fn stage(data: &Workspace, kind: TaskStatus) -> StageId {
    data.stage_for(PORTAL, kind)
}

fn make(data: &mut Workspace, plan: &RulePlan) -> (RuleId, SetupChange) {
    data.make_rule(plan).expect("complete")
}

fn last_words(data: &Workspace, chat: ConversationId) -> (MemberId, String) {
    let chat = data.conversation(chat).expect("it exists");
    let last = chat.messages.last().expect("a message");
    (last.author, last.body.to_string())
}

fn at(data: &mut Workspace, day: u32, hour: u32) {
    data.clock = WorkClock::starting_at(Moment::new(day, hour, 0));
    data.follow_clock();
    data.run_rules();
}

#[test]
fn a_status_sets_off_a_message_in_the_name_of_the_rule() {
    let mut data = workspace();
    let blocked = stage(&data, TaskStatus::Blocked);
    let text = "{tugas} terhambat, {pemilik}. Dari {place}.";
    let rule = plan(
        RuleHome::Project(PORTAL),
        Trigger::Status(blocked),
        vec![post(text)],
    );
    let (id, _) = make(&mut data, &rule);
    data.set_task_status(TASK, TaskStatus::InReview);
    assert!(!data.has_rules_to_run());
    data.set_task_status(TASK, TaskStatus::Blocked);
    assert!(data.has_rules_to_run());
    data.run_rules();
    assert!(!data.has_rules_to_run() && !data.has_cue());
    let (by, words) = last_words(&data, LAUNCH);
    assert_eq!(by.robot(), Some(Robot::Rule(id)));
    let task = data.task(TASK).expect("it exists");
    let wanted = format!(
        "{} {} terhambat, Dewi. Dari Portal gudang.",
        task.key, task.title
    );
    assert_eq!(words, wanted);
    assert_eq!(data.runs_of(id).count(), 1);
}

#[test]
fn a_new_task_sets_off_a_rule_once() {
    let mut data = workspace();
    let more = Deed::MakeTask {
        project: PORTAL,
        title: "Periksa {tugas}".into(),
        owner: RANI,
    };
    let deeds = vec![Deed::Assign(RANI), more];
    let (id, _) = make(
        &mut data,
        &plan(RuleHome::Project(PORTAL), Trigger::Created, deeds),
    );
    data.set_task_status(TASK, TaskStatus::InReview);
    assert!(!data.has_rules_to_run());
    let draft = TaskDraft {
        title: "Beli rak".into(),
        ..TaskDraft::blank(PORTAL, MemberId(3))
    };
    let task = data.create_task(&draft).expect("a title");
    data.run_rules();
    assert_eq!(data.task(task).map(|it| it.owner), Some(RANI));
    // The one that it made is no news to it.
    assert_eq!(data.runs_of(id).count(), 1);
}

#[test]
fn what_a_rule_changes_carries_its_name() {
    let mut data = workspace();
    let done = stage(&data, TaskStatus::Done);
    let review = stage(&data, TaskStatus::InReview);
    let tag = data.tag_named("diperiksa").expect("a name");
    let deeds = vec![Deed::Assign(RANI), Deed::Status(done), Deed::Tag(tag)];
    let rule = plan(RuleHome::Project(PORTAL), Trigger::Status(review), deeds);
    let (id, _) = make(&mut data, &rule);
    data.set_task_status(TASK, TaskStatus::InReview);
    data.run_rules();
    let task = data.task(TASK).expect("it exists");
    assert_eq!((task.owner, task.status), (RANI, TaskStatus::Done));
    let by = task.history.iter().rev().take(3).map(|it| it.by.robot());
    assert!(by.eq([Some(Robot::Rule(id)); 3]));
    // The current member keeps their own name afterwards.
    data.set_task_status(TASK, TaskStatus::Blocked);
    let task = data.task(TASK).expect("it exists");
    assert_eq!(task.history.last().map(|it| it.by), Some(data.me()));
}

#[test]
fn words_make_a_task_that_belongs_to_the_message() {
    let mut data = workspace();
    let deeds = vec![
        Deed::MakeTask {
            project: PORTAL,
            title: "Periksa: {pesan}".into(),
            owner: RANI,
        },
        Deed::Assign(data.me()),
    ];
    let words = Trigger::Words(vec!["Rusak".into()]);
    let rule = plan(RuleHome::Channel(LAUNCH), words, deeds);
    make(&mut data, &rule);
    data.post(LAUNCH, "Perusakan stiker");
    assert!(!data.has_rules_to_run());
    let path = data.say_by(LAUNCH, None, RANI, "Scanner pintu 3 rusak lagi.");
    data.run_rules();
    let message = data.message_at(path.expect("said")).expect("there");
    let task = data.task(message.task.expect("a task")).expect("there");
    assert_eq!(&*task.title, "Periksa: Scanner pintu 3 rusak lagi.");
    assert_eq!(task.owner, data.me());
    let source = data.inbox().next().map(|item| item.source);
    assert_eq!(source, Some(InboxSource::Task(task.id)));
    let line = data.conversation(LAUNCH).and_then(|it| it.messages.last());
    let line = line.and_then(|it| it.event.as_deref());
    assert!(matches!(line, Some(crate::ChatLine::TaskMade(id, _)) if *id == task.id));
}

#[test]
fn everyone_who_comes_in_is_greeted_once() {
    let mut data = workspace();
    let rule = plan(
        RuleHome::Channel(LAUNCH),
        Trigger::Joined,
        vec![post("Selamat datang, {nama}.")],
    );
    make(&mut data, &rule);
    let new = [MemberId(5), MemberId(10)];
    data.add_people(LAUNCH, &new).expect("both are new");
    data.run_rules();
    assert_eq!(last_words(&data, LAUNCH).1, "Selamat datang, Tio.");
    let chat = data.conversation(LAUNCH).expect("it exists");
    let greetings = chat.messages.iter().rev().take(2);
    assert!(greetings.map(|it| it.author).all(|it| it.robot().is_some()));
}

#[test]
fn a_time_comes_once_on_each_chosen_day() {
    let mut data = workspace();
    // Today is a Friday, 10.24.
    let days = Weekdays::new([4, 0]).expect("days");
    let morning = Trigger::Time {
        days,
        minute: 9 * 60,
    };
    let rule = plan(RuleHome::Channel(LAUNCH), morning, vec![post("Rekap")]);
    let (id, _) = make(&mut data, &rule);
    let count = |data: &Workspace| data.runs_of(id).count();
    at(&mut data, mock::TODAY, 11);
    assert_eq!(count(&data), 0);
    at(&mut data, mock::TODAY + 1, 11);
    assert_eq!(count(&data), 0);
    at(&mut data, mock::TODAY + 3, 8);
    assert_eq!(data.next_wake(), 60);
    at(&mut data, mock::TODAY + 3, 9);
    at(&mut data, mock::TODAY + 3, 10);
    assert_eq!(count(&data), 1);
    // Whoever was away for a while hears it once, not for every day.
    at(&mut data, mock::TODAY + 17, 10);
    assert_eq!(count(&data), 2);
}

#[test]
fn only_tasks_that_become_late_count() {
    let mut data = workspace();
    let tell = Deed::Tell {
        who: data.me(),
        text: "{tugas} telat".into(),
    };
    let rule = plan(RuleHome::Project(PORTAL), Trigger::Late, vec![tell]);
    let (id, _) = make(&mut data, &rule);
    data.run_rules();
    assert_eq!(data.runs_of(id).count(), 0);
    let draft = TaskDraft {
        title: "Baru".into(),
        due: Some(Due::on(mock::TODAY)),
        ..TaskDraft::blank(PORTAL, RANI)
    };
    let task = data.create_task(&draft).expect("a title");
    at(&mut data, mock::TODAY + 1, 9);
    let ran = |data: &Workspace| {
        let about = |run: &&Run| run.subject == RuleSubject::Task(task);
        data.runs_of(id).filter(about).count()
    };
    assert_eq!(ran(&data), 1);
    let first = data
        .inbox()
        .find(|it| matches!(it.source, InboxSource::Run(..)));
    assert!(first.is_some_and(InboxItem::is_unread));
    at(&mut data, mock::TODAY + 1, 10);
    assert_eq!(ran(&data), 1);
    // With more time it can become late again.
    data.set_task_due(task, Some(Due::on(mock::TODAY + 2)));
    data.run_rules();
    at(&mut data, mock::TODAY + 3, 9);
    assert_eq!(ran(&data), 2);
}

#[test]
fn conditions_have_to_hold_too() {
    let mut data = workspace();
    let blocked = stage(&data, TaskStatus::Blocked);
    let mut rule = plan(
        RuleHome::Project(PORTAL),
        Trigger::Status(blocked),
        vec![post("Terhambat")],
    );
    rule.conditions = vec![Condition::Owner(RANI), Condition::Priority(Priority::High)];
    let (id, _) = make(&mut data, &rule);
    data.set_task_status(TASK, TaskStatus::Blocked);
    data.run_rules();
    assert_eq!(data.runs_of(id).count(), 0);
    data.set_task_status(TASK, TaskStatus::InProgress);
    data.set_task_owner(TASK, RANI);
    data.set_task_status(TASK, TaskStatus::Blocked);
    data.run_rules();
    assert_eq!(data.runs_of(id).count(), 1);
}

#[test]
fn rules_that_set_each_other_off_are_stopped() {
    let mut data = workspace();
    let (review, blocked) = (
        stage(&data, TaskStatus::InReview),
        stage(&data, TaskStatus::Blocked),
    );
    let home = RuleHome::Project(PORTAL);
    let there = plan(home, Trigger::Status(review), vec![Deed::Status(blocked)]);
    let back = plan(home, Trigger::Status(blocked), vec![Deed::Status(review)]);
    let (first, _) = make(&mut data, &there);
    let (second, _) = make(&mut data, &back);
    data.set_task_status(TASK, TaskStatus::InReview);
    data.run_rules();
    assert!(!data.has_rules_to_run());
    let outcomes: Vec<_> = data.runs_of(first).map(|run| &run.outcome).collect();
    assert!(matches!(outcomes[..], [Outcome::Stopped, Outcome::Did(_)]));
    assert_eq!(data.runs_of(second).count(), 1);
    assert_eq!(data.task(TASK).map(Task::stage), Some(review));
}

#[test]
fn a_rule_does_not_hear_itself() {
    let mut data = workspace();
    let words = Trigger::Words(vec!["stok".into()]);
    let rule = plan(RuleHome::Channel(LAUNCH), words, vec![post("Stok dicatat")]);
    let (id, _) = make(&mut data, &rule);
    data.post(LAUNCH, "Stok tinggal dua");
    data.run_rules();
    assert_eq!(data.runs_of(id).count(), 1);
    assert_eq!(last_words(&data, LAUNCH).1, "Stok dicatat");
}

#[test]
fn a_flood_ends() {
    let mut data = workspace();
    let words = Trigger::Words(vec!["stok".into()]);
    let rule = plan(RuleHome::Channel(LAUNCH), words, vec![post("Dicatat")]);
    let (id, _) = make(&mut data, &rule);
    for _ in 0..60 {
        data.post(LAUNCH, "Stok");
    }
    data.run_rules();
    let stopped = data
        .runs_of(id)
        .filter(|run| run.outcome == Outcome::Stopped);
    assert!(stopped.count() > 0 && !data.has_rules_to_run());
}

#[test]
fn trying_a_rule_out_changes_nothing_and_tells_the_truth() {
    let mut data = workspace();
    let blocked = stage(&data, TaskStatus::Blocked);
    let deeds = vec![post("{tugas} terhambat"), Deed::Assign(RANI)];
    let rule = plan(RuleHome::Project(PORTAL), Trigger::Status(blocked), deeds);
    let count = data.conversation(LAUNCH).map(|it| it.messages.len());
    let shown = data.rehearse(&rule, None).expect("a task");
    assert!(shown.is_real && shown.deeds.iter().all(Result::is_ok));
    assert_eq!(data.conversation(LAUNCH).map(|it| it.messages.len()), count);
    let RuleSubject::Task(task) = shown.subject else {
        panic!("a task of the project");
    };
    assert_eq!(data.task(task).map(Task::stage), Some(blocked));
    make(&mut data, &rule);
    data.set_task_status(task, TaskStatus::InProgress);
    data.set_task_stage(task, blocked);
    data.run_rules();
    let Some(Ok(Effect::Posted { text, .. })) = shown.deeds.first() else {
        panic!("a message");
    };
    assert_eq!(last_words(&data, LAUNCH).1, **text);
}

#[test]
fn what_is_gone_is_left_out_and_the_rest_goes_on() {
    let mut data = workspace();
    let review = stage(&data, TaskStatus::InReview);
    let deeds = vec![post("Halo"), Deed::Assign(RANI), Deed::Tag(TagId(1))];
    let rule = plan(RuleHome::Project(PORTAL), Trigger::Status(review), deeds);
    let (id, _) = make(&mut data, &rule);
    data.set_archived(LAUNCH, true).expect("a manager");
    data.deactivate(RANI).expect("an ordinary member");
    data.set_task_status(TASK, TaskStatus::InReview);
    data.run_rules();
    let run = data.runs_of(id).next().expect("it ran");
    let Outcome::Did(deeds) = &run.outcome else {
        panic!("it went on");
    };
    assert_eq!(deeds[0], Err(Failure::ClosedChat));
    assert_eq!(deeds[1], Err(Failure::NoPerson));
    assert!(matches!(deeds[2], Ok(_) | Err(Failure::AlreadySo)));
}

#[test]
fn rules_come_and_go_in_any_order() {
    let mut data = workspace();
    let rule = plan(
        RuleHome::Channel(LAUNCH),
        Trigger::Joined,
        vec![post("Halo")],
    );
    let (id, made) = make(&mut data, &rule);
    let off = data.switch_rule(id, false).expect("it was on");
    assert!(data.switch_rule(id, false).is_none());
    data.add_people(LAUNCH, &[MemberId(5)]).expect("new");
    assert!(!data.has_rules_to_run());
    let gone = data.delete_rule(id).expect("it is there");
    assert!(data.rule(id).is_none() && data.rules().next().is_none());
    assert!(data.undo_setup(off) && data.undo_setup(gone));
    assert!(data.rule(id).is_some_and(|rule| rule.is_on));
    assert!(!data.undo_setup(gone));
    let mut other = rule.clone();
    other.name = "Sambutan".into();
    let edited = data.edit_rule(id, &other).expect("complete");
    assert_eq!(data.edit_rule(id, &other), Ok(None));
    assert!(data.undo_setup(edited.expect("another name")));
    assert_eq!(data.rule(id).map(|it| &*it.plan.name), Some("Aturan uji"));
    assert!(data.undo_setup(made) && data.rule(id).is_none());
}

#[test]
fn a_rule_has_to_be_complete() {
    let mut data = workspace();
    let home = RuleHome::Channel(LAUNCH);
    let good = plan(home, Trigger::Joined, vec![post("Halo")]);
    let mut check = |change: &dyn Fn(&mut RulePlan)| {
        let mut plan = good.clone();
        change(&mut plan);
        data.make_rule(&plan).err()
    };
    assert_eq!(check(&|it| it.name = " ".into()), Some(RuleProblem::NoName));
    let words = |it: &mut RulePlan| it.trigger = Trigger::Words(vec![" ? ".into()]);
    assert_eq!(check(&words), Some(RuleProblem::NoWords));
    assert_eq!(check(&|it| it.deeds.clear()), Some(RuleProblem::NoDeed));
    let blank = |it: &mut RulePlan| it.deeds = vec![post("Halo"), post(" ")];
    assert_eq!(check(&blank), Some(RuleProblem::Blank(1)));
    let assign = |it: &mut RulePlan| it.deeds = vec![Deed::Assign(RANI)];
    assert_eq!(check(&assign), Some(RuleProblem::NoTask(0)));
    let away = |it: &mut RulePlan| it.home = RuleHome::Channel(ConversationId(6));
    assert_eq!(check(&away), Some(RuleProblem::NotAllowed));
    assert_eq!(check(&|_| {}), None);
    let me = data.me();
    data.set_access(me, Access::Guest).expect("another owner");
    assert_eq!(data.make_rule(&good), Err(RuleProblem::NotAllowed));
}

#[test]
fn a_rule_can_ask_the_current_member_for_approval() {
    let mut data = workspace();
    let done = stage(&data, TaskStatus::Done);
    let ask = Deed::Ask {
        who: data.me(),
        title: "Setujui {tugas}".into(),
    };
    let rule = plan(RuleHome::Project(PORTAL), Trigger::Status(done), vec![ask]);
    make(&mut data, &rule);
    let before = data.approvals_for_me().len();
    data.set_task_status(TASK, TaskStatus::Done);
    data.run_rules();
    let waiting = data.approvals_for_me();
    assert_eq!(waiting.len(), before + 1);
    let id = waiting[before].id;
    assert_eq!(data.approvals_on(TASK).first().map(|it| it.id), Some(id));
    assert!(data.answer_approval(id, true, "").is_some());
}

#[test]
fn the_mock_has_rules_that_have_done_nothing_yet_today() {
    let data = mock::workspace();
    assert!(data.rules().count() >= 3 && !data.has_rules_to_run());
    assert!(data.rules().any(|rule| !rule.is_on));
    assert!(data.apps().count() > 0 && data.conversation(OPERATIONS).is_some());
}

#[test]
fn a_rule_of_an_archived_channel_sleeps_until_it_is_open_again() {
    let mut data = workspace();
    let days = Weekdays::new(0..7).expect("days");
    let nine = Trigger::Time {
        days,
        minute: 9 * 60,
    };
    let task = Deed::MakeTask {
        project: PORTAL,
        title: "Rekap".into(),
        owner: RANI,
    };
    let rule = plan(RuleHome::Channel(LAUNCH), nine, vec![task]);
    let (id, _) = make(&mut data, &rule);
    data.set_archived(LAUNCH, true).expect("a manager");
    at(&mut data, mock::TODAY + 1, 10);
    assert_eq!(data.runs_of(id).count(), 0);
    data.set_archived(LAUNCH, false).expect("a manager");
    at(&mut data, mock::TODAY + 1, 11);
    assert_eq!(data.runs_of(id).count(), 0);
    at(&mut data, mock::TODAY + 2, 10);
    assert_eq!(data.runs_of(id).count(), 1);
}

#[test]
fn a_long_message_can_still_be_asked_about() {
    let mut data = workspace();
    let ask = Deed::Ask {
        who: RANI,
        title: "Setujui: {pesan}".into(),
    };
    let words = Trigger::Words(vec!["beli".into()]);
    let rule = plan(RuleHome::Channel(LAUNCH), words, vec![ask]);
    let (id, _) = make(&mut data, &rule);
    data.post(LAUNCH, &format!("Beli {}", "rak baja ".repeat(30)));
    let shown = data.rehearse(&rule, None).expect("a message");
    data.run_rules();
    let run = data.runs_of(id).next().expect("it ran");
    let Outcome::Did(deeds) = &run.outcome else {
        panic!("it ran");
    };
    let (Ok(Effect::Asked { title, .. }), Ok(Effect::Asked { title: before, .. })) =
        (&deeds[0], &shown.deeds[0])
    else {
        panic!("Rani was asked, not {deeds:?}");
    };
    assert_eq!(title, before);
}

#[test]
fn a_late_task_is_no_news_twice() {
    let mut data = workspace();
    let tell = Deed::Tell {
        who: data.me(),
        text: "{tugas} telat".into(),
    };
    let rule = plan(RuleHome::Project(PORTAL), Trigger::Late, vec![tell]);
    let (id, _) = make(&mut data, &rule);
    let draft = TaskDraft {
        title: "Baru".into(),
        due: Some(Due::on(mock::TODAY)),
        ..TaskDraft::blank(PORTAL, RANI)
    };
    let task = data.create_task(&draft).expect("a title");
    at(&mut data, mock::TODAY + 1, 9);
    let ran = |data: &Workspace| {
        let about = |run: &&Run| run.subject == RuleSubject::Task(task);
        data.runs_of(id).filter(about).count()
    };
    assert_eq!(ran(&data), 1);
    let deleted = data.delete_task(task).expect("it was there");
    at(&mut data, mock::TODAY + 1, 10);
    data.restore_task(&deleted);
    at(&mut data, mock::TODAY + 1, 11);
    assert_eq!(ran(&data), 1);
    data.set_task_status(task, TaskStatus::Done);
    at(&mut data, mock::TODAY + 1, 12);
    data.set_task_status(task, TaskStatus::InProgress);
    at(&mut data, mock::TODAY + 1, 13);
    assert_eq!(ran(&data), 1);
}

#[test]
fn what_does_not_fit_a_rule_uses_nothing_up() {
    let mut data = workspace();
    let words = Trigger::Words(vec!["stok".into()]);
    let mut rule = plan(RuleHome::Channel(LAUNCH), words, vec![post("Dicatat")]);
    rule.conditions = vec![Condition::Author(RANI)];
    let (id, _) = make(&mut data, &rule);
    for _ in 0..60 {
        data.post(LAUNCH, "Stok");
    }
    data.say_by(LAUNCH, None, RANI, "Stok tinggal dua");
    data.run_rules();
    let runs: Vec<_> = data.runs_of(id).map(|run| &run.outcome).collect();
    assert!(matches!(runs[..], [Outcome::Did(_)]), "{runs:?}");
}

#[test]
fn the_words_of_people_are_not_filled_in_again() {
    let mut data = workspace();
    let words = Trigger::Words(vec!["rusak".into()]);
    let rule = plan(
        RuleHome::Channel(LAUNCH),
        words,
        vec![post("{nama} menulis: {pesan} {lain}")],
    );
    make(&mut data, &rule);
    data.say_by(LAUNCH, None, RANI, "Label {tempat} dan {nama} rusak");
    data.run_rules();
    let said = last_words(&data, LAUNCH).1;
    assert_eq!(said, "Rani menulis: Label {tempat} dan {nama} rusak {lain}");
}

#[test]
fn every_task_that_a_rule_gives_me_is_news() {
    let mut data = workspace();
    let me = data.me();
    let make_task = |title: &str| Deed::MakeTask {
        project: PORTAL,
        title: title.into(),
        owner: me,
    };
    let words = Trigger::Words(vec!["rusak".into()]);
    let deeds = vec![make_task("Periksa"), make_task("Ganti")];
    let rule = plan(RuleHome::Channel(LAUNCH), words, deeds);
    make(&mut data, &rule);
    let before = data.inbox().count();
    data.say_by(LAUNCH, None, RANI, "Scanner rusak");
    data.run_rules();
    assert_eq!(data.inbox().count(), before + 2);
}

#[test]
fn an_added_deed_goes_although_it_was_changed_since() {
    for is_first_last in [false, true] {
        let mut data = workspace();
        let words = Trigger::Words(vec!["stok".into()]);
        let before = plan(RuleHome::Channel(LAUNCH), words, vec![post("Satu")]);
        let (id, _) = make(&mut data, &before);
        let mut edit = |deeds: &[&str]| {
            let deeds = deeds.iter().map(|it| post(it)).collect();
            let plan = RulePlan {
                deeds,
                ..before.clone()
            };
            let saved = data.edit_rule(id, &plan);
            saved.expect("a fine plan").expect("a change")
        };
        let mut changes = [edit(&["Satu", "Dua"]), edit(&["Satu", "Tiga"])];
        if is_first_last {
            changes.reverse();
        }
        for change in changes {
            assert!(data.undo_setup(change));
        }
        let rule = data.rule(id).expect("it stays");
        assert_eq!(rule.plan, before, "{is_first_last}");
    }
}

/// Nothing had a limit before there were servers.
#[test]
fn a_mended_rule_can_be_as_long_again_as_it_was() {
    let mut data = workspace();
    let words = Trigger::Words(vec!["stok".into()]);
    let short = plan(RuleHome::Channel(LAUNCH), words, vec![post("Satu")]);
    let (id, _) = make(&mut data, &short);
    let long = RulePlan {
        name: "Panjang ".repeat(40).into(),
        ..short.clone()
    };
    data.rule_mut(id).expect("it").plan = long.clone();
    let change = data.edit_rule(id, &short).expect("a fine plan");
    assert!(data.undo_setup(change.expect("a change")));
    assert_eq!(data.rule(id).expect("it stays").plan, long);
}

#[test]
fn a_text_goes_only_to_who_sees_what_it_names() {
    const DEWI: MemberId = MemberId(3);
    let mut data = workspace();
    let tell = |text: &str| Deed::Tell {
        who: DEWI,
        text: text.into(),
    };
    let deeds = vec![tell("Ada kabar"), tell("{tugas}"), tell("{tempat}")];
    let blocked = stage(&data, TaskStatus::Blocked);
    let rule = plan(RuleHome::Project(PORTAL), Trigger::Status(blocked), deeds);
    let heard = |data: &Workspace| {
        let shown = data.rehearse(&rule, None).expect("a task");
        let heard = shown.deeds.iter().map(Result::is_ok);
        heard.collect::<Vec<_>>()
    };
    assert_eq!(heard(&data), [true, true, true]);
    assert!(data.set_project_members(PORTAL, true, &[RANI]));
    assert!(!data.sees_project(DEWI, PORTAL));
    assert_eq!(heard(&data), [true, false, false]);
}
