//! What broke when someone tried to break it, each case once.

use super::*;

#[test]
fn a_task_that_left_twice_still_returns() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung stok");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    // Both delete it at once, and Dewi takes that back.
    let deleted = rani.act(|it| it.delete_task(task)).expect("it was there");
    let hers = dewi.act(|it| it.delete_task(task)).expect("it was there");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.act(|it| it.restore_task(&hers));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    assert_eq!(rani.titles(), ["Hitung stok"]);
    dewi.act(|it| it.delete_task(task));
    dewi.settle(&mut server);
    rani.settle(&mut server);
    assert_eq!(rani.titles(), [""; 0]);

    assert!(rani.act(|it| it.restore_task(&deleted)));
    assert_eq!(rani.titles(), ["Hitung stok"]);
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(dewi.titles(), ["Hitung stok"]);
    assert_converged(&server, &[&rani, &dewi]);
}

fn priority(client: &Client, task: TaskId) -> Priority {
    client.root.task(task).expect("it is there").priority
}

fn with_a_task() -> (Server, Client, Client, TaskId) {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.plan("Hitung stok");
    rani.settle(&mut server);
    dewi.settle(&mut server);
    (server, rani, dewi, task)
}

#[test]
fn a_change_taken_back_while_away_leaves_the_one_of_someone_else() {
    let (mut server, mut rani, mut dewi, task) = with_a_task();
    rani.cut();
    rani.act(|it| it.set_task_priority(task, Priority::Urgent));
    rani.act(|it| it.set_task_priority(task, Priority::Normal));
    rani.save();
    dewi.act(|it| it.set_task_priority(task, Priority::High));
    dewi.settle(&mut server);

    rani.restart();
    rani.connect(&server);
    rani.stream(&server);
    assert!(rani.receive());
    assert_eq!(priority(&rani, task), Priority::High);
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(priority(&dewi, task), Priority::High);
    assert_converged(&server, &[&rani, &dewi]);
}

#[test]
fn a_change_done_again_after_that_counts() {
    let (mut server, mut rani, mut dewi, task) = with_a_task();
    rani.cut();
    for to in [Priority::Urgent, Priority::Normal, Priority::Urgent] {
        rani.act(|it| it.set_task_priority(task, to));
    }
    dewi.act(|it| it.set_task_priority(task, Priority::High));
    dewi.settle(&mut server);
    rani.connect(&server);
    rani.stream(&server);
    assert!(rani.receive());
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(priority(&rani, task), Priority::Urgent);
    assert_converged(&server, &[&rani, &dewi]);
}

#[test]
fn taking_back_goes_to_what_someone_else_wrote_below_it() {
    let (mut server, mut rani, mut dewi, task) = with_a_task();
    dewi.act(|it| it.set_task_priority(task, Priority::High));
    dewi.settle(&mut server);
    rani.act(|it| it.set_task_priority(task, Priority::Urgent));
    rani.stream(&server);
    assert!(rani.receive());
    assert_eq!(priority(&rani, task), Priority::Urgent);
    rani.settle(&mut server);
    rani.act(|it| it.set_task_priority(task, Priority::Normal));
    assert_eq!(priority(&rani, task), Priority::High);
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(priority(&dewi, task), Priority::High);
    assert_converged(&server, &[&rani, &dewi]);
}

/// The clock of a computer can say anything.
#[test]
fn a_clock_from_another_century_changes_no_order() {
    let (mut server, mut rani, mut dewi) = company();
    let years = 365 * 24 * 60;
    for (ix, year) in [-60, 300, -30, 0, 100_000, 0].into_iter().enumerate() {
        at(year * years);
        rani.say(GENERAL, &format!("Rani {ix}"));
        rani.plan(&format!("Tugas {ix}"));
        rani.save();
        rani.restart();
        rani.settle(&mut server);
        dewi.settle(&mut server);
        at(-year * years);
        dewi.say(GENERAL, &format!("Dewi {ix}"));
        dewi.settle(&mut server);
        rani.settle(&mut server);
    }
    let wanted: Vec<_> = (0..6)
        .flat_map(|ix| [format!("Rani {ix}"), format!("Dewi {ix}")])
        .collect();
    assert_eq!(rani.texts(GENERAL), wanted);
    assert_eq!(rani.titles().len(), 6);
    assert_converged(&server, &[&rani, &dewi]);
}

/// Far more than the bin and the memory of changes hold.
#[test]
fn a_long_time_away_with_much_work_arrives_whole() {
    let (mut server, mut rani, mut dewi) = company();
    rani.cut();
    let tasks: Vec<_> = rani.act(|it| {
        let titles = (0..700).map(|ix| draft(&format!("Tugas {ix}"), STORE));
        titles.filter_map(|draft| it.create_task(&draft)).collect()
    });
    rani.act(|it| {
        for task in &tasks {
            it.set_task_priority(*task, Priority::Urgent);
        }
    });
    rani.act(|it| {
        for task in &tasks[..500] {
            it.delete_task(*task);
        }
    });
    rani.say(GENERAL, &"a".repeat(19_000));
    rani.save();
    rani.restart();
    rani.settle(&mut server);
    dewi.settle(&mut server);
    assert_eq!(server.titles().len(), 200);
    assert_eq!(rani.refused, []);
    assert_converged(&server, &[&rani, &dewi]);
}

/// Restores the sample, or imports a file from before there was a server.
#[test]
fn other_data_leaves_the_workspace_of_the_server_in_reach() {
    let (mut server, mut rani, mut dewi) = company();
    let shared = crate::WorkspaceId(COMPANY);
    let imports: [fn(Workspace) -> Workspace; 2] = [Workspace::with_fresh_sample, |now| {
        now.succeeded_by(mock::workspace())
    }];
    for (ix, import) in imports.into_iter().enumerate() {
        rani.say(GENERAL, &format!("sebelum {ix}"));
        rani.settle(&mut server);
        let sent = server.commands_seen();
        rani.root = import(rani.root.clone());
        rani.notice();
        assert!(rani.replica.is_attached(&rani.root));
        assert_eq!(rani.replica.waiting(), 0);
        rani.settle(&mut server);
        assert_eq!(server.commands_seen(), sent);

        dewi.say(GENERAL, &format!("sementara {ix}"));
        dewi.settle(&mut server);
        rani.settle(&mut server);
        assert!(rani.root.workspaces().iter().any(|it| it.id == shared));
        assert!(rani.root.switch_workspace(shared));
        rani.say(GENERAL, &format!("sesudah {ix}"));
        rani.settle(&mut server);
        dewi.settle(&mut server);
        assert_converged(&server, &[&rani, &dewi]);
    }
}

/// The file can hold that same workspace as it was some time ago.
#[test]
fn an_older_export_does_not_come_before_what_is_known_now() {
    let (mut server, mut rani, dewi) = company();
    rani.say(GENERAL, "satu");
    rani.settle(&mut server);
    let mut old = rani.root.clone();
    old.link = None;
    rani.say(GENERAL, "dua");
    rani.settle(&mut server);
    let sent = server.commands_seen();

    rani.root = rani.root.succeeded_by(old);
    assert_eq!(rani.root.id, crate::WorkspaceId(COMPANY));
    assert_eq!(rani.texts(GENERAL), ["satu", "dua"]);
    rani.notice();
    rani.settle(&mut server);
    assert_eq!(server.commands_seen(), sent);
    assert_eq!(server.texts(GENERAL).len(), 2);
    drop(dewi);
}

/// What someone did in it would go nowhere.
#[test]
fn a_workspace_of_a_server_is_not_opened_where_there_is_none() {
    let (_, rani, _) = company();
    let mut file = rani.root.clone();
    file.link = None;
    let next = mock::workspace().succeeded_by(file.clone());
    assert!(!next.is_on_server());

    file.parked.clear();
    let next = mock::workspace().succeeded_by(file);
    assert!(!next.is_on_server());
    assert!(!next.is_signed_in());
}
