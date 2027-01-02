//! Rules, against a server that follows sections 100 to 105 of the contract.

mod talk;
mod undo;
mod walk;

use inupm_protocol as wire;
use wire::{Command, RunSubject};

use super::{
    super::rules,
    assert_converged, at,
    client::{Client, chat},
    draft,
    server::{self, BUDI, DEWI, GENERAL, LUNCH, MONEY, OWN, RANI, STORE, Server},
};
use crate::{
    Condition, Deed, MemberId, ProjectId, Rule, RuleHome, RuleId, RulePlan, RuleProblem, RuleRest,
    SetupChange, Trigger, sync::UnsentPlace,
};

fn says(chat_id: u64, text: &str) -> Deed {
    Deed::Post {
        chat: chat(chat_id),
        text: text.into(),
    }
}

fn plan(name: &str) -> RulePlan {
    RulePlan {
        name: name.into(),
        home: RuleHome::Channel(chat(GENERAL)),
        trigger: Trigger::Words(vec!["stok".into(), "gudang".into()]),
        conditions: Vec::new(),
        deeds: vec![says(GENERAL, "Dicatat.")],
    }
}

impl Client {
    fn make_rule(&mut self, plan: &RulePlan) -> RuleId {
        let made = self.act(|it| it.make_rule(plan));
        made.expect("a fine plan").0
    }

    /// Changes a plan as the form does.
    fn save_plan(
        &mut self,
        id: RuleId,
        change: impl FnOnce(&mut RulePlan),
    ) -> Result<Option<SetupChange>, RuleProblem> {
        let mut plan = self.rule(id).plan.clone();
        change(&mut plan);
        self.act(|it| it.edit_rule(id, &plan))
    }

    fn rename(&mut self, id: RuleId, name: &str) -> SetupChange {
        let saved = self.save_plan(id, |it| it.name = name.into());
        saved.expect("a fine plan").expect("a change")
    }

    fn rule(&self, id: RuleId) -> &Rule {
        self.root.rule(id).expect("in sight")
    }

    fn rule_names(&self) -> Vec<&str> {
        self.root.rules().map(|it| &*it.plan.name).collect()
    }
}

fn company() -> (Server, Client, Client) {
    at(0);
    let mut server = Server::with_rules();
    let mut rani = Client::new(RANI, &server);
    let mut dewi = Client::new(DEWI, &server);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    (server, rani, dewi)
}

fn meet(server: &mut Server, clients: &mut [&mut Client]) {
    for _ in 0..2 {
        for client in &mut *clients {
            client.settle(server);
        }
    }
    let clients: Vec<_> = clients.iter().map(|it| &**it).collect();
    assert_converged(server, &clients);
}

fn with_rule() -> (Server, Client, Client, RuleId) {
    let (mut server, mut rani, mut dewi) = company();
    let id = rani.make_rule(&plan("Catat stok"));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    (server, rani, dewi, id)
}

fn wired(id: RuleId) -> wire::RuleId {
    id.on_wire().expect("made for a server")
}

const CLOCK: RunSubject = RunSubject::Clock {
    at: wire::Timestamp::from_unix_millis(super::MORNING),
};

#[test]
fn a_rule_reaches_everybody_and_every_command_says_what_was_done() {
    let (mut server, mut rani, mut dewi) = company();
    let id = rani.make_rule(&plan("  Catat \n stok "));
    let [Command::CreateRule { id: sent, plan }] = &rani.waiting()[..] else {
        panic!("one command: {:?}", rani.waiting());
    };
    assert_eq!((*sent, plan.name.as_str()), (wired(id), "Catat stok"));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let rule = dewi.rule(id);
    assert_eq!(rule.plan, rani.rule(id).plan);
    assert_eq!((rule.by, rule.runs_as), (MemberId(RANI), MemberId(RANI)));

    dewi.act(|it| it.switch_rule(id, false)).expect("a change");
    assert!(matches!(
        dewi.waiting()[..],
        [Command::SwitchRule { is_on: false, .. }]
    ));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let rule = rani.rule(id);
    assert!(
        !rule.is_on && rule.runs_as == MemberId(RANI),
        "nobody saved it"
    );

    dewi.rename(id, "Catat gudang");
    assert!(matches!(
        &dewi.waiting()[..],
        [Command::ChangeRule { plan, .. }] if plan.name == "Catat gudang"
    ));
    assert_eq!(dewi.rule(id).runs_as, MemberId(DEWI));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.rule(id).runs_as, MemberId(DEWI));
    assert_eq!(rani.rule_names(), ["Catat gudang"]);

    rani.act(|it| it.delete_rule(id)).expect("a change");
    assert!(matches!(rani.waiting()[..], [Command::DeleteRule { .. }]));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(dewi.root.rule(id).is_none() && server.rule(wired(id)).is_none());
}

/// Two in the same step: the last one of a name must win also in the queue.
#[test]
fn a_new_rule_can_be_switched_off_at_once() {
    let (mut server, mut rani, mut dewi) = company();
    let id = rani.act(|it| {
        let id = it.make_rule(&plan("Diam")).expect("a fine plan").0;
        it.switch_rule(id, false).expect("a change");
        id
    });
    assert!(matches!(
        rani.waiting()[..],
        [Command::CreateRule { .. }, Command::SwitchRule { .. }]
    ));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(!dewi.rule(id).is_on);
}

#[test]
fn saving_it_unchanged_wakes_a_rule_of_someone_who_left() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    assert_eq!(rani.save_plan(id, |_| {}), Ok(None));
    assert_eq!(rani.waiting(), [], "it runs as them already");
    dewi.rename(id, "Milik Dewi");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.root.rule_rest(rani.rule(id)), None);
    server.set_access(DEWI, wire::Access::Guest);
    rani.settle(&mut server);
    assert_eq!(rani.root.rule_rest(rani.rule(id)), Some(RuleRest::Guest));
    assert_eq!(rani.save_plan(id, |_| {}), Ok(None));
    let [Command::ChangeRule { plan, .. }] = &rani.waiting()[..] else {
        panic!("one command: {:?}", rani.waiting());
    };
    assert_eq!(plan.name, "Milik Dewi");
    assert_eq!(rani.root.rule_rest(rani.rule(id)), None);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let rule = server.rule(wired(id)).expect("it");
    assert_eq!(rule.runs_as, server::member(RANI));
}

#[test]
fn a_rule_rests_outside_its_channel_and_in_an_archive() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    dewi.rename(id, "Milik Dewi");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    rani.act(|it| it.remove_person(chat(GENERAL), MemberId(DEWI)));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.root.rule_rest(rani.rule(id)), Some(RuleRest::Outside));
    assert_eq!(
        dewi.save_plan(id, |_| {}),
        Err(RuleProblem::NotAllowed),
        "they cannot write there"
    );

    let mut other = plan("Di gudang");
    other.home = RuleHome::Project(ProjectId(STORE));
    other.trigger = Trigger::Late;
    let other = rani.make_rule(&other);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.root.rule_rest(rani.rule(other)), None);
    server.archive_project(STORE, true);
    rani.settle(&mut server);
    assert_eq!(
        rani.root.rule_rest(rani.rule(other)),
        Some(RuleRest::Archived)
    );
    assert!(!rani.root.can_make_rules(rani.rule(other).plan.home));
    assert!(rani.act(|it| it.delete_rule(other)).is_some());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(server.rule(wired(other)).is_none());
}

#[test]
fn work_without_a_connection_arrives_on_top_of_what_others_did() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    rani.cut();
    rani.act(|it| it.switch_rule(id, false)).expect("a change");
    let own = rani.make_rule(&plan("Milik Rani"));
    rani.rename(own, "Punya Rani");
    rani.save();
    let before = rani.picture();
    rani.restart();
    assert_eq!(rani.picture(), before);

    dewi.rename(id, "Judul Dewi");
    dewi.settle(&mut server);
    rani.reconnect(&mut server);
    rani.stream(&server);
    assert!(rani.receive());
    let rule = rani.rule(id);
    assert_eq!((&*rule.plan.name, rule.is_on), ("Judul Dewi", false));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.rule_names(), ["Judul Dewi", "Punya Rani"]);
    assert_eq!(rani.kept_words(), []);
}

#[test]
fn words_of_a_refused_plan_are_kept_once() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    rani.cut();
    rani.rename(id, "Nama pertama");
    let saved = rani.save_plan(id, |it| {
        it.name = "Nama kedua".into();
        it.deeds.push(says(GENERAL, "Teks panjang"));
    });
    assert!(saved.is_ok());
    rani.act(|it| it.switch_rule(id, false)).expect("a change");
    rani.say(GENERAL, "halo");
    dewi.act(|it| it.delete_rule(id)).expect("a change");
    dewi.settle(&mut server);
    rani.settle(&mut server);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let rule = wired(id);
    let mut words = rani.kept_words();
    words.retain(|it| !["Nama pertama", "Dicatat."].contains(&it.1));
    let place = UnsentPlace::Rule { rule };
    assert_eq!(words, [(place, "Nama kedua"), (place, "Teks panjang")]);
    assert_eq!(server.texts(GENERAL), ["halo"]);
}

#[test]
fn what_is_about_a_refused_rule_goes_with_it() {
    let (mut server, mut rani, mut dewi) = company();
    rani.cut();
    let mut new = plan("Ditolak");
    new.home = RuleHome::Project(ProjectId(STORE));
    new.trigger = Trigger::Late;
    let id = rani.make_rule(&new);
    rani.act(|it| it.switch_rule(id, false)).expect("a change");
    rani.say(GENERAL, "halo");
    server.archive_project(STORE, true);
    rani.settle(&mut server);
    assert!(rani.root.rule(id).is_none() && rani.waiting().is_empty());
    assert_eq!(rani.refused.len(), 1);
    assert!(rani.refused[0].is_worth_telling());
    assert_eq!(server.texts(GENERAL), ["halo"]);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
}

/// Somebody else makes the same tag first, so the plan means theirs.
#[test]
fn a_rule_goes_after_a_tag_that_became_another_one() {
    let (mut server, mut rani, mut dewi) = company();
    rani.cut();
    let tag = rani.act(|it| it.tag_named("mendesak")).expect("a tag");
    let mut new = plan("Beri label");
    new.home = RuleHome::Project(ProjectId(STORE));
    new.trigger = Trigger::Tagged(tag);
    new.deeds = vec![Deed::Tag(tag)];
    let id = rani.make_rule(&new);
    let theirs = dewi.act(|it| it.tag_named("Mendesak")).expect("a tag");
    let task = dewi.plan("Hitung");
    dewi.act(|it| it.set_tagged(task, theirs, true));
    dewi.settle(&mut server);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!((rani.refused.len(), theirs == tag), (0, false));
    let plan = &dewi.rule(id).plan;
    assert_eq!(plan.trigger, Trigger::Tagged(theirs));
    assert_eq!(plan.deeds, [Deed::Tag(theirs)]);
}

/// The same for a chat, and what is refused takes the rules in it along.
#[test]
fn a_plan_tells_which_chats_it_names() {
    let (_, rani, _, id) = with_rule();
    let plan = rani.replica.base.rules[&wired(id)].plan.clone();
    let mut command = Command::CreateRule {
        id: wired(id),
        plan,
    };
    let (from, to) = (server::conversation(GENERAL), server::conversation(MONEY));
    assert_eq!(rules::chats_in(&command), [from, from]);
    let turn = |command: &mut Command| {
        rules::turn_name(command, rules::Name::Chat(from), rules::Name::Chat(to))
    };
    assert!(turn(&mut command) && !turn(&mut command), "once");
    assert_eq!(rules::chats_in(&command), [to, to]);
}

#[test]
fn what_this_version_does_not_know_is_neither_shown_nor_touched() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    let other = rani.make_rule(&plan("Lain"));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    server.replan(wired(id), |it| it.deeds.push(wire::RuleDeed::Unknown));
    rani.settle(&mut server);
    assert_eq!(rani.rule_names(), ["Lain"]);
    assert!(rani.root.rule(id).is_none());
    assert_eq!(rani.waiting(), []);
    rani.rename(other, "Lain sekali");
    rani.save();
    rani.restart();
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let rule = server.rule(wired(id)).expect("it stays");
    assert_eq!(
        (rule.plan.deeds.len(), rule.plan.name.as_str()),
        (2, "Catat stok")
    );
    for unknown in [
        |it: &mut wire::RulePlan| it.trigger = wire::RuleTrigger::Unknown,
        |it: &mut wire::RulePlan| {
            it.trigger = wire::RuleTrigger::Late;
            it.conditions = vec![wire::RuleCondition::Priority {
                priority: wire::Priority::Unknown,
            }];
        },
    ] {
        server.replan(wired(id), |it| it.deeds.truncate(1));
        server.replan(wired(id), unknown);
        rani.settle(&mut server);
        assert_eq!(rani.rule_names(), ["Lain sekali"]);
    }
    server.replan(wired(id), |it| it.conditions.clear());
    rani.settle(&mut server);
    assert_eq!(rani.rule_names().len(), 2, "it comes to light");
}

#[test]
fn a_rule_comes_and_goes_with_its_home() {
    let (mut server, mut rani, mut dewi) = company();
    let mut budi = Client::new(BUDI, &server);
    let mut hidden = plan("Rahasia");
    hidden.home = RuleHome::Channel(chat(MONEY));
    let id = rani.make_rule(&hidden);
    let all = &mut [&mut rani, &mut dewi, &mut budi];
    meet(&mut server, all);
    assert!(budi.root.rule(id).is_none());
    let change = dewi.rename(id, "Rahasia Dewi");
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);

    rani.act(|it| it.remove_person(chat(MONEY), MemberId(DEWI)));
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    assert!(dewi.root.rule(id).is_none() && dewi.rule_names().is_empty());
    assert!(!dewi.undo(change));
    for file in [&dewi.disk.0, &dewi.disk.1] {
        let file = String::from_utf8_lossy(file.as_deref().expect("a file"));
        assert!(!file.contains("Rahasia"), "nothing of it stays");
    }
    rani.act(|it| it.add_people(chat(MONEY), &[MemberId(DEWI)]));
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    assert_eq!(dewi.rule_names(), ["Rahasia Dewi"]);

    // To another home, where everybody sees it, and back.
    let to = |rani: &mut Client, home: u64| {
        let saved = rani.save_plan(id, |it| it.home = RuleHome::Channel(chat(home)));
        saved.expect("a fine plan").expect("a change")
    };
    let moved = to(&mut rani, GENERAL);
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    assert_eq!(budi.rule_names(), ["Rahasia Dewi"]);
    assert!(rani.undo(moved));
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    assert_eq!(budi.rule_names(), Vec::<&str>::new());
}

#[test]
fn nobody_makes_what_a_server_would_refuse() {
    let (mut server, mut rani, mut dewi) = company();
    let mut mine = plan("Pribadi");
    mine.home = RuleHome::Project(ProjectId(OWN));
    mine.trigger = Trigger::Late;
    let refused = rani.act(|it| it.make_rule(&mine));
    assert_eq!(refused.map(|it| it.0), Err(RuleProblem::NotAllowed));
    let mut far = plan("Jauh");
    far.deeds.push(says(LUNCH, "Makan"));
    let refused = rani.act(|it| it.make_rule(&far));
    assert_eq!(refused.map(|it| it.0), Err(RuleProblem::OutOfReach(1)));
    // What a colleague put there may stay.
    let id = dewi.make_rule(&far);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    rani.rename(id, "Jauh sekali");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.refused, []);
    assert_eq!(dewi.rule_names(), ["Jauh sekali"]);

    server.set_access(DEWI, wire::Access::Guest);
    dewi.settle(&mut server);
    assert!(dewi.root.rule(id).is_some(), "guests see them too");
    assert!(!dewi.root.can_make_rules(RuleHome::Channel(chat(GENERAL))));
    assert!(dewi.act(|it| it.switch_rule(id, false)).is_none());
    assert!(dewi.act(|it| it.delete_rule(id)).is_none());
    assert_eq!(dewi.waiting(), []);
}

#[test]
fn a_server_without_rules_gets_none() {
    at(0);
    let mut server = Server::with_goals();
    let mut rani = Client::new(RANI, &server);
    rani.settle(&mut server);
    let refused = rani.act(|it| it.make_rule(&plan("Semua")));
    assert_eq!(refused.map(|it| it.0), Err(RuleProblem::NotAllowed));
    assert!(!rani.root.can_make_rules(RuleHome::Channel(chat(GENERAL))));
}

/// Only the person with the private project knows its tags.
#[test]
fn a_rule_names_no_private_tag() {
    let (mut server, mut rani, mut dewi) = company();
    let own = rani.act(|it| it.create_task(&draft("Pajak", OWN)));
    let shared = rani.plan("Hitung");
    for (task, name) in [(own.expect("a task"), "rahasia"), (shared, "umum")] {
        rani.act(|it| {
            let tag = it.tag_named(name).expect("a tag");
            assert!(it.set_tagged(task, tag, true));
        });
        meet(&mut server, &mut [&mut rani, &mut dewi]);
    }
    let names: Vec<_> = rani.root.used_tags().iter().map(|it| &*it.name).collect();
    assert_eq!(names, ["rahasia", "umum"]);
    let offered: Vec<_> = rani.root.tags_for_rules().iter().map(|it| it.id).collect();
    let secret = rani.act(|it| it.tag_named("rahasia")).expect("it");
    let known = rani.act(|it| it.tag_named("umum")).expect("it");
    assert_eq!(offered, [known]);

    let mut fine = plan("Gudang");
    fine.home = RuleHome::Project(ProjectId(STORE));
    fine.trigger = Trigger::Late;
    let refused = |rani: &mut Client, change: &dyn Fn(&mut RulePlan)| {
        let mut plan = fine.clone();
        change(&mut plan);
        rani.act(|it| it.make_rule(&plan)).map(|it| it.0)
    };
    let by = refused(&mut rani, &|it| it.trigger = Trigger::Tagged(secret));
    assert_eq!(by, Err(RuleProblem::Mismatch));
    let by = refused(&mut rani, &|it| {
        it.conditions = vec![Condition::Tag(secret)];
    });
    assert_eq!(by, Err(RuleProblem::Mismatch));
    let by = refused(&mut rani, &|it| it.deeds.push(Deed::Tag(secret)));
    assert_eq!(by, Err(RuleProblem::OutOfReach(1)));
    assert!(refused(&mut rani, &|it| it.deeds.push(Deed::Tag(known))).is_ok());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.refused, []);
}

/// Each part is as the one who changed it wanted.
#[test]
fn an_edit_without_a_connection_keeps_what_a_colleague_changed_elsewhere() {
    for is_loaded_again in [false, true] {
        let (mut server, mut rani, mut dewi, id) = with_rule();
        rani.cut();
        rani.rename(id, "Nama Rani");
        let saved = rani.save_plan(id, |it| it.name = "Nama kedua".into());
        assert!(saved.is_ok());
        dewi.save_plan(id, |it| {
            it.name = "Nama Dewi".into();
            it.deeds[0] = says(GENERAL, "Teks Dewi");
        })
        .expect("a fine plan");
        dewi.settle(&mut server);
        if is_loaded_again {
            rani.load(&server);
        }
        rani.settle(&mut server);
        meet(&mut server, &mut [&mut rani, &mut dewi]);
        let plan = &dewi.rule(id).plan;
        assert_eq!(&*plan.name, "Nama kedua", "{is_loaded_again}");
        assert_eq!(plan.deeds, [says(GENERAL, "Teks Dewi")]);
        assert_eq!(rani.refused, []);
    }
}

#[test]
fn whoever_wakes_a_rule_too_late_changes_nothing() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    dewi.rename(id, "Milik Dewi");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let mut budi = Client::new(BUDI, &server);
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    server.set_access(DEWI, wire::Access::Guest);
    rani.settle(&mut server);
    budi.settle(&mut server);
    rani.cut();
    assert_eq!(rani.save_plan(id, |_| {}), Ok(None));
    assert_eq!(rani.waiting().len(), 1);
    budi.rename(id, "Milik Budi");
    budi.settle(&mut server);
    rani.settle(&mut server);
    meet(&mut server, &mut [&mut rani, &mut dewi, &mut budi]);
    let rule = server.rule(wired(id)).expect("it");
    assert_eq!(rule.plan.name, "Milik Budi");
    assert_eq!(rule.runs_as, server::member(BUDI));
}

/// A plan that nobody wrote must not go out.
#[test]
fn two_edits_that_make_no_sense_together_stay_apart() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    rani.cut();
    let store = RuleHome::Project(ProjectId(STORE));
    let saved = rani.save_plan(id, |it| (it.home, it.trigger) = (store, Trigger::Late));
    assert!(saved.is_ok());
    let by = Condition::Author(MemberId(RANI));
    let saved = dewi.save_plan(id, |it| it.conditions = vec![by]);
    assert!(saved.is_ok());
    dewi.settle(&mut server);
    rani.settle(&mut server);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let plan = &dewi.rule(id).plan;
    assert_eq!((plan.home, &plan.conditions[..]), (store, &[][..]));
    assert_eq!(rani.refused, []);
}

/// What an older version wrote has none of this, and loads everything again.
#[test]
fn a_file_from_before_rules_opens() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    rani.say(GENERAL, "halo");
    rani.settle(&mut server);
    let bytes = rani.disk.0.clone().expect("a file");
    let mut file: serde_json::Value = serde_json::from_slice(&bytes).expect("sound");
    assert_eq!(file["records"], wire::RECORDS);
    file["records"] = 9.into();
    let base = file["base"].as_array_mut().expect("a list");
    let count = base.len();
    base.retain(|it| it["record"] != "rule");
    assert_eq!(base.len(), count - 1);
    rani.disk.0 = Some(serde_json::to_vec(&file).expect("sound"));
    rani.restart();
    assert_eq!(rani.texts(GENERAL), ["halo"]);
    assert!(rani.root.rule(id).is_none() && rani.replica.needs_snapshot());
    rani.settle(&mut server);
    assert_eq!(rani.rule_names(), ["Catat stok"]);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
}

/// The same record in the copy and behind the screen means that nobody has to
/// look into it.
#[test]
fn a_rule_that_nobody_changed_is_shared() {
    let (mut server, mut rani, mut dewi, id) = with_rule();
    let other = rani.make_rule(&plan("Lain"));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let from = |client: &Client, id| {
        let from = client.rule(id).loaded.0.as_ref();
        std::sync::Arc::clone(&from.expect("it was written").0)
    };
    let before = (from(&dewi, id), from(&dewi, other));
    dewi.rename(id, "Baru");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(!std::sync::Arc::ptr_eq(&before.0, &from(&dewi, id)));
    assert!(std::sync::Arc::ptr_eq(&before.1, &from(&dewi, other)));
}
