//! The commands of step 4, and their names on the wire.

use inupm_protocol::{
    Batch, Command, CommandId, Dates, Day, Emoji, FieldKind, FieldTrait, FieldValue, GoalStatus,
    LabelField, LinkIs, NewComment, NewDetails, NewField, NewMessage, NewOption, NewProject,
    NewStage, NewStep, NewTask, NewTemplate, Origin, Priority, ProjectField, RelationIs,
    RelationKind, Repeat, StageField, StageKind, StepField, TaskField,
};
use serde_json::{json, to_value};

use super::{due, id, is_written, plan, returns, values};

pub(crate) fn commands() -> Vec<Command> {
    let mut commands = in_projects();
    commands.extend(on_fields());
    commands.extend(of_tags_and_templates());
    commands.extend(on_tasks());
    commands.extend(on_steps_and_comments());
    commands
}

fn in_projects() -> Vec<Command> {
    vec![
        Command::CreateProject(NewProject {
            id: id(9),
            name: "Gudang".into(),
            prefix: "GD".into(),
        }),
        Command::ChangeProject {
            project: id(9),
            to: ProjectField::Archived { is_archived: true },
            only_if: Some(ProjectField::Archived { is_archived: false }),
        },
        Command::ChangeProject {
            project: id(9),
            to: ProjectField::Client {
                value: "PT Sumber Rejeki".into(),
            },
            only_if: None,
        },
        Command::ChangeProject {
            project: id(9),
            to: ProjectField::Category {
                value: "Produk digital".into(),
            },
            only_if: Some(ProjectField::Category {
                value: String::new(),
            }),
        },
        Command::ChangeProject {
            project: id(9),
            to: ProjectField::Deadline {
                day: Day::new(20_800),
            },
            only_if: Some(ProjectField::Deadline { day: None }),
        },
        Command::ChangeProject {
            project: id(9),
            to: ProjectField::Health { status: None },
            only_if: Some(ProjectField::Health {
                status: Some(GoalStatus::Behind),
            }),
        },
        Command::ChangeProject {
            project: id(9),
            to: ProjectField::Restricted {
                is_restricted: true,
            },
            only_if: None,
        },
        Command::SetProjectMember {
            project: id(9),
            member: id(2),
            is_in: true,
        },
        Command::AddStage(NewStage {
            id: id(95),
            project: id(9),
            kind: StageKind::InReview,
            name: "Dicek".into(),
            color: Some(1),
            after: Some(id(91)),
        }),
        Command::ChangeStage {
            stage: id(95),
            to: StageField::Color { value: None },
            only_if: Some(StageField::Color { value: Some(1) }),
        },
        Command::PlaceStage {
            stage: id(95),
            after: None,
        },
        Command::DeleteStage {
            stage: id(95),
            into: id(90),
        },
        Command::RestoreStage { stage: id(95) },
    ]
}

fn on_fields() -> Vec<Command> {
    let label = || LabelField::Name {
        value: "Timur".into(),
    };
    let option = || NewOption {
        id: id(41),
        name: "Timur".into(),
        color: 2,
    };
    vec![
        Command::AddField(NewField {
            id: id(40),
            project: id(9),
            name: "Wilayah".into(),
            kind: FieldKind::Choice,
            is_shown: true,
            options: vec![option()],
        }),
        Command::ChangeField {
            field: id(40),
            to: FieldTrait::Shown { is_shown: false },
            only_if: None,
        },
        Command::PlaceField {
            field: id(40),
            after: Some(id(31)),
        },
        Command::DeleteField { field: id(40) },
        Command::RestoreField { field: id(40) },
        Command::AddOption {
            field: id(40),
            option: option(),
        },
        Command::ChangeOption {
            option: id(41),
            to: label(),
            only_if: Some(label()),
        },
        Command::DeleteOption { option: id(41) },
        Command::RestoreOption { option: id(41) },
    ]
}

fn of_tags_and_templates() -> Vec<Command> {
    vec![
        Command::CreateTag {
            id: id(20),
            name: "rak".into(),
            color: 7,
            private_in: Some(id(9)),
        },
        Command::ChangeTag {
            tag: id(20),
            to: LabelField::Color { value: 3 },
            only_if: None,
        },
        Command::MergeTag {
            tag: id(20),
            into: id(21),
        },
        Command::DeleteTag { tag: id(20) },
        Command::RestoreTag {
            tag: id(20),
            from: Some(id(21)),
        },
        Command::SaveTemplate(NewTemplate {
            id: id(80),
            project: id(9),
            name: "Cabang baru".into(),
            plans: vec![plan()],
        }),
        Command::RenameTemplate {
            template: id(80),
            name: "Cabang".into(),
            only_if: Some("Cabang baru".into()),
        },
        Command::DeleteTemplate { template: id(80) },
        Command::RestoreTemplate { template: id(80) },
    ]
}

fn new_task() -> NewTask {
    NewTask {
        id: id(12),
        project: id(9),
        title: "Pesan rak".into(),
        description: String::new(),
        stage: id(90),
        priority: Priority::Normal,
        owner: id(1),
        dates: Dates::default(),
        after: None,
        details: NewDetails {
            whole: Some(id(11)),
            helpers: vec![id(2)],
            tags: vec![id(20)],
            steps: vec![NewStep {
                id: id(51),
                text: "Ukur".into(),
                owner: Some(id(1)),
                due: Some(due()),
            }],
            values: values(),
            files: vec![id(60)],
            repeat: Some(Repeat::Weekdays { days: 0b1_0101 }),
            origin: Some(Origin::Template { template: id(80) }),
        },
    }
}

fn on_tasks() -> Vec<Command> {
    let change = |to| Command::ChangeTask {
        task: id(12),
        to,
        only_if: None,
    };
    let from_task = NewTask {
        details: NewDetails {
            origin: Some(Origin::Task { task: id(11) }),
            ..NewDetails::default()
        },
        ..new_task()
    };
    vec![
        Command::CreateTasks {
            tasks: vec![new_task(), from_task],
        },
        change(TaskField::Whole { value: None }),
        change(TaskField::Repeat {
            value: Some(Repeat::WorkDay),
        }),
        change(TaskField::Value {
            field: id(31),
            value: Some(FieldValue::Checked),
        }),
        Command::TagTask {
            task: id(12),
            tag: id(20),
            is_on: true,
            before: Some(id(21)),
        },
        Command::SetHelper {
            task: id(12),
            member: id(2),
            is_helping: false,
        },
        Command::MoveTask {
            task: id(12),
            to: id(8),
            from: id(9),
        },
        Command::Relate {
            task: id(12),
            other: id(13),
            kind: Some(RelationKind::Blocks),
            only_if: Some(RelationIs { kind: None }),
        },
        Command::AddTaskFiles {
            task: id(12),
            files: vec![id(60)],
        },
        Command::RemoveTaskFile {
            task: id(12),
            file: id(60),
        },
        Command::RestoreTaskFile {
            task: id(12),
            file: id(60),
        },
        Command::LinkMessage {
            message: id(30),
            task: None,
            only_if: Some(LinkIs { task: Some(id(12)) }),
        },
        Command::SendMessage(NewMessage {
            shares: Some(id(12)),
            ..NewMessage::text(id(30), id(5), "")
        }),
    ]
}

fn on_steps_and_comments() -> Vec<Command> {
    let step = |to, only_if| Command::ChangeStep {
        step: id(51),
        to,
        only_if,
    };
    vec![
        Command::AddStep {
            task: id(12),
            step: NewStep {
                id: id(51),
                text: "Ukur".into(),
                owner: None,
                due: None,
            },
            after: Some(id(50)),
        },
        step(StepField::Done { is_done: true }, None),
        step(
            StepField::Text {
                value: "Ukur lagi".into(),
            },
            None,
        ),
        step(
            StepField::Owner { value: None },
            Some(StepField::Owner { value: Some(id(2)) }),
        ),
        step(StepField::Due { value: Some(due()) }, None),
        Command::PlaceStep {
            step: id(51),
            after: None,
        },
        Command::DeleteStep { step: id(51) },
        Command::RestoreStep { step: id(51) },
        Command::AddComment(NewComment {
            id: id(70),
            task: id(12),
            body: "Sudah".into(),
            answers: Some(id(69)),
            files: vec![id(61)],
        }),
        Command::EditComment {
            comment: id(70),
            body: "Belum".into(),
        },
        Command::DeleteComment { comment: id(70) },
        Command::RestoreComment { comment: id(70) },
        Command::ReactToComment {
            comment: id(70),
            emoji: Emoji::Custom { id: id(3) },
            is_on: true,
        },
    ]
}

#[test]
fn commands_return() {
    for command in commands() {
        returns(&command);
    }
    returns(&Batch {
        id: CommandId::from_bytes([1; 16]),
        commands: commands(),
    });
}

/// The words on the wire, which nobody may change by renaming something here.
#[test]
fn commands_have_these_names() {
    let name = |command: &Command| {
        let json = to_value(command).expect("it can be written");
        json["command"].as_str().expect("a name").to_owned()
    };
    let names: Vec<_> = commands().iter().map(name).collect();
    let expected = "create_project change_project change_project change_project change_project \
        change_project change_project set_project_member add_stage change_stage place_stage delete_stage restore_stage add_field change_field place_field delete_field restore_field add_option \
        change_option delete_option restore_option create_tag change_tag merge_tag delete_tag \
        restore_tag save_template rename_template delete_template restore_template create_tasks \
        change_task change_task change_task tag_task set_helper move_task relate add_task_files \
        remove_task_file restore_task_file link_message send_message add_step change_step \
        change_step change_step change_step place_step delete_step restore_step add_comment \
        edit_comment delete_comment restore_comment react_to_comment";
    assert_eq!(names.join(" "), expected);
    // `field` says which kind of value it is, so the ID has another name.
    is_written(
        &TaskField::Value {
            field: id(31),
            value: Some(FieldValue::Number { value: 2_500 }),
        },
        &json!({ "field": "value", "in": 31, "value": { "type": "number", "value": 2500 } }),
    );
    is_written(
        &Command::LinkMessage {
            message: id(30),
            task: Some(id(12)),
            only_if: Some(LinkIs { task: None }),
        },
        &json!({ "command": "link_message", "message": 30, "task": 12, "only_if": {} }),
    );
    // Nothing on it, and not whatever it has.
    is_written(
        &Command::LinkMessage {
            message: id(30),
            task: Some(id(12)),
            only_if: None,
        },
        &json!({ "command": "link_message", "message": 30, "task": 12 }),
    );
}
