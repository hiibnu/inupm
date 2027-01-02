//! Two people at once, one after the other in both orders where that matters.

use inupm_protocol::{Command, RefusalReason};

use super::{
    super::{
        super::{Replica, UnsentPlace},
        draft,
        server::{BUDI, GENERAL, OWN, STORE},
    },
    *,
};
use crate::{
    Amount, FieldKind, FieldValue, GoalStatus, MemberId, NameProblem, Priority, ProjectDraft,
    ProjectFacts, ProjectId, Relation, StageId, TaskStatus, Workspace,
};

const SHOP: ProjectId = ProjectId(STORE);
const PRIVATE: ProjectId = ProjectId(OWN);

/// The first status for work that goes on.
const DOING: StageId = StageId(STORE * 10 + 1);

fn plan(client: &mut Client, title: &str) -> TaskId {
    let task = client.act(|it| it.create_task(&draft(title, STORE)));
    task.expect("a task")
}

/// A task that both know.
fn shared(server: &mut Server, rani: &mut Client, dewi: &mut Client, title: &str) -> TaskId {
    let task = plan(rani, title);
    meet(server, [rani, dewi]);
    task
}

fn put_tag(client: &mut Client, task: TaskId, name: &str) {
    let tag = client.act(|it| it.tag_named(name)).expect("a good name");
    assert!(client.act(|it| it.set_tagged(task, tag, true)));
}

fn tags(client: &Client, task: TaskId) -> Vec<String> {
    let data = &client.root;
    let tags = data.tags_on(data.task(task).expect("it is there"));
    let tags = tags.into_iter().filter_map(|it| data.tag(it));
    tags.map(|it| it.name.to_string()).collect()
}

fn key(client: &Client, task: TaskId) -> String {
    let task = client.root.task(task).expect("it is there");
    task.key.to_string()
}

fn stage_names(data: &Workspace) -> Vec<String> {
    let stages = data.stages(SHOP).filter_map(|it| it.name.as_deref());
    stages.map(str::to_owned).collect()
}

// Two people at once

#[test]
fn what_two_people_say_about_a_project_is_kept_from_both() {
    let (mut server, mut rani, mut dewi) = company();
    let change = |client: &mut Client, change: &dyn Fn(&mut ProjectFacts)| {
        let mut facts = client.root.project(SHOP).expect("it").facts.clone();
        change(&mut facts);
        assert!(client.act(|it| it.set_project_facts(SHOP, facts)));
    };
    change(&mut rani, &|it| it.client = "PT Sumber".into());
    change(&mut rani, &|it| it.deadline = Some(120));
    change(&mut dewi, &|it| it.health = Some(GoalStatus::AtRisk));
    change(&mut dewi, &|it| it.category = "Situs web".into());
    meet(&mut server, [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        let facts = &client.root.project(SHOP).expect("it").facts;
        assert_eq!(&*facts.client, "PT Sumber");
        assert_eq!(&*facts.category, "Situs web");
        assert_eq!(
            (facts.deadline, facts.health),
            (Some(120), Some(GoalStatus::AtRisk))
        );
    }

    // All of it can be taken away again.
    change(&mut dewi, &|it| *it = ProjectFacts::default());
    meet(&mut server, [&mut rani, &mut dewi]);
    let facts = &rani.root.project(SHOP).expect("it").facts;
    assert_eq!(*facts, ProjectFacts::default());
    assert_eq!(rani.refused.len() + dewi.refused.len(), 0);
}

#[test]
fn two_people_who_make_the_same_tag_end_with_one() {
    let (mut server, mut rani, mut dewi) = company();
    let one = plan(&mut rani, "Susun rak");
    let two = plan(&mut dewi, "Beli rak");
    put_tag(&mut rani, one, "rak");
    put_tag(&mut dewi, two, "Rak");
    let lost = dewi.root.task(two).expect("it").tags[0];
    // It goes on being used before the answer is there.
    let three = plan(&mut dewi, "Cat rak");
    assert!(dewi.act(|it| it.set_tagged(three, lost, true)));

    meet(&mut server, [&mut rani, &mut dewi]);
    for client in [&rani, &dewi] {
        for task in [one, two, three] {
            assert_eq!(tags(client, task), ["rak"]);
        }
    }
    // What this device still calls by the old ID, such as a filter.
    let kept = dewi.root.task(one).expect("it").tags[0];
    assert_ne!(kept, lost);
    assert_eq!(dewi.root.living_tags(&[lost]), [kept]);
    dewi.save();
    dewi.restart();
    assert_eq!(dewi.root.living_tags(&[lost]), [kept]);
}

#[test]
fn a_status_is_deleted_while_someone_uses_it() {
    for is_used_first in [true, false] {
        let (mut server, mut rani, mut dewi) = company();
        let task = shared(&mut server, &mut rani, &mut dewi, "Hitung stok");
        let first = rani.root.task(task).expect("it").stage;
        rani.act(|it| it.delete_stage(DOING, StageId(STORE * 10 + 2)));
        dewi.act(|it| it.set_task_stage(task, DOING));
        if is_used_first {
            dewi.settle(&mut server);
        }
        rani.settle(&mut server);
        meet(&mut server, [&mut dewi, &mut rani]);
        let stage = rani.root.task(task).expect("it").stage;
        if is_used_first {
            assert_eq!(stage, StageId(STORE * 10 + 2));
        } else {
            assert_eq!(stage, first);
            assert_eq!(dewi.refused[0].reason, RefusalReason::Unavailable);
        }
    }
}

#[test]
fn the_last_status_for_new_work_stays() {
    let (mut server, mut rani, mut dewi) = company();
    let new = rani.act(|it| it.add_stage(SHOP, "Ide", TaskStatus::NotStarted));
    let (new, old) = (new.expect("a status"), StageId(STORE * 10));
    meet(&mut server, [&mut rani, &mut dewi]);
    assert!(rani.act(|it| it.delete_stage(old, new)).is_some());
    assert!(dewi.act(|it| it.delete_stage(new, old)).is_some());
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(dewi.refused.len(), 1);
    for client in [&rani, &dewi] {
        assert!(client.root.is_stage_live(new) && !client.root.is_stage_live(old));
    }
}

#[test]
fn a_tag_is_merged_while_someone_puts_it_on_a_task() {
    for is_merged_first in [true, false] {
        let (mut server, mut rani, mut dewi) = company();
        let (one, two) = (plan(&mut rani, "Susun rak"), plan(&mut rani, "Beli kasir"));
        put_tag(&mut rani, one, "rak");
        put_tag(&mut rani, two, "toko");
        meet(&mut server, [&mut rani, &mut dewi]);
        let tag = |client: &Client, task| client.root.task(task).expect("it").tags[0];
        let (from, into) = (tag(&rani, one), tag(&rani, two));
        let three = plan(&mut dewi, "Cat dinding");
        dewi.act(|it| it.set_tagged(three, from, true));
        let merged = rani.act(|it| it.merge_tags(from, into)).expect("merged");
        if is_merged_first {
            rani.settle(&mut server);
        }
        dewi.settle(&mut server);
        meet(&mut server, [&mut rani, &mut dewi]);
        assert_eq!(tags(&rani, three), ["toko"]);
        // Taking it back brings the old name to both tasks.
        assert!(rani.act(|it| it.undo_tag_change(merged)));
        meet(&mut server, [&mut rani, &mut dewi]);
        assert_eq!(tags(&dewi, three), ["rak"]);
        assert_eq!(tags(&dewi, one), ["rak"]);
        assert_eq!(tags(&dewi, two), ["toko"]);
    }
}

#[test]
fn two_halves_of_a_circle_do_not_close_it() {
    let (mut server, mut rani, mut dewi) = company();
    let (one, two) = (plan(&mut rani, "Cat"), plan(&mut rani, "Rak"));
    let three = plan(&mut rani, "Lampu");
    let wait = Some(Relation::BlockedBy);
    assert!(rani.act(|it| it.set_relation(one, two, wait)).is_ok());
    meet(&mut server, [&mut rani, &mut dewi]);
    assert!(rani.act(|it| it.set_relation(two, three, wait)).is_ok());
    assert!(dewi.act(|it| it.set_relation(three, one, wait)).is_ok());
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(dewi.refused.len(), 1);
    assert_eq!(dewi.root.relation(two, three), wait);
    assert_eq!(dewi.root.relation(three, one), None);
}

#[test]
fn a_task_moves_while_someone_edits_it() {
    for is_moved_first in [true, false] {
        let (mut server, mut rani, mut dewi) = company();
        let project = ProjectDraft {
            name: "Kasir".into(),
            prefix: "KS".into(),
        };
        let project = rani.act(|it| it.create_project(&project)).expect("made");
        let task = shared(&mut server, &mut rani, &mut dewi, "Hitung stok");
        rani.act(|it| it.move_to_project(task, project))
            .expect("moved");
        dewi.act(|it| it.rename_task(task, "Hitung kas"));
        dewi.act(|it| it.add_step(task, "Buka laci"));
        if is_moved_first {
            rani.settle(&mut server);
        }
        dewi.settle(&mut server);
        meet(&mut server, [&mut rani, &mut dewi]);
        for client in [&rani, &dewi] {
            let shown = client.root.task(task).expect("it");
            assert_eq!((&*shown.title, &*shown.key), ("Hitung kas", "KS-1"));
            assert_eq!(steps(client, task), ["Buka laci"]);
        }
        assert!(dewi.refused.is_empty() && rani.refused.is_empty());
    }
}

#[test]
fn two_people_sort_the_steps_of_a_task() {
    let (mut server, mut rani, mut dewi) = company();
    let task = plan(&mut rani, "Hitung stok");
    for text in ["a", "b", "c", "d", "e"] {
        rani.act(|it| it.add_step(task, text));
    }
    meet(&mut server, [&mut rani, &mut dewi]);
    let ids: Vec<_> = rani.root.task(task).expect("it").steps.clone();
    let id = |ix: usize| ids[ix].id;
    let moved = rani.act(|it| it.move_step(task, id(4), Some(id(0))));
    dewi.act(|it| it.move_step(task, id(0), Some(id(3))))
        .expect("moved");
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(steps(&rani, task), ["e", "b", "c", "a", "d"]);
    // Only the own move is taken back.
    assert!(rani.act(|it| it.undo_step_move(&moved.expect("moved"))));
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(steps(&dewi, task), ["b", "c", "a", "d", "e"]);
}

#[test]
fn a_task_becomes_a_part_while_it_gets_one() {
    for is_part_first in [true, false] {
        let (mut server, mut rani, mut dewi) = company();
        let whole = plan(&mut rani, "Buka toko");
        let task = shared(&mut server, &mut rani, &mut dewi, "Hitung stok");
        assert!(rani.act(|it| it.set_parent(task, Some(whole))).is_some());
        let part = dewi
            .act(|it| it.create_subtask(task, "Rak A"))
            .expect("made");
        if is_part_first {
            rani.settle(&mut server);
            meet(&mut server, [&mut dewi, &mut rani]);
            assert!(dewi.root.task(part).is_none());
            assert_eq!(dewi.replica.unsent()[0].text, "Rak A");
            assert_eq!(rani.root.parent_of(task).map(|it| it.id), Some(whole));
        } else {
            meet(&mut server, [&mut dewi, &mut rani]);
            assert_eq!(rani.refused.len(), 1);
            assert_eq!(rani.root.parent_of(part).map(|it| it.id), Some(task));
            assert!(rani.root.parent_of(task).is_none());
        }
    }
}

#[test]
fn two_new_tasks_never_get_one_number() {
    let (mut server, mut rani, mut dewi) = company();
    let (one, two) = (plan(&mut rani, "Hitung stok"), plan(&mut dewi, "Buka laci"));
    assert_eq!(key(&rani, one), key(&dewi, two));
    meet(&mut server, [&mut dewi, &mut rani]);
    for client in [&rani, &dewi] {
        assert_eq!(
            (key(client, one), key(client, two)),
            ("GD-2".into(), "GD-1".into())
        );
    }
}

#[test]
fn different_fields_both_stay_and_the_last_of_the_same_wins() {
    let (mut server, mut rani, mut dewi) = company();
    let task = plan(&mut rani, "Hitung stok");
    let field = |client: &mut Client, name: &str| {
        let made = client.act(|it| it.add_field(SHOP, name, FieldKind::Number));
        made.expect("a field")
    };
    let (price, count) = (field(&mut rani, "Harga"), field(&mut rani, "Jumlah"));
    meet(&mut server, [&mut rani, &mut dewi]);
    let number = |it| Some(FieldValue::Number(Amount::whole(it)));
    assert!(rani.act(|it| it.set_task_field(task, price, number(5))));
    assert!(dewi.act(|it| it.set_task_field(task, count, number(7))));
    assert!(dewi.act(|it| it.set_task_field(task, price, number(9))));
    rani.settle(&mut server);
    meet(&mut server, [&mut dewi, &mut rani]);
    let shown = rani.root.task(task).expect("it");
    let value = |field| rani.root.field_value(shown, field).cloned();
    assert_eq!((value(price), value(count)), (number(9), number(7)));
}

// Undo

#[test]
fn undo_never_overwrites_what_someone_else_decided_since() {
    for knows_it in [true, false] {
        let (mut server, mut rani, mut dewi) = company();
        let task = plan(&mut rani, "Hitung stok");
        rani.act(|it| it.add_step(task, "Rak A"));
        put_tag(&mut rani, task, "rak");
        let other = shared(&mut server, &mut rani, &mut dewi, "Beli rak");
        let tag = rani.root.task(task).expect("it").tags[0];

        let stage = rani.act(|it| it.rename_stage(DOING, "Jalan"));
        let color = rani.act(|it| it.recolor_tag(tag, 9)).expect("changed");
        let name = rani.act(|it| it.rename_tag(tag, "Rak besar"));
        let relation = rani.act(|it| it.set_relation(task, other, Some(Relation::Related)));
        meet(&mut server, [&mut rani, &mut dewi]);

        assert!(dewi.act(|it| it.rename_stage(DOING, "Proses")).is_ok());
        assert!(dewi.act(|it| it.recolor_tag(tag, 4)).is_some());
        assert!(dewi.act(|it| it.rename_tag(tag, "Rak kecil")).is_ok());
        let turned = dewi.act(|it| it.set_relation(task, other, Some(Relation::Blocks)));
        assert!(turned.is_ok());
        dewi.settle(&mut server);
        if knows_it {
            rani.settle(&mut server);
        }

        rani.act(|it| it.undo_tag_change(name.expect("ok").expect("changed")));
        rani.act(|it| it.undo_setup(stage.expect("ok").expect("changed")));
        rani.act(|it| _ = it.undo_relation(relation.expect("changed")));
        rani.act(|it| it.undo_tag_change(color));
        meet(&mut server, [&mut rani, &mut dewi]);

        let shown = rani.root.tag(tag).expect("it");
        assert_eq!((&*shown.name, shown.color), ("Rak kecil", 4));
        assert_eq!(stage_names(&rani.root), ["Proses"]);
        assert_eq!(rani.root.relation(task, other), Some(Relation::Blocks));
        assert_eq!(rani.refused.len(), 0);
    }
}

#[test]
fn taking_back_behind_other_work_does_not_undo_what_someone_else_decided_either() {
    let (mut server, mut rani, mut dewi) = company();
    let task = plan(&mut rani, "Hitung stok");
    rani.act(|it| it.set_task_priority(task, Priority::High));
    rani.settle(&mut server);
    dewi.settle(&mut server);
    dewi.act(|it| it.set_task_priority(task, Priority::Urgent));
    dewi.settle(&mut server);
    // The news comes while something else is on its way.
    rani.say(GENERAL, "sebentar");
    rani.act(|it| it.set_task_priority(task, Priority::Normal));
    rani.stream(&server);
    assert!(rani.receive());
    rani.settle(&mut server);
    let shown = rani.root.task(task).expect("it is there");
    assert_eq!(shown.priority, Priority::Urgent);
}

#[test]
fn undo_in_either_order_ends_where_it_began() {
    for is_newest_first in [true, false] {
        let (mut server, mut rani, mut dewi) = company();
        let task = shared(&mut server, &mut rani, &mut dewi, "Hitung stok");
        rani.act(|it| it.set_task_stage(task, DOING));
        meet(&mut server, [&mut rani, &mut dewi]);
        let before = rani.work();
        let review = StageId(STORE * 10 + 2);
        let first = rani.act(|it| it.rename_stage(DOING, "Jalan"));
        let first = first.expect("ok").expect("changed");
        let second = rani
            .act(|it| it.delete_stage(DOING, review))
            .expect("deleted");
        meet(&mut server, [&mut rani, &mut dewi]);
        let order = if is_newest_first {
            [second, first]
        } else {
            [first, second]
        };
        for change in order {
            assert!(rani.act(|it| it.undo_setup(change)));
        }
        meet(&mut server, [&mut rani, &mut dewi]);
        assert_eq!(rani.work(), before);
    }
}

#[test]
fn a_status_that_returns_leaves_those_that_moved_on() {
    let (mut server, mut rani, mut dewi) = company();
    let one = plan(&mut rani, "Hitung stok");
    let two = shared(&mut server, &mut rani, &mut dewi, "Beli rak");
    for task in [one, two] {
        rani.act(|it| it.set_task_stage(task, DOING));
    }
    let gone = rani.act(|it| it.delete_stage(DOING, StageId(STORE * 10 + 2)));
    meet(&mut server, [&mut rani, &mut dewi]);
    let done = StageId(STORE * 10 + 4);
    dewi.act(|it| it.set_task_stage(two, done));
    meet(&mut server, [&mut dewi, &mut rani]);
    assert!(rani.act(|it| it.undo_setup(gone.expect("deleted"))));
    meet(&mut server, [&mut rani, &mut dewi]);
    let stage = |task| dewi.root.task(task).expect("it").stage;
    assert_eq!((stage(one), stage(two)), (DOING, done));
}

#[test]
fn a_move_is_taken_back_with_its_number_its_whole_and_its_relations() {
    let (mut server, mut rani, mut dewi) = company();
    let me = |title: &str, project| draft(title, project);
    let whole = rani
        .act(|it| it.create_task(&me("Pajak", OWN)))
        .expect("made");
    let part = rani
        .act(|it| it.create_subtask(whole, "Kuitansi"))
        .expect("made");
    let other = rani
        .act(|it| it.create_task(&me("Bank", OWN)))
        .expect("made");
    rani.act(|it| it.set_relation(part, other, Some(Relation::BlockedBy)))
        .expect("related");
    put_tag(&mut rani, part, "rahasia");
    meet(&mut server, [&mut rani, &mut dewi]);
    let before = rani.work();
    assert!(!dewi.work().contains("rahasia"));

    let moved = rani
        .act(|it| it.move_to_project(part, SHOP))
        .expect("moved");
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(key(&dewi, part), "GD-1");
    assert_eq!(tags(&dewi, part), ["rahasia"]);
    assert!(rani.root.relation(part, other).is_none());

    assert!(rani.act(|it| it.undo_place(&moved)));
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(rani.refused.len(), 0);
    assert!(dewi.root.task(part).is_none());
    assert_eq!(rani.root.parent_of(part).map(|it| it.id), Some(whole));
    assert_eq!(rani.root.relation(part, other), Some(Relation::BlockedBy));
    // The key that it had meanwhile, and that others know the tag, stay.
    assert_eq!(key(&rani, part), "PR-2");
    assert_ne!(rani.work(), before);
}

#[test]
fn a_private_task_that_others_worked_on_stays_shared() {
    let (mut server, mut rani, mut dewi) = company();
    let task = shared(&mut server, &mut rani, &mut dewi, "Hitung stok");
    dewi.act(|it| it.set_helpers(task, &[MemberId(DEWI)]));
    dewi.settle(&mut server);
    // Rani does not know that yet.
    rani.act(|it| it.move_to_project(task, PRIVATE))
        .expect("moved");
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(rani.refused[0].reason, RefusalReason::Unavailable);
    assert_eq!(rani.root.task(task).expect("it").project, SHOP);
}

// Without a connection

fn open_shop(client: &mut Client) -> (ProjectId, TaskId) {
    let project = ProjectDraft {
        name: "Cabang".into(),
        prefix: "CB".into(),
    };
    let project = client.act(|it| it.create_project(&project)).expect("made");
    let stage = client.act(|it| it.add_stage(project, "Izin", TaskStatus::InProgress));
    let task = client.act(|it| it.create_task(&draft("Sewa ruko", project.0)));
    let task = task.expect("made");
    client.act(|it| it.set_task_stage(task, stage.expect("made")));
    for text in ["Survei", "Tawar", "Bayar"] {
        client.act(|it| it.add_step(task, text));
    }
    put_tag(client, task, "cabang");
    client
        .act(|it| it.create_subtask(task, "Cek listrik"))
        .expect("made");
    (project, task)
}

#[test]
fn a_project_made_without_a_connection_arrives_once_also_if_the_application_ends() {
    let (mut server, mut rani, mut dewi) = company();
    rani.cut();
    let (project, task) = open_shop(&mut rani);
    rani.save();
    let count = rani.replica.waiting();
    // It ends before each batch leaves, and before each answer is heard.
    for round in 0..count * 2 {
        rani.restart();
        rani.connect(&server);
        rani.send();
        rani.reach(&mut server);
        if round % 2 == 1 {
            rani.hear();
        }
        rani.save();
    }
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(rani.refused.len(), 0);
    let shown = dewi.root.task(task).expect("it");
    assert_eq!(
        (&*shown.key, shown.status),
        ("CB-1", TaskStatus::InProgress)
    );
    assert_eq!(steps(&dewi, task), ["Survei", "Tawar", "Bayar"]);
    assert_eq!(tags(&dewi, task), ["cabang"]);
    let there = dewi.root.tasks.values().filter(|it| it.project == project);
    assert_eq!(there.count(), 2);
}

#[test]
fn a_refused_project_takes_everything_in_it_along_and_keeps_the_words() {
    let (mut server, mut rani, mut dewi) = company();
    rani.cut();
    let (project, _) = open_shop(&mut rani);
    let other = plan(&mut rani, "Hitung stok");
    put_tag(&mut rani, other, "cabang");
    let same = ProjectDraft {
        name: "CABANG".into(),
        prefix: "CA".into(),
    };
    dewi.act(|it| it.create_project(&same)).expect("made");
    dewi.settle(&mut server);
    meet(&mut server, [&mut rani, &mut dewi]);

    assert_eq!(rani.refused.len(), 1);
    assert_eq!(rani.refused[0].reason, RefusalReason::Taken);
    assert!(rani.root.project(project).is_none());
    let words: Vec<_> = rani.replica.unsent().iter().map(|it| &*it.text).collect();
    assert_eq!(
        words,
        ["Sewa ruko", "Survei", "Tawar", "Bayar", "Cek listrik"]
    );
    // What only shared a tag with it does without.
    assert!(dewi.root.task(other).is_some());
    assert_eq!(tags(&dewi, other).len(), 0);
}

#[test]
fn a_task_does_without_a_field_that_was_refused() {
    let (mut server, mut rani, mut dewi) = company();
    let task = shared(&mut server, &mut rani, &mut dewi, "Hitung stok");
    rani.cut();
    let field = rani.act(|it| it.add_field(SHOP, "Harga", FieldKind::Checkbox));
    let field = field.expect("made");
    rani.act(|it| {
        it.set_task_field(task, field, Some(FieldValue::Checked));
        it.rename_task(task, "Hitung stok akhir")
    });
    dewi.act(|it| it.add_field(SHOP, "harga", FieldKind::Number))
        .expect("made");
    dewi.settle(&mut server);
    meet(&mut server, [&mut rani, &mut dewi]);
    let shown = dewi.root.task(task).expect("it");
    assert_eq!(&*shown.title, "Hitung stok akhir");
    assert_eq!(shown.fields.len(), 0);
    assert_eq!(rani.root.fields(SHOP).count(), 1);
}

// Access, versions, limits

#[test]
fn whoever_loses_a_project_keeps_nothing_of_it() {
    let mut server = Server::with_work();
    server.limit_to_shop(BUDI);
    let (mut rani, mut budi) = (Client::new(RANI, &server), Client::new(BUDI, &server));
    let task = plan(&mut rani, "Hitung stok");
    rani.act(|it| it.add_step(task, "Rahasia dagang"));
    rani.act(|it| it.add_stage(SHOP, "Nego harga", TaskStatus::InReview))
        .expect("made");
    rani.act(|it| it.add_field(SHOP, "Untung", FieldKind::Number))
        .expect("made");
    meet(&mut server, [&mut rani, &mut budi]);
    assert_eq!(steps(&budi, task), ["Rahasia dagang"]);
    // A guest reads and comments, and changes nothing else.
    assert!(!budi.root.add_step(task, "Curi"));
    assert!(budi.act(|it| it.answer_comment(task, None, "Bagus")));
    assert_eq!(
        budi.root.add_field(SHOP, "Rugi", FieldKind::Number),
        Err(NameProblem::NotAllowed)
    );
    assert_eq!(budi.root.tag_named("rugi"), Err(NameProblem::NotAllowed));

    server.take_out_of_shop(BUDI);
    budi.settle(&mut server);
    assert!(budi.root.projects.is_empty() && budi.root.tasks.is_empty());
    budi.save();
    let copy = String::from_utf8(budi.disk.0.clone().expect("saved")).expect("JSON");
    let data = budi.disk.1.as_deref().expect("saved");
    for word in ["Hitung stok", "Rahasia dagang", "Nego harga", "Untung"] {
        assert!(!copy.contains(word), "{word} is in the copy");
        let is_there = data.windows(word.len()).any(|it| it == word.as_bytes());
        assert!(!is_there, "{word} is in the file of the workspace");
    }
}

#[test]
fn only_its_people_hear_of_a_restricted_project() {
    let (mut server, mut rani, mut dewi) = company();
    let mut budi = Client::new(BUDI, &server);
    let task = shared(&mut server, &mut rani, &mut dewi, "Gaji pegawai");
    budi.settle(&mut server);
    assert!(budi.root.task(task).is_some());

    assert!(rani.act(|it| it.set_project_members(SHOP, true, &[])));
    meet(&mut server, [&mut rani, &mut budi]);
    assert!(budi.root.project(SHOP).is_none() && budi.root.task(task).is_none());

    let him = MemberId(BUDI);
    assert!(rani.act(|it| it.set_project_members(SHOP, true, &[him])));
    meet(&mut server, [&mut rani, &mut budi]);
    assert!(budi.root.task(task).is_some());
    // He changes who works on it while he is taken out.
    budi.cut();
    assert!(budi.act(|it| it.set_project_members(SHOP, false, &[him])));
    assert!(rani.act(|it| it.set_project_members(SHOP, true, &[])));
    rani.settle(&mut server);
    budi.connect(&server);
    meet(&mut server, [&mut rani, &mut budi]);
    assert_eq!(budi.refused.len(), 1);
    assert!(budi.root.task(task).is_none() && rani.root.task(task).is_some());
}

#[test]
fn a_copy_of_the_version_before_goes_on_and_sends_what_waits() {
    let (_, _, _) = company();
    let mut old = Server::new();
    let mut rani = Client::new(RANI, &old);
    rani.settle(&mut old);
    rani.cut();
    let task = plan(&mut rani, "Hitung stok");
    rani.act(|it| it.rename_task(task, "Hitung stok akhir"));
    rani.save();
    // What that version did not write, and the number of its records.
    let mut file: serde_json::Value =
        serde_json::from_slice(rani.disk.0.as_deref().expect("saved")).expect("JSON");
    let whole = file.as_object_mut().expect("an object");
    for new in ["facts", "tag_aliases", "parts"] {
        assert!(whole.remove(new).is_some(), "{new}");
    }
    whole.insert("records".into(), 2.into());
    rani.disk.0 = Some(serde_json::to_vec(&file).expect("JSON"));

    let mut server = Server::with_work();
    server.epoch = inupm_protocol::Epoch::from_bytes([9; 16]);
    rani.restart();
    assert!(rani.replica.needs_snapshot());
    assert_eq!(rani.replica.waiting(), 2);
    rani.settle(&mut server);
    assert_eq!(server.titles(), ["Hitung stok akhir"]);
    assert_same(&server, &[&rani]);
}

#[test]
fn a_server_without_these_things_never_hears_of_them() {
    at(0);
    let mut server = Server::new();
    let mut rani = Client::new(RANI, &server);
    let task = plan(&mut rani, "Hitung stok");
    rani.settle(&mut server);
    let before = rani.work();
    rani.act(|it| {
        it.projects[0].name = "Lain".into();
        _ = it.set_tagged(task, crate::TagId(1), true);
        it.add_step(task, "Rak A");
        it.set_helpers(task, &[MemberId(DEWI)]);
        _ = it.set_relation(task, task, None);
        assert!(it.add_stage(SHOP, "Izin", TaskStatus::Done).is_err());
    });
    assert_eq!(rani.replica.waiting(), 0);
    assert_eq!(rani.work(), before);
}

#[test]
fn too_many_tasks_at_once_are_not_made_at_all() {
    let (mut server, mut rani, mut dewi) = company();
    let mut make = |count: usize| {
        for nth in 0..count {
            let made = rani.root.create_task(&draft(&format!("kata {nth}"), STORE));
            assert!(made.is_some());
        }
        let step = rani.replica.notice(&mut rani.root);
        let is_too_much = step.is_too_much;
        rani.done(step);
        is_too_much
    };
    assert!(make(501));
    assert!(!make(500));
    assert_eq!(rani.replica.waiting(), 1);
    assert!(matches!(rani.waiting()[..], [Command::CreateTasks { .. }]));
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(dewi.root.tasks.len(), 500);
}

#[test]
fn a_copy_with_its_parts_is_one_decision() {
    let (mut server, mut rani, mut dewi) = company();
    let whole = plan(&mut rani, "Buka toko");
    rani.act(|it| it.create_subtask(whole, "Sapu"))
        .expect("made");
    rani.act(|it| it.add_step(whole, "Lampu"));
    put_tag(&mut rani, whole, "toko");
    meet(&mut server, [&mut rani, &mut dewi]);
    let copies = rani.act(|it| it.duplicate_task(whole, "Tutup toko", true));
    let waiting = rani.waiting();
    let [Command::CreateTasks { tasks }] = &waiting[..] else {
        panic!("{waiting:?}");
    };
    assert_eq!(tasks.len(), 2);
    // The server of this step does not know templates and copies yet.
    assert!(tasks[0].details.origin.is_none());
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(steps(&dewi, copies[0]), ["Lampu"]);
    assert_eq!(tags(&dewi, copies[0]), ["toko"]);
    assert_eq!(
        dewi.root.parent_of(copies[1]).map(|it| it.id),
        Some(copies[0])
    );
    assert!(rani.act(|it| it.unmake_tasks(&copies)));
    meet(&mut server, [&mut rani, &mut dewi]);
    assert_eq!(dewi.root.tasks.len(), 2);
}

#[test]
fn unsent_words_say_where_they_belong() {
    let (mut server, mut rani, mut dewi) = company();
    let task = shared(&mut server, &mut rani, &mut dewi, "Hitung stok");
    rani.act(|it| it.add_step(task, "Rak A"));
    rani.settle(&mut server);
    let step = rani.root.task(task).expect("it").steps[0].id;
    rani.act(|it| it.rename_step(task, step, "Rak A dan B"));
    rani.act(|it| it.add_step(task, "Rak C"));
    dewi.act(|it| it.delete_task(task));
    dewi.settle(&mut server);
    meet(&mut server, [&mut rani, &mut dewi]);
    let unsent: Vec<_> = rani.replica.unsent().iter().collect();
    assert_eq!(unsent.len(), 2);
    assert!(matches!(unsent[0].place, UnsentPlace::StepText { .. }));
    assert!(matches!(unsent[1].place, UnsentPlace::Step { .. }));
    let again = Replica::read(&rani.replica.to_bytes().expect("a file")).expect("good");
    assert_eq!(again.unsent(), rani.replica.unsent());
}
