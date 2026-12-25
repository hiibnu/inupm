//! What must hold about projects that are put away, whatever people do.

use std::{path::Path, time::UNIX_EPOCH};

use inupm_domain::{
    Cue, DocHome, Due, FieldKind, Group, MemberId, NewFile, PlaceChange, Placement, Priority,
    ProjectDraft, ProjectId, Relation, RelationChange, Repeat, SavedFile, SetupChange, StageId,
    StepMove, StepTask, TaskDraft, TaskId, TaskStatus, Workspace, mock,
};

const PORTAL: ProjectId = ProjectId(1);
const SITE: ProjectId = ProjectId(2);
const RANI: MemberId = MemberId(2);
/// In the portal, with steps, parts, comments, and files.
const TASK: TaskId = TaskId(214);

/// The same numbers for the same seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).expect("a small number")
    }

    fn pick_ix(&mut self, count: usize) -> Option<usize> {
        (count > 0).then(|| self.roll(count))
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.roll(from.len())])
    }
}

fn tasks(data: &Workspace) -> Vec<TaskId> {
    data.tasks().map(|task| task.id).collect()
}

/// Every project, also those that are put away.
fn projects(data: &Workspace) -> Vec<ProjectId> {
    let mut all = data.projects();
    all.extend(data.archived_projects());
    let mut all: Vec<_> = all.into_iter().map(|project| project.id).collect();
    all.sort();
    all
}

/// Everything that belongs to a project.
fn picture(data: &Workspace, id: ProjectId) -> Vec<String> {
    let project = data.project(id).expect("it is there");
    let mut lines = vec![format!("{} {}", project.name, project.prefix)];
    for task in data.tasks().filter(|task| task.project == id) {
        let parts: Vec<_> = data.subtasks(task.id).map(|part| part.id).collect();
        let whole = data.parent_of(task.id).map(|whole| whole.id);
        let relations = data.relations(task.id);
        // Others lead elsewhere, and end when the task there goes.
        let inside = relations.iter().filter(|(_, task)| task.project == id);
        let relations: Vec<_> = inside.map(|(it, task)| (it, task.id)).collect();
        lines.push(format!("{task:?} {parts:?} {whole:?} {relations:?}"));
    }
    lines.extend(data.stages(id).map(|it| format!("{it:?}")));
    lines.extend(data.fields(id).map(|it| format!("{it:?}")));
    lines.extend(data.templates(id).map(|it| format!("{it:?}")));
    let docs = data.docs_in(DocHome::Project(id));
    lines.extend(docs.iter().map(|it| format!("{it:?}")));
    lines
}

/// What offers to take something back hold, but for deletions: those always
/// come back.
#[derive(Default)]
struct Undos {
    places: Vec<PlaceChange>,
    relations: Vec<RelationChange>,
    steps: Vec<StepMove>,
    step_tasks: Vec<StepTask>,
    setups: Vec<SetupChange>,
}

impl Undos {
    fn apply(&mut self, data: &mut Workspace, dice: &mut Dice) -> Option<()> {
        match dice.roll(5) {
            0 => _ = data.undo_place(&self.places[dice.pick_ix(self.places.len())?]),
            1 => _ = data.undo_relation(dice.pick(&self.relations)?),
            2 => _ = data.undo_step_move(&self.steps[dice.pick_ix(self.steps.len())?]),
            3 => {
                let ix = dice.pick_ix(self.step_tasks.len())?;
                data.undo_step_task(&self.step_tasks[ix]);
            }
            _ => _ = data.undo_setup(dice.pick(&self.setups)?),
        }
        Some(())
    }
}

fn change_task(data: &mut Workspace, dice: &mut Dice, undos: &mut Undos) -> Option<()> {
    let all = tasks(data);
    let (task, other) = (dice.pick(&all)?, dice.pick(&all)?);
    let project = dice.pick(&projects(data))?;
    let steps: Vec<_> = data.task(task)?.steps.iter().map(|it| it.id).collect();
    let comments: Vec<_> = data.task(task)?.comments.iter().map(|it| it.id).collect();
    let me = data.me();
    match dice.roll(30) {
        0 => _ = data.set_task_status(task, dice.pick(&TaskStatus::ALL)?),
        1 => {
            let stages: Vec<_> = data.stages(project).map(|stage| stage.id).collect();
            _ = data.set_task_stage(task, dice.pick(&stages)?);
        }
        2 => _ = data.set_task_owner(task, dice.pick(&[me, RANI])?),
        3 => _ = data.set_task_priority(task, dice.pick(&Priority::ALL)?),
        4 => _ = data.set_task_due(task, Some(Due::on(90))),
        5 => _ = data.move_task_to_day(task, 95),
        6 => _ = data.set_helpers(task, &[RANI, me]),
        7 => {
            let tag = data.tag_named(["satu", "dua"][dice.roll(2)]).ok()?;
            data.set_tagged(task, tag, dice.roll(2) == 0);
        }
        8 => _ = data.add_step(task, "Langkah"),
        9 => _ = data.toggle_step(task, dice.pick(&steps)?),
        10 => _ = data.delete_step(task, dice.pick(&steps)?),
        11 => undos
            .steps
            .extend(data.move_step(task, dice.pick(&steps)?, None)),
        12 => {
            let is_part = dice.roll(2) == 0;
            let made = data.make_step_a_task(task, dice.pick(&steps)?, is_part);
            undos.step_tasks.extend(made);
        }
        13 => _ = data.create_subtask(task, "Bagian"),
        14 => undos.places.extend(data.set_parent(task, Some(other))),
        15 => undos.places.extend(data.set_parent(task, None)),
        16 => {
            let relation = dice.pick(&Relation::ALL);
            undos
                .relations
                .extend(data.set_relation(task, other, relation));
        }
        17 => undos.relations.extend(data.set_relation(task, other, None)),
        18 => _ = data.comment(task, "Catatan"),
        19 => _ = data.delete_comment(task, dice.pick(&comments)?),
        20 => _ = data.edit_comment(task, dice.pick(&comments)?, "Lain"),
        21 => undos.places.extend(data.move_to_project(task, project)),
        22 => _ = data.duplicate_task(task, "Salinan", true),
        23 => _ = data.delete_task(task),
        24 => {
            let priority = dice.pick(&Priority::ALL)?;
            data.move_task(task, Group::Priority(priority), Placement::After(other));
        }
        25 => _ = data.set_task_repeat(task, Some(Repeat::Daily)),
        26 => _ = data.attach_to_task(task, vec![NewFile::from_bytes("a.txt", *b"a")]),
        27 => _ = data.rename_task(task, "Nama lain"),
        28 => _ = data.describe_task(task, "Uraian lain"),
        _ => {
            _ = data.create_task(&TaskDraft {
                title: "Baru".into(),
                ..TaskDraft::blank(project, me)
            });
        }
    }
    Some(())
}

fn change_project(data: &mut Workspace, dice: &mut Dice, undos: &mut Undos) -> Option<()> {
    let project = dice.pick(&projects(data))?;
    let stages: Vec<_> = data.stages(project).map(|stage| stage.id).collect();
    let fields: Vec<_> = data.fields(project).map(|field| field.id).collect();
    let templates: Vec<_> = data.templates(project).map(|it| it.id).collect();
    let docs = data.docs_in(DocHome::Project(project));
    let docs: Vec<_> = docs.iter().map(|doc| doc.id).collect();
    let name = format!("nama {}", dice.roll(9));
    match dice.roll(17) {
        0 => _ = data.add_stage(project, &name, dice.pick(&TaskStatus::ALL)?),
        1 => undos
            .setups
            .extend(data.rename_stage(dice.pick(&stages)?, &name).ok()?),
        2 => undos
            .setups
            .extend(data.recolor_stage(dice.pick(&stages)?, Some(3))),
        3 => _ = data.move_stage(dice.pick(&stages)?, dice.roll(2) == 0),
        4 => {
            let pair: (StageId, StageId) = (dice.pick(&stages)?, dice.pick(&stages)?);
            _ = data.delete_stage(pair.0, pair.1);
        }
        5 => _ = data.add_field(project, &name, FieldKind::Choice),
        6 => undos
            .setups
            .extend(data.rename_field(dice.pick(&fields)?, &name).ok()?),
        7 => _ = data.show_field(dice.pick(&fields)?, true),
        8 => _ = data.delete_field(dice.pick(&fields)?),
        9 => _ = data.add_option(dice.pick(&fields)?, &name),
        10 => _ = data.save_project_as_template(project, &name),
        11 => {
            let renamed = data.rename_template(dice.pick(&templates)?, &name);
            undos.setups.extend(renamed.ok()?);
        }
        12 => _ = data.use_template(dice.pick(&templates)?),
        13 => _ = data.create_doc(DocHome::Project(project), &name, "Isi"),
        14 => _ = data.write_doc(dice.pick(&docs)?, &name, "Isi lain"),
        15 => {
            let prefix = data.suggest_prefix(&name);
            _ = data.create_project(&ProjectDraft { name, prefix });
        }
        _ => _ = data.rename_project(project, &name),
    }
    Some(())
}

#[test]
fn nothing_changes_in_what_is_put_away() {
    for seed in 1..=25 {
        let (mut data, mut dice) = (mock::workspace(), Dice(seed * 7919));
        let mut undos = Undos::default();
        for step in 0..150 {
            if dice.roll(12) == 0 {
                let project = dice.pick(&projects(&data)).expect("one");
                let before = picture(&data, project);
                let is_open = data.is_project_open(project);
                data.set_project_archived(project, is_open);
                assert_eq!(picture(&data, project), before, "seed {seed}, {step}");
            }
            let away: Vec<_> = data.archived_projects().iter().map(|it| it.id).collect();
            let before: Vec<_> = away.iter().map(|id| picture(&data, *id)).collect();
            match dice.roll(6) {
                0 | 1 => change_project(&mut data, &mut dice, &mut undos),
                2 => undos.apply(&mut data, &mut dice),
                _ => change_task(&mut data, &mut dice, &mut undos),
            };
            data.run_rules();
            for (id, before) in away.iter().zip(&before) {
                let after = picture(&data, *id);
                let changed = before.iter().zip(&after).find(|(old, new)| old != new);
                assert!(
                    changed.is_none() && before.len() == after.len(),
                    "seed {seed}, step {step}: {changed:#?}"
                );
            }
            assert!(data.projects().iter().any(|project| !project.is_private()));
        }
        let files = Path::new("/files");
        let bytes = data.snapshot(files).to_bytes(UNIX_EPOCH, &[]);
        let read = SavedFile::read(&bytes, files).expect("a file of ours");
        let (read, _) = read.resume(UNIX_EPOCH);
        assert_eq!(projects(&read), projects(&data));
        for id in projects(&data) {
            let is_open = |data: &Workspace| data.is_project_open(id);
            assert_eq!(is_open(&read), is_open(&data));
            assert_eq!(
                picture(&read, id).len(),
                picture(&data, id).len(),
                "seed {seed}"
            );
        }
    }
}

#[test]
fn a_step_waits_for_its_project_when_its_task_left_that() {
    let mut data = mock::workspace();
    let step = data.task(TASK).expect("there").steps[0].id;
    let change = data.make_step_a_task(TASK, step, false).expect("made");
    assert!(data.move_to_project(change.made, SITE).is_some());
    assert!(data.set_project_archived(PORTAL, true));
    let before = picture(&data, PORTAL);
    assert!(!data.undo_step_task(&change));
    assert_eq!(picture(&data, PORTAL), before);
    assert!(data.task(change.made).is_some());
    assert!(data.set_project_archived(PORTAL, false));
    assert!(data.undo_step_task(&change));
    assert_eq!(data.task(TASK).expect("there").steps[0].id, step);
    assert!(data.task(change.made).is_none());
}

#[test]
fn nobody_starts_an_answer_that_an_archived_project_does_not_take() {
    let mut data = mock::workspace();
    assert!(data.set_task_owner(TASK, RANI));
    let gave = data.take_cue().expect("a task for her");
    assert!(data.comment(TASK, "Sudah sampai mana?"));
    let said = data.take_cue().expect("a question");
    let doc = data.create_doc(DocHome::Project(PORTAL), "Rencana", "Isi");
    let doc = doc.expect("a title");
    assert!(data.comment_doc(doc, None, "@Rani sudah pas?").is_some());
    let on_doc = data.take_cue().expect("a question");
    assert!(matches!(gave, Cue::Gave(_)) && matches!(on_doc, Cue::CommentedDoc(..)));
    for cue in [gave, said, on_doc] {
        assert!(data.who_answers(cue).is_some(), "{cue:?}");
    }
    assert!(data.set_project_archived(PORTAL, true));
    for cue in [gave, said, on_doc] {
        assert!(!data.start_typing(cue), "{cue:?}");
        assert!(!data.answer_cue(cue), "{cue:?}");
        assert_eq!(data.fresh_place(), None, "{cue:?}");
    }
}

#[test]
fn a_rule_of_an_archived_project_stays_as_it_is() {
    use inupm_domain::{Deed, RuleHome, RulePlan, Trigger};
    let mut data = mock::workspace();
    let plan = RulePlan {
        name: "Kabari".into(),
        home: RuleHome::Project(PORTAL),
        trigger: Trigger::Late,
        conditions: Vec::new(),
        deeds: vec![Deed::Assign(RANI)],
    };
    let (id, _) = data.make_rule(&plan).expect("complete");
    let off = data.switch_rule(id, false).expect("it was on");
    assert!(data.set_project_archived(PORTAL, true));
    assert!(!data.undo_setup(off));
    assert!(!data.rule(id).expect("there").is_on);
    let gone = data.delete_rule(id).expect("it can go");
    assert!(data.undo_setup(gone), "what was deleted comes back");
    assert!(data.set_project_archived(PORTAL, false));
    assert!(data.undo_setup(off));
    assert!(data.rule(id).expect("there").is_on);
}

#[test]
fn what_keeps_a_task_from_going_back_is_known() {
    let mut data = mock::workspace();
    let task = tasks(&data).into_iter().find(|id| {
        let task = data.task(*id).expect("there");
        task.project == PORTAL && data.parent_of(*id).is_none()
    });
    let task = task.expect("one of the portal");
    let moved = data.move_to_project(task, SITE).expect("another project");
    assert!(!data.left_archived(&moved));
    assert!(data.set_project_archived(PORTAL, true));
    assert!(!data.undo_place(&moved) && data.left_archived(&moved));
    assert!(data.set_project_archived(PORTAL, false));
    assert!(data.undo_place(&moved));
}
