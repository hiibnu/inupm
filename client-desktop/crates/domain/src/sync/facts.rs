//! One thing that is set about a project, about something in it, about a
//! message, or between two tasks. All of them follow the same rule: the last one wins, and whoever takes
//! a change back never overwrites what someone else decided since.

use inupm_protocol as wire;
use serde::{Deserialize, Serialize};
use wire::{
    Command, FieldTrait, LabelField, LinkIs, ProjectField, RelationIs, RelationKind, StageField,
    StepField,
};

use super::view::View;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub(super) enum Fact {
    Project {
        project: wire::ProjectId,
        value: ProjectField,
    },
    Stage {
        stage: wire::StageId,
        value: StageField,
    },
    Field {
        field: wire::FieldId,
        value: FieldTrait,
    },
    Option {
        option: wire::OptionId,
        value: LabelField,
    },
    Tag {
        tag: wire::TagId,
        value: LabelField,
    },
    Step {
        step: wire::StepId,
        value: StepField,
    },
    /// What `other`, the one with the higher ID, is to `task`.
    Relation {
        task: wire::TaskId,
        other: wire::TaskId,
        kind: Option<RelationKind>,
    },
    Template {
        template: wire::TemplateId,
        name: String,
    },
    Team {
        team: wire::TeamId,
        name: String,
    },
    /// The task that a message is about.
    Link {
        message: wire::MessageId,
        task: Option<wire::TaskId>,
    },
}

fn project_now(known: &wire::Project, like: &ProjectField) -> Option<ProjectField> {
    Some(match like {
        ProjectField::Name { .. } => ProjectField::Name {
            value: known.name.clone(),
        },
        ProjectField::Archived { .. } => ProjectField::Archived {
            is_archived: known.is_archived,
        },
        ProjectField::Restricted { .. } => ProjectField::Restricted {
            is_restricted: known.is_restricted,
        },
        other => return known.facts.now(other),
    })
}

impl Fact {
    pub fn relation(task: wire::TaskId, other: wire::TaskId, kind: Option<RelationKind>) -> Self {
        if task < other {
            Self::Relation { task, other, kind }
        } else {
            Self::Relation {
                task: other,
                other: task,
                kind: kind.map(RelationKind::opposite),
            }
        }
    }

    /// Whether both are about the same thing, whatever they say.
    pub fn is_same_thing(&self, to: &Self) -> bool {
        match (self, to) {
            (
                Self::Project { project, value },
                Self::Project {
                    project: other,
                    value: to,
                },
            ) => project == other && value.is_same_field(to),
            (
                Self::Stage { stage, value },
                Self::Stage {
                    stage: other,
                    value: to,
                },
            ) => stage == other && value.is_same_field(to),
            (
                Self::Field { field, value },
                Self::Field {
                    field: other,
                    value: to,
                },
            ) => field == other && value.is_same_field(to),
            (
                Self::Option { option, value },
                Self::Option {
                    option: other,
                    value: to,
                },
            ) => option == other && value.is_same_field(to),
            (
                Self::Tag { tag, value },
                Self::Tag {
                    tag: other,
                    value: to,
                },
            ) => tag == other && value.is_same_field(to),
            (
                Self::Step { step, value },
                Self::Step {
                    step: other,
                    value: to,
                },
            ) => step == other && value.is_same_field(to),
            (
                Self::Relation { task, other, .. },
                Self::Relation {
                    task: one,
                    other: two,
                    ..
                },
            ) => (task, other) == (one, two),
            (
                Self::Template { template, .. },
                Self::Template {
                    template: other, ..
                },
            ) => template == other,
            (Self::Team { team, .. }, Self::Team { team: other, .. }) => team == other,
            (Self::Link { message, .. }, Self::Link { message: other, .. }) => message == other,
            _ => false,
        }
    }

    /// What a command sets, and what has to be there for that.
    pub fn of(command: &Command) -> Option<(Self, Option<Self>)> {
        Some(match command {
            Command::ChangeProject {
                project,
                to,
                only_if,
            } => {
                let of = |value: &ProjectField| Self::Project {
                    project: *project,
                    value: value.clone(),
                };
                (of(to), only_if.as_ref().map(of))
            }
            Command::ChangeStage { stage, to, only_if } => {
                let of = |value: &StageField| Self::Stage {
                    stage: *stage,
                    value: value.clone(),
                };
                (of(to), only_if.as_ref().map(of))
            }
            Command::ChangeField { field, to, only_if } => {
                let of = |value: &FieldTrait| Self::Field {
                    field: *field,
                    value: value.clone(),
                };
                (of(to), only_if.as_ref().map(of))
            }
            Command::ChangeOption {
                option,
                to,
                only_if,
            } => {
                let of = |value: &LabelField| Self::Option {
                    option: *option,
                    value: value.clone(),
                };
                (of(to), only_if.as_ref().map(of))
            }
            Command::ChangeTag { tag, to, only_if } => {
                let of = |value: &LabelField| Self::Tag {
                    tag: *tag,
                    value: value.clone(),
                };
                (of(to), only_if.as_ref().map(of))
            }
            Command::ChangeStep { step, to, only_if } => {
                let of = |value: &StepField| Self::Step {
                    step: *step,
                    value: value.clone(),
                };
                (of(to), only_if.as_ref().map(of))
            }
            Command::Relate {
                task,
                other,
                kind,
                only_if,
            } => {
                let of = |kind| Self::relation(*task, *other, kind);
                (of(*kind), only_if.map(|it| of(it.kind)))
            }
            Command::RenameTemplate {
                template,
                name,
                only_if,
            } => {
                let of = |name: &String| Self::Template {
                    template: *template,
                    name: name.clone(),
                };
                (of(name), only_if.as_ref().map(of))
            }
            Command::RenameTeam {
                team,
                name,
                only_if,
            } => {
                let of = |name: &String| Self::Team {
                    team: *team,
                    name: name.clone(),
                };
                (of(name), only_if.as_ref().map(of))
            }
            Command::LinkMessage {
                message,
                task,
                only_if,
            } => {
                let of = |task| Self::Link {
                    message: *message,
                    task,
                };
                (of(*task), only_if.map(|it| of(it.task)))
            }
            _ => return None,
        })
    }

    pub fn into_command(self, only_if: Option<Self>) -> Command {
        match self {
            Self::Project { project, value } => Command::ChangeProject {
                project,
                to: value,
                only_if: only_if.and_then(|it| match it {
                    Self::Project { value, .. } => Some(value),
                    _ => None,
                }),
            },
            Self::Stage { stage, value } => Command::ChangeStage {
                stage,
                to: value,
                only_if: only_if.and_then(|it| match it {
                    Self::Stage { value, .. } => Some(value),
                    _ => None,
                }),
            },
            Self::Field { field, value } => Command::ChangeField {
                field,
                to: value,
                only_if: only_if.and_then(|it| match it {
                    Self::Field { value, .. } => Some(value),
                    _ => None,
                }),
            },
            Self::Option { option, value } => Command::ChangeOption {
                option,
                to: value,
                only_if: only_if.and_then(|it| match it {
                    Self::Option { value, .. } => Some(value),
                    _ => None,
                }),
            },
            Self::Tag { tag, value } => Command::ChangeTag {
                tag,
                to: value,
                only_if: only_if.and_then(|it| match it {
                    Self::Tag { value, .. } => Some(value),
                    _ => None,
                }),
            },
            Self::Step { step, value } => Command::ChangeStep {
                step,
                to: value,
                only_if: only_if.and_then(|it| match it {
                    Self::Step { value, .. } => Some(value),
                    _ => None,
                }),
            },
            Self::Relation { task, other, kind } => Command::Relate {
                task,
                other,
                kind,
                only_if: only_if.and_then(|it| match it {
                    Self::Relation { kind, .. } => Some(RelationIs { kind }),
                    _ => None,
                }),
            },
            Self::Template { template, name } => Command::RenameTemplate {
                template,
                name,
                only_if: only_if.and_then(|it| match it {
                    Self::Template { name, .. } => Some(name),
                    _ => None,
                }),
            },
            Self::Team { team, name } => Command::RenameTeam {
                team,
                name,
                only_if: only_if.and_then(|it| match it {
                    Self::Team { name, .. } => Some(name),
                    _ => None,
                }),
            },
            Self::Link { message, task } => Command::LinkMessage {
                message,
                task,
                only_if: only_if.and_then(|it| match it {
                    Self::Link { task, .. } => Some(LinkIs { task }),
                    _ => None,
                }),
            },
        }
    }

    /// What a view says about the same thing. Nothing if it is not there.
    pub fn now(&self, view: &View) -> Option<Self> {
        Some(match self {
            Self::Project { project, value } => {
                let known = view.projects.get(&(*project).into())?;
                Self::Project {
                    project: *project,
                    value: project_now(known, value)?,
                }
            }
            Self::Stage { stage, value } => {
                let known = view.stage(*stage)?;
                Self::Stage {
                    stage: *stage,
                    value: match value {
                        StageField::Name { .. } => StageField::Name {
                            value: known.name.clone(),
                        },
                        StageField::Color { .. } => StageField::Color { value: known.color },
                        StageField::Unknown => return None,
                    },
                }
            }
            Self::Field { field, value } => {
                let known = view.known_field(*field)?;
                Self::Field {
                    field: *field,
                    value: match value {
                        FieldTrait::Name { .. } => FieldTrait::Name {
                            value: known.name.clone(),
                        },
                        FieldTrait::Shown { .. } => FieldTrait::Shown {
                            is_shown: known.is_shown,
                        },
                        FieldTrait::Unknown => return None,
                    },
                }
            }
            Self::Option { option, value } => {
                let known = view.option(*option)?;
                Self::Option {
                    option: *option,
                    value: label(value, &known.name, known.color)?,
                }
            }
            Self::Tag { tag, value } => {
                let known = view.tags.get(tag).filter(|it| it.fate.is_none())?;
                Self::Tag {
                    tag: *tag,
                    value: label(value, &known.name, known.color)?,
                }
            }
            Self::Step { step, value } => {
                let known = view.step(*step)?;
                Self::Step {
                    step: *step,
                    value: match value {
                        StepField::Text { .. } => StepField::Text {
                            value: known.text.clone(),
                        },
                        StepField::Done { .. } => StepField::Done {
                            is_done: known.is_done,
                        },
                        StepField::Owner { .. } => StepField::Owner { value: known.owner },
                        StepField::Due { .. } => StepField::Due { value: known.due },
                        StepField::Unknown => return None,
                    },
                }
            }
            Self::Relation { task, other, .. } => {
                let is_there = |id: &wire::TaskId| view.tasks.contains_key(&(*id).into());
                if !is_there(task) || !is_there(other) {
                    return None;
                }
                Self::Relation {
                    task: *task,
                    other: *other,
                    kind: view.relation(*task, *other),
                }
            }
            Self::Template { template, .. } => Self::Template {
                template: *template,
                name: view.templates.get(template)?.name.clone(),
            },
            Self::Team { team, .. } => Self::Team {
                team: *team,
                name: view.personal.teams.get(team)?.name.clone(),
            },
            Self::Link { message, .. } => Self::Link {
                message: *message,
                task: view.task_of(&view.line((*message).into())?.record),
            },
        })
    }
}

fn label(like: &LabelField, name: &str, color: u64) -> Option<LabelField> {
    Some(match like {
        LabelField::Name { .. } => LabelField::Name {
            value: name.to_owned(),
        },
        LabelField::Color { .. } => LabelField::Color { value: color },
        LabelField::Unknown => return None,
    })
}
