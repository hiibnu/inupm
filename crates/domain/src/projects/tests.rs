use std::{path::Path, time::UNIX_EPOCH};

use super::*;
use crate::{
    ConversationId, DocHome, Due, Group, MemberId, Placement, Priority, Query, Relation, RuleHome,
    Scope, TaskDraft, TaskStatus, WorkspaceId, covers, mock, saving::SavedFile, setup::Setup,
};

const PORTAL: ProjectId = ProjectId(1);
const SITE: ProjectId = ProjectId(2);
const AUDIT: ProjectId = ProjectId(3);
const PERSONAL: ProjectId = ProjectId(4);
const FIRST: WorkspaceId = WorkspaceId(0);
const SECOND: WorkspaceId = WorkspaceId(1);
/// In the portal, with steps, parts, comments, and files.
const TASK: TaskId = TaskId(214);

fn draft(name: &str, prefix: &str) -> ProjectDraft {
    ProjectDraft {
        name: name.into(),
        prefix: prefix.into(),
    }
}

fn add(data: &mut Workspace, project: ProjectId) -> Option<TaskId> {
    let me = data.me();
    data.create_task(&TaskDraft {
        title: "Zirkonium".into(),
        ..TaskDraft::blank(project, me)
    })
}

fn open(data: &Workspace) -> Vec<ProjectId> {
    data.projects().iter().map(|project| project.id).collect()
}

/// Everything a file would hold, for comparing.
fn text_of(data: &Workspace) -> String {
    let mut tasks: Vec<_> = data.tasks.values().collect();
    tasks.sort_by_key(|task| task.id);
    format!("{tasks:?}{:?}{:?}", data.task_order, data.setup.stages)
}

#[test]
fn a_new_project_is_empty_and_ready_for_work() {
    let mut data = mock::workspace();
    let id = data
        .create_project(&draft("  Gudang   Bekasi ", " gbk "))
        .expect("free");
    let project = data.project(id).expect("it is there");
    assert_eq!((&*project.name, &*project.prefix), ("Gudang Bekasi", "GBK"));
    // The private one stays last.
    assert_eq!(open(&data), [PORTAL, SITE, AUDIT, id, PERSONAL]);
    assert_eq!(data.stages(id).count(), TaskStatus::ALL.len());
    assert!(data.tasks().all(|task| task.project != id));

    let task = add(&mut data, id).expect("a title");
    assert_eq!(&*data.task(task).expect("there").key, "GBK-1");
    assert!(data.set_task_status(task, TaskStatus::Done));
    assert!(data.move_to_project(task, SITE).is_some());
}

#[test]
fn a_name_belongs_to_one_project() {
    let mut data = mock::workspace();
    for (name, problem) in [
        (" ", NameProblem::Missing),
        ("portal GUDANG", NameProblem::Taken),
        (&*"a".repeat(41), NameProblem::TooLong),
    ] {
        assert_eq!(data.check_project_name(name, None), Err(problem), "{name}");
    }
    let taken = data.create_project(&draft("Portal gudang", "PO"));
    assert_eq!(taken, Err(ProjectProblem::Name(NameProblem::Taken)));
    // Also the name of an archived one, which may return.
    assert!(data.set_project_archived(SITE, true));
    let taken = data.check_project_name("Situs perusahaan", None);
    assert_eq!(taken, Err(NameProblem::Taken));
}

#[test]
fn a_prefix_is_short_plain_and_its_own() {
    let data = mock::workspace();
    for (typed, problem) in [
        ("", PrefixProblem::Missing),
        ("G", PrefixProblem::Unclear),
        ("GUDANG", PrefixProblem::Unclear),
        ("2G", PrefixProblem::Unclear),
        ("PG2", PrefixProblem::Unclear),
        ("G-B", PrefixProblem::Unclear),
        ("ÉB", PrefixProblem::Unclear),
        ("pg", PrefixProblem::Taken),
        ("PRB", PrefixProblem::Taken),
    ] {
        assert_eq!(data.check_prefix(typed), Err(problem), "{typed}");
    }
    assert_eq!(data.check_prefix(" gdgbk ").as_deref(), Ok("GDGBK"));
}

#[test]
fn a_suggested_prefix_is_always_free() {
    let mut data = mock::workspace();
    assert_eq!(data.suggest_prefix("  "), "");
    assert_eq!(data.suggest_prefix("Gudang Bekasi"), "GB");
    assert_eq!(data.suggest_prefix("Pesta gudang"), "PGA");
    assert_eq!(data.suggest_prefix("Pasar 24 jam"), "PJ");
    for number in 0..800 {
        let name = format!("Pesta gudang {}", "i".repeat(number % 20 + 1));
        for name in [name, "?".into(), "倉庫".into(), "7".into()] {
            let prefix = data.suggest_prefix(&name);
            assert_eq!(data.check_prefix(&prefix).as_deref(), Ok(&*prefix));
            assert!(!prefix.contains(|it: char| it.is_ascii_digit()), "{prefix}");
        }
        let prefix = data.suggest_prefix("Pesta gudang");
        let made = data.create_project(&draft(&format!("Nomor {number}"), &prefix));
        assert!(made.is_ok(), "{prefix}");
    }
}

#[test]
fn a_new_name_leaves_the_keys_alone() {
    let mut data = mock::workspace();
    assert_eq!(data.rename_project(PORTAL, " Portal  toko "), Ok(true));
    assert_eq!(data.rename_project(PORTAL, "Portal toko"), Ok(false));
    let project = data.project(PORTAL).expect("there");
    assert_eq!((&*project.name, &*project.prefix), ("Portal toko", "PG"));
    assert_eq!(&*data.task(TASK).expect("there").key, "PG-214");
    assert_eq!(
        data.rename_project(PORTAL, "situs perusahaan"),
        Err(NameProblem::Taken)
    );
    assert_eq!(
        data.rename_project(PERSONAL, "Rahasia"),
        Err(NameProblem::NotAllowed)
    );
    data.set_project_archived(SITE, true);
    assert_eq!(
        data.rename_project(SITE, "Situs"),
        Err(NameProblem::NotAllowed)
    );
}

#[test]
fn an_archived_project_leaves_every_choice_and_returns() {
    let mut data = mock::workspace();
    let task = data.task(TASK).expect("there").clone();
    assert!(covers(Scope::Mine, &task, &data) || !task.is_worked_on_by(data.me()));
    let before = (open(&data), text_of(&data));
    let mine = |data: &Workspace| {
        let tasks = data.tasks();
        let mine = tasks.filter(|task| covers(Scope::Mine, task, data));
        mine.filter(|task| task.project == PORTAL).count()
    };
    let had = mine(&data);
    assert!(had > 0);
    assert!(data.set_project_archived(PORTAL, true));
    assert!(!data.set_project_archived(PORTAL, true));

    assert_eq!(open(&data), [SITE, AUDIT, PERSONAL]);
    let archived: Vec<_> = data.archived_projects().iter().map(|it| it.id).collect();
    assert_eq!(archived, [PORTAL]);
    assert_eq!(mine(&data), 0);
    assert!(
        data.find_tasks(&Query::default(), None)
            .iter()
            .all(|id| { data.task(*id).is_some_and(|task| task.project != PORTAL) })
    );
    assert!(!data.can_make_rules(RuleHome::Project(PORTAL)));
    assert!(!data.can_write_docs(DocHome::Project(PORTAL)));
    assert!(
        data.set_channel_project(ConversationId(2), Some(PORTAL))
            .is_none()
    );

    // It can still be found and read.
    assert!(data.task(TASK).is_some());
    let found = data.search(&Query::new("pg 214"), 5);
    assert!(found.iter().any(|(hit, _)| *hit == crate::Hit::Task(TASK)));

    assert!(data.set_project_archived(PORTAL, false));
    assert_eq!((open(&data), text_of(&data)), before);
    assert_eq!(mine(&data), had);
}

#[test]
fn nothing_changes_in_an_archived_project() {
    let mut data = mock::workspace();
    let me = data.me();
    let task = data.task(TASK).expect("there").clone();
    let steps: Vec<_> = task.steps.iter().map(|step| step.id).collect();
    let part = data.subtasks(TASK).next().expect("a part").id;
    let comment = task.comments.first().expect("a comment").id;
    let other = add(&mut data, SITE).expect("a title");
    let stage = data.stage_for(PORTAL, TaskStatus::Done);
    let tag = data.used_tags()[0].id;
    assert!(data.set_project_archived(PORTAL, true));
    let before = text_of(&data);

    assert!(add(&mut data, PORTAL).is_none());
    assert!(!data.rename_task(TASK, "Lain"));
    assert!(!data.describe_task(TASK, "Lain"));
    assert!(!data.set_task_status(TASK, TaskStatus::Done));
    assert!(!data.set_task_stage(TASK, stage));
    assert!(!data.set_task_owner(TASK, MemberId(2)));
    assert!(!data.set_task_priority(TASK, Priority::Normal));
    assert!(!data.set_task_due(TASK, Some(Due::on(300))));
    assert!(!data.set_helpers(TASK, &[me]));
    assert!(!data.set_tags(TASK, &[tag]) && !data.set_tags(TASK, &[]));
    assert!(!data.add_step(TASK, "Lagi") && !data.toggle_step(TASK, steps[0]));
    assert!(data.delete_step(TASK, steps[0]).is_none());
    assert!(data.move_step(TASK, steps[0], None).is_none());
    assert!(data.make_step_a_task(TASK, steps[0], false).is_none());
    assert!(data.create_subtask(TASK, "Bagian").is_none());
    assert!(data.set_parent(part, None).is_none());
    assert!(
        data.set_relation(TASK, other, Some(Relation::Related))
            .is_err()
    );
    assert!(!data.comment(TASK, "Halo"));
    assert!(!data.toggle_comment_reaction(TASK, comment, crate::ReactionKind::Love));
    assert!(data.move_to_project(TASK, SITE).is_none());
    assert!(data.move_to_project(other, PORTAL).is_none());
    assert_eq!(data.duplicate_task(TASK, "Salinan", true).len(), 0);
    assert!(data.delete_task(TASK).is_none());
    let top = data.task_order[0];
    assert!(!data.move_task(
        TASK,
        Group::Priority(Priority::Normal),
        Placement::Before(top)
    ));
    assert!(data.add_stage(PORTAL, "Uji", TaskStatus::InReview).is_err());
    assert!(!data.move_stage(stage, false));
    assert!(data.recolor_stage(stage, Some(3)).is_none());
    assert!(data.save_task_as_template(TASK, "Rencana").is_err());
    assert_eq!(text_of(&data), before);
}

#[test]
fn undo_waits_until_the_project_is_open_and_loses_nothing() {
    let mut data = mock::workspace();
    let step = data.task(TASK).expect("there").steps[0].id;
    let deleted_step = data.delete_step(TASK, step).expect("there");
    let gone = add(&mut data, PORTAL).expect("a title");
    let deleted = data.delete_task(gone).expect("there");
    let moved = data.move_to_project(TASK, SITE).expect("another project");
    let from = data.stage_for(PORTAL, TaskStatus::Blocked);
    let to = data.stage_for(PORTAL, TaskStatus::InProgress);
    let stage = data.delete_stage(from, to).expect("it can go");
    assert!(data.set_project_archived(PORTAL, true));

    assert!(!data.undo_place(&moved));
    assert!(!data.undo_setup(stage));
    // What was deleted always comes back.
    assert!(data.restore_step(&deleted_step));
    assert!(data.restore_task(&deleted));

    assert!(data.set_project_archived(PORTAL, false));
    assert!(data.undo_setup(stage));
    assert!(data.undo_place(&moved));
    assert_eq!(&*data.task(TASK).expect("there").key, "PG-214");
}

#[test]
fn one_shared_project_stays_open() {
    let mut data = mock::workspace();
    assert!(!data.set_project_archived(PERSONAL, true));
    assert!(data.set_project_archived(PORTAL, true));
    assert!(data.set_project_archived(SITE, true));
    assert!(data.is_last_project(AUDIT) && !data.is_last_project(PORTAL));
    assert!(!data.set_project_archived(AUDIT, true));
    assert_eq!(open(&data), [AUDIT, PERSONAL]);
}

#[test]
fn a_channel_finds_its_project_again() {
    let mut data = mock::workspace();
    let chat = ConversationId(4);
    let before = data.channel_project(chat);
    data.set_channel_project(chat, Some(AUDIT));
    assert_ne!(before, Some(PORTAL));
    data.set_project_archived(AUDIT, true);
    assert_eq!(data.channel_project(chat), None);
    assert_ne!(data.recent_project(chat), Some(AUDIT));
    data.set_project_archived(AUDIT, false);
    assert_eq!(data.channel_project(chat), Some(AUDIT));
}

#[test]
fn a_guest_does_none_of_it() {
    let mut data = mock::workspace();
    assert!(data.switch_workspace(SECOND));
    let id = data.projects()[0].id;
    let before = open(&data);
    assert_eq!(
        data.create_project(&draft("Baru", "BR")),
        Err(ProjectProblem::Name(NameProblem::NotAllowed))
    );
    assert_eq!(
        data.rename_project(id, "Baru"),
        Err(NameProblem::NotAllowed)
    );
    assert!(!data.set_project_archived(id, true));
    assert_eq!(open(&data), before);
}

#[test]
fn projects_stay_with_their_workspace_and_in_the_file() {
    let mut data = mock::workspace();
    let id = data
        .create_project(&draft("Gudang Bekasi", "GB"))
        .expect("free");
    add(&mut data, id).expect("a title");
    data.rename_project(SITE, "Situs baru").expect("free");
    assert!(data.set_project_archived(PORTAL, true));

    assert!(data.switch_workspace(SECOND));
    assert!(data.project(id).is_none());
    // The way back of a notice that stands there still does nothing here.
    assert!(!data.set_project_archived(PORTAL, false));
    assert!(data.switch_workspace(FIRST));
    let before = open(&data);
    assert!(before.contains(&id) && !before.contains(&PORTAL));

    let files = std::path::Path::new("/files");
    let bytes = data.snapshot(files).to_bytes(std::time::UNIX_EPOCH, &[]);
    let read = crate::SavedFile::read(&bytes, files).expect("a file of ours");
    let (read, _) = read.resume(std::time::UNIX_EPOCH);
    assert_eq!(open(&read), before);
    assert_eq!(read.archived_projects().len(), 1);
    assert_eq!(&*read.project(SITE).expect("there").name, "Situs baru");
    assert_eq!(read.stages(id).count(), TaskStatus::ALL.len());
    // A file that came along is kept elsewhere from then on.
    let keys = |data: &Workspace| -> Vec<_> {
        let mut keys: Vec<_> = data.tasks.values().map(|it| it.key.clone()).collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(&read), keys(&data));
    assert_eq!(read.task_order, data.task_order);
}

#[test]
fn a_project_with_a_digit_in_its_code_goes_on() {
    let mut data = mock::workspace();
    let id = ProjectId(90);
    data.projects.push(Project::new(id, "Gudang lama", "PG2"));
    data.setup = Setup::new(&data.projects);
    let first = add(&mut data, id).expect("a title");
    let files = Path::new("/files");
    let file = data.snapshot(files).to_bytes(UNIX_EPOCH, &[]);
    let mut data = SavedFile::read(&file, files)
        .expect("it opens")
        .resume(UNIX_EPOCH)
        .0;
    let project = data.project(id).expect("it is there");
    assert_eq!(&*project.prefix, "PG2");
    let second = add(&mut data, id).expect("a title");
    let key = |task| data.task(task).expect("there").key.to_string();
    assert_eq!([key(first), key(second)], ["PG2-1", "PG2-2"]);
    let named = data.task_keys("Lihat pg2-1 dulu");
    assert_eq!(named.first().map(|(_, task)| *task), Some(first));
}
