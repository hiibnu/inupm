//! That everyone who follows the deliveries ends with what the server has,
//! whatever happens to projects, tags, and tasks at the same time, and that
//! nobody hears of what is private to someone else.
#![cfg(debug_assertions)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{work::*, *};
use inupm_protocol::{
    Command, CommentId, ConversationId, FieldKind, FieldTrait, FieldValue, FileId, LabelField,
    Load, NewDetails, Outcome, Priority, Project, ProjectId, Record, RelationKind, Repeat, Scope,
    Seq, StageField, StageId, StageKind, StepField, StepId, Tag, TagFate, TagId, TaskField, TaskId,
    TemplateId,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

/// What someone deleted themselves, so that they can bring it back.
#[derive(Default)]
struct Gone {
    tasks: Vec<TaskId>,
    stages: Vec<StageId>,
    steps: Vec<StepId>,
    tags: Vec<TagId>,
    fields: Vec<inupm_protocol::FieldId>,
    options: Vec<inupm_protocol::OptionId>,
    comments: Vec<CommentId>,
    files: Vec<(TaskId, FileId)>,
    templates: Vec<TemplateId>,
}

/// One person with what they see, who does something with it.
struct Walker<'a> {
    person: &'a Person,
    dice: Dice,
    people: [inupm_protocol::MemberId; 3],
    /// What nobody else may ever hear.
    secret: String,
    /// Tasks in the private project that once had a secret in them.
    marked: BTreeSet<TaskId>,
    /// Whether the copy knows all that this person did, so that they do not
    /// take something out of the private project whose secret they overlook.
    is_current: bool,
    gone: Gone,
    /// Files that are on no task yet.
    fresh: Vec<FileId>,
    umum: ConversationId,
}

impl Walker<'_> {
    fn word(&mut self, is_private: bool) -> String {
        let number = self.dice.roll(12);
        if is_private {
            format!("{} {number}", self.secret)
        } else {
            format!("kata {number}")
        }
    }

    fn details(&mut self, project: &Project, copy: &Copy) -> NewDetails {
        let is_private = project.is_private;
        let tasks = copy.tasks();
        let near = tasks.iter().filter(|it| it.project == project.id);
        let near: Vec<_> = near.map(|it| it.id).collect();
        let tags: Vec<_> = usable_tags(copy, is_private);
        let mut details = NewDetails::default();
        if self.dice.roll(2) == 0 {
            details.whole = self.dice.pick(&near);
        }
        details.tags.extend(self.dice.pick(&tags));
        let text = self.word(is_private);
        details.steps.push(new_step(&text));
        details
    }

    fn step(&mut self, copy: &Copy) -> Option<(TaskId, StepId, bool)> {
        let tasks = copy.tasks();
        let steps = tasks.iter().flat_map(|task| {
            let steps = task.details.steps.iter();
            steps.map(|it| (task.id, it.id, is_private(copy, task.project)))
        });
        let steps: Vec<_> = steps.collect();
        self.dice.pick(&steps)
    }

    /// Something to do with a task.
    fn on_a_task(&mut self, copy: &Copy) -> Option<Command> {
        let tasks = copy.tasks();
        let task = self.dice.pick(&tasks)?;
        let id = task.id;
        let hidden = is_private(copy, task.project);
        let project = copy.projects().find(|it| it.id == task.project)?;
        let near = tasks.iter().filter(|it| it.project == task.project);
        let near: Vec<_> = near.map(|it| it.id).collect();
        let all: Vec<_> = tasks.iter().map(|it| it.id).collect();
        let person = self.dice.pick(&self.people)?;
        Some(match self.dice.roll(22) {
            0 => {
                if hidden {
                    self.marked.insert(id);
                }
                sets(id, title(&self.word(hidden)))
            }
            1 => {
                let value = [Priority::Normal, Priority::High][self.dice.roll(2)];
                sets(id, TaskField::Priority { value })
            }
            2 => sets(id, TaskField::Owner { value: person }),
            3 | 4 => {
                let stages: Vec<_> = project.stages.iter().map(|it| it.id).collect();
                to_stage(id, self.dice.pick(&stages)?)
            }
            5 | 6 => joins(id, self.dice.pick(&near).filter(|_| self.dice.roll(4) > 0)),
            7 => {
                let field = project.fields.first()?;
                let option = field.options.first()?;
                let value = FieldValue::Choice { option: option.id };
                let value = (self.dice.roll(3) > 0).then_some(value);
                fills(id, field.id, value)
            }
            8 => Command::PlaceTask {
                task: id,
                after: self.dice.pick(&all),
            },
            9 => {
                self.gone.tasks.push(id);
                Command::DeleteTask { task: id }
            }
            10 | 11 => {
                let kinds = [RelationKind::BlockedBy, RelationKind::Related];
                let kind = self.dice.pick(&kinds).filter(|_| self.dice.roll(4) > 0);
                relates(id, self.dice.pick(&all)?, kind)
            }
            12 | 13 => helps(id, person, self.dice.roll(3) > 0),
            14 | 15 => {
                let tag = self.dice.pick(&usable_tags(copy, hidden))?;
                let before = self.dice.pick(&task.details.tags);
                Command::TagTask {
                    task: id,
                    tag,
                    is_on: self.dice.roll(3) > 0,
                    before: before.filter(|it| *it != tag),
                }
            }
            16 => {
                if hidden {
                    self.marked.insert(id);
                }
                let text = self.word(hidden);
                adds_step(id, new_step(&text), None)
            }
            _ => {
                let projects: Vec<_> = copy.projects().map(|it| it.id).collect();
                let to = self.dice.pick(&projects)?;
                let parts = tasks.iter().filter(|it| it.details.whole == Some(id));
                let mut moving = parts.map(|it| it.id).chain([id]);
                // The next one of a series has the words of the one before.
                let has_secret = |id: TaskId| {
                    let Some(task) = copy.task(id) else {
                        return false;
                    };
                    // A tag that is on a shared task is everyone's, with its name.
                    let mut tags = copy.tags().filter(|it| it.private_in.is_some());
                    serde_json::to_string(task).unwrap().contains(&self.secret)
                        || tags.any(|it| task.details.tags.contains(&it.id))
                };
                if hidden && !self.is_current {
                    return None;
                }
                if hidden && moving.any(|it| self.marked.contains(&it) || has_secret(it)) {
                    return None;
                }
                moves(id, task.project, to)
            }
        })
    }

    /// Something to do with a project and what every task in it can have.
    fn around(&mut self, copy: &Copy) -> Option<Command> {
        let projects: Vec<_> = copy.projects().collect();
        let project = self.dice.pick(&projects)?;
        let hidden = project.is_private;
        let word = self.word(hidden);
        let stages: Vec<_> = project.stages.iter().map(|it| it.id).collect();
        let field = project.fields.first();
        let kinds = [StageKind::InProgress, StageKind::Done];
        Some(match self.dice.roll(12) {
            0 | 1 if hidden => return None,
            0 => Command::CreateProject(new_project(&word, &self.prefix())),
            1 => renames_project(project.id, &word),
            2 => archives(project.id, self.dice.roll(3) == 0),
            3 => {
                let kind = self.dice.pick(&kinds)?;
                Command::AddStage(new_stage(project.id, kind, &word))
            }
            4 => Command::ChangeStage {
                stage: self.dice.pick(&stages)?,
                to: StageField::Name { value: Some(word) },
                only_if: None,
            },
            5 => Command::PlaceStage {
                stage: self.dice.pick(&stages)?,
                after: self.dice.pick(&stages),
            },
            6 | 7 => {
                let stage = self.dice.pick(&stages)?;
                self.gone.stages.push(stage);
                let into = self.dice.pick(&stages)?;
                Command::DeleteStage { stage, into }
            }
            8 if project.fields.len() < 3 => {
                let new = new_field(project.id, FieldKind::Choice, &word, &[&word]);
                Command::AddField(new)
            }
            8 | 9 => {
                let field = field?.id;
                self.gone.fields.push(field);
                Command::DeleteField { field }
            }
            10 => Command::ChangeField {
                field: field?.id,
                to: FieldTrait::Name { value: word },
                only_if: None,
            },
            _ => {
                let option = field?.options.first()?.id;
                self.gone.options.push(option);
                Command::DeleteOption { option }
            }
        })
    }

    /// Something to do with a tag or a step.
    fn small(&mut self, copy: &Copy) -> Option<Command> {
        let tags: Vec<&Tag> = copy.tags().filter(|it| it.fate.is_none()).collect();
        Some(match self.dice.roll(12) {
            0 | 1 => {
                let own = copy.projects().find(|it| it.is_private)?.id;
                let hidden = self.dice.roll(2) == 0;
                let word = self.word(hidden);
                creates_tag(tag_id(), &word, hidden.then_some(own))
            }
            2 => {
                let tag = self.dice.pick(&tags)?;
                let word = self.word(tag.private_in.is_some());
                Command::ChangeTag {
                    tag: tag.id,
                    to: LabelField::Name { value: word },
                    only_if: None,
                }
            }
            3 => {
                let [tag, into] = [self.dice.pick(&tags)?.id, self.dice.pick(&tags)?.id];
                Command::MergeTag { tag, into }
            }
            4 => {
                let tag = self.dice.pick(&tags)?.id;
                self.gone.tags.push(tag);
                Command::DeleteTag { tag }
            }
            5 => {
                let merged = copy.tags().filter_map(|it| match it.fate {
                    Some(TagFate::MergedInto { tag }) => Some((it.id, tag)),
                    _ => None,
                });
                let (tag, from) = self.dice.pick(&merged.collect::<Vec<_>>())?;
                Command::RestoreTag {
                    tag,
                    from: Some(from),
                }
            }
            6 | 7 => {
                let (_, step, _) = self.step(copy)?;
                let is_done = self.dice.roll(3) > 0;
                sets_step(step, StepField::Done { is_done })
            }
            8 => {
                let (_, step, _) = self.step(copy)?;
                let value = self.dice.pick(&self.people);
                sets_step(step, StepField::Owner { value })
            }
            9 => {
                let (task, step, _) = self.step(copy)?;
                let steps = &copy.task(task)?.details.steps;
                let after = steps.iter().map(|it| it.id).rfind(|it| *it != step);
                Command::PlaceStep { step, after }
            }
            _ => {
                let (_, step, _) = self.step(copy)?;
                self.gone.steps.push(step);
                Command::DeleteStep { step }
            }
        })
    }

    /// Something that is said about a task, or hangs on it.
    fn around_a_task(&mut self, copy: &Copy) -> Option<Command> {
        let tasks = copy.tasks();
        let task = self.dice.pick(&tasks)?;
        let hidden = is_private(copy, task.project);
        let word = self.word(hidden);
        let comments: Vec<_> = tasks.iter().flat_map(|it| copy.comments(it.id)).collect();
        let own = comments.iter().filter(|it| it.author == self.person.id);
        let own: Vec<_> = own.copied().collect();
        let messages = copy.messages().into_iter();
        let messages = messages.filter(|it| it.author == self.person.id && !it.shares_task);
        let messages: Vec<_> = messages.map(|it| it.id).collect();
        let templates = copy.records.values().filter_map(|it| match it {
            Record::Template(it) => Some((it.id, it.project)),
            _ => None,
        });
        let templates: Vec<_> = templates.collect();
        Some(match self.dice.roll(20) {
            0..=4 => {
                if hidden {
                    self.marked.insert(task.id);
                }
                let mut new = new_comment(task.id, &word, &[]);
                new.answers = self.dice.pick(&copy.comments(task.id)).map(|it| it.id);
                Command::AddComment(new)
            }
            5 => {
                let comment = self.dice.pick(&own)?;
                let word = self.word(is_private(copy, comment.project));
                edits(comment.id, &word)
            }
            6 | 7 => {
                let comment = self.dice.pick(&own)?.id;
                self.gone.comments.push(comment);
                Command::DeleteComment { comment }
            }
            8 => likes(self.dice.pick(&comments)?.id, self.dice.roll(3) > 0),
            9 | 10 => {
                let every = [Repeat::Day, Repeat::WorkDay, Repeat::Month { day: 31 }];
                let every = self.dice.pick(&every);
                repeats(task.id, every.filter(|_| self.dice.roll(5) > 0))
            }
            11 => {
                let file = self.fresh.pop()?;
                if self.dice.roll(2) == 0 {
                    if hidden {
                        self.marked.insert(task.id);
                    }
                    Command::AddComment(new_comment(task.id, "", &[file]))
                } else {
                    Command::AddTaskFiles {
                        task: task.id,
                        files: vec![file],
                    }
                }
            }
            12 => {
                let held = tasks.iter().filter(|it| !it.details.files.is_empty());
                let held = self.dice.pick(&held.collect::<Vec<_>>())?;
                let file = held.details.files[0].file.id;
                self.gone.files.push((held.id, file));
                Command::RemoveTaskFile {
                    task: held.id,
                    file,
                }
            }
            13 | 14 => links(
                self.dice.pick(&messages)?,
                (self.dice.roll(4) > 0).then_some(task.id),
            ),
            15 => Command::SendMessage(shares(self.umum, task.id)),
            16 => says(message_id(), self.umum, "Soal itu"),
            17 => {
                let plan = plan_of(&word, self.person.id);
                Command::SaveTemplate(new_template(task.project, &word, vec![plan]))
            }
            18 => {
                let (template, project) = self.dice.pick(&templates)?;
                Command::RenameTemplate {
                    template,
                    name: self.word(is_private(copy, project)),
                    only_if: None,
                }
            }
            _ => {
                let (template, _) = self.dice.pick(&templates)?;
                self.gone.templates.push(template);
                Command::DeleteTemplate { template }
            }
        })
    }

    fn prefix(&mut self) -> String {
        let letter = |it: usize| char::from(b'A' + u8::try_from(it).unwrap());
        (0..3).map(|_| letter(self.dice.roll(26))).collect()
    }

    fn back(&mut self) -> Option<Command> {
        let gone = &mut self.gone;
        Some(match self.dice.roll(12) {
            8 | 9 => Command::RestoreComment {
                comment: gone.comments.pop()?,
            },
            10 => {
                let (task, file) = gone.files.pop()?;
                Command::RestoreTaskFile { task, file }
            }
            11 => Command::RestoreTemplate {
                template: gone.templates.pop()?,
            },
            0..=2 => Command::RestoreTask {
                task: gone.tasks.pop()?,
            },
            3 => Command::RestoreStage {
                stage: gone.stages.pop()?,
            },
            4 => Command::RestoreStep {
                step: gone.steps.pop()?,
            },
            5 => Command::RestoreTag {
                tag: gone.tags.pop()?,
                from: None,
            },
            6 => Command::RestoreField {
                field: gone.fields.pop()?,
            },
            _ => Command::RestoreOption {
                option: gone.options.pop()?,
            },
        })
    }

    fn anything(&mut self, copy: &Copy) -> Command {
        loop {
            let command = match self.dice.roll(17) {
                0 | 1 => self.create(copy),
                2 => self.back(),
                3 | 4 => self.around(copy),
                5 | 6 => self.small(copy),
                7..=10 => self.around_a_task(copy),
                _ => self.on_a_task(copy),
            };
            if let Some(command) = command {
                return command;
            }
        }
    }

    fn create(&mut self, copy: &Copy) -> Option<Command> {
        let projects: Vec<_> = copy.projects().collect();
        let project = self.dice.pick(&projects)?;
        let owner = if project.is_private {
            self.person.id
        } else {
            self.dice.pick(&self.people)?
        };
        // Some in the private project have no secret, so that they can go out.
        let is_open = project.is_private && self.dice.roll(2) == 0;
        let new = if is_open {
            new_task(project.id, "terbuka", owner)
        } else {
            let details = self.details(project, copy);
            let new = with(project.id, &self.word(project.is_private), owner, details);
            if project.is_private {
                self.marked.insert(new.id);
            }
            new
        };
        Some(if self.dice.roll(3) == 0 {
            let more = new_task(project.id, "terbuka", owner);
            Command::CreateTasks {
                tasks: vec![new, more],
            }
        } else {
            Command::CreateTask(new)
        })
    }
}

fn is_private(copy: &Copy, project: ProjectId) -> bool {
    copy.projects().any(|it| it.id == project && it.is_private)
}

/// A private one only on private tasks, because it is everyone's otherwise.
fn usable_tags(copy: &Copy, hidden: bool) -> Vec<TagId> {
    let tags = copy.tags().filter(|it| it.fate.is_none());
    let tags = tags.filter(|it| hidden || it.private_in.is_none());
    tags.map(|it| it.id).collect()
}

fn name_of(command: &Command) -> String {
    let command = serde_json::to_value(command).unwrap();
    command["command"].as_str().unwrap().to_owned()
}

struct Ended {
    copy: Copy,
    heard: String,
    accepted: BTreeMap<String, usize>,
}

/// Works for a while, and loses the connection again and again.
async fn walk(world: &World, person: &Person, seed: u64) -> Ended {
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let mut fresh = Vec::new();
    for _ in 0..6 {
        fresh.push(person.task_file("berkas.pdf").await);
    }
    let mut walker = Walker {
        person,
        dice: Dice(seed),
        people: [rani.id, world.dewi.id, world.budi.id],
        secret: format!("rahasia-{}", person.id.get()),
        marked: BTreeSet::new(),
        is_current: true,
        gone: Gone::default(),
        fresh,
        umum,
    };
    let mut copy = person.copy().await;
    let mut heard = String::new();
    let mut accepted = BTreeMap::new();
    for round in 0..14 {
        let mut live = person.follow(&copy).await;
        // Looks at a few tasks, as someone who opens them.
        for _ in 0..4 {
            let tasks: Vec<_> = copy.tasks().iter().map(|it| it.id).collect();
            if let Some(task) = walker.dice.pick(&tasks) {
                let before = copy.held.get(&task).copied();
                let before = before.filter(|it| it.0 > 1);
                copy.load(&mut live, Load::Comments { task, before }).await;
            }
        }
        if person.id == rani.id {
            // The guest comes and goes, and with them all that they see.
            let budi = world.budi.id;
            let command = if round % 3 == 1 {
                Command::RemoveFromChannel {
                    conversation: umum,
                    member: budi,
                }
            } else {
                Command::AddToChannel {
                    conversation: umum,
                    members: vec![budi],
                }
            };
            person.send(&batch(vec![command])).await;
        }
        for turn in 1..=22 {
            let command = walker.anything(&copy);
            let name = name_of(&command);
            // Whoever does not know that something became everyone's would write
            // a secret into it.
            let opens = [
                "move_task",
                "tag_task",
                "create_task",
                "create_tasks",
                "create_tag",
                "merge_tag",
                "restore_tag",
            ];
            let opens = opens.contains(&name.as_str());
            let answer = person.send(&batch(vec![command])).await;
            if answer.outcome == Outcome::Accepted {
                *accepted.entry(name).or_default() += 1;
            }
            // The cable is cut before the last one arrives.
            walker.is_current = opens || (turn < 22 && walker.dice.roll(3) > 0);
            if walker.is_current {
                copy.follow_to(&mut live, answer.seq).await;
            }
        }
        heard.push_str(&live.heard);
    }
    Ended {
        copy,
        heard,
        accepted,
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn everyone_ends_with_the_same_tasks(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = rani.project("Gudang").await;
    world.make_guest(budi).await;
    world.link(rani.channel("umum").await, gudang).await;
    let ends = tokio::join!(
        walk(&world, rani, 11),
        walk(&world, dewi, 12),
        walk(&world, budi, 13)
    );
    let last = rani.snapshot().await.seq;
    assert!(last > Seq(200), "enough happened: {last:?}");
    let mut done = BTreeMap::<String, usize>::new();
    let people = [rani, dewi, budi];
    for (person, end) in people.into_iter().zip([ends.0, ends.1, ends.2]) {
        let mut copy = end.copy;
        let mut live = person.follow(&copy).await;
        copy.follow_to(&mut live, last).await;
        copy.must_match(person).await;
        for (name, count) in end.accepted {
            *done.entry(name).or_default() += count;
        }
        let heard = end.heard + &live.heard;
        // Otherwise it would say nothing that the others did not hear theirs.
        assert!(heard.contains(&format!("rahasia-{}", person.id.get())));
        let own = copy.projects().find(|it| it.is_private).unwrap().id;
        assert!(heard.contains(&format!("\"project\":{},", own.get())));
        for other in people.into_iter().filter(|it| it.id != person.id) {
            let secret = format!("rahasia-{}", other.id.get());
            assert!(!heard.contains(&secret), "{:?} heard {secret}", person.id);
            let own = other.copy().await;
            let own = own.projects().find(|it| it.is_private).unwrap().id;
            assert!(!copy.has(Scope::Project { id: own }));
            let named = format!("\"project\":{}", own.get());
            assert!(!heard.contains(&format!("{named},")), "{named}");
            assert!(!heard.contains(&format!("{named}}}")), "{named}");
        }
    }
    // Which rare ones are refused depends on the IDs, which are never the same.
    assert!(done.len() >= 40, "{} kinds: {done:?}", done.len());

    // What the words of the history say fits the tasks, one number each.
    let entries = "SELECT count(*) FROM task_changes c JOIN tasks t
            ON t.workspace_id = c.workspace_id AND t.id = c.task_id
        WHERE c.number > t.last_change";
    assert_eq!(world.number(entries).await, 0);
    let created = "SELECT count(*) FROM tasks t WHERE NOT EXISTS (SELECT 1 FROM task_changes c
        WHERE c.workspace_id = t.workspace_id AND c.task_id = t.id)";
    assert_eq!(world.number(created).await, 0);
    let twice = "SELECT count(*) FROM (SELECT 1 FROM task_keys
        GROUP BY workspace_id, project_id, number HAVING count(*) > 1) it";
    assert_eq!(world.number(twice).await, 0);
    world.counts_every_byte().await;
}
