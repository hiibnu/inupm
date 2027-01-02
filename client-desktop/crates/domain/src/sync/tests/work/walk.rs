//! Three people do anything there is to do with projects and tasks, in any
//! order that a die comes up with, and take it back in any order too.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use inupm_protocol as wire;
use wire::{Command, Epoch, RecordKey};

use super::{
    super::{
        client::Request,
        draft,
        server::{BUDI, OWN},
        walk::{Dice, keep_little},
    },
    *,
};
use crate::{
    Amount, Due, FieldId, FieldKind, FieldValue, GoalStatus, Group, MemberId, PlaceChange,
    Placement, ProjectDraft, ProjectFacts, ProjectId, Relation, RelationChange, SetupChange,
    StageId, StepId, StepMove, StepTask, TagChange, TagId, TaskStatus, Workspace,
    steps::DeletedStep, sync::UnsentPlace, task::DeletedTask,
};

/// What a person can still take back.
enum Notice {
    Setup(SetupChange),
    Tag(TagChange),
    Tagging(TaskId, Vec<TagId>, Vec<TagId>),
    Step(DeletedStep),
    Order(StepMove),
    Place(PlaceChange),
    Relation(RelationChange),
    Made(StepTask),
    Copies(Vec<TaskId>),
    Task(Box<DeletedTask>),
}

struct Walk {
    dice: Dice,
    texts: u32,
}

const NAMES: [&str; 7] = ["rak", "Rak", "gudang", "kasir", "stok", "Stok", "baru"];

impl Walk {
    fn text(&mut self) -> String {
        self.texts += 1;
        format!("kata {}", self.texts)
    }

    /// Few of them, so that people run into each other.
    fn name(&mut self) -> &'static str {
        self.dice.pick(&NAMES).expect("one")
    }

    fn act(&mut self, data: &mut Workspace, notices: &mut Vec<Notice>) {
        match self.dice.roll(46) {
            0 => self.project(data),
            1..=3 => self.stage(data, notices),
            4..=6 => self.field(data, notices),
            7 | 8 | 15 | 16 => self.tag(data, notices),
            9 | 10 => {
                if let Some(project) = self.any_project(data) {
                    let title = self.text();
                    data.create_task(&draft(&title, project.0));
                }
            }
            12 => {
                if let Some(task) = self.task(data) {
                    let has_parts = self.dice.roll(2) == 0;
                    let copies = data.duplicate_task(task, &self.text(), has_parts);
                    notices.push(Notice::Copies(copies));
                }
            }
            13 => {
                let deleted = self.task(data).and_then(|it| data.delete_task(it));
                notices.extend(deleted.map(|it| Notice::Task(Box::new(it))));
            }
            11 | 14 => {
                if let (Some(task), Some(project)) = (self.task(data), self.any_project(data)) {
                    let change = data.move_to_project(task, project);
                    notices.extend(change.map(Notice::Place));
                }
            }
            17..=37 => {
                if let Some(task) = self.task(data) {
                    self.change(data, notices, task);
                }
            }
            _ => {
                if !notices.is_empty() {
                    let ix = self.dice.roll(notices.len());
                    undo(data, notices.swap_remove(ix));
                }
            }
        }
    }

    fn any_project(&mut self, data: &Workspace) -> Option<ProjectId> {
        let ids: Vec<_> = data.projects().into_iter().map(|it| it.id).collect();
        self.dice.pick(&ids)
    }

    fn task(&mut self, data: &Workspace) -> Option<TaskId> {
        let there = data.task_order.iter().copied();
        let there: Vec<_> = there.filter(|id| data.task(*id).is_some()).collect();
        self.dice.pick(&there)
    }

    fn project(&mut self, data: &mut Workspace) {
        let Some(id) = self.any_project(data) else {
            return;
        };
        match self.dice.roll(7) {
            0 | 1 if data.projects.len() < 6 => {
                let name = self.name().to_owned();
                let prefix = self.dice.pick(&["RA", "RB", "RC"]).expect("one").to_owned();
                _ = data.create_project(&ProjectDraft { name, prefix });
            }
            2 => _ = data.rename_project(id, self.name()),
            3 => _ = data.set_project_archived(id, true),
            4 => {
                let health = self.dice.pick(&GoalStatus::ALL);
                let client: Arc<str> = self.name().into();
                let deadline = self.dice.pick(&[90, 99, 120]);
                let facts = ProjectFacts {
                    category: Arc::clone(&client),
                    client,
                    deadline,
                    health,
                };
                _ = data.set_project_facts(id, facts);
            }
            5 => {
                let everyone: Vec<_> = data.members().iter().map(|it| it.id).collect();
                let one = self.dice.pick(&everyone).expect("one");
                _ = data.set_project_members(id, self.dice.roll(3) == 0, &[one]);
            }
            _ => {
                let closed: Vec<_> = data.archived_projects().iter().map(|it| it.id).collect();
                if let Some(id) = self.dice.pick(&closed) {
                    data.set_project_archived(id, false);
                }
            }
        }
    }

    fn stage(&mut self, data: &mut Workspace, notices: &mut Vec<Notice>) {
        let Some(project) = self.any_project(data) else {
            return;
        };
        let ids: Vec<_> = data.stages(project).map(|it| it.id).collect();
        let (one, other) = (self.dice.pick(&ids), self.dice.pick(&ids));
        let (one, other): (StageId, StageId) = one.zip(other).expect("a project has some");
        let change = match self.dice.roll(6) {
            0 => {
                let kind = self.dice.pick(&TaskStatus::ALL).expect("one");
                _ = data.add_stage(project, self.name(), kind);
                None
            }
            1 => data.rename_stage(one, self.name()).ok().flatten(),
            2 => data.recolor_stage(one, Some(self.dice.roll(5) as u64)),
            3 => {
                data.move_stage(one, self.dice.roll(2) == 0);
                None
            }
            _ => data.delete_stage(one, other),
        };
        notices.extend(change.map(Notice::Setup));
    }

    fn a_field(&mut self, data: &Workspace, project: ProjectId) -> Option<FieldId> {
        let ids: Vec<_> = data.fields(project).map(|it| it.id).collect();
        self.dice.pick(&ids)
    }

    fn field(&mut self, data: &mut Workspace, notices: &mut Vec<Notice>) {
        let Some(project) = self.any_project(data) else {
            return;
        };
        let known = self.a_field(data, project);
        let Some(id) = known.filter(|_| self.dice.roll(5) > 0) else {
            let kinds = [
                FieldKind::Text,
                FieldKind::Number,
                FieldKind::Choice,
                FieldKind::Choice,
                FieldKind::Date,
                FieldKind::Person,
                FieldKind::Checkbox,
            ];
            let kind = self.dice.pick(&kinds).expect("one");
            if let Ok(field) = data.add_field(project, self.name(), kind)
                && kind == FieldKind::Choice
            {
                _ = data.add_option(field, self.name());
                _ = data.add_option(field, self.name());
            }
            return;
        };
        let options = data.field(id).map_or_else(Vec::new, |it| {
            it.options().map(|it| it.id).collect::<Vec<_>>()
        });
        let option = self.dice.pick(&options);
        let change = match (self.dice.roll(7), option) {
            (0, _) => data.rename_field(id, self.name()).ok().flatten(),
            (1, _) => {
                data.show_field(id, self.dice.roll(2) == 0);
                None
            }
            (2, _) => data.delete_field(id),
            (3 | 4, Some(option)) => data.delete_option(id, option),
            (5, Some(option)) => data.rename_option(id, option, self.name()).ok().flatten(),
            _ => {
                _ = data.add_option(id, self.name());
                None
            }
        };
        notices.extend(change.map(Notice::Setup));
    }

    fn a_tag(&mut self, data: &Workspace) -> Option<TagId> {
        let ids: Vec<_> = data.used_tags().iter().map(|it| it.id).collect();
        self.dice.pick(&ids)
    }

    fn tag(&mut self, data: &mut Workspace, notices: &mut Vec<Notice>) {
        let (Some(one), Some(other)) = (self.a_tag(data), self.a_tag(data)) else {
            return;
        };
        let change = match self.dice.roll(5) {
            0 | 1 => data.rename_tag(one, self.name()).ok().flatten(),
            2 => data.recolor_tag(one, self.dice.roll(5) as u64),
            3 => data.delete_tag(one),
            _ => data.merge_tags(one, other),
        };
        notices.extend(change.map(Notice::Tag));
    }

    fn person(&mut self) -> MemberId {
        MemberId(self.dice.pick(&[RANI, DEWI, BUDI]).expect("one"))
    }

    fn change(&mut self, data: &mut Workspace, notices: &mut Vec<Notice>, id: TaskId) {
        let task = data.task(id).expect("it was picked").clone();
        let steps: Vec<StepId> = task.steps.iter().map(|it| it.id).collect();
        let step = self.dice.pick(&steps);
        match (self.dice.roll(20), step) {
            (0, _) => _ = data.rename_task(id, &self.text()),
            (1 | 2, _) => {
                let stages: Vec<_> = data.stages(task.project).map(|it| it.id).collect();
                data.set_task_stage(id, self.dice.pick(&stages).expect("one"));
            }
            (3, _) => _ = data.set_task_owner(id, self.person()),
            (4, _) => {
                let people = [self.person(), self.person()];
                data.set_helpers(id, &people[..self.dice.roll(3)]);
            }
            (5 | 6, _) => {
                let before = data.tags_on(&task);
                let Ok(tag) = data.tag_named(self.name()) else {
                    return;
                };
                let is_on = !before.contains(&tag);
                data.set_tagged(id, tag, is_on);
                let after = data.tags_on(data.task(id).expect("it"));
                notices.push(Notice::Tagging(id, before, after));
            }
            (7, _) => {
                let mut tags = data.tags_on(&task);
                tags.reverse();
                data.set_tags(id, &tags);
            }
            (8, _) => self.value(data, id, task.project),
            (9 | 10, _) => {
                let other = self.task(data);
                let to = other.filter(|_| self.dice.roll(4) > 0);
                let change = data.set_parent(id, to);
                notices.extend(change.map(Notice::Place));
            }
            (11, _) => _ = data.create_subtask(id, &self.text()),
            (12 | 13, _) => {
                let other = self.task(data).expect("at least this one");
                let all = [Relation::BlockedBy, Relation::Blocks, Relation::Related];
                let to = self.dice.pick(&all).filter(|_| self.dice.roll(5) > 0);
                let change = data.set_relation(id, other, to).ok();
                notices.extend(change.map(Notice::Relation));
            }
            (14, _) => {
                let other = self.task(data).expect("at least this one");
                data.move_task(id, Group::Status(task.status), Placement::After(other));
            }
            (15 | 16, Some(step)) => self.step(data, notices, id, step),
            (17, Some(step)) => {
                let before = self.dice.pick(&steps).filter(|_| self.dice.roll(4) > 0);
                let change = data.move_step(id, step, before);
                notices.extend(change.map(Notice::Order));
            }
            (18, Some(step)) => {
                let change = data.make_step_a_task(id, step, self.dice.roll(2) == 0);
                if let Some(change) = &change {
                    // Its words are those of the step, which may be refused
                    // elsewhere.
                    data.rename_task(change.made, &self.text());
                }
                notices.extend(change.map(Notice::Made));
            }
            _ => _ = data.add_step(id, &self.text()),
        }
    }

    fn value(&mut self, data: &mut Workspace, id: TaskId, project: ProjectId) {
        let Some(field) = self.a_field(data, project) else {
            return;
        };
        let known = data.field(field).expect("it was picked");
        let options: Vec<_> = known.options().map(|it| it.id).collect();
        let value = match known.kind {
            FieldKind::Text => Some(FieldValue::Text(self.text().into())),
            FieldKind::Number => Some(FieldValue::Number(Amount::whole(
                i64::try_from(self.dice.roll(4)).expect("small"),
            ))),
            FieldKind::Choice => self.dice.pick(&options).map(FieldValue::Choice),
            FieldKind::Date => Some(FieldValue::Date(200)),
            FieldKind::Person => Some(FieldValue::Person(self.person())),
            FieldKind::Checkbox => Some(FieldValue::Checked),
        };
        let value = value.filter(|_| self.dice.roll(5) > 0);
        data.set_task_field(id, field, value);
    }

    fn step(&mut self, data: &mut Workspace, notices: &mut Vec<Notice>, id: TaskId, step: StepId) {
        match self.dice.roll(6) {
            0 => _ = data.toggle_step(id, step),
            1 => _ = data.rename_step(id, step, &self.text()),
            2 => _ = data.set_step_owner(id, step, Some(self.person())),
            3 => _ = data.set_step_due(id, step, Some(Due::on(201))),
            _ => notices.extend(data.delete_step(id, step).map(Notice::Step)),
        }
    }
}

fn undo(data: &mut Workspace, notice: Notice) {
    match notice {
        Notice::Setup(it) => _ = data.undo_setup(it),
        Notice::Tag(it) => _ = data.undo_tag_change(it),
        Notice::Tagging(task, before, after) => _ = data.undo_tagging(task, &before, &after),
        Notice::Step(it) => _ = data.restore_step(&it),
        Notice::Order(it) => _ = data.undo_step_move(&it),
        Notice::Place(it) => _ = data.undo_place(&it),
        Notice::Relation(it) => _ = data.undo_relation(it),
        Notice::Made(it) => _ = data.undo_step_task(&it),
        Notice::Copies(it) => _ = data.unmake_tasks(&it),
        Notice::Task(it) => _ = data.restore_task(&it),
    }
}

type Title = (usize, String);
type Titles = BTreeMap<Title, BTreeSet<wire::TaskId>>;

/// Titles that were on a disk have to end up somewhere, and only once.
#[derive(Default)]
struct Promises {
    saved: Titles,
    /// Also those that never came to a disk.
    made: Titles,
    /// What was said on a task without files, once it was on a disk.
    said: BTreeMap<Title, wire::CommentId>,
}

impl Promises {
    fn note(&mut self, who: usize, client: &Client, is_saved: bool) {
        let entries = client.replica.queue.iter();
        for command in entries.flat_map(|it| &it.batch.commands) {
            let new = match command {
                Command::CreateTask(task) => std::slice::from_ref(task),
                Command::CreateTasks { tasks } => &tasks[..],
                Command::AddComment(it) if is_saved && it.files.is_empty() => {
                    self.said.insert((who, it.body.clone()), it.id);
                    &[]
                }
                _ => &[],
            };
            for task in new {
                let title = (who, task.title.clone());
                if is_saved {
                    self.saved.entry(title.clone()).or_default().insert(task.id);
                }
                self.made.entry(title).or_default().insert(task.id);
            }
        }
    }

    /// The parts of a copy have the titles of the parts, so they are counted.
    fn check(&self, server: &Server, clients: &[Client]) {
        let missing = |ids: &BTreeSet<wire::TaskId>| {
            let ids = ids.iter().map(|id| RecordKey::Task { id: *id });
            ids.filter(|key| !server.knows(*key)).count()
        };
        for ((who, text), id) in &self.said {
            let mut unsent = clients[*who].replica.unsent().iter();
            let is_kept = unsent.any(|it| it.text == *text);
            let has_come = server.knows(RecordKey::Comment { id: *id });
            assert!(has_come != is_kept, "{text:?} {has_come}");
        }
        for (title, made) in &self.made {
            let unsent =
                clients[title.0].replica.unsent().iter().filter(|it| {
                    matches!(it.place, UnsentPlace::NewTask { .. }) && it.text == title.1
                });
            let (unsent, most) = (unsent.count(), missing(made));
            let least = self.saved.get(title).map_or(0, missing);
            let range = least..=most;
            assert!(range.contains(&unsent), "{title:?}: {unsent} of {range:?}");
        }
    }
}

fn walk(seed: u64, steps: u32, has_backups: bool, has_talk: bool) -> usize {
    at(0);
    let mut server = if has_talk {
        Server::with_talk()
    } else {
        Server::with_work()
    };
    let mut clients = [RANI, DEWI, BUDI].map(|me| Client::new(me, &server));
    let mut notices: [Vec<Notice>; 3] = Default::default();
    let mut taken: [Vec<talk::Said>; 3] = Default::default();
    let mut walk = Walk {
        dice: Dice(seed),
        texts: 0,
    };
    let mut promises = Promises::default();
    let mut backup = server.clone();
    clients.iter_mut().for_each(keep_little);
    for step in 0..steps {
        at(i64::from(step / 4));
        let who = walk.dice.roll(clients.len());
        let client = &mut clients[who];
        match walk.dice.roll(27) {
            0..=6 => {
                if has_talk && walk.dice.roll(2) == 0 {
                    let text = walk.text();
                    talk::say(&mut walk.dice, &mut client.root, &mut taken[who], &text);
                } else {
                    walk.act(&mut client.root, &mut notices[who]);
                }
                // Sometimes something else comes first.
                if walk.dice.roll(4) > 0 {
                    client.notice();
                    promises.note(who, client, false);
                }
            }
            7 => {
                client.notice();
                client.save_copy();
                promises.note(who, client, true);
            }
            8 => {
                client.notice();
                client.save();
                promises.note(who, client, true);
            }
            9 if has_talk => client.upload(&mut server),
            10 if has_talk && walk.dice.roll(2) == 0 => {
                if walk.dice.roll(3) == 0 {
                    client.look_everywhere();
                }
                client.ask(&server);
            }
            9..=11 => _ = client.send(),
            12 | 13 => client.reach(&mut server),
            14 | 15 => client.hear(),
            16 | 17 => client.stream(&server),
            18 | 19 => _ = client.receive(),
            20 if walk.dice.roll(3) == 0 => client.cut(),
            21 if client.wire.is_none() => client.connect(&server),
            22 if walk.dice.roll(4) == 0 => {
                client.restart();
                notices[who].clear();
                taken[who].clear();
            }
            // The answer got lost.
            23 if matches!(client.request, Some(Request::Answered(_))) => client.request = None,
            24 if has_backups && walk.dice.roll(8) == 0 => {
                if walk.dice.roll(2) == 0 {
                    backup = server.clone();
                } else {
                    server = backup.clone();
                    let number = u8::try_from(step % 250).expect("small");
                    server.epoch = Epoch::from_bytes([number + 2; 16]);
                    clients.iter_mut().for_each(Client::cut);
                }
            }
            25 if walk.dice.roll(6) == 0 => {
                client.cut();
                client.load(&server);
            }
            _ => {}
        }
    }
    for client in &mut clients {
        client.notice();
        client.save();
        client.cut();
    }
    for _ in 0..2 {
        for client in &mut clients {
            client.settle(&mut server);
        }
    }
    assert_same(&server, &clients.iter().collect::<Vec<_>>());
    if has_talk {
        talk::assert_same_talk(&mut server, &mut clients.iter_mut().collect::<Vec<_>>());
    }
    if !has_backups {
        promises.check(&server, &clients);
    }
    let own = ProjectId(OWN);
    assert!(clients[1..].iter().all(|it| it.root.project(own).is_none()));
    clients.iter().map(|client| client.refused.len()).sum()
}

fn walks(seeds: std::ops::Range<u64>, steps: u32, has_backups: bool, has_talk: bool) {
    let (mut refused, count) = (0, seeds.clone().count());
    for seed in seeds {
        let walked = std::panic::catch_unwind(|| walk(seed, steps, has_backups, has_talk));
        refused += walked.unwrap_or_else(|_| panic!("the walk with seed {seed} went wrong"));
    }
    // Or the walks avoid what is hard.
    assert!(refused > count / 4, "only {refused} refusals");
}

#[test]
fn any_order_of_work_ends_the_same_for_everyone() {
    walks(0..20, 700, false, false);
}

#[test]
fn work_also_ends_the_same_after_a_backup() {
    walks(1000..1010, 700, true, false);
}

#[test]
fn any_order_of_work_and_talk_ends_the_same_for_everyone() {
    walks(2000..2020, 700, false, true);
}

#[test]
fn talk_also_ends_the_same_after_a_backup() {
    walks(3000..3010, 700, true, true);
}
