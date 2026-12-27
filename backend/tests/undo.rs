//! Taking back what one did, in any order, after others changed the same
//! thing: their work stays. Section 27 of the contract.
#![cfg(debug_assertions)]

mod common;

use common::{work::*, *};
use inupm_protocol::{
    Command, Dates, Day, Due, FieldId, FieldKind, FieldTrait, FieldValue, LabelField, MemberId,
    MessageId, OptionId, Priority, Project, ProjectField, ProjectId, Repeat, StageField, StageId,
    StepField, StepId, TagId, TaskField, TaskId, TemplateId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// Everything that has one value at a time, which `only_if` can name.
#[derive(Clone, Copy, Debug)]
enum Thing {
    Task(TaskId, &'static str),
    Step(StepId, &'static str),
    Value(FieldId),
    Project,
    Stage(StageId, &'static str),
    Field(FieldId, &'static str),
    Option(OptionId, &'static str),
    Tag(TagId, &'static str),
    Template(TemplateId),
    /// Which task a message is about.
    Link(MessageId),
}

struct Places {
    project: ProjectId,
    task: TaskId,
    owners: [MemberId; 3],
    wholes: [TaskId; 2],
}

fn word(nth: usize) -> String {
    ["Awal", "Satu", "Dua"][nth].to_owned()
}

fn day(nth: usize) -> Option<Due> {
    let day = 20_000 + i32::try_from(nth).unwrap();
    (nth > 0).then(|| Due {
        day: Day::try_from(day).unwrap(),
        minute: None,
    })
}

impl Places {
    /// The command that gives the thing its value number `to`, if it still has
    /// number `only_if`.
    fn set(&self, thing: Thing, to: usize, only_if: Option<usize>) -> Command {
        let label = |of, nth| match of {
            "name" => LabelField::Name { value: word(nth) },
            _ => LabelField::Color {
                value: nth.try_into().unwrap(),
            },
        };
        match thing {
            Thing::Task(task, of) => {
                let field = |nth| self.task_field(of, nth);
                let only_if = only_if.map(field);
                Command::ChangeTask {
                    task,
                    to: field(to),
                    only_if,
                }
            }
            Thing::Value(id) => {
                let field = |nth| TaskField::Value {
                    field: id,
                    value: (nth > 0).then(|| FieldValue::Text { value: word(nth) }),
                };
                Command::ChangeTask {
                    task: self.task,
                    to: field(to),
                    only_if: only_if.map(field),
                }
            }
            Thing::Step(step, of) => {
                let field = |nth: usize| match of {
                    "text" => StepField::Text { value: word(nth) },
                    "done" => StepField::Done { is_done: nth > 0 },
                    "owner" => StepField::Owner {
                        value: (nth > 0).then(|| self.owners[nth]),
                    },
                    _ => StepField::Due { value: day(nth) },
                };
                Command::ChangeStep {
                    step,
                    to: field(to),
                    only_if: only_if.map(field),
                }
            }
            Thing::Project => {
                let field = |nth| ProjectField::Name { value: word(nth) };
                Command::ChangeProject {
                    project: self.project,
                    to: field(to),
                    only_if: only_if.map(field),
                }
            }
            Thing::Stage(stage, of) => {
                let field = |nth: usize| match of {
                    "name" => StageField::Name {
                        value: (nth > 0).then(|| word(nth)),
                    },
                    _ => StageField::Color {
                        value: (nth > 0).then(|| nth.try_into().unwrap()),
                    },
                };
                Command::ChangeStage {
                    stage,
                    to: field(to),
                    only_if: only_if.map(field),
                }
            }
            Thing::Field(id, of) => {
                let field = |nth: usize| match of {
                    "name" => FieldTrait::Name { value: word(nth) },
                    _ => FieldTrait::Shown { is_shown: nth > 0 },
                };
                Command::ChangeField {
                    field: id,
                    to: field(to),
                    only_if: only_if.map(field),
                }
            }
            Thing::Option(option, of) => Command::ChangeOption {
                option,
                to: label(of, to),
                only_if: only_if.map(|nth| label(of, nth)),
            },
            Thing::Template(template) => Command::RenameTemplate {
                template,
                name: word(to),
                only_if: only_if.map(word),
            },
            Thing::Link(message) => match only_if {
                Some(now) => links_if(message, self.linked(to), self.linked(now)),
                None => links(message, self.linked(to)),
            },
            Thing::Tag(tag, of) => Command::ChangeTag {
                tag,
                to: label(of, to),
                only_if: only_if.map(|nth| label(of, nth)),
            },
        }
    }

    fn linked(&self, nth: usize) -> Option<TaskId> {
        (nth > 0).then(|| self.wholes[nth - 1])
    }

    fn task_field(&self, of: &str, nth: usize) -> TaskField {
        match of {
            "title" => TaskField::Title { value: word(nth) },
            "description" => TaskField::Description {
                value: if nth > 0 { word(nth) } else { String::new() },
            },
            "stage" => TaskField::Stage {
                value: stage(self.project, nth.try_into().unwrap()),
            },
            "priority" => TaskField::Priority {
                value: [Priority::Normal, Priority::High, Priority::Urgent][nth],
            },
            "owner" => TaskField::Owner {
                value: self.owners[nth],
            },
            "repeat" => TaskField::Repeat {
                value: [None, Some(Repeat::Day), Some(Repeat::Month { day: 31 })][nth],
            },
            "whole" => TaskField::Whole {
                value: (nth > 0).then(|| self.wholes[nth - 1]),
            },
            _ => TaskField::Dates {
                value: Dates {
                    start: None,
                    due: day(nth),
                },
            },
        }
    }

    /// Which of its values the thing has, as `person` sees it.
    async fn now(&self, person: &Person, thing: Thing) -> usize {
        let copy = person.copy().await;
        let task = copy.task(self.task).unwrap();
        let project: &Project = copy.projects().find(|it| it.id == self.project).unwrap();
        let nth = |is_it: &dyn Fn(usize) -> bool| (0..3).find(|nth| is_it(*nth)).unwrap();
        let color = |it: u64| usize::try_from(it).unwrap();
        match thing {
            Thing::Task(_, of) => nth(&|nth| match self.task_field(of, nth) {
                TaskField::Title { value } => task.title == value,
                TaskField::Description { value } => task.description == value,
                TaskField::Stage { value } => task.stage == value,
                TaskField::Priority { value } => task.priority == value,
                TaskField::Owner { value } => task.owner == value,
                TaskField::Repeat { value } => task.details.repeat == value,
                TaskField::Whole { value } => task.details.whole == value,
                TaskField::Dates { value } => task.dates == value,
                other => panic!("{other:?}"),
            }),
            Thing::Value(field) => {
                let value = task.details.values.iter().find(|it| it.field == field);
                value.map_or(0, |it| {
                    nth(&|nth| it.value == FieldValue::Text { value: word(nth) })
                })
            }
            Thing::Step(id, of) => {
                let step = task.details.steps.iter().find(|it| it.id == id).unwrap();
                match of {
                    "text" => nth(&|nth| step.text == word(nth)),
                    "done" => usize::from(step.is_done),
                    "owner" => step
                        .owner
                        .map_or(0, |it| nth(&|nth| self.owners[nth] == it)),
                    _ => nth(&|nth| step.due == day(nth)),
                }
            }
            Thing::Project => nth(&|nth| project.name == word(nth)),
            Thing::Stage(id, of) => {
                let stage = project.stages.iter().find(|it| it.id == id).unwrap();
                match of {
                    "name" => stage
                        .name
                        .as_ref()
                        .map_or(0, |it| nth(&|nth| *it == word(nth))),
                    _ => stage.color.map_or(0, color),
                }
            }
            Thing::Field(id, of) => {
                let field = project.fields.iter().find(|it| it.id == id).unwrap();
                match of {
                    "name" => nth(&|nth| field.name == word(nth)),
                    _ => usize::from(field.is_shown),
                }
            }
            Thing::Option(id, of) => {
                let mut options = project.fields.iter().flat_map(|it| &it.options);
                let option = options.find(|it| it.id == id).unwrap();
                match of {
                    "name" => nth(&|nth| option.name == word(nth)),
                    _ => color(option.color),
                }
            }
            Thing::Template(id) => {
                let template = copy.template(id).unwrap();
                nth(&|nth| template.name == word(nth))
            }
            Thing::Link(id) => {
                let link = copy.message(id).unwrap().task.as_ref();
                nth(&|nth| link.map(|it| it.task) == self.linked(nth))
            }
            Thing::Tag(id, of) => {
                let tag = copy.tag(id).unwrap();
                match of {
                    "name" => nth(&|nth| tag.name == word(nth)),
                    _ => color(tag.color),
                }
            }
        }
    }
}

/// Three people change every kind of thing and take it back, each their own
/// changes and in any order. What the thing has is always what the last one
/// gave it who was allowed to.
#[sqlx::test(migrator = "MIGRATOR")]
async fn undo_never_takes_what_others_did(pool: PgPool) {
    let world = World::new(pool).await;
    let people = [&world.rani, &world.dewi, &world.budi];
    let [rani, ..] = people;
    let project = rani.make_project("Awal", "AW").await;
    let task = rani.plan(project, "Awal").await;
    let places = Places {
        project,
        task,
        owners: people.map(|it| it.id),
        wholes: [
            rani.plan(project, "Induk 1").await,
            rani.plan(project, "Induk 2").await,
        ],
    };
    let step = rani.step(task, "Awal").await;
    let text = new_field(project, FieldKind::Text, "Teks", &[]);
    let choice = new_field(project, FieldKind::Choice, "Awal", &["Awal"]);
    let tag = rani.make_tag("Awal", None).await;
    let [value, field, option] = [text.id.get(), choice.id.get(), choice.options[0].id.get()];
    let [value, field] = [value, field].map(|it| FieldId::new(it).unwrap());
    let option = OptionId::new(option).unwrap();
    let grey = |option| Command::ChangeOption {
        option,
        to: LabelField::Color { value: 0 },
        only_if: None,
    };
    rani.do_all(vec![
        Command::AddField(text),
        Command::AddField(choice),
        grey(option),
        Command::ChangeTag {
            tag,
            to: LabelField::Color { value: 0 },
            only_if: None,
        },
    ])
    .await;

    let template = new_template(project, "Awal", vec![plan_of("", rani.id)]);
    let template_id = template.id;
    rani.act(Command::SaveTemplate(template)).await;
    let said = rani.say(rani.channel("umum").await, "Soal itu").await;
    let mut things = vec![
        Thing::Value(value),
        Thing::Project,
        Thing::Template(template_id),
        Thing::Link(said),
    ];
    let of_task = [
        "title",
        "description",
        "stage",
        "priority",
        "owner",
        "whole",
        "dates",
        "repeat",
    ];
    things.extend(of_task.map(|of| Thing::Task(task, of)));
    things.extend(["text", "done", "owner", "due"].map(|of| Thing::Step(step, of)));
    let review = stage(project, 3);
    for of in ["name", "other"] {
        things.push(Thing::Stage(review, of));
        things.push(Thing::Field(field, of));
        things.push(Thing::Option(option, of));
        things.push(Thing::Tag(tag, of));
    }
    let walks = things.into_iter().enumerate().map(|(seed, thing)| {
        let places = &places;
        async move {
            let mut dice = Dice(7 + u64::try_from(seed).unwrap());
            let has_two = matches!(thing, Thing::Step(_, "done") | Thing::Field(_, "other"));
            let values = if has_two { 2 } else { 3 };
            let mut now = 0;
            let mut done = Vec::<(usize, usize, usize)>::new();
            let mut kept = 0;
            for _ in 0..14 {
                let who = dice.roll(3);
                let mine: Vec<_> = (0..done.len()).filter(|nth| done[*nth].0 == who).collect();
                if let Some(nth) = dice.pick(&mine).filter(|_| dice.roll(2) == 0) {
                    let (_, from, to) = done.remove(nth);
                    people[who].act(places.set(thing, from, Some(to))).await;
                    if now == to {
                        now = from;
                    } else {
                        kept += 1;
                    }
                } else {
                    let to = dice.roll(values);
                    people[who].act(places.set(thing, to, None)).await;
                    if to != now {
                        done.push((who, now, to));
                    }
                    now = to;
                }
                assert_eq!(places.now(people[who], thing).await, now, "{thing:?}");
            }
            kept
        }
    });
    let mut kept = 0;
    for walk in walks {
        kept += walk.await;
    }
    assert!(kept > 10, "work of others was in the way: {kept}");
}
