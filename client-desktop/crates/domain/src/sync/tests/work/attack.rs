//! What somebody could still see, undo or miscount after things went another
//! way than they thought.

use super::{
    super::{
        draft,
        server::{BUDI, GENERAL, OWN, STORE},
    },
    *,
};
use crate::{FilePlace, NewFile, OnScreen, ProjectDraft, ProjectId, StageId};

const SHOP: ProjectId = ProjectId(STORE);
const PRIVATE: ProjectId = ProjectId(OWN);
const DOING: StageId = StageId(STORE * 10 + 1);

/// Two people and a task that both know, on a server with everything.
fn at_work(title: &str) -> (Server, Client, Client, TaskId) {
    at(0);
    let mut server = Server::with_talk();
    let mut rani = Client::new(RANI, &server);
    let mut dewi = Client::new(DEWI, &server);
    let task = rani.act(|it| it.create_task(&draft(title, STORE)));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    (server, rani, dewi, task.expect("made"))
}

fn both(server: &mut Server, one: &mut Client, other: &mut Client) {
    one.settle(server);
    other.settle(server);
    one.settle(server);
}

/// Neither the copy nor the file of the workspace holds one of the words.
fn holds_none(client: &mut Client, words: &[&str]) {
    client.save();
    let (copy, data) = client.disk.clone();
    for (file, bytes) in [("copy", copy), ("workspace", data)] {
        let bytes = bytes.expect("saved");
        for word in words {
            let is_there = bytes.windows(word.len()).any(|it| it == word.as_bytes());
            assert!(!is_there, "{word} is in the file of the {file}");
        }
    }
}

#[test]
fn a_task_that_became_private_leaves_no_history_and_no_latest_changes() {
    let (mut server, mut rani, mut dewi, task) = at_work("Hitung stok");
    rani.act(|it| it.rename_task(task, "Gaji pegawai"));
    rani.settle(&mut server);
    dewi.act(|it| it.look_at(vec![OnScreen::History(task), OnScreen::Overview(SHOP)]));
    dewi.settle(&mut server);
    assert!(dewi.root.past_of(task).is_some());
    let latest = dewi.root.latest_past(SHOP).expect("asked");
    assert!(latest.iter().any(|it| it.task == task));

    rani.act(|it| it.move_to_project(task, PRIVATE))
        .expect("ok");
    rani.settle(&mut server);
    dewi.stream(&server);
    assert!(dewi.receive());
    assert!(dewi.root.task(task).is_none());
    assert!(dewi.root.past_of(task).is_none());
    let latest = dewi.root.latest_past(SHOP).unwrap_or_default();
    assert!(latest.iter().all(|it| it.task != task), "{latest:?}");
}

#[test]
fn taking_back_two_changes_overwrites_nothing_that_someone_else_decided() {
    for order in [[1, 0], [0, 1]] {
        let (mut server, mut rani, mut dewi) = company();
        let mut changes = ["Jalan", "Dikerjakan"].map(|name| {
            let change = rani.act(|it| it.rename_stage(DOING, name));
            Some(change.expect("ok").expect("changed"))
        });
        meet(&mut server, [&mut rani, &mut dewi]);
        dewi.act(|it| it.rename_stage(DOING, "Proses")).expect("ok");
        dewi.settle(&mut server);
        // Rani does not know that yet.
        for ix in order {
            let change = changes[ix].take().expect("once");
            assert!(rani.act(|it| it.undo_setup(change)));
        }
        meet(&mut server, [&mut rani, &mut dewi]);
        let name = |it: &Client| it.root.stage(DOING).and_then(|it| it.name.clone());
        assert_eq!(name(&dewi).as_deref(), Some("Proses"), "{order:?}");
        assert_eq!(name(&rani), name(&dewi));
    }
}

#[test]
fn going_back_two_steps_on_a_task_overwrites_nothing_either() {
    let (mut server, mut rani, mut dewi) = company();
    let task = rani.act(|it| it.create_task(&draft("Hitung stok", STORE)));
    let task = task.expect("made");
    for to in ["Hitung rak", "Hitung gudang"] {
        rani.act(|it| it.rename_task(task, to));
    }
    meet(&mut server, [&mut rani, &mut dewi]);
    dewi.act(|it| it.rename_task(task, "Hitung toko"));
    dewi.settle(&mut server);
    for to in ["Hitung rak", "Hitung stok"] {
        rani.act(|it| it.rename_task(task, to));
    }
    meet(&mut server, [&mut rani, &mut dewi]);
    let shown = dewi.root.task(task).expect("it");
    assert_eq!(&*shown.title, "Hitung toko");
}

/// Without anybody else both go all the way back, also before the first of
/// them reached the server.
#[test]
fn taking_back_two_changes_goes_all_the_way_back() {
    for is_away in [true, false] {
        let (mut server, mut rani, mut dewi) = company();
        let before = rani.work();
        if is_away {
            rani.cut();
        }
        let changes = ["Jalan", "Dikerjakan"].map(|name| {
            let change = rani.act(|it| it.rename_stage(DOING, name));
            change.expect("ok").expect("changed")
        });
        if !is_away {
            meet(&mut server, [&mut rani, &mut dewi]);
        }
        for change in changes.into_iter().rev() {
            assert!(rani.act(|it| it.undo_setup(change)));
        }
        meet(&mut server, [&mut rani, &mut dewi]);
        assert_eq!(rani.work(), before);
    }
}

/// A guest worked on it, and then it moved to a project out of their sight.
#[test]
fn a_task_that_went_out_of_sight_leaves_no_words_behind() {
    at(0);
    let mut server = Server::with_talk();
    let (mut rani, mut budi) = (Client::new(RANI, &server), Client::new(BUDI, &server));
    let branch = ProjectDraft {
        name: "Cabang".into(),
        prefix: "CB".into(),
    };
    let branch = rani.act(|it| it.create_project(&branch)).expect("made");
    assert!(rani.act(|it| it.set_project_members(branch, true, &[])));
    let task = budi.act(|it| it.create_task(&draft("Gaji pegawai", STORE)));
    let task = task.expect("made");
    budi.act(|it| it.add_step(task, "Potongan utang"));
    let slip = NewFile::from_bytes("slip gaji.txt", *b"isi");
    budi.act(|it| it.attach_to_task(task, vec![slip]));
    budi.act(|it| it.answer_comment(task, None, "Naikkan sedikit"));
    budi.act(|it| it.look_at(vec![OnScreen::Task(task)]));
    both(&mut server, &mut budi, &mut rani);
    // All of it goes and could come back.
    let shown = budi.root.task(task).expect("it");
    let (step, file) = (shown.steps[0].id, shown.files[0].file.id);
    let comment = shown.comments[0].id;
    let step = budi.act(|it| it.delete_step(task, step)).expect("gone");
    budi.act(|it| it.remove_file(FilePlace::Task(task), file))
        .expect("gone");
    budi.act(|it| it.delete_comment(task, comment))
        .expect("gone");
    let deleted = budi.act(|it| it.delete_task(task)).expect("gone");
    both(&mut server, &mut budi, &mut rani);
    assert!(budi.act(|it| it.restore_task(&deleted)));
    budi.act(|it| it.look_at(Vec::new()));
    both(&mut server, &mut budi, &mut rani);

    rani.act(|it| it.move_to_project(task, branch)).expect("ok");
    both(&mut server, &mut rani, &mut budi);
    assert!(budi.root.task(task).is_none() && rani.root.task(task).is_some());
    let words = ["Gaji pegawai", "Potongan utang", "slip gaji", "Naikkan"];
    holds_none(&mut budi, &words);
    // An old notice still stands there, and makes nothing new.
    budi.act(|it| it.restore_step(&step));
    both(&mut server, &mut budi, &mut rani);
    assert!(budi.root.task(task).is_none());
    holds_none(&mut budi, &words);
}

#[test]
fn a_comment_that_went_and_came_back_counts_once_also_after_a_restart() {
    let (mut server, mut rani, _, task) = at_work("Hitung stok");
    for words in ["satu", "dua"] {
        rani.act(|it| it.answer_comment(task, None, words));
    }
    rani.act(|it| it.look_at(vec![OnScreen::Task(task)]));
    rani.settle(&mut server);
    let count = |it: &Client| it.root.task(task).expect("it").comment_count();
    assert_eq!(count(&rani), 2);
    let id = rani.root.task(task).expect("it").comments[0].id;
    rani.cut();

    let deleted = rani.act(|it| it.delete_comment(task, id)).expect("gone");
    assert_eq!(count(&rani), 1);
    let mut again = rani.clone();
    again.save();
    again.restart();
    assert_eq!(count(&again), 1, "gone, and started again");
    again.settle(&mut server.clone());
    assert_eq!(count(&again), 1, "the server knows");

    assert!(rani.act(|it| it.restore_comment(&deleted)));
    assert_eq!(count(&rani), 2);
    rani.save();
    rani.restart();
    assert_eq!(count(&rani), 2, "back, and started again");
    rani.settle(&mut server);
    assert_eq!(count(&rani), 2);
}

/// The same for somebody who deleted it before they knew, or wants it back.
#[test]
fn a_task_out_of_sight_leaves_no_words_when_its_end_is_refused() {
    at(0);
    let mut server = Server::with_work();
    let (mut rani, mut budi) = (Client::new(RANI, &server), Client::new(BUDI, &server));
    let branch = ProjectDraft {
        name: "Cabang".into(),
        prefix: "CB".into(),
    };
    let branch = rani.act(|it| it.create_project(&branch)).expect("made");
    assert!(rani.act(|it| it.set_project_members(branch, true, &[])));
    let tasks = ["Gaji pegawai", "Gaji direktur"]
        .map(|title| rani.act(|it| it.create_task(&draft(title, STORE))));
    let [early, late] = tasks.map(|it| it.expect("made"));
    both(&mut server, &mut rani, &mut budi);
    let deleted = budi.act(|it| it.delete_task(late)).expect("gone");
    assert!(budi.act(|it| it.restore_task(&deleted)));
    both(&mut server, &mut budi, &mut rani);
    for task in [early, late] {
        rani.act(|it| it.move_to_project(task, branch)).expect("ok");
    }
    rani.settle(&mut server);

    budi.act(|it| it.delete_task(early)).expect("still there");
    budi.settle(&mut server);
    assert_eq!(budi.refused.len(), 1);
    holds_none(&mut budi, &["Gaji"]);
    budi.act(|it| it.restore_task(&deleted));
    budi.settle(&mut server);
    assert!(budi.root.tasks.is_empty());
    holds_none(&mut budi, &["Gaji"]);
}

/// The backup that the server went back to may not have it.
#[test]
fn what_was_said_stays_in_sight_after_the_server_went_back() {
    let (mut server, mut rani, _, task) = at_work("Hitung stok");
    rani.act(|it| it.look_at(vec![OnScreen::Task(task)]));
    rani.settle(&mut server);
    let mut old = server.clone();
    old.epoch = inupm_protocol::Epoch::from_bytes([9; 16]);
    rani.act(|it| it.answer_comment(task, None, "sudah"));
    rani.say(GENERAL, "halo");
    // Both arrive, the answers never do.
    for _ in 0..2 {
        rani.save();
        rani.send();
        rani.reach(&mut server);
        rani.stream(&server);
        rani.receive();
    }
    rani.cut();
    rani.load(&old);
    let count = rani.root.task(task).expect("it").comment_count();
    assert_eq!(count, 1);
    assert_eq!(rani.texts(GENERAL), ["halo"]);
    rani.settle(&mut old);
    assert_eq!(rani.root.task(task).expect("it").comment_count(), 1);
}

/// Somebody else was first with the name, so the tag goes on as theirs.
#[test]
fn taking_back_the_name_of_a_tag_that_became_another_overwrites_nothing() {
    for is_late in [false, true] {
        let (mut server, mut rani, mut dewi) = company();
        let task = rani.act(|it| it.create_task(&draft("Hitung stok", STORE)));
        both(&mut server, &mut rani, &mut dewi);
        let theirs = dewi.act(|it| it.tag_named("rak")).expect("ok");
        dewi.act(|it| it.set_tagged(task.expect("made"), theirs, true));
        dewi.settle(&mut server);
        let own = rani.act(|it| it.tag_named("Rak")).expect("ok");
        rani.act(|it| it.set_tagged(task.expect("made"), own, true));
        let renamed = rani.act(|it| it.rename_tag(own, "Rak besar"));
        let renamed = renamed.expect("ok").expect("changed");
        rani.settle(&mut server);
        dewi.settle(&mut server);
        dewi.act(|it| it.rename_tag(theirs, "Rak kecil"))
            .expect("ok");
        dewi.settle(&mut server);
        if is_late {
            rani.settle(&mut server);
        }
        rani.act(|it| it.undo_tag_change(renamed));
        both(&mut server, &mut rani, &mut dewi);
        let name = |it: &Client| it.root.tag(theirs).map(|it| it.name.clone());
        assert_eq!(name(&dewi).as_deref(), Some("Rak kecil"), "{is_late}");
        assert_eq!(name(&rani), name(&dewi));
    }
}

#[test]
fn taking_back_a_move_leaves_where_someone_else_put_it_since() {
    for knows_it in [false, true] {
        let (mut server, mut rani, mut dewi) = company();
        let [west, east] = [("Barat", "BR"), ("Timur", "TM")].map(|(name, prefix)| {
            let project = ProjectDraft {
                name: name.into(),
                prefix: prefix.into(),
            };
            rani.act(|it| it.create_project(&project)).expect("made")
        });
        let task = rani.act(|it| it.create_task(&draft("Hitung stok", STORE)));
        let task = task.expect("made");
        meet(&mut server, [&mut rani, &mut dewi]);
        let moved = rani.act(|it| it.move_to_project(task, west)).expect("ok");
        meet(&mut server, [&mut rani, &mut dewi]);
        dewi.act(|it| it.move_to_project(task, east)).expect("ok");
        dewi.settle(&mut server);
        if knows_it {
            rani.settle(&mut server);
        }
        rani.act(|it| it.undo_place(&moved));
        meet(&mut server, [&mut rani, &mut dewi]);
        let project = |it: &Client| it.root.task(task).expect("it").project;
        assert_eq!((project(&dewi), project(&rani)), (east, east), "{knows_it}");
    }
}

#[test]
fn taking_back_a_part_leaves_what_someone_else_made_it_part_of() {
    for knows_it in [false, true] {
        let (mut server, mut rani, mut dewi) = company();
        let [task, one, other] = ["Hitung stok", "Gudang", "Toko"]
            .map(|title| rani.act(|it| it.create_task(&draft(title, STORE))))
            .map(|it| it.expect("made"));
        let put = rani.act(|it| it.set_parent(task, Some(one))).expect("ok");
        meet(&mut server, [&mut rani, &mut dewi]);
        dewi.act(|it| it.set_parent(task, Some(other))).expect("ok");
        dewi.settle(&mut server);
        if knows_it {
            rani.settle(&mut server);
        }
        rani.act(|it| it.undo_place(&put));
        meet(&mut server, [&mut rani, &mut dewi]);
        let whole = |it: &Client| it.root.parent_of(task).map(|it| it.id);
        assert_eq!((whole(&dewi), whole(&rani)), (Some(other), Some(other)));
    }
}
