//! What people take back after something else took its place.

use inupm_domain::{FieldKind, ProjectId, Scope, TaskId, TaskStatus, ViewSetup, Workspace, mock};

const PORTAL: ProjectId = ProjectId(1);
const SITE: ProjectId = ProjectId(2);
/// In progress.
const TASK: TaskId = TaskId(214);

fn assert_apart<'a>(names: impl Iterator<Item = &'a str>) {
    let mut names: Vec<_> = names.map(str::to_lowercase).collect();
    names.sort();
    let count = names.len();
    names.dedup();
    assert_eq!(names.len(), count, "{names:?}");
}

#[test]
fn a_task_finds_its_own_status_after_two_were_deleted_and_it_moved() {
    // Which of the three changes goes back first, second, and last.
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut data = mock::workspace();
        let stage = |data: &Workspace, kind| data.stage_for(PORTAL, kind);
        let own = data.task(TASK).expect("a task").stage();
        let review = stage(&data, TaskStatus::InReview);
        let blocked = stage(&data, TaskStatus::Blocked);
        let first = data.delete_stage(own, review).expect("not the last");
        let second = data.delete_stage(review, blocked).expect("not the last");
        let moved = data.move_to_project(TASK, SITE).expect("a move");
        for step in order {
            assert!(match step {
                0 => data.undo_setup(first),
                1 => data.undo_setup(second),
                _ => data.undo_place(&moved),
            });
        }
        let task = data.task(TASK).expect("a task");
        assert_eq!((task.project, task.stage()), (PORTAL, own), "{order:?}");
    }
}

#[test]
fn a_deleted_task_that_moved_on_keeps_its_status() {
    let mut data = mock::workspace();
    let own = data.task(TASK).expect("a task").stage();
    let review = data.stage_for(PORTAL, TaskStatus::InReview);
    let change = data.delete_stage(own, review).expect("not the last");
    assert!(data.set_task_status(TASK, TaskStatus::Done));
    let deleted = data.delete_task(TASK).expect("it exists");
    assert!(data.undo_setup(change));
    assert!(data.restore_task(&deleted));
    assert_eq!(data.task(TASK).expect("a task").status, TaskStatus::Done);
}

#[test]
fn what_returns_to_a_taken_name_gets_a_number() {
    let mut data = mock::workspace();
    let old = data
        .add_field(PORTAL, "Vendor", FieldKind::Text)
        .expect("free");
    let gone = data.delete_field(old).expect("it exists");
    data.add_field(PORTAL, "vendor", FieldKind::Text)
        .expect("free");
    assert!(data.undo_setup(gone));
    assert_eq!(&*data.field(old).expect("a field").name, "Vendor 2");
    assert_apart(data.fields(PORTAL).map(|it| &*it.name));

    let choice = data
        .add_field(PORTAL, "Pilihan", FieldKind::Choice)
        .expect("free");
    let old = data
        .add_option(choice, "Satu")
        .expect("free")
        .expect("a choice");
    let gone = data.delete_option(choice, old).expect("it exists");
    data.add_option(choice, "Satu").expect("free");
    assert!(data.undo_setup(gone));
    assert_apart(
        data.field(choice)
            .expect("a field")
            .options()
            .map(|it| &*it.name),
    );

    let long = "Status yang amat panjang";
    let old = data
        .add_stage(PORTAL, long, TaskStatus::Blocked)
        .expect("free");
    let into = data.stage_for(PORTAL, TaskStatus::Done);
    let gone = data.delete_stage(old, into).expect("not the last");
    data.add_stage(PORTAL, long, TaskStatus::Blocked)
        .expect("free");
    assert!(data.undo_setup(gone));
    assert_apart(data.stages(PORTAL).filter_map(|it| it.name.as_deref()));

    let scope = Scope::Project(PORTAL);
    let old = data
        .save_view(scope, "Minggu ini", &ViewSetup::first(scope))
        .expect("free");
    let renamed = data.rename_view(old, "Lain").expect("free").expect("new");
    data.save_view(scope, "Minggu ini", &ViewSetup::first(scope))
        .expect("free");
    assert!(data.undo_setup(renamed));
    assert_apart(data.views(scope).map(|it| &*it.name));

    let old = data
        .save_task_as_template(TASK, "Rilis")
        .expect("free")
        .expect("a plan");
    let gone = data.delete_template(old).expect("it exists");
    data.save_task_as_template(TASK, "Rilis").expect("free");
    assert!(data.undo_setup(gone));
    assert_apart(data.templates(PORTAL).map(|it| &*it.name));
}

#[test]
fn a_standard_status_that_returns_differs_from_a_new_one_called_the_same() {
    let mut data = mock::workspace();
    let old = data.stage_for(PORTAL, TaskStatus::Blocked);
    let into = data.stage_for(PORTAL, TaskStatus::InReview);
    let gone = data.delete_stage(old, into).expect("not the last");
    data.add_stage(PORTAL, "Terblokir", TaskStatus::InProgress)
        .expect("free");
    let standard = |kind| match kind {
        TaskStatus::Blocked => "Terblokir".to_owned(),
        other => format!("{other:?}"),
    };
    assert!(data.undo_setup_called(gone, &standard));
    let name = data.stage(old).expect("a status").name.clone();
    assert_eq!(name.as_deref(), Some("Terblokir 2"));
}
