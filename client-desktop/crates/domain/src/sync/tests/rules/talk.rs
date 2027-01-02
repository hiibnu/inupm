//! What rules say and do there, who it counts for, and what the inbox, the page
//! of a rule, and the audit log say about it.

use super::*;
use crate::{
    AuditKind, Effect, InboxList, InboxReason, InboxSource, MessagePath, OnScreen, Outcome, Robot,
    RunsHere, Workspace,
};

fn robot(id: RuleId) -> MemberId {
    Robot::Rule(id).actor()
}

fn name_of(client: &Client, who: MemberId) -> &str {
    client.root.actor_name(who).expect("a name")
}

fn path(client: &Client, body: &str) -> MessagePath {
    MessagePath::in_chat(chat(GENERAL), client.find(GENERAL, body))
}

fn told(client: &Client) -> Vec<(InboxReason, MemberId, bool)> {
    let items = client.root.inbox();
    items.map(|it| (it.reason, it.from, it.is_read)).collect()
}

fn look(client: &mut Client) {
    client.act(|it| it.look_at(vec![OnScreen::Inbox(InboxList::All)]));
}

#[test]
fn what_a_rule_says_is_from_the_rule_and_news_to_its_person() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    look(&mut rani);
    rani.say(GENERAL, "halo");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    server.run(wired(id), CLOCK);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        let at = path(client, "Dicatat.");
        let message = client.root.message_at(at).expect("it");
        assert_eq!(message.author, robot(id));
        assert_eq!(name_of(client, message.author), "Catat stok");
        assert!(client.root.can_delete(chat(GENERAL), message));
    }
    let at = path(&rani, "Dicatat.");
    assert_eq!(
        rani.chat(GENERAL).first_unread,
        Some(at.id),
        "they never saw it"
    );
    assert!(!rani.act(|it| it.edit_message(at, "Lain")));

    // The newest name holds, also for what was said before.
    dewi.rename(id, "Catat gudang");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(name_of(&rani, robot(id)), "Catat gudang");

    let deleted = dewi.act(|it| it.delete_message(at)).expect("it goes");
    assert!(matches!(
        dewi.waiting()[..],
        [Command::DeleteMessage { .. }]
    ));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.texts(GENERAL), ["halo"]);
    assert!(dewi.act(|it| it.restore_message(&deleted)));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.texts(GENERAL), ["halo", "Dicatat."]);
    assert_eq!(rani.refused.len() + dewi.refused.len(), 0);
}

#[test]
fn only_who_may_post_there_deletes_what_a_rule_said() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    server.run(wired(id), CLOCK);
    server.let_only_managers_post(GENERAL);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let may = |client: &Client| {
        let message = client.root.message_at(path(client, "Dicatat."));
        client.root.can_delete(chat(GENERAL), message.expect("it"))
    };
    assert_eq!((may(&rani), may(&dewi)), (true, false));
    let at = path(&dewi, "Dicatat.");
    assert!(dewi.act(|it| it.delete_message(at)).is_none());
    assert_eq!(dewi.waiting(), []);
}

#[test]
fn words_of_a_rule_are_passed_on_with_its_name() {
    let (mut server, mut rani, mut dewi) = company();
    let mut new = plan("Rahasia uang");
    new.home = RuleHome::Channel(chat(MONEY));
    let id = rani.make_rule(&new);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    server.run(wired(id), CLOCK);
    let mut budi = Client::new(BUDI, &server);
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    // The rule itself is out of sight for Budi, and its words are not.
    let message = budi.root.message_at(path(&budi, "Dicatat.")).expect("it");
    assert_eq!(name_of(&budi, message.author), "Rahasia uang");
    assert!(budi.root.rule(id).is_none());
    budi.restart();
    assert_eq!(name_of(&budi, robot(id)), "Rahasia uang");

    let at = path(&dewi, "Dicatat.");
    let quote = dewi.root.quote_of(at).expect("words to pass on");
    let to = crate::Destination::Conversation(chat(LUNCH));
    dewi.act(|it| it.forward(quote, to, "lihat")).expect("sent");
    dewi.settle(&mut server);
    let sent = dewi.find(LUNCH, "lihat");
    let sent = MessagePath::in_chat(chat(LUNCH), sent);
    let message = dewi.root.message_at(sent).expect("it");
    let quote = message.quote.as_ref().expect("it came along");
    assert_eq!(quote.author, robot(id));
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
}

#[test]
fn a_rule_calls_its_person_and_tells_people() {
    let (mut server, mut rani, mut dewi) = company();
    look(&mut rani);
    look(&mut dewi);
    let mut new = plan("Kabari");
    let tell = |who, text: &str| Deed::Tell {
        who: MemberId(who),
        text: text.into(),
    };
    new.deeds = vec![
        says(GENERAL, "Lihat ini @Rani"),
        tell(DEWI, "Stok habis"),
        tell(DEWI, "Hubungi gudang"),
    ];
    let id = rani.make_rule(&new);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let (said, run) = server.run(wired(id), CLOCK);
    server.run(wired(id), CLOCK);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(said.len(), 1);
    let calls = told(&rani);
    assert_eq!(calls, [(InboxReason::Mention, robot(id), false); 2]);

    assert_eq!(told(&dewi), [(InboxReason::Rule, robot(id), false); 2]);
    let rows = dewi.root.inbox_list(InboxList::All);
    assert_eq!((rows.len(), rows[0].items.len()), (1, 2), "one row");
    assert_eq!(dewi.root.inbox_list(InboxList::Tasks).len(), 0);
    let news = dewi.root.told_by_rule(run.into()).expect("its words");
    assert_eq!(&*news.text, "Stok habis\nHubungi gudang");
    assert!(matches!(news.subject, Some(crate::RuleSubject::Clock(_))));
    assert!(dewi.root.rule_run(run.into()).is_none(), "nobody looked");

    dewi.save_copy();
    dewi.replica.tell(&mut dewi.root);
    let arrived = dewi.root.take_arrivals();
    let arrived: Vec<_> = arrived.iter().map(|it| (it.reason, it.from)).collect();
    assert_eq!(arrived[0], (Some(InboxReason::Rule), robot(id)));
    assert!(dewi.act(|it| it.read_rule(id)));
    assert!(matches!(
        dewi.waiting()[..],
        [Command::ReadInbox {
            about: wire::InboxSubject::Rule { .. },
            ..
        }]
    ));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(told(&dewi).iter().all(|it| it.2));

    // The words stay when the rule goes, and after the next start.
    rani.act(|it| it.delete_rule(id)).expect("a change");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    dewi.restart();
    let item = dewi.root.inbox().next().copied().expect("an item");
    let InboxSource::Run(rule, run) = item.source else {
        panic!("{:?}", item.source);
    };
    assert_eq!(&**dewi.root.rule_name(rule).expect("a name"), "Kabari");
    assert!(dewi.root.told_by_rule(run).is_some());
}

#[test]
fn what_a_rule_did_comes_while_someone_looks() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    assert_eq!(dewi.root.runs_here(id), RunsHere::All, "it never ran");
    dewi.act(|it| it.look_at(vec![OnScreen::Rule(id)]));
    assert!(
        dewi.replica
            .next_load()
            .is_none_or(|it| !matches!(it.1, wire::Load::RuleRuns { .. }))
    );
    dewi.settle(&mut server);
    assert_eq!(dewi.root.runs_of(id).count(), 0);

    let (_, first) = server.run(wired(id), CLOCK);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let (_, second) = server.run(wired(id), CLOCK);
    dewi.stream(&server);
    assert!(dewi.receive());
    assert_eq!(dewi.rule(id).last_run, Some(second.into()));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let runs: Vec<_> = dewi.root.runs_of(id).collect();
    let ids: Vec<_> = runs.iter().map(|it| it.id).collect();
    assert_eq!(ids, [second.into(), first.into()], "the newest first");
    let Outcome::Did(effects) = &runs[0].outcome else {
        panic!("{:?}", runs[0].outcome);
    };
    assert!(matches!(
        &effects[..],
        [Ok(Effect::Posted {
            message: Some(_),
            ..
        })]
    ));
    assert_eq!(dewi.root.runs_here(id), RunsHere::All);

    // Whoever does not look asks for nothing, and no file has them.
    assert_eq!(rani.root.runs_of(id).count(), 0);
    let file = String::from_utf8(dewi.disk.0.clone().expect("a file")).expect("text");
    assert!(!file.contains("outcome"));
    dewi.act(|it| it.look_at(Vec::new()));
    assert_eq!(dewi.root.runs_of(id).count(), 0);
    assert_eq!(rani.root.runs_here(id), RunsHere::Offline);
}

#[test]
fn nothing_of_a_rule_runs_here() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    let mut clocked = plan("Tiap hari");
    clocked.trigger = Trigger::Time {
        days: crate::Weekdays::new(0..7).expect("days"),
        minute: 9 * 60 + 1,
    };
    rani.make_rule(&clocked);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    rani.say(GENERAL, "stok gudang");
    for minute in [1, 2, 60 * 24] {
        at(minute);
        rani.act(Workspace::run_rules);
    }
    assert!(!rani.root.has_rules_to_run());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(server.texts(GENERAL), ["stok gudang"]);
    assert_eq!(rani.root.robots.runs.len(), 0);
    let plan = &rani.rule(id).plan;
    let real = rani.root.rehearse(plan, Some(id)).expect("an example");
    assert!(real.is_real, "a message with that word is there");

    let said = real.subject;
    rani.save_plan(id, |it| it.deeds = vec![says(GENERAL, "Stok dicatat")])
        .expect("a fine plan");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    server.run(wired(id), CLOCK);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let plan = &rani.rule(id).plan;
    let real = rani.root.rehearse(plan, Some(id)).expect("an example");
    assert_eq!(real.subject, said, "it never hears itself");
}

/// Nobody can call a robot by name on a server, so its number never leaves.
#[test]
fn a_robot_never_goes_over_the_wire() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    assert_eq!(robot(id).on_wire(), None);
    server.run(wired(id), CLOCK);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let by = crate::Condition::Author(robot(id));
    let saved = rani.save_plan(id, |it| it.conditions = vec![by]);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let rule = server.rule(wired(id)).expect("it");
    assert_eq!(rule.plan.conditions, [], "{saved:?}");
}

#[test]
fn the_audit_log_is_only_what_a_server_tells() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    rani.rename(id, "Nama baru");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(rani.root.audit.is_empty(), "nothing is noted here");
    assert_eq!(
        rani.root.can_see_audit(),
        rani.root.offers(wire::Capability::Audit)
    );
    server.capabilities.push(wire::Capability::Audit);
    rani.cut();
    rani.load(&server);
    dewi.cut();
    dewi.load(&server);
    assert!(rani.root.can_see_audit() && !dewi.root.can_see_audit());

    let entry = |number: u64, what| wire::AuditEntry {
        id: wire::AuditId::new(number).expect("an ID"),
        at: wire::Timestamp::from_unix_millis(super::super::MORNING),
        by: server::member(DEWI),
        what,
    };
    let switched = wire::Audited::RuleSwitched {
        rule: wired(id),
        name: Some("Nama lama".into()),
        is_on: false,
    };
    let first = wire::AuditPage {
        entries: vec![entry(9, switched), entry(8, wire::Audited::Unknown)],
        has_older: true,
    };
    rani.act(|it| it.take_audit(None, &first));
    let before = rani.root.older_audit().expect("there is more");
    assert_eq!(before.get(), 8);
    let older = wire::AuditPage {
        entries: vec![entry(
            3,
            wire::Audited::RuleDeleted {
                rule: wired(id),
                name: None,
            },
        )],
        has_older: false,
    };
    rani.act(|it| it.take_audit(Some(before), &older));
    assert_eq!(rani.root.older_audit(), None);
    let all: Vec<_> = rani.root.audit().collect();
    assert_eq!(all[0].what, AuditKind::RuleSwitched(id, false));
    let name = rani.root.audited_rule(all[0]).expect("a name");
    assert_eq!(&**name, "Nama lama");
    rani.save();
    for file in [&rani.disk.0, &rani.disk.1] {
        let file = String::from_utf8_lossy(file.as_deref().expect("a file"));
        assert!(!file.contains("Nama lama"));
    }
}

/// Whoever the rule runs as stands behind it, and everybody reads its name.
#[test]
fn a_rule_asks_and_changes_a_task_in_its_own_name() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    let task = rani.plan("Hitung");
    let draft = crate::ApprovalDraft {
        kind: crate::ApprovalKind::Document,
        title: "Setujui".into(),
        note: String::new(),
        files: Vec::new(),
        approvers: vec![MemberId(DEWI)],
        is_in_order: false,
        task: None,
        chat: None,
    };
    let (asked, _) = rani.act(|it| it.ask_approval(draft)).expect("complete");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    server.credit(
        wired(id),
        asked.on_wire().expect("there"),
        task.on_wire().expect("there"),
    );
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    rani.act(|it| it.look_at(vec![OnScreen::Task(task), OnScreen::History(task)]));
    rani.settle(&mut server);

    for client in [&rani, &dewi] {
        let approval = client.root.approval(asked).expect("it");
        assert_eq!(approval.by, robot(id));
        assert!(approval.is_from(MemberId(RANI)) && !approval.is_from(MemberId(DEWI)));
    }
    let past = rani.root.past_of(task).expect("it was looked at");
    assert_eq!(past.items.last().map(|it| it.by), Some(robot(id)));
    assert_eq!(dewi.act(|it| it.withdraw_approval(asked)).map(|_| ()), None);
    assert!(rani.act(|it| it.withdraw_approval(asked)).is_some());
    rani.settle(&mut server);
    assert_eq!(rani.refused, []);
}
