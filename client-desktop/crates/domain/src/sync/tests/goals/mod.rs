//! Goals, against a server that follows sections 95 to 97 of the contract.

mod sharing;
mod undo;
mod walk;

use inupm_protocol as wire;
use wire::Command;

use super::{
    assert_converged, at,
    client::Client,
    draft,
    server::{BUDI, DEWI, GENERAL, OWN, RANI, STORE, Server},
};
use crate::{
    Amount, Goal, GoalId, GoalPlan, GoalProblem, GoalStatus, KeyResult, Measure, MemberId,
    MessageFilter, ProjectId, Quarter, Query, ResultId, SetupChange, Workspace, sync::UnsentPlace,
};

fn number(title: &str, to: i64) -> KeyResult {
    KeyResult {
        id: ResultId::NEW,
        title: title.into(),
        measure: Measure::Number {
            from: Amount::whole(0),
            to: Amount::whole(to),
            unit: "gudang".into(),
        },
    }
}

fn plan(title: &str) -> GoalPlan {
    GoalPlan {
        title: title.into(),
        owner: MemberId(RANI),
        quarter: Quarter {
            year: 2027,
            number: 1,
        },
        results: vec![number("Terhubung", 12), number("Dihitung", 6)],
        projects: Vec::new(),
        tasks: Vec::new(),
    }
}

impl Client {
    fn set_goal(&mut self, plan: GoalPlan) -> GoalId {
        let saved = self.act(|it| it.save_goal(None, plan));
        saved.expect("a fine plan").0
    }

    /// Changes a plan as the form does.
    fn replan(&mut self, id: GoalId, change: impl FnOnce(&mut GoalPlan)) -> SetupChange {
        let mut plan = self.goal(id).plan.clone();
        change(&mut plan);
        let saved = self.act(|it| it.save_goal(Some(id), plan));
        saved.expect("a fine plan").1.expect("a change")
    }

    fn check_in(&mut self, id: GoalId, note: &str, value: i64) -> SetupChange {
        let values = [(self.goal(id).plan.results[0].id, Amount::whole(value))];
        let said = self.act(|it| it.check_in(id, GoalStatus::AtRisk, note, &values));
        said.expect("it says something")
    }

    fn goal(&self, id: GoalId) -> &Goal {
        self.root.goal(id).expect("in sight")
    }

    fn title(&self, id: GoalId) -> &str {
        &self.goal(id).plan.title
    }

    fn notes(&self, id: GoalId) -> Vec<&str> {
        self.goal(id).check_ins().map(|it| &*it.note).collect()
    }

    /// Where the first result stands.
    fn stands(&self, id: GoalId) -> Option<Amount> {
        let goal = self.goal(id);
        goal.value(&goal.plan.results[0])
    }

    pub fn undo(&mut self, change: SetupChange) -> bool {
        self.act(|it| it.undo_setup(change))
    }

    pub fn kept_words(&self) -> Vec<(UnsentPlace, &str)> {
        let words = self.replica.unsent().iter();
        words.map(|it| (it.place, it.text.as_str())).collect()
    }
}

fn company() -> (Server, Client, Client) {
    at(0);
    let mut server = Server::with_goals();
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

fn with_goal() -> (Server, Client, Client, GoalId) {
    let (mut server, mut rani, mut dewi) = company();
    let id = rani.set_goal(plan("Semua gudang"));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    (server, rani, dewi, id)
}

fn wired(id: GoalId) -> wire::GoalId {
    id.on_wire().expect("made for a server")
}

#[test]
fn a_new_goal_reaches_everybody_with_its_tasks() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung stok");
    let mut new = plan("  Semua \n gudang ");
    (new.projects, new.tasks) = (vec![ProjectId(STORE)], vec![task]);
    let id = rani.set_goal(new);
    let [
        _,
        Command::CreateGoal {
            title,
            results,
            projects,
            ..
        },
        Command::LinkGoalTask {
            is_linked: true, ..
        },
    ] = &rani.waiting()[..]
    else {
        panic!("three commands: {:?}", rani.waiting());
    };
    assert_eq!((title.as_str(), projects.len()), ("Semua gudang", 1));
    assert!(results[0].id < results[1].id, "in the order of the form");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let plan = &dewi.goal(id).plan;
    assert_eq!(plan, &rani.goal(id).plan);
    assert_eq!(
        (&*plan.results[0].title, &*plan.results[1].title),
        ("Terhubung", "Dihitung")
    );
    assert_eq!((plan.tasks.len(), plan.projects.len()), (1, 1));
    let found = dewi
        .root
        .find_goals(&Query::new("gudang"), MessageFilter::default());
    assert!(!found.is_empty(), "the application finds it itself");

    rani.act(|it| it.delete_goal(id));
    assert!(matches!(
        rani.waiting()[..],
        [Command::DeleteGoal { goal }] if goal == wired(id)
    ));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert!(dewi.root.goal(id).is_none() && server.goal(id.0).is_none());
}

#[test]
fn a_change_says_only_what_differs() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    rani.replan(id, |it| it.title = "Tiga gudang".into());
    let [Command::ChangeGoal { change, .. }] = &rani.waiting()[..] else {
        panic!("one command: {:?}", rani.waiting());
    };
    let only_title = wire::GoalChange {
        title: Some("Tiga gudang".into()),
        ..wire::GoalChange::default()
    };
    assert_eq!(*change, only_title);

    at(1);
    dewi.replan(id, |it| {
        it.owner = MemberId(DEWI);
        it.results[1].title = "Dihitung ulang".into();
        it.results.push(number("Dicat", 3));
        it.projects.push(ProjectId(STORE));
    });
    let [Command::ChangeGoal { change, .. }] = &dewi.waiting()[..] else {
        panic!("one command: {:?}", dewi.waiting());
    };
    assert_eq!((change.results.len(), change.projects.len()), (2, 1));
    assert!(change.title.is_none() && change.without_results.is_empty());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let all = &rani.goal(id).plan;
    assert_eq!((&*all.title, all.owner), ("Tiga gudang", MemberId(DEWI)));
    let titles: Vec<_> = all.results.iter().map(|it| &*it.title).collect();
    assert_eq!(titles, ["Terhubung", "Dihitung ulang", "Dicat"]);

    // The same projects in another order are no change.
    let same = rani.goal(id).plan.clone();
    assert_eq!(rani.act(|it| it.save_goal(Some(id), same)), Ok((id, None)));
    assert_eq!(rani.waiting(), []);
}

#[test]
fn a_plan_keeps_tasks_that_the_reader_does_not_hold() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    let (gone, stays) = (rani.plan("Hilang"), rani.plan("Tetap"));
    rani.act(|it| {
        it.link_goal_task(id, gone, true).expect("a link");
        it.link_goal_task(id, stays, true).expect("a link");
    });
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let deleted = rani.act(|it| it.delete_task(gone)).expect("deleted");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    dewi.replan(id, |it| it.title = "Lain".into());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(server.goal(id.0).expect("it").tasks.len(), 2);
    assert_eq!(dewi.root.goal_task_count(dewi.goal(id)).1, 1);
    rani.act(|it| it.restore_task(&deleted));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.root.goal_task_count(dewi.goal(id)).1, 2);

    let own = rani.act(|it| it.create_task(&draft("Sendiri", OWN)));
    let own = own.expect("a task");
    assert!(rani.act(|it| it.link_goal_task(id, own, true)).is_none());
}

#[test]
fn what_people_say_is_the_same_for_everybody() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    rani.check_in(id, " Lambat ", 4);
    rani.settle(&mut server);
    at(1);
    dewi.settle(&mut server);
    let values = [(dewi.goal(id).plan.results[1].id, Amount::whole(0))];
    dewi.act(|it| it.check_in(id, GoalStatus::OnTrack, "", &values));
    let [Command::CheckInGoal { values, .. }] = &dewi.waiting()[..] else {
        panic!("one command: {:?}", dewi.waiting());
    };
    assert!(values.is_empty(), "nothing moved");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        assert_eq!(client.notes(id), ["", "Lambat"]);
        assert_eq!(client.goal(id).status(), Some(GoalStatus::OnTrack));
        assert_eq!(client.stands(id), Some(Amount::whole(4)));
    }
    let hers = rani.goal(id).check_ins().next().expect("it").id;
    assert!(rani.act(|it| it.delete_check_in(id, hers)).is_none());
    dewi.act(|it| it.delete_check_in(id, hers))
        .expect("her own");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.goal(id).status(), Some(GoalStatus::AtRisk));
}

/// Dewi's clock is late, and both speak within one minute.
#[test]
fn what_waits_is_the_newest_whatever_the_clocks_say() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    at(10);
    rani.check_in(id, "satu", 3);
    rani.check_in(id, "dua", 4);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    at(5);
    dewi.cut();
    dewi.check_in(id, "tiga", 7);
    let check = |client: &Client| {
        assert_eq!(client.notes(id), ["tiga", "dua", "satu"]);
        assert_eq!(client.stands(id), Some(Amount::whole(7)));
        let goal = client.goal(id);
        let (news, result) = (goal.check_ins().next(), goal.plan.results[0].id);
        let before = goal.values_before(news.expect("it").id, result);
        assert_eq!(before, Some(Amount::whole(4)));
    };
    check(&dewi);
    dewi.save();
    dewi.restart();
    check(&dewi);
    at(11);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    check(&dewi);
    check(&rani);

    // What was said while it waited is older for everybody.
    dewi.cut();
    dewi.check_in(id, "lima", 9);
    at(12);
    rani.check_in(id, "empat", 8);
    rani.settle(&mut server);
    dewi.reconnect(&mut server);
    dewi.stream(&server);
    assert!(dewi.receive());
    assert_eq!(dewi.notes(id)[..2], ["lima", "empat"]);
    at(13);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(rani.notes(id)[..2], ["lima", "empat"]);
}

#[test]
fn work_without_a_connection_arrives_on_top_of_what_others_did() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    rani.cut();
    rani.replan(id, |it| it.title = "Judul Rani".into());
    let task = rani.plan("Baru");
    rani.act(|it| it.link_goal_task(id, task, true));
    rani.check_in(id, "dari gudang", 5);
    let own = rani.set_goal(plan("Milik Rani"));
    rani.save();
    let before = rani.picture();
    rani.restart();
    assert_eq!(rani.picture(), before);

    dewi.replan(id, |it| {
        it.owner = MemberId(BUDI);
        it.results.remove(1);
    });
    dewi.settle(&mut server);
    rani.reconnect(&mut server);
    rani.stream(&server);
    assert!(rani.receive());
    let plan = &rani.goal(id).plan;
    assert_eq!((&*plan.title, plan.owner), ("Judul Rani", MemberId(BUDI)));
    assert_eq!((plan.results.len(), plan.tasks.len()), (1, 1));
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.title(own), "Milik Rani");
    assert_eq!(dewi.notes(id), ["dari gudang"]);
    assert_eq!(rani.kept_words(), []);
}

#[test]
fn words_that_were_not_taken_are_kept_once() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    rani.cut();
    rani.replan(id, |it| it.title = "Judul pertama".into());
    rani.replan(id, |it| it.title = "Judul kedua".into());
    rani.check_in(id, "catatan panjang", 5);
    rani.check_in(id, "", 6);
    dewi.act(|it| it.delete_goal(id));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    let goal = wired(id);
    let mut words = rani.kept_words();
    words.retain(|it| it.1 != "Judul pertama");
    assert_eq!(
        words,
        [
            (UnsentPlace::Goal { goal }, "Judul kedua"),
            (UnsentPlace::CheckIn { goal }, "catatan panjang"),
        ]
    );
}

#[test]
fn what_is_about_a_refused_goal_goes_with_it() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    rani.cut();
    let mut new = plan("Ditolak");
    (new.owner, new.tasks) = (MemberId(DEWI), vec![task]);
    let id = rani.set_goal(new);
    rani.replan(id, |it| it.title = "Tetap ditolak".into());
    rani.check_in(id, "sudah jalan", 2);
    rani.say(GENERAL, "halo");
    server.set_access(DEWI, wire::Access::Guest);
    rani.settle(&mut server);
    assert!(rani.root.goal(id).is_none() && rani.waiting().is_empty());
    assert_eq!(rani.refused.len(), 1);
    assert!(rani.refused[0].is_worth_telling());
    let goal = wired(id);
    assert_eq!(
        rani.kept_words(),
        [
            (UnsentPlace::Goal { goal }, "Tetap ditolak"),
            (UnsentPlace::CheckIn { goal }, "sudah jalan"),
        ]
    );
    assert_eq!(server.texts(GENERAL), ["halo"]);
    let mut other = plan("Lain");
    other.owner = MemberId(DEWI);
    let owner = rani.act(|it| it.save_goal(None, other));
    assert_eq!(owner, Err(GoalProblem::WrongOwner));
}

/// The task never reached the server, so nothing can count it.
#[test]
fn a_refused_task_goes_out_of_a_goal() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    rani.cut();
    let task = rani.plan("Ditolak");
    let mut new = plan("Dengan tugas");
    new.tasks = vec![task];
    let other = rani.set_goal(new);
    rani.act(|it| it.link_goal_task(id, task, true));
    server.archive_project(STORE, true);
    rani.settle(&mut server);
    assert!(rani.root.task(task).is_none());
    meet(&mut server, &mut [&mut rani, &mut dewi]);
    assert_eq!(dewi.goal(other).plan.tasks, []);
    assert_eq!(dewi.goal(id).plan.tasks, []);
}

#[test]
fn a_server_without_goals_gets_none() {
    at(0);
    let mut server = Server::with_docs();
    let mut rani = Client::new(RANI, &server);
    rani.settle(&mut server);
    let refused = rani.act(|it| it.save_goal(None, plan("Semua")));
    assert_eq!(refused, Err(GoalProblem::NotAllowed));
    assert!(!rani.root.can_set_goals());
}

/// What an older version wrote has none of this, and loads everything again.
#[test]
fn a_file_from_before_goals_opens() {
    let (mut server, mut rani, mut dewi, id) = with_goal();
    rani.say(GENERAL, "halo");
    rani.settle(&mut server);
    rani.save();
    let bytes = rani.disk.0.clone().expect("a file");
    let text = String::from_utf8(bytes).expect("text");
    let current = format!("\"records\":{}", wire::RECORDS);
    assert!(text.contains(&current), "{}", &text[..200]);
    let mut file: serde_json::Value = serde_json::from_str(&text).expect("sound");
    file["records"] = 8.into();
    let base = file["base"].as_array_mut().expect("a list");
    let count = base.len();
    base.retain(|it| it["record"] != "goal");
    assert_eq!(base.len(), count - 1);
    rani.disk.0 = Some(serde_json::to_vec(&file).expect("sound"));
    rani.restart();
    assert_eq!(rani.texts(GENERAL), ["halo"]);
    assert!(rani.root.goal(id).is_none() && rani.replica.needs_snapshot());
    rani.settle(&mut server);
    assert_eq!(rani.title(id), "Semua gudang");
    meet(&mut server, &mut [&mut rani, &mut dewi]);
}
