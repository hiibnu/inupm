//! What hangs on tasks and projects, in the words of the server and of this
//! application.

use std::sync::Arc;

use inupm_protocol as wire;

use super::convert::{dates, day, status, wire_dates, wire_day};
use crate::{
    Amount, CommentId, Dates, Due, Field, FieldId, FieldKind, FieldOption, FieldValue, FileSource,
    GoalStatus, OptionId, ProjectFacts, ProjectId, Relation, Repeat, Step, StepId, Tag, TagId,
    TaskFile, TaskStatus, Template, TemplateId, Weekdays,
    tags::Fate,
    templates::{PlannedDue, TaskPlan},
};

pub(super) fn project_facts(of: &wire::ProjectFacts) -> ProjectFacts {
    ProjectFacts {
        client: of.client.as_str().into(),
        category: of.category.as_str().into(),
        deadline: of.deadline.map(day),
        health: of.health.map(goal_status),
    }
}

/// Also how a goal goes.
pub(super) fn goal_status(of: wire::GoalStatus) -> GoalStatus {
    match of {
        wire::GoalStatus::OnTrack => GoalStatus::OnTrack,
        wire::GoalStatus::AtRisk | wire::GoalStatus::Unknown => GoalStatus::AtRisk,
        wire::GoalStatus::Behind => GoalStatus::Behind,
    }
}

pub(super) fn wire_goal_status(of: GoalStatus) -> wire::GoalStatus {
    match of {
        GoalStatus::OnTrack => wire::GoalStatus::OnTrack,
        GoalStatus::AtRisk => wire::GoalStatus::AtRisk,
        GoalStatus::Behind => wire::GoalStatus::Behind,
    }
}

impl From<wire::GoalStatus> for GoalStatus {
    fn from(of: wire::GoalStatus) -> Self {
        goal_status(of)
    }
}

impl From<GoalStatus> for wire::GoalStatus {
    fn from(of: GoalStatus) -> Self {
        wire_goal_status(of)
    }
}

/// What this person said about a project that the server does not know yet.
pub(super) fn changed_facts(
    shown: &ProjectFacts,
    known: &wire::ProjectFacts,
) -> Vec<wire::ProjectField> {
    let before = project_facts(known);
    let mut changes = Vec::new();
    if shown.client != before.client {
        changes.push(wire::ProjectField::Client {
            value: shown.client.to_string(),
        });
    }
    if shown.category != before.category {
        changes.push(wire::ProjectField::Category {
            value: shown.category.to_string(),
        });
    }
    if shown.deadline != before.deadline {
        changes.push(wire::ProjectField::Deadline {
            day: shown.deadline.and_then(wire_day),
        });
    }
    if shown.health != before.health {
        changes.push(wire::ProjectField::Health {
            status: shown.health.map(wire_goal_status),
        });
    }
    changes
}

/// What a template does not say in a way that this version knows is left out.
pub(super) fn template(of: &wire::Template) -> Template {
    Template {
        id: of.id.into(),
        project: of.project.into(),
        name: of.name.as_str().into(),
        plans: of.plans.iter().map(plan).collect(),
        is_gone: false,
    }
}

fn plan(of: &wire::TaskPlan) -> TaskPlan {
    let values = of.values.iter();
    let steps = of.steps.iter().map(|it| {
        let step = Step {
            id: StepId(0),
            text: it.text.as_str().into(),
            is_done: false,
            owner: it.owner.map(Into::into),
            due: None,
        };
        (step, it.due.map(planned))
    });
    TaskPlan {
        title: of.title.as_str().into(),
        description: of.description.as_str().into(),
        priority: super::convert::priority(of.priority),
        owner: of.owner.into(),
        helpers: super::convert::people(&of.helpers),
        start: of.start,
        due: of.due.map(planned),
        tags: of.tags.iter().map(|it| (*it).into()).collect(),
        fields: values
            .filter_map(|it| Some((it.field.into(), value(&it.value)?)))
            .collect(),
        steps: steps.collect(),
        repeat: of.repeat.and_then(repeat),
        whole: of.whole.and_then(|it| usize::try_from(it).ok()),
    }
}

fn planned(of: wire::PlannedDue) -> PlannedDue {
    let due = due(Some(wire::Due {
        day: wire::Day::LAST,
        minute: of.minute,
    }));
    PlannedDue {
        after: of.after,
        time: due.and_then(Due::time),
    }
}

/// Nothing if no server can know something that it needs.
pub(super) fn wire_plan(of: &TaskPlan) -> Option<wire::TaskPlan> {
    let steps = of.steps.iter().map(|(step, due)| wire::PlannedStep {
        text: step.text.to_string(),
        owner: step.owner.and_then(crate::MemberId::on_wire),
        due: due.map(wire_planned),
    });
    let values = of.fields.iter().filter_map(|(field, value)| {
        Some(wire::ValueIn {
            field: field.on_wire()?,
            value: wire_value(value)?,
        })
    });
    let helpers = of.helpers.iter().filter_map(|it| it.on_wire());
    Some(wire::TaskPlan {
        title: of.title.to_string(),
        description: of.description.to_string(),
        priority: super::convert::wire_priority(of.priority),
        owner: of.owner.on_wire()?,
        helpers: helpers.collect(),
        start: of.start,
        due: of.due.map(wire_planned),
        tags: of.tags.iter().filter_map(|it| it.on_wire()).collect(),
        values: values.collect(),
        steps: steps.collect(),
        repeat: of.repeat.map(wire_repeat),
        whole: of.whole.and_then(|it| u32::try_from(it).ok()),
    })
}

fn wire_planned(of: PlannedDue) -> wire::PlannedDue {
    let any_day = Due::on(0).with_time(of.time);
    let due = dates_until(Some(any_day)).and_then(|it| it.due);
    wire::PlannedDue {
        after: of.after,
        minute: due.and_then(|it| it.minute),
    }
}

/// Whether both name the same files, and the screen has each where it is now.
pub(super) fn is_same_files(
    shown: &[TaskFile],
    known: &[wire::TaskFile],
    sources: &super::convert::Sources,
) -> bool {
    let mut pairs = shown.iter().zip(known);
    shown.len() == known.len()
        && pairs.all(|(shown, known)| {
            shown.file.id.0 == known.file.id.get()
                && *shown.file.name == *known.file.name
                && shown.by.0 == known.by.get()
                && match (&shown.file.source, sources.get(&known.file.id)) {
                    (shown, Some(source)) => shown == source,
                    (FileSource::Server { picture }, None) => {
                        *picture == known.file.picture.map(|it| (it.width, it.height))
                    }
                    (_, None) => false,
                }
        })
}

/// The files of a task, as the screen shows them.
pub(super) fn task_files(
    of: &[wire::TaskFile],
    sources: &super::convert::Sources,
    utc_offset: i64,
) -> Vec<TaskFile> {
    let files = of.iter().flat_map(|it| {
        let file = super::convert::files(std::slice::from_ref(&it.file), sources);
        file.into_iter().map(|file| TaskFile {
            file,
            by: it.by.into(),
            at: crate::Moment::of(it.at, utc_offset),
        })
    });
    files.collect()
}

macro_rules! ids {
    ($($name:ident),* $(,)?) => {$(
        impl From<wire::$name> for $name {
            fn from(id: wire::$name) -> Self {
                Self(id.get())
            }
        }

        impl $name {
            /// Nothing if no server can know it.
            pub fn on_wire(self) -> Option<wire::$name> {
                wire::$name::new(self.0)
            }
        }
    )*};
}

ids!(CommentId, FieldId, OptionId, StepId, TagId, TemplateId);

/// Nothing for a rhythm of a newer version.
pub(super) fn repeat(of: wire::Repeat) -> Option<Repeat> {
    Some(match of {
        wire::Repeat::Day => Repeat::Daily,
        wire::Repeat::WorkDay => Repeat::WorkDays,
        wire::Repeat::Week => Repeat::Weekly,
        wire::Repeat::TwoWeeks => Repeat::Fortnightly,
        wire::Repeat::Month { day } => Repeat::Monthly(day.into()),
        wire::Repeat::Weekdays { days } => {
            let is_on = |day: &u32| days & 1 << day != 0;
            Repeat::On(Weekdays::new((0..7).filter(is_on))?)
        }
        wire::Repeat::Unknown => return None,
    })
}

pub(super) fn wire_repeat(of: Repeat) -> wire::Repeat {
    match of {
        Repeat::Daily => wire::Repeat::Day,
        Repeat::WorkDays => wire::Repeat::WorkDay,
        Repeat::Weekly => wire::Repeat::Week,
        Repeat::Fortnightly => wire::Repeat::TwoWeeks,
        Repeat::Monthly(day) => wire::Repeat::Month {
            day: u8::try_from(day.clamp(1, 31)).unwrap_or(31),
        },
        Repeat::On(days) => wire::Repeat::Weekdays {
            days: days.iter().fold(0, |set, day| set | 1 << day),
        },
    }
}

pub(super) fn wire_kind(of: TaskStatus) -> wire::StageKind {
    match of {
        TaskStatus::NotStarted => wire::StageKind::NotStarted,
        TaskStatus::InProgress => wire::StageKind::InProgress,
        TaskStatus::InReview => wire::StageKind::InReview,
        TaskStatus::Blocked => wire::StageKind::Blocked,
        TaskStatus::Done => wire::StageKind::Done,
    }
}

pub(super) fn due(of: Option<wire::Due>) -> Option<Due> {
    dates(wire::Dates {
        start: None,
        due: of,
    })
    .due
}

/// Nothing if the day is beyond the calendar of the server.
pub(super) fn dates_until(of: Option<Due>) -> Option<wire::Dates> {
    wire_dates(Dates {
        start: None,
        due: of,
    })
}

pub(super) fn step(of: &wire::Step) -> Step {
    Step {
        id: of.id.into(),
        text: of.text.as_str().into(),
        is_done: of.is_done,
        owner: of.owner.map(Into::into),
        due: due(of.due),
    }
}

pub(super) fn new_step(of: &Step) -> Option<wire::NewStep> {
    let owner = match of.owner {
        Some(owner) => Some(owner.on_wire()?),
        None => None,
    };
    Some(wire::NewStep {
        id: of.id.on_wire()?,
        text: of.text.to_string(),
        owner,
        due: dates_until(of.due)?.due,
    })
}

/// Nothing for a kind that this version does not know. The whole field is left
/// out then.
pub(super) fn field_kind(of: wire::FieldKind) -> Option<FieldKind> {
    Some(match of {
        wire::FieldKind::Text => FieldKind::Text,
        wire::FieldKind::Number => FieldKind::Number,
        wire::FieldKind::Choice => FieldKind::Choice,
        wire::FieldKind::Date => FieldKind::Date,
        wire::FieldKind::Person => FieldKind::Person,
        wire::FieldKind::Checkbox => FieldKind::Checkbox,
        wire::FieldKind::Unknown => return None,
    })
}

pub(super) fn wire_field_kind(of: FieldKind) -> wire::FieldKind {
    match of {
        FieldKind::Text => wire::FieldKind::Text,
        FieldKind::Number => wire::FieldKind::Number,
        FieldKind::Choice => wire::FieldKind::Choice,
        FieldKind::Date => wire::FieldKind::Date,
        FieldKind::Person => wire::FieldKind::Person,
        FieldKind::Checkbox => wire::FieldKind::Checkbox,
    }
}

pub(super) fn field(of: &wire::Field, project: ProjectId) -> Option<Field> {
    let options = of.options.iter().map(option).collect();
    let kind = field_kind(of.kind)?;
    let name = of.name.as_str().into();
    Some(Field::shared(
        of.id.into(),
        project,
        name,
        kind,
        of.is_shown,
        options,
    ))
}

pub(super) fn option(of: &wire::FieldOption) -> FieldOption {
    FieldOption::shared(of.id.into(), of.name.as_str().into(), of.color)
}

pub(super) fn new_option(of: &FieldOption) -> Option<wire::NewOption> {
    Some(wire::NewOption {
        id: of.id.on_wire()?,
        name: of.name.to_string(),
        color: of.color,
    })
}

/// Nothing for one that this version cannot show.
pub(super) fn value(of: &wire::FieldValue) -> Option<FieldValue> {
    Some(match of {
        wire::FieldValue::Text { value } => FieldValue::Text(value.as_str().into()),
        wire::FieldValue::Number { value } => FieldValue::Number(Amount::thousandths(*value)),
        wire::FieldValue::Choice { option } => FieldValue::Choice((*option).into()),
        wire::FieldValue::Date { day: of } => FieldValue::Date(day(*of)),
        wire::FieldValue::Person { member } => FieldValue::Person((*member).into()),
        wire::FieldValue::Checked => FieldValue::Checked,
        wire::FieldValue::Unknown => return None,
    })
}

pub(super) fn wire_value(of: &FieldValue) -> Option<wire::FieldValue> {
    Some(match of {
        FieldValue::Text(value) => wire::FieldValue::Text {
            value: value.to_string(),
        },
        FieldValue::Number(value) => wire::FieldValue::Number {
            value: value.in_thousandths(),
        },
        FieldValue::Choice(option) => wire::FieldValue::Choice {
            option: option.on_wire()?,
        },
        FieldValue::Date(day) => wire::FieldValue::Date {
            day: wire_day(*day)?,
        },
        FieldValue::Person(member) => wire::FieldValue::Person {
            member: member.on_wire()?,
        },
        FieldValue::Checked => wire::FieldValue::Checked,
    })
}

pub(super) fn relation(of: wire::RelationKind) -> Option<Relation> {
    Some(match of {
        wire::RelationKind::BlockedBy => Relation::BlockedBy,
        wire::RelationKind::Blocks => Relation::Blocks,
        wire::RelationKind::Related => Relation::Related,
        wire::RelationKind::Unknown => return None,
    })
}

pub(super) fn wire_relation(of: Relation) -> wire::RelationKind {
    match of {
        Relation::BlockedBy => wire::RelationKind::BlockedBy,
        Relation::Blocks => wire::RelationKind::Blocks,
        Relation::Related => wire::RelationKind::Related,
    }
}

pub(super) fn fate(of: Option<wire::TagFate>) -> Fate {
    match of {
        None => Fate::Live,
        Some(wire::TagFate::MergedInto { tag }) => Fate::MergedInto(tag.into()),
        Some(wire::TagFate::Deleted | wire::TagFate::Unknown) => Fate::Deleted,
    }
}

pub(super) fn tag(of: &wire::Tag) -> Tag {
    let mut tag = Tag::new(of.id.into(), Arc::from(of.name.as_str()));
    tag.color = of.color;
    tag.fate = fate(of.fate);
    tag.is_private = of.private_in.is_some();
    tag
}

/// The five statuses that every project begins with.
pub(super) fn standard_stages(project: ProjectId) -> Vec<wire::Stage> {
    let stages = TaskStatus::ALL.into_iter().filter_map(|kind| {
        Some(wire::Stage {
            id: crate::stages::standard_stage(project, kind).on_wire()?,
            kind: wire_kind(kind),
            name: None,
            color: None,
        })
    });
    stages.collect()
}

/// How far a stage is, also of a kind that this version does not know.
pub(super) fn is_kind(stage: &wire::Stage, kind: TaskStatus) -> bool {
    status(stage.kind) == kind
}

/// Whether the screen shows a value as it is on the server.
pub(super) fn is_same_value(shown: &FieldValue, known: &wire::FieldValue) -> bool {
    match (shown, known) {
        (FieldValue::Text(shown), wire::FieldValue::Text { value }) => **shown == **value,
        _ => value(known).as_ref() == Some(shown),
    }
}

/// Whether a task says the same in its fields, whatever they mean by now.
pub(super) fn is_same_values(shown: &[(FieldId, FieldValue)], known: &[wire::ValueIn]) -> bool {
    let mut pairs = shown.iter().zip(known);
    shown.len() == known.len()
        && pairs.all(|((field, shown), known)| {
            field.0 == known.field.get() && is_same_value(shown, &known.value)
        })
}

pub(super) fn is_same_step(shown: &Step, known: &wire::Step) -> bool {
    shown.id.0 == known.id.get()
        && *shown.text == *known.text
        && shown.is_done == known.is_done
        && shown.owner.map(|it| it.0) == known.owner.map(wire::MemberId::get)
        && shown.due == due(known.due)
}
